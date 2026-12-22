use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::contracts::{
    AssetChunk, AssetInfo, AssetPage, PackageDigest, PluginError, PluginErrorCode,
};
use crate::package::{PackagePath, VerifiedPackage};

pub const DEFAULT_ASSET_CACHE_BYTES: usize = 64 * 1024 * 1024;
pub const DEFAULT_ASSET_CACHE_ENTRIES: usize = 32;
pub const MAX_ASSET_FILE_BYTES: u64 = 4 * 1024 * 1024;
pub const MAX_ASSET_CHUNK_BYTES: u32 = 65_536;
pub const MAX_ASSET_PAGE_ENTRIES: u32 = 100;

#[derive(Clone)]
pub struct PackageAssetCache {
    inner: Arc<Mutex<AssetCacheInner>>,
}

struct AssetCacheInner {
    entries: HashMap<PackageDigest, CacheEntry>,
    lru: VecDeque<PackageDigest>,
    total_bytes: usize,
    max_bytes: usize,
    max_entries: usize,
}

struct CacheEntry {
    assets: Arc<BTreeMap<PackagePath, Vec<u8>>>,
    bytes: usize,
}

impl AssetCacheInner {
    fn touch(&mut self, digest: &PackageDigest) {
        if let Some(index) = self.lru.iter().position(|entry| entry == digest) {
            self.lru.remove(index);
        }
        self.lru.push_back(digest.clone());
    }

    fn remove_entry(&mut self, digest: &PackageDigest) -> Option<Arc<BTreeMap<PackagePath, Vec<u8>>>> {
        self.lru.retain(|entry| entry != digest);
        let entry = self.entries.remove(digest)?;
        self.total_bytes = self.total_bytes.saturating_sub(entry.bytes);
        Some(entry.assets)
    }

    fn make_room(&mut self, incoming_bytes: usize) {
        while self.total_bytes.saturating_add(incoming_bytes) > self.max_bytes
            || self.entries.len() >= self.max_entries
        {
            let Some(oldest) = self.lru.pop_front() else {
                break;
            };
            if let Some(entry) = self.entries.remove(&oldest) {
                self.total_bytes = self.total_bytes.saturating_sub(entry.bytes);
            }
        }
    }
}

impl PackageAssetCache {
    pub fn new() -> Self {
        Self::with_limits(DEFAULT_ASSET_CACHE_BYTES, DEFAULT_ASSET_CACHE_ENTRIES)
    }

    pub fn with_capacity(max_bytes: usize) -> Self {
        Self::with_limits(max_bytes, DEFAULT_ASSET_CACHE_ENTRIES)
    }

    pub fn with_limits(max_bytes: usize, max_entries: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(AssetCacheInner {
                entries: HashMap::new(),
                lru: VecDeque::new(),
                total_bytes: 0,
                max_bytes,
                max_entries: max_entries.max(1),
            })),
        }
    }

    fn lock(&self) -> MutexGuard<'_, AssetCacheInner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn get(&self, digest: &PackageDigest) -> Option<Arc<BTreeMap<PackagePath, Vec<u8>>>> {
        let mut inner = self.lock();
        let assets = inner.entries.get(digest)?.assets.clone();
        inner.touch(digest);
        Some(assets)
    }

    pub fn get_or_insert_from_package(
        &self,
        package: &VerifiedPackage,
    ) -> Arc<BTreeMap<PackagePath, Vec<u8>>> {
        let digest = package.digest();
        if let Some(assets) = self.get(digest) {
            return assets;
        }
        let assets: BTreeMap<PackagePath, Vec<u8>> = package
            .assets()
            .map(|(path, bytes)| (path.clone(), bytes.to_vec()))
            .collect();
        self.insert_assets(digest.clone(), assets)
    }

    pub fn insert_assets(
        &self,
        digest: PackageDigest,
        assets: BTreeMap<PackagePath, Vec<u8>>,
    ) -> Arc<BTreeMap<PackagePath, Vec<u8>>> {
        if let Some(existing) = self.get(&digest) {
            return existing;
        }
        let assets = normalize_asset_map(assets);
        let bytes = assets.values().map(Vec::len).sum();
        let assets = Arc::new(assets);
        let mut inner = self.lock();
        if bytes > inner.max_bytes {
            return assets;
        }
        inner.remove_entry(&digest);
        inner.make_room(bytes);
        inner.total_bytes = inner.total_bytes.saturating_add(bytes);
        inner.entries.insert(
            digest.clone(),
            CacheEntry {
                assets: assets.clone(),
                bytes,
            },
        );
        inner.touch(&digest);
        assets
    }

    pub fn remove(&self, digest: &PackageDigest) -> Option<Arc<BTreeMap<PackagePath, Vec<u8>>>> {
        self.lock().remove_entry(digest)
    }

    pub fn read_asset(
        &self,
        digest: &PackageDigest,
        path: &str,
        offset: u64,
        max_bytes: u32,
    ) -> Result<AssetChunk, PluginError> {
        if !(1..=MAX_ASSET_CHUNK_BYTES).contains(&max_bytes) {
            return Err(invalid_asset_input("asset_chunk_size_invalid"));
        }
        let path = normalize_asset_path(path)?;
        let assets = self
            .get(digest)
            .ok_or_else(|| invalid_asset_input("asset_package_unavailable"))?;
        let bytes = assets
            .get(&path)
            .ok_or_else(|| invalid_asset_input("asset_not_found"))?;
        let total_bytes = bytes.len() as u64;
        if total_bytes > MAX_ASSET_FILE_BYTES {
            return Err(
                PluginError::new(PluginErrorCode::ResourceLimit).with_domain_code("asset_too_large")
            );
        }
        if offset > total_bytes {
            return Err(invalid_asset_input("asset_offset_invalid"));
        }
        let start = usize::try_from(offset).map_err(|_| invalid_asset_input("asset_offset_invalid"))?;
        let end = start.saturating_add(max_bytes as usize).min(bytes.len());
        let data = bytes[start..end].to_vec();
        let next_offset = if end < bytes.len() {
            Some(end as u64)
        } else {
            None
        };
        Ok(AssetChunk {
            data,
            next_offset,
            total_bytes,
        })
    }

    pub fn asset_info(
        &self,
        digest: &PackageDigest,
        path: &str,
    ) -> Result<AssetInfo, PluginError> {
        let path = normalize_asset_path(path)?;
        let assets = self
            .get(digest)
            .ok_or_else(|| invalid_asset_input("asset_package_unavailable"))?;
        let bytes = assets
            .get(&path)
            .ok_or_else(|| invalid_asset_input("asset_not_found"))?;
        Ok(AssetInfo {
            path: path.as_str().to_owned(),
            size_bytes: bytes.len() as u64,
        })
    }

    pub fn list_assets(
        &self,
        digest: &PackageDigest,
        prefix: &str,
        offset: u32,
        limit: u32,
    ) -> Result<AssetPage, PluginError> {
        if !(1..=MAX_ASSET_PAGE_ENTRIES).contains(&limit) {
            return Err(invalid_asset_input("asset_page_limit_invalid"));
        }
        let prefix = normalize_asset_prefix(prefix)?;
        let exact_prefix = prefix.trim_end_matches('/');
        let assets = self
            .get(digest)
            .ok_or_else(|| invalid_asset_input("asset_package_unavailable"))?;
        let filtered: Vec<AssetInfo> = assets
            .iter()
            .filter(|(path, _)| {
                let path = path.as_str();
                path.starts_with(prefix.as_str()) || path == exact_prefix
            })
            .map(|(path, bytes)| AssetInfo {
                path: path.as_str().to_owned(),
                size_bytes: bytes.len() as u64,
            })
            .collect();
        let start = offset as usize;
        if start >= filtered.len() {
            return Ok(AssetPage {
                entries: Vec::new(),
                next_offset: None,
            });
        }
        let end = start.saturating_add(limit as usize).min(filtered.len());
        let entries = filtered[start..end].to_vec();
        let next_offset = if end < filtered.len() {
            Some(end as u32)
        } else {
            None
        };
        Ok(AssetPage {
            entries,
            next_offset,
        })
    }
}

impl Default for PackageAssetCache {
    fn default() -> Self {
        Self::new()
    }
}

fn normalize_asset_map(
    assets: BTreeMap<PackagePath, Vec<u8>>,
) -> BTreeMap<PackagePath, Vec<u8>> {
    assets
        .into_iter()
        .filter_map(|(path, bytes)| {
            normalize_asset_path(path.as_str())
                .ok()
                .map(|path| (path, bytes))
        })
        .collect()
}

fn normalize_asset_path(raw: &str) -> Result<PackagePath, PluginError> {
    if raw.is_empty()
        || raw != raw.trim()
        || raw.starts_with('/')
        || raw.ends_with('/')
        || raw.contains('\\')
        || raw.contains('\0')
        || raw == "assets"
    {
        return Err(invalid_asset_input("asset_path_invalid"));
    }
    let relative = raw.strip_prefix("assets/").unwrap_or(raw);
    if relative.is_empty()
        || relative
            .split('/')
            .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err(invalid_asset_input("asset_path_invalid"));
    }
    let canonical = format!("assets/{relative}");
    PackagePath::parse(&canonical).map_err(|_| invalid_asset_input("asset_path_invalid"))
}

fn normalize_asset_prefix(raw: &str) -> Result<String, PluginError> {
    if raw.is_empty() {
        return Ok("assets/".to_owned());
    }
    if raw != raw.trim()
        || raw.starts_with('/')
        || raw.contains("//")
        || raw.contains('\\')
        || raw.contains('\0')
    {
        return Err(invalid_asset_input("asset_prefix_invalid"));
    }
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(invalid_asset_input("asset_prefix_invalid"));
    }
    let relative = if trimmed == "assets" {
        ""
    } else {
        trimmed.strip_prefix("assets/").unwrap_or(trimmed)
    };
    if relative.is_empty() {
        return Ok("assets/".to_owned());
    }
    if relative
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err(invalid_asset_input("asset_prefix_invalid"));
    }
    let canonical = format!("assets/{relative}");
    PackagePath::parse(&canonical).map_err(|_| invalid_asset_input("asset_prefix_invalid"))?;
    Ok(format!("{canonical}/"))
}

fn invalid_asset_input(domain_code: &str) -> PluginError {
    PluginError::new(PluginErrorCode::InvalidInput).with_domain_code(domain_code)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use super::{
        MAX_ASSET_CHUNK_BYTES, MAX_ASSET_FILE_BYTES, PackageAssetCache,
    };
    use crate::contracts::{PackageDigest, PluginErrorCode};
    use crate::package::PackagePath;

    fn digest(label: &str) -> PackageDigest {
        PackageDigest::from_bytes(label.as_bytes())
    }

    fn assets(entries: &[(&str, &[u8])]) -> BTreeMap<PackagePath, Vec<u8>> {
        entries
            .iter()
            .map(|(raw, bytes)| {
                (
                    PackagePath::parse(raw).expect("package path"),
                    bytes.to_vec(),
                )
            })
            .collect()
    }

    #[test]
    fn cache_evicts_least_recently_used_entries() {
        let cache = PackageAssetCache::with_limits(8, 2);
        let first = digest("first");
        let second = digest("second");
        let third = digest("third");
        cache.insert_assets(first.clone(), assets(&[("assets/first.bin", b"1234")]));
        cache.insert_assets(second.clone(), assets(&[("assets/second.bin", b"5678")]));
        assert!(cache.get(&first).is_some());
        cache.insert_assets(third.clone(), assets(&[("assets/third.bin", b"9012")]));
        assert!(cache.get(&second).is_none());
        assert!(cache.get(&first).is_some());
        assert!(cache.get(&third).is_some());

        let entries = PackageAssetCache::with_limits(1024, 2);
        let a = digest("a");
        let b = digest("b");
        let c = digest("c");
        entries.insert_assets(a.clone(), assets(&[("assets/a.bin", b"a")]));
        entries.insert_assets(b.clone(), assets(&[("assets/b.bin", b"b")]));
        assert!(entries.get(&a).is_some());
        entries.insert_assets(c.clone(), assets(&[("assets/c.bin", b"c")]));
        assert!(entries.get(&b).is_none());
        assert!(entries.get(&a).is_some());
        assert!(entries.get(&c).is_some());
    }

    #[test]
    fn cache_rejects_traversal_and_invalid_asset_paths() {
        let cache = PackageAssetCache::new();
        let digest = digest("traversal");
        cache.insert_assets(digest.clone(), assets(&[("assets/ok.txt", b"ok")]));
        assert_eq!(
            cache.read_asset(&digest, "ok.txt", 0, 16).unwrap().data,
            b"ok"
        );
        assert_eq!(
            cache.asset_info(&digest, "assets/ok.txt").unwrap().path,
            "assets/ok.txt"
        );
        for bad in [
            "",
            "/etc/passwd",
            "../secret",
            "assets/../secret",
            ".",
            "..",
            "./ok.txt",
            "assets/./ok.txt",
            "assets\\ok.txt",
            "assets/ok\0.txt",
            "assets/",
            "assets",
            " assets/ok.txt",
            "assets/ok.txt ",
        ] {
            assert_eq!(
                cache.read_asset(&digest, bad, 0, 16).unwrap_err().code(),
                PluginErrorCode::InvalidInput
            );
            assert_eq!(
                cache.asset_info(&digest, bad).unwrap_err().code(),
                PluginErrorCode::InvalidInput
            );
        }
        for bad_prefix in ["/", "../", "assets/..", "assets\\nested", "assets/n\0ested"] {
            assert_eq!(
                cache
                    .list_assets(&digest, bad_prefix, 0, 10)
                    .unwrap_err()
                    .code(),
                PluginErrorCode::InvalidInput
            );
        }
    }

    #[test]
    fn cache_enforces_file_and_chunk_limits() {
        let cache = PackageAssetCache::new();
        let oversized = digest("oversized");
        let oversized_bytes = vec![0_u8; MAX_ASSET_FILE_BYTES as usize + 1];
        cache.insert_assets(
            oversized.clone(),
            assets(&[("assets/oversized.bin", oversized_bytes.as_slice())]),
        );
        assert_eq!(
            cache
                .read_asset(&oversized, "assets/oversized.bin", 0, 16)
                .unwrap_err()
                .code(),
            PluginErrorCode::ResourceLimit
        );

        let data = vec![7_u8; MAX_ASSET_CHUNK_BYTES as usize + 100];
        let chunked = digest("chunked");
        cache.insert_assets(
            chunked.clone(),
            assets(&[("assets/data.bin", data.as_slice())]),
        );
        for max_bytes in [0, MAX_ASSET_CHUNK_BYTES + 1] {
            assert_eq!(
                cache
                    .read_asset(&chunked, "data.bin", 0, max_bytes)
                    .unwrap_err()
                    .code(),
                PluginErrorCode::InvalidInput
            );
        }
        let first = cache
            .read_asset(&chunked, "data.bin", 0, MAX_ASSET_CHUNK_BYTES)
            .unwrap();
        assert_eq!(first.data.len(), MAX_ASSET_CHUNK_BYTES as usize);
        assert_eq!(first.next_offset, Some(MAX_ASSET_CHUNK_BYTES as u64));
        assert_eq!(first.total_bytes, data.len() as u64);
        let second = cache
            .read_asset(
                &chunked,
                "data.bin",
                first.next_offset.expect("next offset"),
                MAX_ASSET_CHUNK_BYTES,
            )
            .unwrap();
        assert_eq!(second.data.len(), 100);
        assert_eq!(second.next_offset, None);
        assert_eq!(second.total_bytes, data.len() as u64);
        assert_eq!(
            cache
                .read_asset(&chunked, "data.bin", second.total_bytes + 1, 16)
                .unwrap_err()
                .code(),
            PluginErrorCode::InvalidInput
        );
    }

    #[test]
    fn cache_lists_assets_with_pagination_and_prefix() {
        let cache = PackageAssetCache::new();
        let digest = digest("page");
        cache.insert_assets(
            digest.clone(),
            assets(&[
                ("assets/b.txt", b"bb"),
                ("assets/a.txt", b"a"),
                ("assets/nested/c.txt", b"ccc"),
                ("assets/nested/d.txt", b"dddd"),
                ("assets/other/e.txt", b"eeeee"),
            ]),
        );
        let page = cache.list_assets(&digest, "assets/", 0, 2).unwrap();
        assert_eq!(
            page.entries
                .iter()
                .map(|entry| entry.path.as_str())
                .collect::<Vec<_>>(),
            vec!["assets/a.txt", "assets/b.txt"]
        );
        assert_eq!(page.next_offset, Some(2));
        let page = cache.list_assets(&digest, "assets/", 2, 2).unwrap();
        assert_eq!(
            page.entries
                .iter()
                .map(|entry| entry.path.as_str())
                .collect::<Vec<_>>(),
            vec!["assets/nested/c.txt", "assets/nested/d.txt"]
        );
        assert_eq!(page.next_offset, Some(4));
        let page = cache.list_assets(&digest, "assets/", 4, 2).unwrap();
        assert_eq!(
            page.entries
                .iter()
                .map(|entry| entry.path.as_str())
                .collect::<Vec<_>>(),
            vec!["assets/other/e.txt"]
        );
        assert_eq!(page.next_offset, None);

        let nested = cache.list_assets(&digest, "nested", 0, 100).unwrap();
        assert_eq!(
            nested
                .entries
                .iter()
                .map(|entry| entry.path.as_str())
                .collect::<Vec<_>>(),
            vec!["assets/nested/c.txt", "assets/nested/d.txt"]
        );
        assert_eq!(nested.next_offset, None);

        let info = cache.asset_info(&digest, "assets/nested/c.txt").unwrap();
        assert_eq!(info.path, "assets/nested/c.txt");
        assert_eq!(info.size_bytes, 3);
        assert_eq!(
            cache
                .asset_info(&digest, "assets/missing.txt")
                .unwrap_err()
                .code(),
            PluginErrorCode::InvalidInput
        );
        for limit in [0, 101] {
            assert_eq!(
                cache
                    .list_assets(&digest, "assets/", 0, limit)
                    .unwrap_err()
                    .code(),
                PluginErrorCode::InvalidInput
            );
        }
    }

    #[test]
    fn cache_shares_entries_and_removes() {
        let cache = PackageAssetCache::new();
        let clone = cache.clone();
        let digest = digest("shared");
        let first = cache.insert_assets(digest.clone(), assets(&[("assets/a.bin", b"a")]));
        let second = clone.get(&digest).expect("cached assets");
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(
            clone
                .read_asset(&digest, "a.bin", 0, 16)
                .unwrap()
                .data,
            b"a"
        );
        assert!(clone.remove(&digest).is_some());
        assert!(cache.get(&digest).is_none());
    }
}
