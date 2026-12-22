use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use unicode_normalization::UnicodeNormalization;
use zip::read::ZipReadOptions;
use zip::{CompressionMethod, ZipArchive};

use crate::contracts::{
    InspectedPackage, Localization, PackageDigest, PluginError, PluginErrorCode, PluginManifest,
};
use crate::manifest::{
    MAX_LOCALE_BYTES, MAX_MANIFEST_BYTES, parse_json_object, parse_localization, parse_manifest,
    validate_localization,
};

pub const MAX_PACKAGE_BYTES: u64 = 20 * 1024 * 1024;
pub const MAX_UNPACKED_BYTES: u64 = 20 * 1024 * 1024;
pub const MAX_PACKAGE_ENTRIES: usize = 2_000;
pub const MAX_PATH_BYTES: usize = 1024;
pub const MAX_PATH_DEPTH: usize = 32;
pub const MAX_SKILLS_BYTES: u64 = 4 * 1024 * 1024;
pub const MAX_SKILLS_FILES: usize = 256;
pub const MAX_SKILLS_DEPTH: usize = 4;
pub const MAX_TEAMS_BYTES: u64 = 4 * 1024 * 1024;
pub const MAX_TEAMS_FILES: usize = 512;
pub const MAX_TEAMS_DEPTH: usize = 8;
pub const MAX_TOOL_SCHEMA_BYTES: usize = 64 * 1024;
pub const MAX_TOOL_SCHEMA_FILES: usize = 32;

const MAX_PATH_SEGMENT_BYTES: usize = 255;
const EOCD_SIGNATURE: u32 = 0x0605_4b50;
const ZIP64_EOCD_LOCATOR_SIGNATURE: u32 = 0x0706_4b50;
const COMPONENT_MAGIC: [u8; 4] = [0x00, 0x61, 0x73, 0x6d];
const COMPONENT_VERSION: [u8; 4] = [0x0d, 0x00, 0x01, 0x00];

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PackagePath(String);

impl PackagePath {
    pub fn parse(raw: &str) -> Result<Self, PluginError> {
        if raw.is_empty() || raw.len() > MAX_PATH_BYTES {
            return Err(invalid_package());
        }
        if raw.starts_with('/') || raw.contains('\\') || raw.contains(':') {
            return Err(invalid_package());
        }
        if raw
            .bytes()
            .any(|byte| byte == 0 || byte < 0x20 || byte == 0x7f)
        {
            return Err(invalid_package());
        }
        let segments: Vec<&str> = raw.split('/').collect();
        if segments.len() > MAX_PATH_DEPTH {
            return Err(invalid_package());
        }
        for segment in &segments {
            if segment.is_empty() || *segment == "." || *segment == ".." {
                return Err(invalid_package());
            }
            if segment.len() > MAX_PATH_SEGMENT_BYTES {
                return Err(invalid_package());
            }
            if segment.ends_with('.') || segment.ends_with(' ') {
                return Err(invalid_package());
            }
            if is_reserved_device_name(segment) {
                return Err(invalid_package());
            }
        }
        Ok(Self(raw.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for PackagePath {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug)]
pub struct VerifiedPackage {
    manifest: PluginManifest,
    digest: PackageDigest,
    wasm: Vec<u8>,
    locales: BTreeMap<String, String>,
    assets: BTreeMap<PackagePath, Vec<u8>>,
    skills: BTreeMap<PackagePath, Vec<u8>>,
    teams: BTreeMap<PackagePath, Vec<u8>>,
    tools: BTreeMap<PackagePath, Vec<u8>>,
}

impl VerifiedPackage {
    pub fn parse(bytes: &[u8]) -> Result<Self, PluginError> {
        let (package, _, _) = parse_verified(bytes)?;
        Ok(package)
    }

    pub fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    pub fn digest(&self) -> &PackageDigest {
        &self.digest
    }

    pub fn wasm(&self) -> &[u8] {
        &self.wasm
    }

    pub fn locale_json(&self, locale: &str) -> Option<&str> {
        self.locales.get(locale).map(String::as_str)
    }

    pub fn asset(&self, path: &PackagePath) -> Option<&[u8]> {
        self.assets.get(path).map(Vec::as_slice)
    }

    pub fn assets(&self) -> impl Iterator<Item = (&PackagePath, &[u8])> + '_ {
        self.assets
            .iter()
            .map(|(path, bytes)| (path, bytes.as_slice()))
    }

    pub fn skills(&self) -> impl Iterator<Item = (&PackagePath, &[u8])> + '_ {
        self.skills
            .iter()
            .map(|(path, bytes)| (path, bytes.as_slice()))
    }

    pub fn teams(&self) -> impl Iterator<Item = (&PackagePath, &[u8])> + '_ {
        self.teams
            .iter()
            .map(|(path, bytes)| (path, bytes.as_slice()))
    }

    pub fn tools(&self) -> impl Iterator<Item = (&PackagePath, &[u8])> + '_ {
        self.tools
            .iter()
            .map(|(path, bytes)| (path, bytes.as_slice()))
    }

    pub fn localization(&self) -> Result<Localization, PluginError> {
        let mut localization = Localization::default();
        for (locale, text) in &self.locales {
            let entries = parse_localization(locale, text.as_bytes())?;
            localization.insert(locale.clone(), entries);
        }
        Ok(localization)
    }
}

pub fn inspect_package(bytes: &[u8]) -> Result<InspectedPackage, PluginError> {
    let (package, unpacked_bytes, entry_count) = parse_verified(bytes)?;
    Ok(InspectedPackage::new(
        package.manifest().clone(),
        package.digest().clone(),
        bytes.len() as u64,
        unpacked_bytes,
        entry_count,
        false,
    ))
}

fn parse_verified(bytes: &[u8]) -> Result<(VerifiedPackage, u64, usize), PluginError> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_PACKAGE_BYTES {
        return Err(invalid_package());
    }
    let digest = PackageDigest::from_bytes(bytes);
    scan_end_of_central_directory(bytes)?;
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| invalid_package())?;
    let entry_count = archive.len();
    if entry_count == 0 || entry_count > MAX_PACKAGE_ENTRIES {
        return Err(invalid_package());
    }
    if archive.has_duplicate_names() {
        return Err(invalid_package());
    }
    if archive
        .has_overlapping_entries()
        .map_err(|_| invalid_package())?
    {
        return Err(invalid_package());
    }
    archive
        .validate_header_consistency()
        .map_err(|_| invalid_package())?;
    if archive.raw_zip64_extensible_data_sector().is_some() {
        return Err(invalid_package());
    }

    let mut entries = Vec::with_capacity(entry_count);
    let mut declared_total = 0_u64;
    for index in 0..entry_count {
        let entry = archive
            .by_index_data(index)
            .map_err(|_| invalid_package())?;
        let raw_name = entry.name_raw().to_vec();
        let name = std::str::from_utf8(&raw_name).map_err(|_| invalid_package())?;
        if entry.encrypted() || entry.is_symlink() {
            return Err(invalid_package());
        }
        if let Some(mode) = entry.unix_mode() {
            let kind = mode & 0o170000;
            if !matches!(kind, 0 | 0o100000 | 0o40000) {
                return Err(invalid_package());
            }
        }
        let is_directory = entry.is_dir()
            || name.ends_with('/')
            || entry.external_attributes() & 0x10 != 0
            || entry
                .unix_mode()
                .is_some_and(|mode| mode & 0o170000 == 0o40000);
        let method = entry.compression();
        if !matches!(
            method,
            CompressionMethod::Stored | CompressionMethod::Deflated
        ) {
            return Err(invalid_package());
        }
        let declared_size = entry.size();
        let compressed_size = entry.compressed_size();
        if declared_size == u64::MAX || compressed_size == u64::MAX {
            return Err(invalid_package());
        }
        if method == CompressionMethod::Stored && compressed_size != declared_size {
            return Err(invalid_package());
        }
        if is_directory && declared_size != 0 {
            return Err(invalid_package());
        }
        let path = parse_entry_path(name, is_directory)?;
        declared_total = declared_total
            .checked_add(declared_size)
            .ok_or_else(invalid_package)?;
        if declared_total > MAX_UNPACKED_BYTES {
            return Err(invalid_package());
        }
        entries.push(ParsedEntry {
            path,
            is_directory,
            declared_size,
        });
    }
    validate_path_collisions(&entries)?;

    let mut manifest_bytes: Option<Vec<u8>> = None;
    let mut wasm: Option<Vec<u8>> = None;
    let mut locales: BTreeMap<String, String> = BTreeMap::new();
    let mut assets: BTreeMap<PackagePath, Vec<u8>> = BTreeMap::new();
    let mut skills: BTreeMap<PackagePath, Vec<u8>> = BTreeMap::new();
    let mut teams: BTreeMap<PackagePath, Vec<u8>> = BTreeMap::new();
    let mut tools: BTreeMap<PackagePath, Vec<u8>> = BTreeMap::new();
    let mut skills_present = false;
    let mut teams_present = false;
    let mut skills_files = 0_usize;
    let mut teams_files = 0_usize;
    let mut tools_files = 0_usize;
    let mut skills_bytes = 0_u64;
    let mut teams_bytes = 0_u64;
    let mut actual_total = 0_u64;
    for (index, parsed) in entries.iter().enumerate() {
        let mut file = archive
            .by_index_with_options(
                index,
                ZipReadOptions::new().enforce_header_consistency(true),
            )
            .map_err(|_| invalid_package())?;
        let mut data = Vec::new();
        let limit = parsed.declared_size.saturating_add(1);
        file.by_ref()
            .take(limit)
            .read_to_end(&mut data)
            .map_err(|_| invalid_package())?;
        if data.len() as u64 != parsed.declared_size {
            return Err(invalid_package());
        }
        actual_total = actual_total
            .checked_add(data.len() as u64)
            .ok_or_else(invalid_package)?;
        if actual_total > MAX_UNPACKED_BYTES {
            return Err(invalid_package());
        }
        if parsed.is_directory {
            if !data.is_empty() {
                return Err(invalid_package());
            }
            let path = parsed.path.as_str();
            if !allowed_directory_path(path) {
                return Err(invalid_package());
            }
            if path == "skills" || path.starts_with("skills/") {
                validate_assistant_depth(path, "skills", MAX_SKILLS_DEPTH)?;
                skills_present = true;
            } else if path == "teams" || path.starts_with("teams/") {
                validate_assistant_depth(path, "teams", MAX_TEAMS_DEPTH)?;
                teams_present = true;
            } else if path == "tools" || path.starts_with("tools/") {
                validate_assistant_depth(path, "tools", MAX_PATH_DEPTH)?;
            }
            continue;
        }
        let path = parsed.path.as_str();
        if path == "plugin.toml" {
            if manifest_bytes.is_some() {
                return Err(invalid_package());
            }
            if data.len() as u64 > MAX_MANIFEST_BYTES {
                return Err(invalid_package());
            }
            manifest_bytes = Some(data);
        } else if path == "plugin.wasm" {
            if wasm.is_some() {
                return Err(invalid_package());
            }
            wasm = Some(data);
        } else if let Some(locale) = locale_from_path(path) {
            if data.len() > MAX_LOCALE_BYTES {
                return Err(invalid_package());
            }
            let text = String::from_utf8(data).map_err(|_| invalid_package())?;
            if locales.insert(locale.to_owned(), text).is_some() {
                return Err(invalid_package());
            }
        } else if path.starts_with("assets/") {
            assets.insert(parsed.path.clone(), data);
        } else if path.starts_with("skills/") {
            validate_assistant_depth(path, "skills", MAX_SKILLS_DEPTH)?;
            skills_present = true;
            skills_files += 1;
            if skills_files > MAX_SKILLS_FILES {
                return Err(invalid_package());
            }
            skills_bytes = skills_bytes
                .checked_add(data.len() as u64)
                .ok_or_else(invalid_package)?;
            if skills_bytes > MAX_SKILLS_BYTES {
                return Err(invalid_package());
            }
            skills.insert(parsed.path.clone(), data);
        } else if path.starts_with("teams/") {
            validate_assistant_depth(path, "teams", MAX_TEAMS_DEPTH)?;
            teams_present = true;
            teams_files += 1;
            if teams_files > MAX_TEAMS_FILES {
                return Err(invalid_package());
            }
            teams_bytes = teams_bytes
                .checked_add(data.len() as u64)
                .ok_or_else(invalid_package)?;
            if teams_bytes > MAX_TEAMS_BYTES {
                return Err(invalid_package());
            }
            teams.insert(parsed.path.clone(), data);
        } else if path.starts_with("tools/") {
            validate_assistant_depth(path, "tools", MAX_PATH_DEPTH)?;
            if data.len() > MAX_TOOL_SCHEMA_BYTES {
                return Err(invalid_package());
            }
            tools_files += 1;
            if tools_files > MAX_TOOL_SCHEMA_FILES {
                return Err(invalid_package());
            }
            let text = std::str::from_utf8(&data).map_err(|_| invalid_package())?;
            parse_json_object(text)?;
            tools.insert(parsed.path.clone(), data);
        } else {
            return Err(invalid_package());
        }
    }

    let manifest_bytes = manifest_bytes.ok_or_else(invalid_package)?;
    let manifest_text = String::from_utf8(manifest_bytes).map_err(|_| invalid_package())?;
    let manifest = parse_manifest(&manifest_text)?;
    let wasm = wasm.ok_or_else(invalid_package)?;
    validate_component_header(&wasm)?;
    if !locales.contains_key("en") {
        return Err(invalid_package());
    }
    let mut localization = Localization::default();
    for (locale, text) in &locales {
        let entries = parse_localization(locale, text.as_bytes())?;
        localization.insert(locale.clone(), entries);
    }
    validate_localization(&manifest, &localization)?;
    let assistant = manifest.contributions().assistant();
    if assistant.skills() {
        if skills_files == 0 {
            return Err(invalid_package());
        }
    } else if skills_present {
        return Err(invalid_package());
    }
    if assistant.teams() {
        if teams_files == 0 {
            return Err(invalid_package());
        }
    } else if teams_present {
        return Err(invalid_package());
    }
    for tool in assistant.tools() {
        let path = PackagePath::parse(tool.parameters_schema())?;
        if !tools.contains_key(&path) {
            return Err(invalid_package());
        }
    }
    Ok((
        VerifiedPackage {
            manifest,
            digest,
            wasm,
            locales,
            assets,
            skills,
            teams,
            tools,
        },
        actual_total,
        entry_count,
    ))
}

struct ParsedEntry {
    path: PackagePath,
    is_directory: bool,
    declared_size: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EntryKind {
    File,
    Directory,
}

fn parse_entry_path(raw: &str, is_directory: bool) -> Result<PackagePath, PluginError> {
    let name = if is_directory {
        raw.strip_suffix('/').unwrap_or(raw)
    } else {
        raw
    };
    PackagePath::parse(name)
}

fn validate_path_collisions(entries: &[ParsedEntry]) -> Result<(), PluginError> {
    let mut raw_paths: BTreeMap<String, EntryKind> = BTreeMap::new();
    let mut folded_paths: BTreeMap<String, EntryKind> = BTreeMap::new();
    for entry in entries {
        let kind = if entry.is_directory {
            EntryKind::Directory
        } else {
            EntryKind::File
        };
        let raw = entry.path.as_str().to_owned();
        if raw_paths.insert(raw, kind).is_some() {
            return Err(invalid_package());
        }
        let folded = fold_path(entry.path.as_str());
        if folded_paths.insert(folded, kind).is_some() {
            return Err(invalid_package());
        }
    }
    for path in raw_paths.keys() {
        check_prefix_conflicts(path, &raw_paths)?;
    }
    for path in folded_paths.keys() {
        check_prefix_conflicts(path, &folded_paths)?;
    }
    Ok(())
}

fn check_prefix_conflicts(
    path: &str,
    paths: &BTreeMap<String, EntryKind>,
) -> Result<(), PluginError> {
    let segments: Vec<&str> = path.split('/').collect();
    for end in 1..segments.len() {
        let prefix = segments[..end].join("/");
        if paths.get(&prefix) == Some(&EntryKind::File) {
            return Err(invalid_package());
        }
    }
    Ok(())
}

fn fold_path(path: &str) -> String {
    path.nfc().collect::<String>().to_lowercase()
}

fn allowed_directory_path(path: &str) -> bool {
    path == "i18n"
        || path == "assets"
        || path.starts_with("assets/")
        || path == "skills"
        || path.starts_with("skills/")
        || path == "teams"
        || path.starts_with("teams/")
        || path == "tools"
        || path.starts_with("tools/")
}

fn validate_assistant_depth(path: &str, root: &str, maximum: usize) -> Result<(), PluginError> {
    let depth = if path == root {
        0
    } else {
        path.split('/').count().saturating_sub(1)
    };
    if depth > maximum {
        return Err(invalid_package());
    }
    Ok(())
}

fn locale_from_path(path: &str) -> Option<&str> {
    let segments: Vec<&str> = path.split('/').collect();
    if segments.len() != 2 || segments[0] != "i18n" {
        return None;
    }
    let file_name = segments[1].strip_suffix(".json")?;
    if file_name.is_empty() {
        return None;
    }
    Some(file_name)
}

fn validate_component_header(bytes: &[u8]) -> Result<(), PluginError> {
    if bytes.len() < 8 {
        return Err(invalid_package());
    }
    if !bytes.starts_with(&COMPONENT_MAGIC) || bytes.get(4..8) != Some(COMPONENT_VERSION.as_slice())
    {
        return Err(invalid_package());
    }
    Ok(())
}

fn is_reserved_device_name(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or(segment);
    let upper = stem.to_ascii_uppercase();
    if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    let bytes = upper.as_bytes();
    if bytes.len() == 4 && bytes.starts_with(b"COM") && matches!(bytes[3], b'1'..=b'9') {
        return true;
    }
    if bytes.len() == 4 && bytes.starts_with(b"LPT") && matches!(bytes[3], b'1'..=b'9') {
        return true;
    }
    false
}

fn scan_end_of_central_directory(bytes: &[u8]) -> Result<(), PluginError> {
    if bytes.len() < 22 {
        return Err(invalid_package());
    }
    let window_start = bytes.len().saturating_sub(64 * 1024 + 22);
    let mut index = bytes.len() - 22;
    let mut eocd_offset = None;
    loop {
        let signature = u32::from_le_bytes([
            bytes[index],
            bytes[index + 1],
            bytes[index + 2],
            bytes[index + 3],
        ]);
        if signature == EOCD_SIGNATURE {
            let comment_length =
                u16::from_le_bytes([bytes[index + 20], bytes[index + 21]]) as usize;
            if index + 22 + comment_length == bytes.len() {
                eocd_offset = Some(index);
                break;
            }
        }
        if index == window_start {
            break;
        }
        index -= 1;
    }
    let Some(offset) = eocd_offset else {
        return Err(invalid_package());
    };
    if offset >= 20 {
        let locator_signature = u32::from_le_bytes([
            bytes[offset - 20],
            bytes[offset - 19],
            bytes[offset - 18],
            bytes[offset - 17],
        ]);
        if locator_signature == ZIP64_EOCD_LOCATOR_SIGNATURE {
            return Err(invalid_package());
        }
    }
    let disk_number = u16::from_le_bytes([bytes[offset + 4], bytes[offset + 5]]);
    let central_disk = u16::from_le_bytes([bytes[offset + 6], bytes[offset + 7]]);
    let total_entries = u16::from_le_bytes([bytes[offset + 10], bytes[offset + 11]]);
    if disk_number != 0 || central_disk != 0 {
        return Err(invalid_package());
    }
    if total_entries == u16::MAX || total_entries as usize > MAX_PACKAGE_ENTRIES {
        return Err(invalid_package());
    }
    let central_size = u32::from_le_bytes([
        bytes[offset + 12],
        bytes[offset + 13],
        bytes[offset + 14],
        bytes[offset + 15],
    ]);
    let central_offset = u32::from_le_bytes([
        bytes[offset + 16],
        bytes[offset + 17],
        bytes[offset + 18],
        bytes[offset + 19],
    ]);
    if central_size == u32::MAX || central_offset == u32::MAX {
        return Err(invalid_package());
    }
    Ok(())
}

fn invalid_package() -> PluginError {
    PluginError::new(PluginErrorCode::InvalidPackage)
}
