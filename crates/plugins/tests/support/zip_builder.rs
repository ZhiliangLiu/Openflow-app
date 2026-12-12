use std::io::Write;

use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};

const LOCAL_HEADER_SIGNATURE: u32 = 0x0403_4b50;
const CENTRAL_HEADER_SIGNATURE: u32 = 0x0201_4b50;
const EOCD_SIGNATURE: u32 = 0x0605_4b50;
const ZIP64_EOCD_SIGNATURE: u32 = 0x0606_4b50;
const ZIP64_EOCD_LOCATOR_SIGNATURE: u32 = 0x0706_4b50;
const VERSION_NEEDED: u16 = 20;
const UNIX_VERSION_MADE_BY: u16 = 30;
const UTF8_FLAG: u16 = 0x0800;
const ENCRYPTED_FLAG: u16 = 0x0001;
const DOS_DATE_1980_01_01: u16 = 0x0021;

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: Vec<u8>,
    pub local_name: Option<Vec<u8>>,
    pub data: Vec<u8>,
    pub method: u16,
    pub crc32: u32,
    pub compressed_size: u32,
    pub uncompressed_size: u32,
    pub flags: u16,
    pub system: u8,
    pub external_attributes: u32,
    pub local_header_offset: Option<u32>,
    pub write_local_header: bool,
}

impl Entry {
    pub fn stored(name: impl Into<Vec<u8>>, data: impl Into<Vec<u8>>) -> Self {
        let name = name.into();
        let data = data.into();
        Self {
            name,
            local_name: None,
            crc32: crc32(&data),
            compressed_size: data.len() as u32,
            uncompressed_size: data.len() as u32,
            data,
            method: 0,
            flags: UTF8_FLAG,
            system: 3,
            external_attributes: 0o100644 << 16,
            local_header_offset: None,
            write_local_header: true,
        }
    }

    pub fn deflated(name: impl Into<Vec<u8>>, data: impl Into<Vec<u8>>) -> Self {
        let name = name.into();
        let data = data.into();
        let compressed = deflate(&data);
        Self {
            name,
            local_name: None,
            crc32: crc32(&data),
            compressed_size: compressed.len() as u32,
            uncompressed_size: data.len() as u32,
            data: compressed,
            method: 8,
            flags: UTF8_FLAG,
            system: 3,
            external_attributes: 0o100644 << 16,
            local_header_offset: None,
            write_local_header: true,
        }
    }

    pub fn deflated_with_declared_size(
        name: impl Into<Vec<u8>>,
        data: impl Into<Vec<u8>>,
        declared_size: u32,
    ) -> Self {
        let mut entry = Self::deflated(name, data);
        entry.uncompressed_size = declared_size;
        entry
    }

    pub fn with_method(mut self, method: u16) -> Self {
        self.method = method;
        self
    }

    pub fn with_crc(mut self, crc32: u32) -> Self {
        self.crc32 = crc32;
        self
    }

    pub fn encrypted(mut self) -> Self {
        self.flags |= ENCRYPTED_FLAG;
        self
    }

    pub fn with_unix_mode(mut self, mode: u32) -> Self {
        self.system = 3;
        self.external_attributes = mode << 16;
        self
    }

    pub fn with_local_name(mut self, name: impl Into<Vec<u8>>) -> Self {
        self.local_name = Some(name.into());
        self
    }

    pub fn overlapping_at(mut self, offset: u32) -> Self {
        self.local_header_offset = Some(offset);
        self.write_local_header = false;
        self
    }
}

#[derive(Default)]
pub struct ZipBuilder {
    entries: Vec<Entry>,
    disk_number: u16,
    central_disk: u16,
    zip64: bool,
}

impl ZipBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_entries(mut self, entries: impl IntoIterator<Item = Entry>) -> Self {
        self.entries.extend(entries);
        self
    }

    pub fn with_entry(mut self, entry: Entry) -> Self {
        self.entries.push(entry);
        self
    }

    pub fn with_disk(mut self, disk_number: u16) -> Self {
        self.disk_number = disk_number;
        self.central_disk = disk_number;
        self
    }

    pub fn with_zip64(mut self) -> Self {
        self.zip64 = true;
        self
    }

    pub fn build(self) -> Vec<u8> {
        let mut local = Vec::new();
        let mut central_entries: Vec<(u32, &Entry)> = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            let offset = if entry.write_local_header {
                let offset = local.len() as u32;
                write_local_header(&mut local, entry);
                offset
            } else {
                entry.local_header_offset.unwrap_or(0)
            };
            central_entries.push((offset, entry));
        }
        let central_offset = local.len() as u32;
        let mut central = Vec::new();
        for (offset, entry) in &central_entries {
            write_central_header(&mut central, entry, *offset);
        }
        let central_size = central.len() as u32;
        let entry_count = central_entries.len() as u16;
        let mut bytes = local;
        bytes.extend_from_slice(&central);
        if self.zip64 {
            let zip64_offset = bytes.len() as u64;
            write_zip64_eocd(
                &mut bytes,
                central_entries.len() as u64,
                central_size as u64,
                central_offset as u64,
                self.disk_number,
                self.central_disk,
            );
            write_zip64_eocd_locator(&mut bytes, zip64_offset);
            write_eocd(
                &mut bytes,
                self.disk_number,
                self.central_disk,
                0xffff,
                0xffff,
                0xffff_ffff,
                0xffff_ffff,
            );
        } else {
            write_eocd(
                &mut bytes,
                self.disk_number,
                self.central_disk,
                entry_count,
                entry_count,
                central_size,
                central_offset,
            );
        }
        bytes
    }
}

fn write_local_header(bytes: &mut Vec<u8>, entry: &Entry) {
    let name = entry.local_name.as_deref().unwrap_or(&entry.name);
    put_u32(bytes, LOCAL_HEADER_SIGNATURE);
    put_u16(bytes, VERSION_NEEDED);
    put_u16(bytes, entry.flags);
    put_u16(bytes, entry.method);
    put_u16(bytes, 0);
    put_u16(bytes, DOS_DATE_1980_01_01);
    put_u32(bytes, entry.crc32);
    put_u32(bytes, entry.compressed_size);
    put_u32(bytes, entry.uncompressed_size);
    put_u16(bytes, name.len() as u16);
    put_u16(bytes, 0);
    bytes.extend_from_slice(name);
    bytes.extend_from_slice(&entry.data);
}

fn write_central_header(bytes: &mut Vec<u8>, entry: &Entry, local_offset: u32) {
    put_u32(bytes, CENTRAL_HEADER_SIGNATURE);
    put_u16(bytes, (u16::from(entry.system) << 8) | UNIX_VERSION_MADE_BY);
    put_u16(bytes, VERSION_NEEDED);
    put_u16(bytes, entry.flags);
    put_u16(bytes, entry.method);
    put_u16(bytes, 0);
    put_u16(bytes, DOS_DATE_1980_01_01);
    put_u32(bytes, entry.crc32);
    put_u32(bytes, entry.compressed_size);
    put_u32(bytes, entry.uncompressed_size);
    put_u16(bytes, entry.name.len() as u16);
    put_u16(bytes, 0);
    put_u16(bytes, 0);
    put_u16(bytes, 0);
    put_u16(bytes, 0);
    put_u32(bytes, entry.external_attributes);
    put_u32(bytes, local_offset);
    bytes.extend_from_slice(&entry.name);
}

fn write_eocd(
    bytes: &mut Vec<u8>,
    disk_number: u16,
    central_disk: u16,
    entries_this_disk: u16,
    total_entries: u16,
    central_size: u32,
    central_offset: u32,
) {
    put_u32(bytes, EOCD_SIGNATURE);
    put_u16(bytes, disk_number);
    put_u16(bytes, central_disk);
    put_u16(bytes, entries_this_disk);
    put_u16(bytes, total_entries);
    put_u32(bytes, central_size);
    put_u32(bytes, central_offset);
    put_u16(bytes, 0);
}

fn write_zip64_eocd(
    bytes: &mut Vec<u8>,
    entries: u64,
    central_size: u64,
    central_offset: u64,
    disk_number: u16,
    central_disk: u16,
) {
    put_u32(bytes, ZIP64_EOCD_SIGNATURE);
    put_u64(bytes, 44);
    put_u16(bytes, ((3_u16) << 8) | 45);
    put_u16(bytes, 45);
    put_u32(bytes, u32::from(disk_number));
    put_u32(bytes, u32::from(central_disk));
    put_u64(bytes, entries);
    put_u64(bytes, entries);
    put_u64(bytes, central_size);
    put_u64(bytes, central_offset);
}

fn write_zip64_eocd_locator(bytes: &mut Vec<u8>, zip64_eocd_offset: u64) {
    put_u32(bytes, ZIP64_EOCD_LOCATOR_SIGNATURE);
    put_u32(bytes, 0);
    put_u64(bytes, zip64_eocd_offset);
    put_u32(bytes, 1);
}

fn put_u16(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut Vec<u8>, value: u64) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.update(data);
    crc.sum()
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    if encoder.write_all(data).is_err() {
        return Vec::new();
    }
    match encoder.finish() {
        Ok(compressed) => compressed,
        Err(_) => Vec::new(),
    }
}
