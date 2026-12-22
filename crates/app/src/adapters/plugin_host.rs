use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, Weak};

use uuid::Uuid;
use workspace::Workspace;
use workspace::WorkspacePath;
use workspace::WriteMode;
use workspace::WriteOptions;

use crate::*;

const REGISTRY_MAX_BYTES: u64 = 4 * 1024 * 1024;
const PACKAGE_MAX_BYTES: u64 = 20 * 1024 * 1024;
const CONFIG_MAX_BYTES: u64 = 64 * 1024;
const BUSY_RETRY_LIMIT: usize = 12;
const BUSY_RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(20);
const STAGING_DIRECTORY: &str = ".openflow/tasks/staging";
const STAGED_FILE_MAX_BYTES: u64 = 100 * 1024 * 1024;
const KV_KEY_MAX_CHARACTERS: usize = 256;
const KV_KEY_MAX_BYTES: usize = KV_KEY_MAX_CHARACTERS * 4;
const KV_VALUE_MAX_BYTES: usize = 256 * 1024;
const KV_TOTAL_MAX_BYTES: usize = 16 * 1024 * 1024;
const KV_LIST_LIMIT: usize = 1000;
const KV_ENTRY_HEADER_BYTES: usize = 8;
const KV_ENTRY_MAX_BYTES: u64 =
    (KV_ENTRY_HEADER_BYTES + KV_KEY_MAX_BYTES + KV_VALUE_MAX_BYTES) as u64;

pub(crate) struct PluginStaging {
    workspace: Workspace,
    root: WorkspacePath,
}

impl PluginStaging {
    pub(crate) fn new(workspace: Workspace) -> Result<Self, plugins::PluginError> {
        let root = parse_path(STAGING_DIRECTORY)?;
        Ok(Self { workspace, root })
    }

    pub(crate) async fn stage(
        &self,
        call: &plugins::CallContext,
        media_type: plugins::PluginMediaType,
        mime_type: &str,
        bytes: Vec<u8>,
    ) -> Result<plugins::StagingFile, plugins::PluginError> {
        let size = bytes.len() as u64;
        if size == 0 || size > STAGED_FILE_MAX_BYTES {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::ResourceLimit,
            ));
        }
        let token = Uuid::new_v4().to_string();
        let directory = parse_path(&format!("{}/{token}", self.root.as_str()))?;
        self.workspace
            .create_directory(&directory)
            .await
            .map_err(storage_error)?;
        let extension = staging_extension(mime_type);
        let path = parse_path(&format!("{}/0.{extension}", directory.as_str()))?;
        let cancel = call.cancellation().clone();
        let options = WriteOptions::default()
            .owner_only()
            .with_cancel(cancel.clone());
        self.workspace
            .write_with_options(&path, &bytes, WriteMode::CreateNew, options)
            .await
            .map_err(storage_error)?;
        let digest = self
            .workspace
            .digest_file(&path, &cancel)
            .await
            .map_err(storage_error)?;
        Ok(plugins::StagingFile::new(
            token,
            path.as_str().to_owned(),
            digest.blake3().to_owned(),
            size,
            media_type,
            mime_type.to_owned(),
        ))
    }
}

fn staging_extension(mime_type: &str) -> &'static str {
    let mime = mime_type
        .split(';')
        .next()
        .unwrap_or(mime_type)
        .trim()
        .to_ascii_lowercase();
    match mime.as_str() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/avif" => "avif",
        "image/bmp" => "bmp",
        "image/tiff" => "tiff",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        "video/ogg" => "ogv",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/wav" | "audio/x-wav" | "audio/wave" => "wav",
        "audio/ogg" => "ogg",
        "audio/webm" => "weba",
        "audio/flac" => "flac",
        "audio/aac" => "aac",
        "audio/mp4" => "m4a",
        "audio/opus" => "opus",
        "audio/pcm" => "pcm",
        _ => "bin",
    }
}

pub(crate) async fn stage_plugin_media(
    handle: &AppHandle,
    call: &plugins::CallContext,
    media_type: plugins::PluginMediaType,
    mime_type: String,
    bytes: Vec<u8>,
) -> Result<plugins::StagingFile, plugins::PluginError> {
    call.check()?;
    let (workspace, _) = handle
        .semantic_workspace()
        .map_err(|_| unavailable_error())?;
    PluginStaging::new(workspace)?
        .stage(call, media_type, &mime_type, bytes)
        .await
}

pub(crate) struct DataPluginStorage {
    workspace: Workspace,
    _lease: ProjectEditLease,
    kv_lock: tokio::sync::Mutex<()>,
    kv_usage: std::sync::Mutex<HashMap<plugins::PluginId, usize>>,
}

impl DataPluginStorage {
    pub(crate) async fn open(
        data_directory: &Path,
        lock_directory: &Path,
    ) -> Result<Self, AppError> {
        let root = WorkspaceRoot::open_or_create(data_directory).await?;
        let lease = root
            .try_lock_editing(&lock_directory.join("plugins"))
            .await
            .map_err(storage_open_error)?;
        Ok(Self {
            workspace: Workspace::new(root),
            _lease: lease,
            kv_lock: tokio::sync::Mutex::new(()),
            kv_usage: std::sync::Mutex::new(HashMap::new()),
        })
    }

    pub(crate) async fn sweep_candidates(
        &self,
        referenced: &BTreeMap<plugins::PluginId, plugins::PackageDigest>,
        cancel: &CancellationToken,
    ) -> Result<(), plugins::PluginError> {
        for (plugin, active) in referenced {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            let directory = Self::package_directory(plugin)?;
            let entries = match self.workspace.list(&directory).await {
                Ok(entries) => entries,
                Err(WorkspaceError::NotFound) => continue,
                Err(error) => return Err(storage_error(error)),
            };
            let active = active.to_hex();
            for entry in entries {
                if entry.entry_type() != workspace::EntryType::File {
                    continue;
                }
                let Some(name) = entry.path().as_str().rsplit('/').next() else {
                    continue;
                };
                let Some(digest) = name.strip_suffix(".ofplugin") else {
                    continue;
                };
                if digest == active.as_str() {
                    continue;
                }
                self.remove_entry(entry.path()).await?;
            }
        }
        Ok(())
    }

    async fn remove_entry(&self, path: &WorkspacePath) -> Result<(), plugins::PluginError> {
        match self.workspace.prepare_deletion(path, false).await {
            Ok(target) => self
                .workspace
                .remove(target.confirmed_by_user())
                .await
                .map_err(storage_error),
            Err(WorkspaceError::NotFound) => Ok(()),
            Err(error) => Err(storage_error(error)),
        }
    }

    async fn ensure_directory(&self, path: &WorkspacePath) -> Result<(), plugins::PluginError> {
        let mut attempts = 0;
        loop {
            match self.workspace.create_directory(path).await {
                Ok(()) | Err(WorkspaceError::AlreadyExists) => return Ok(()),
                Err(WorkspaceError::Busy) if attempts < BUSY_RETRY_LIMIT => {
                    attempts += 1;
                    tokio::time::sleep(BUSY_RETRY_DELAY).await;
                }
                Err(error) => return Err(storage_error(error)),
            }
        }
    }

    fn package_directory(
        plugin: &plugins::PluginId,
    ) -> Result<WorkspacePath, plugins::PluginError> {
        parse_path(&format!("plugins/packages/{}", plugin_segment(plugin)))
    }

    fn config_directory(plugin: &plugins::PluginId) -> Result<WorkspacePath, plugins::PluginError> {
        parse_path(&format!("plugins/config/{}", plugin_segment(plugin)))
    }

    fn kv_directory(plugin: &plugins::PluginId) -> Result<WorkspacePath, plugins::PluginError> {
        parse_path(&format!("plugins/kv/{}", plugin_segment(plugin)))
    }

    fn kv_path(
        plugin: &plugins::PluginId,
        key: &str,
    ) -> Result<WorkspacePath, plugins::PluginError> {
        let digest = blake3::hash(key.as_bytes()).to_hex().to_string();
        parse_path(&format!(
            "plugins/kv/{}/{digest}.kv",
            plugin_segment(plugin)
        ))
    }

    fn package_path(
        plugin: &plugins::PluginId,
        digest: &plugins::PackageDigest,
    ) -> Result<WorkspacePath, plugins::PluginError> {
        parse_path(&format!(
            "plugins/packages/{}/{}.ofplugin",
            plugin_segment(plugin),
            digest.to_hex()
        ))
    }

    fn config_path(
        plugin: &plugins::PluginId,
        digest: &plugins::PackageDigest,
    ) -> Result<WorkspacePath, plugins::PluginError> {
        parse_path(&format!(
            "plugins/config/{}/{}.json",
            plugin_segment(plugin),
            digest.to_hex()
        ))
    }
}

impl plugins::PluginStorage for DataPluginStorage {
    fn read_registry<'a>(
        &'a self,
        cancel: &'a CancellationToken,
    ) -> plugins::PluginFuture<'a, Option<plugins::PluginRegistryBlob>> {
        Box::pin(async move {
            let path = parse_path("plugins/registry.json")?;
            let Some((bytes, revision)) =
                self.read_capped(&path, REGISTRY_MAX_BYTES, cancel).await?
            else {
                return Ok(None);
            };
            Ok(Some(plugins::PluginRegistryBlob::new(
                bytes,
                Some(revision),
            )))
        })
    }

    fn write_registry<'a>(
        &'a self,
        bytes: &'a [u8],
        expected: Option<&'a str>,
        cancel: &'a CancellationToken,
    ) -> plugins::PluginFuture<'a, String> {
        Box::pin(async move {
            let path = parse_path("plugins/registry.json")?;
            self.ensure_directory(&parse_path("plugins")?).await?;
            self.write_conditional(
                &path,
                bytes,
                expected,
                plugins::PluginErrorCode::StaleHandle,
                cancel,
            )
            .await
        })
    }

    fn read_package<'a>(
        &'a self,
        plugin: &'a plugins::PluginId,
        digest: &'a plugins::PackageDigest,
        cancel: &'a CancellationToken,
    ) -> plugins::PluginFuture<'a, Option<Vec<u8>>> {
        Box::pin(async move {
            let path = Self::package_path(plugin, digest)?;
            Ok(self
                .read_capped(&path, PACKAGE_MAX_BYTES + 1, cancel)
                .await?
                .map(|(bytes, _)| bytes))
        })
    }

    fn create_package<'a>(
        &'a self,
        plugin: &'a plugins::PluginId,
        digest: &'a plugins::PackageDigest,
        bytes: &'a [u8],
        cancel: &'a CancellationToken,
    ) -> plugins::PluginFuture<'a, ()> {
        Box::pin(async move {
            self.ensure_directory(&parse_path("plugins")?).await?;
            self.ensure_directory(&parse_path("plugins/packages")?)
                .await?;
            self.ensure_directory(&Self::package_directory(plugin)?)
                .await?;
            let path = Self::package_path(plugin, digest)?;
            let mode = WriteMode::CreateNew;
            let options = WriteOptions::default()
                .owner_only()
                .with_cancel(cancel.clone());
            match self
                .workspace
                .write_with_options(&path, bytes, mode, options)
                .await
            {
                Ok(_) => Ok(()),
                Err(WorkspaceError::AlreadyExists) => {
                    let Some((existing, _)) = self
                        .read_capped(&path, PACKAGE_MAX_BYTES + 1, cancel)
                        .await?
                    else {
                        return Err(unavailable_error());
                    };
                    if existing.as_slice() == bytes {
                        Ok(())
                    } else {
                        Err(plugins::PluginError::new(
                            plugins::PluginErrorCode::InvalidPackage,
                        ))
                    }
                }
                Err(error) => Err(storage_error(error)),
            }
        })
    }

    fn delete_package<'a>(
        &'a self,
        plugin: &'a plugins::PluginId,
        digest: &'a plugins::PackageDigest,
        _cancel: &'a CancellationToken,
    ) -> plugins::PluginFuture<'a, ()> {
        Box::pin(async move {
            self.remove_entry(&Self::package_path(plugin, digest)?)
                .await
        })
    }

    fn retained_data<'a>(
        &'a self,
        plugin: &'a plugins::PluginId,
        cancel: &'a CancellationToken,
    ) -> plugins::PluginFuture<'a, plugins::RetainedPluginData> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            let mut packages = Vec::new();
            let package_directory = Self::package_directory(plugin)?;
            match self.workspace.list(&package_directory).await {
                Ok(entries) => {
                    for entry in entries {
                        if entry.entry_type() != workspace::EntryType::File {
                            continue;
                        }
                        let Some(name) = entry.path().as_str().rsplit('/').next() else {
                            continue;
                        };
                        let Some(digest) = name.strip_suffix(".ofplugin") else {
                            continue;
                        };
                        if let Ok(digest) = plugins::PackageDigest::parse_hex(digest) {
                            packages.push(digest);
                        }
                    }
                }
                Err(WorkspaceError::NotFound) => {}
                Err(error) => return Err(storage_error(error)),
            }
            packages.sort_by(|left, right| left.as_bytes().cmp(right.as_bytes()));
            packages.dedup();
            let mut config = None;
            let config_directory = Self::config_directory(plugin)?;
            match self.workspace.list(&config_directory).await {
                Ok(mut entries) => {
                    entries.sort_by(|left, right| left.path().as_str().cmp(right.path().as_str()));
                    for entry in entries {
                        if entry.entry_type() != workspace::EntryType::File {
                            continue;
                        }
                        let Some(file_name) = entry.path().as_str().rsplit('/').next() else {
                            continue;
                        };
                        let Some(stem) = file_name.strip_suffix(".json") else {
                            continue;
                        };
                        if plugins::PackageDigest::parse_hex(stem).is_err() {
                            continue;
                        }
                        let Some((bytes, revision)) = self
                            .read_capped(entry.path(), CONFIG_MAX_BYTES + 1, cancel)
                            .await?
                        else {
                            continue;
                        };
                        let Ok(json) = String::from_utf8(bytes) else {
                            continue;
                        };
                        if serde_json::from_str::<serde_json::Value>(&json).is_err() {
                            continue;
                        }
                        config = Some(plugins::ConfigDocument::new(revision, json));
                        break;
                    }
                }
                Err(WorkspaceError::NotFound) => {}
                Err(error) => return Err(storage_error(error)),
            }
            Ok(plugins::RetainedPluginData::new(packages, config))
        })
    }

    fn read_config<'a>(
        &'a self,
        plugin: &'a plugins::PluginId,
        digest: &'a plugins::PackageDigest,
        cancel: &'a CancellationToken,
    ) -> plugins::PluginFuture<'a, Option<plugins::ConfigDocument>> {
        Box::pin(async move {
            let path = Self::config_path(plugin, digest)?;
            let Some((bytes, revision)) = self
                .read_capped(&path, CONFIG_MAX_BYTES + 1, cancel)
                .await?
            else {
                return Ok(None);
            };
            let json = String::from_utf8(bytes)
                .map_err(|_| plugins::PluginError::new(plugins::PluginErrorCode::InvalidPackage))?;
            Ok(Some(plugins::ConfigDocument::new(revision, json)))
        })
    }

    fn write_config<'a>(
        &'a self,
        plugin: &'a plugins::PluginId,
        digest: &'a plugins::PackageDigest,
        expected: Option<&'a str>,
        json: &'a str,
        cancel: &'a CancellationToken,
    ) -> plugins::PluginFuture<'a, plugins::ConfigDocument> {
        Box::pin(async move {
            self.ensure_directory(&parse_path("plugins")?).await?;
            self.ensure_directory(&parse_path("plugins/config")?)
                .await?;
            self.ensure_directory(&Self::config_directory(plugin)?)
                .await?;
            let path = Self::config_path(plugin, digest)?;
            let revision = self
                .write_conditional(
                    &path,
                    json.as_bytes(),
                    expected,
                    plugins::PluginErrorCode::ConfigConflict,
                    cancel,
                )
                .await?;
            Ok(plugins::ConfigDocument::new(revision, json.to_owned()))
        })
    }

    fn delete_config<'a>(
        &'a self,
        plugin: &'a plugins::PluginId,
        digest: &'a plugins::PackageDigest,
        _cancel: &'a CancellationToken,
    ) -> plugins::PluginFuture<'a, ()> {
        Box::pin(async move { self.remove_entry(&Self::config_path(plugin, digest)?).await })
    }
}

impl DataPluginStorage {
    async fn read_capped(
        &self,
        path: &WorkspacePath,
        max_bytes: u64,
        cancel: &CancellationToken,
    ) -> Result<Option<(Vec<u8>, String)>, plugins::PluginError> {
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        match self.workspace.read_limited(path, max_bytes, cancel).await {
            Ok(content) => {
                let (bytes, revision) = content.into_parts();
                Ok(Some((bytes, revision.as_str().to_owned())))
            }
            Err(WorkspaceError::NotFound) => Ok(None),
            Err(error) => Err(storage_error(error)),
        }
    }

    async fn write_conditional(
        &self,
        path: &WorkspacePath,
        bytes: &[u8],
        expected: Option<&str>,
        conflict: plugins::PluginErrorCode,
        cancel: &CancellationToken,
    ) -> Result<String, plugins::PluginError> {
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        let (mode, entry_key) = match expected {
            Some(expected) => {
                let content = match self.workspace.read(path, cancel).await {
                    Ok(content) => content,
                    Err(WorkspaceError::NotFound) => {
                        return Err(plugins::PluginError::new(conflict));
                    }
                    Err(error) => return Err(storage_error(error)),
                };
                let entry_key = content.entry_key().clone();
                let (_, current) = content.into_parts();
                if current.as_str() != expected {
                    return Err(plugins::PluginError::new(conflict));
                }
                (
                    WriteMode::Overwrite {
                        expected: Some(current),
                    },
                    Some(entry_key),
                )
            }
            None => (WriteMode::CreateNew, None),
        };
        let mut options = WriteOptions::default()
            .owner_only()
            .with_cancel(cancel.clone());
        if let Some(entry_key) = entry_key {
            options = options.with_expected_entry(entry_key);
        }
        match self
            .workspace
            .write_with_options(path, bytes, mode, options)
            .await
        {
            Ok(revision) => Ok(revision.as_str().to_owned()),
            Err(WorkspaceError::Conflict | WorkspaceError::FileChanged) => {
                Err(plugins::PluginError::new(conflict))
            }
            Err(WorkspaceError::AlreadyExists) => Err(plugins::PluginError::new(conflict)),
            Err(error) => Err(storage_error(error)),
        }
    }

    async fn remove_entry_recursive(
        &self,
        path: &WorkspacePath,
    ) -> Result<(), plugins::PluginError> {
        match self.workspace.prepare_deletion(path, true).await {
            Ok(target) => self
                .workspace
                .remove(target.confirmed_by_user())
                .await
                .map_err(storage_error),
            Err(WorkspaceError::NotFound) => Ok(()),
            Err(error) => Err(storage_error(error)),
        }
    }

    async fn kv_paths(
        &self,
        plugin: &plugins::PluginId,
        cancel: &CancellationToken,
    ) -> Result<Vec<WorkspacePath>, plugins::PluginError> {
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        let directory = Self::kv_directory(plugin)?;
        let entries = match self.workspace.list(&directory).await {
            Ok(entries) => entries,
            Err(WorkspaceError::NotFound) => return Ok(Vec::new()),
            Err(error) => return Err(storage_error(error)),
        };
        let mut paths = Vec::new();
        for entry in entries {
            if entry.entry_type() != workspace::EntryType::File {
                continue;
            }
            let Some(name) = entry.path().as_str().rsplit('/').next() else {
                continue;
            };
            if is_kv_filename(name) {
                paths.push(entry.path().clone());
            }
        }
        Ok(paths)
    }

    async fn read_kv_entry(
        &self,
        path: &WorkspacePath,
        cancel: &CancellationToken,
    ) -> Result<Option<KvEntry>, plugins::PluginError> {
        let Some((bytes, _)) = self.read_capped(path, KV_ENTRY_MAX_BYTES, cancel).await? else {
            return Ok(None);
        };
        let (key, value) = decode_kv_entry(&bytes).ok_or_else(unavailable_error)?;
        Ok(Some(KvEntry { key, value }))
    }

    async fn kv_entries(
        &self,
        plugin: &plugins::PluginId,
        cancel: &CancellationToken,
    ) -> Result<Vec<KvEntry>, plugins::PluginError> {
        let mut entries = Vec::new();
        for path in self.kv_paths(plugin, cancel).await? {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            match self.read_kv_entry(&path, cancel).await {
                Ok(Some(entry)) => entries.push(entry),
                Ok(None) => {}
                Err(error) if error.code() == plugins::PluginErrorCode::CapabilityUnavailable => {}
                Err(error) => return Err(error),
            }
        }
        Ok(entries)
    }

    async fn kv_usage_for(
        &self,
        plugin: &plugins::PluginId,
        cancel: &CancellationToken,
    ) -> Result<usize, plugins::PluginError> {
        if let Some(total) = self
            .kv_usage
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(plugin)
            .copied()
        {
            return Ok(total);
        }
        let entries = self.kv_entries(plugin, cancel).await?;
        let total = entries.iter().map(|entry| entry.value.len()).sum();
        self.kv_usage
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(plugin.clone(), total);
        Ok(total)
    }

    pub(crate) async fn kv_get(
        &self,
        plugin: &plugins::PluginId,
        key: &str,
        cancel: &CancellationToken,
    ) -> Result<Option<String>, plugins::PluginError> {
        let _guard = self.kv_lock.lock().await;
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        validate_kv_key(key)?;
        let path = Self::kv_path(plugin, key)?;
        let Some(entry) = self.read_kv_entry(&path, cancel).await? else {
            return Ok(None);
        };
        if entry.key != key {
            return Err(unavailable_error());
        }
        Ok(Some(entry.value))
    }

    pub(crate) async fn kv_set(
        &self,
        plugin: &plugins::PluginId,
        key: &str,
        value: &str,
        cancel: &CancellationToken,
    ) -> Result<(), plugins::PluginError> {
        let _guard = self.kv_lock.lock().await;
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        validate_kv_key(key)?;
        if value.len() > KV_VALUE_MAX_BYTES {
            return Err(kv_limit_error());
        }
        self.ensure_directory(&parse_path("plugins")?).await?;
        self.ensure_directory(&parse_path("plugins/kv")?).await?;
        self.ensure_directory(&Self::kv_directory(plugin)?).await?;
        let path = Self::kv_path(plugin, key)?;
        let existing = self.read_kv_entry(&path, cancel).await?;
        let old_size = existing
            .as_ref()
            .map(|entry| entry.value.len())
            .unwrap_or(0);
        let current = self.kv_usage_for(plugin, cancel).await?;
        let next_total = current
            .saturating_sub(old_size)
            .saturating_add(value.len());
        if next_total > KV_TOTAL_MAX_BYTES {
            return Err(kv_limit_error());
        }
        let bytes = encode_kv_entry(key, value);
        let options = WriteOptions::default()
            .owner_only()
            .with_cancel(cancel.clone());
        self.workspace
            .write_with_options(
                &path,
                &bytes,
                WriteMode::Overwrite { expected: None },
                options,
            )
            .await
            .map_err(storage_error)?;
        self.kv_usage
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(plugin.clone(), next_total);
        Ok(())
    }

    pub(crate) async fn kv_delete(
        &self,
        plugin: &plugins::PluginId,
        key: &str,
        cancel: &CancellationToken,
    ) -> Result<(), plugins::PluginError> {
        let _guard = self.kv_lock.lock().await;
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        validate_kv_key(key)?;
        let path = Self::kv_path(plugin, key)?;
        let existing = self.read_kv_entry(&path, cancel).await?;
        self.remove_entry(&path).await?;
        if let Some(entry) = existing
            && let Some(total) = self
                .kv_usage
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .get_mut(plugin)
        {
            *total = total.saturating_sub(entry.value.len());
        }
        Ok(())
    }

    pub(crate) async fn kv_list(
        &self,
        plugin: &plugins::PluginId,
        prefix: &str,
        cancel: &CancellationToken,
    ) -> Result<Vec<String>, plugins::PluginError> {
        let _guard = self.kv_lock.lock().await;
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        let entries = self.kv_entries(plugin, cancel).await?;
        let mut keys: Vec<String> = entries
            .into_iter()
            .map(|entry| entry.key)
            .filter(|key| key.starts_with(prefix))
            .collect();
        keys.sort();
        keys.truncate(KV_LIST_LIMIT);
        Ok(keys)
    }

    pub(crate) async fn delete_kv(
        &self,
        plugin: &plugins::PluginId,
        cancel: &CancellationToken,
    ) -> Result<(), plugins::PluginError> {
        let _guard = self.kv_lock.lock().await;
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        let directory = Self::kv_directory(plugin)?;
        self.remove_entry_recursive(&directory).await?;
        self.kv_usage
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(plugin);
        Ok(())
    }
}

struct KvEntry {
    key: String,
    value: String,
}

fn validate_kv_key(key: &str) -> Result<(), plugins::PluginError> {
    let characters = key.chars().count();
    if (1..=KV_KEY_MAX_CHARACTERS).contains(&characters) {
        Ok(())
    } else {
        Err(kv_limit_error())
    }
}

fn kv_limit_error() -> plugins::PluginError {
    plugins::PluginError::new(plugins::PluginErrorCode::KvLimitExceeded)
}

fn is_kv_filename(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".kv") else {
        return false;
    };
    stem.len() == 64 && stem.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn encode_kv_entry(key: &str, value: &str) -> Vec<u8> {
    let key = key.as_bytes();
    let value = value.as_bytes();
    let mut bytes = Vec::with_capacity(KV_ENTRY_HEADER_BYTES + key.len() + value.len());
    bytes.extend_from_slice(&(key.len() as u32).to_be_bytes());
    bytes.extend_from_slice(&(value.len() as u32).to_be_bytes());
    bytes.extend_from_slice(key);
    bytes.extend_from_slice(value);
    bytes
}

fn decode_kv_entry(bytes: &[u8]) -> Option<(String, String)> {
    let key_length = u32::from_be_bytes(bytes.get(0..4)?.try_into().ok()?) as usize;
    let value_length = u32::from_be_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
    if key_length > KV_KEY_MAX_BYTES || value_length > KV_VALUE_MAX_BYTES {
        return None;
    }
    let key_end = KV_ENTRY_HEADER_BYTES.checked_add(key_length)?;
    let value_end = key_end.checked_add(value_length)?;
    if bytes.len() != value_end {
        return None;
    }
    let key = std::str::from_utf8(bytes.get(KV_ENTRY_HEADER_BYTES..key_end)?)
        .ok()?
        .to_owned();
    let value = std::str::from_utf8(bytes.get(key_end..value_end)?)
        .ok()?
        .to_owned();
    validate_kv_key(&key).ok()?;
    Some((key, value))
}

pub(crate) struct AppPluginHost {
    shared: Weak<Shared>,
}

impl AppPluginHost {
    pub(crate) fn new(shared: Weak<Shared>) -> Self {
        Self { shared }
    }

    fn handle(&self) -> Result<AppHandle, plugins::PluginError> {
        self.shared.upgrade().map(AppHandle).ok_or_else(stale_error)
    }

    fn kv_storage(
        &self,
        call: &plugins::CallContext,
    ) -> Result<Arc<DataPluginStorage>, plugins::PluginError> {
        let handle = self.handle()?;
        handle
            .state()
            .available()
            .map_err(|_| plugins::PluginError::new(plugins::PluginErrorCode::Cancelled))?;
        let (grants, permissions) = handle.0.plugins.http_grants_for_call(call)?;
        if !grants.storage() || !permissions.storage() {
            return Err(permission_denied_error());
        }
        call.check()?;
        handle.0.plugins.storage()
    }
}

impl plugins::HostServices for AppPluginHost {
    fn get_config(
        &self,
        call: &plugins::CallContext,
    ) -> plugins::HostFuture<'_, plugins::ConfigDocument> {
        let handle = self.handle();
        let call = call.clone();
        Box::pin(async move {
            let handle = handle?;
            handle.0.plugins.get_config_for_call(&handle, &call).await
        })
    }

    fn set_config(
        &self,
        call: &plugins::CallContext,
        expected_revision: String,
        json: String,
    ) -> plugins::HostFuture<'_, plugins::ConfigDocument> {
        let handle = self.handle();
        let call = call.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .set_config_for_call(&handle, &call, &expected_revision, &json)
                .await
        })
    }

    fn read_node_input(
        &self,
        call: &plugins::CallContext,
        node: &plugins::NodeBinding,
    ) -> plugins::HostFuture<'_, plugins::NodeInput> {
        let handle = self.handle();
        let call = call.clone();
        let node = node.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .read_node_input(&handle, &call, &node)
                .await
        })
    }

    fn read_node_prompt_source(
        &self,
        call: &plugins::CallContext,
        node: &plugins::NodeBinding,
    ) -> plugins::HostFuture<'_, plugins::PromptSource> {
        let handle = self.handle();
        let call = call.clone();
        let node = node.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .read_node_prompt_source(&handle, &call, &node)
                .await
        })
    }

    fn write_node_prompt(
        &self,
        call: &plugins::CallContext,
        node: &plugins::NodeBinding,
        expected_revision: String,
        prompt: String,
    ) -> plugins::HostFuture<'_, String> {
        let handle = self.handle();
        let call = call.clone();
        let node = node.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .write_node_prompt(&handle, &call, &node, &expected_revision, &prompt)
                .await
        })
    }

    fn set_node_status(
        &self,
        call: &plugins::CallContext,
        node: &plugins::NodeBinding,
        label_key: String,
        cancellable: bool,
    ) -> plugins::HostFuture<'_, ()> {
        let handle = self.handle();
        let call = call.clone();
        let node = node.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .set_node_status(&handle, &call, &node, &label_key, cancellable)
                .await
        })
    }

    fn clear_node_status(
        &self,
        call: &plugins::CallContext,
        node: &plugins::NodeBinding,
    ) -> plugins::HostFuture<'_, ()> {
        let handle = self.handle();
        let call = call.clone();
        let node = node.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .clear_node_status(&handle, &call, &node)
                .await
        })
    }

    fn http_send(
        &self,
        call: &plugins::CallContext,
        request: plugins::PluginHttpRequest,
    ) -> plugins::HostFuture<'_, plugins::PluginHttpResponse> {
        let handle = self.handle();
        let call = call.clone();
        Box::pin(async move {
            let handle = handle?;
            let (grants, permissions) = handle.0.plugins.http_grants_for_call(&call)?;
            crate::adapters::plugin_http::send_plugin_http(
                &handle,
                &call,
                &grants,
                &permissions,
                request,
            )
            .await
        })
    }

    fn http_send_staged(
        &self,
        call: &plugins::CallContext,
        request: plugins::PluginHttpRequest,
    ) -> plugins::HostFuture<'_, plugins::PluginStagedResponse> {
        let handle = self.handle();
        let call = call.clone();
        Box::pin(async move {
            let handle = handle?;
            let (grants, permissions) = handle.0.plugins.http_grants_for_call(&call)?;
            crate::adapters::plugin_http::send_plugin_http_staged(
                &handle,
                &call,
                &grants,
                &permissions,
                request,
            )
            .await
        })
    }

    fn stage_media(
        &self,
        call: &plugins::CallContext,
        media_type: plugins::PluginMediaType,
        mime_type: String,
        bytes: Vec<u8>,
    ) -> plugins::HostFuture<'_, plugins::StagingFile> {
        let handle = self.handle();
        let call = call.clone();
        Box::pin(async move {
            let handle = handle?;
            stage_plugin_media(&handle, &call, media_type, mime_type, bytes).await
        })
    }

    fn convert_audio(
        &self,
        call: &plugins::CallContext,
        bytes: Vec<u8>,
        format: plugins::PluginAudioFormat,
        sample_rate: Option<u32>,
        bitrate_kbps: Option<u16>,
    ) -> plugins::HostFuture<'_, Vec<u8>> {
        let handle = self.handle();
        let call = call.clone();
        Box::pin(async move {
            let handle = handle?;
            call.check()?;
            match format {
                plugins::PluginAudioFormat::Mp3 => {}
            }
            let settings = handle.0.settings.as_ref().map(|store| store.snapshot());
            let Some(ffmpeg) = crate::media_generation::resolve_ffmpeg(settings.as_ref()) else {
                return Err(plugins::PluginError::new(
                    plugins::PluginErrorCode::CapabilityUnavailable,
                ));
            };
            let permit = tokio::select! {
                () = call.cancellation().cancelled() => {
                    return Err(plugins::PluginError::new(
                        plugins::PluginErrorCode::Cancelled,
                    ));
                }
                acquired = tokio::time::timeout_at(
                    call.deadline().into(),
                    handle.0.audio_conversion_slots.clone().acquire_owned(),
                ) => match acquired {
                    Err(_) => {
                        return Err(plugins::PluginError::new(
                            plugins::PluginErrorCode::Timeout,
                        ));
                    }
                    Ok(Err(_)) => return Err(stale_error()),
                    Ok(Ok(permit)) => permit,
                }
            };
            let converter =
                media::audio::AudioConverter::new(ffmpeg, handle.0.audio_staging_directory.clone());
            let cancel = call.cancellation().clone();
            let limit = call
                .deadline()
                .saturating_duration_since(std::time::Instant::now())
                .min(std::time::Duration::from_secs(30));
            let converted = tokio::task::spawn_blocking(move || {
                converter.convert_wav(
                    &bytes,
                    sample_rate,
                    bitrate_kbps.unwrap_or(128),
                    &cancel,
                    limit,
                )
            })
            .await;
            drop(permit);
            let converted = converted.map_err(|_| stale_error())?;
            converted.map_err(audio_conversion_error)
        })
    }

    fn browser_open_tab(
        &self,
        call: &plugins::CallContext,
        url: String,
    ) -> plugins::HostFuture<'_, plugins::TabBinding> {
        let handle = self.handle();
        let call = call.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .browser_open_tab(&handle, &call, &url)
                .await
        })
    }

    fn browser_close_tab(
        &self,
        call: &plugins::CallContext,
        tab: &plugins::TabBinding,
    ) -> plugins::HostFuture<'_, ()> {
        let handle = self.handle();
        let call = call.clone();
        let tab = tab.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .browser_close_tab(&handle, &call, &tab)
                .await
        })
    }

    fn browser_query_state(
        &self,
        call: &plugins::CallContext,
        tab: &plugins::TabBinding,
    ) -> plugins::HostFuture<'_, plugins::BrowserPageState> {
        let handle = self.handle();
        let call = call.clone();
        let tab = tab.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .browser_query_state(&handle, &call, &tab)
                .await
        })
    }

    fn browser_element_present(
        &self,
        call: &plugins::CallContext,
        tab: &plugins::TabBinding,
        selector: String,
    ) -> plugins::HostFuture<'_, bool> {
        let handle = self.handle();
        let call = call.clone();
        let tab = tab.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .browser_element_present(&handle, &call, &tab, &selector)
                .await
        })
    }

    fn browser_fill_text(
        &self,
        call: &plugins::CallContext,
        tab: &plugins::TabBinding,
        selector: String,
        value: String,
    ) -> plugins::HostFuture<'_, ()> {
        let handle = self.handle();
        let call = call.clone();
        let tab = tab.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .browser_fill_text(&handle, &call, &tab, &selector, &value)
                .await
        })
    }

    fn browser_attach_files(
        &self,
        call: &plugins::CallContext,
        tab: &plugins::TabBinding,
        selector: String,
        files: Vec<plugins::MediaBinding>,
    ) -> plugins::HostFuture<'_, ()> {
        let handle = self.handle();
        let call = call.clone();
        let tab = tab.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .browser_attach_files(&handle, &call, &tab, &selector, &files)
                .await
        })
    }

    fn browser_arm_capture(
        &self,
        call: &plugins::CallContext,
        tab: &plugins::TabBinding,
        node: &plugins::NodeBinding,
    ) -> plugins::HostFuture<'_, plugins::CaptureBinding> {
        let handle = self.handle();
        let call = call.clone();
        let tab = tab.clone();
        let node = node.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .browser_arm_capture(&handle, &call, &tab, &node)
                .await
        })
    }

    fn browser_disarm_capture(
        &self,
        call: &plugins::CallContext,
        capture: &plugins::CaptureBinding,
    ) -> plugins::HostFuture<'_, ()> {
        let handle = self.handle();
        let call = call.clone();
        let capture = capture.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .browser_disarm_capture(&handle, &call, &capture)
                .await
        })
    }

    fn browser_adopt_download(
        &self,
        call: &plugins::CallContext,
        capture: &plugins::CaptureBinding,
        download: &plugins::DownloadBinding,
    ) -> plugins::HostFuture<'_, ()> {
        let handle = self.handle();
        let call = call.clone();
        let capture = capture.clone();
        let download = download.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .browser_adopt_download(&handle, &call, &capture, &download)
                .await
        })
    }

    fn kv_get(
        &self,
        call: &plugins::CallContext,
        key: String,
    ) -> plugins::HostFuture<'_, Option<String>> {
        let call = call.clone();
        Box::pin(async move {
            let storage = self.kv_storage(&call)?;
            storage
                .kv_get(call.plugin(), &key, call.cancellation())
                .await
        })
    }

    fn kv_set(
        &self,
        call: &plugins::CallContext,
        key: String,
        value: String,
    ) -> plugins::HostFuture<'_, ()> {
        let call = call.clone();
        Box::pin(async move {
            let storage = self.kv_storage(&call)?;
            storage
                .kv_set(call.plugin(), &key, &value, call.cancellation())
                .await
        })
    }

    fn kv_delete(
        &self,
        call: &plugins::CallContext,
        key: String,
    ) -> plugins::HostFuture<'_, ()> {
        let call = call.clone();
        Box::pin(async move {
            let storage = self.kv_storage(&call)?;
            storage
                .kv_delete(call.plugin(), &key, call.cancellation())
                .await
        })
    }

    fn kv_list(
        &self,
        call: &plugins::CallContext,
        prefix: String,
    ) -> plugins::HostFuture<'_, Vec<String>> {
        let call = call.clone();
        Box::pin(async move {
            let storage = self.kv_storage(&call)?;
            storage
                .kv_list(call.plugin(), &prefix, call.cancellation())
                .await
        })
    }

    fn assistant_sections_changed(
        &self,
        call: &plugins::CallContext,
    ) -> plugins::HostFuture<'_, ()> {
        let handle = self.handle();
        let call = call.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .assistant_sections_changed_for_call(&handle, &call)
                .await
        })
    }

    fn assistant_contribution_states(
        &self,
        call: &plugins::CallContext,
    ) -> plugins::HostFuture<'_, Vec<plugins::ContributionState>> {
        let handle = self.handle();
        let call = call.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .assistant_contribution_states_for_call(&handle, &call)
                .await
        })
    }

    fn assistant_set_contributions(
        &self,
        call: &plugins::CallContext,
        kinds: Vec<plugins::AssistantContribution>,
        enabled: bool,
    ) -> plugins::HostFuture<'_, Vec<plugins::ContributionState>> {
        let handle = self.handle();
        let call = call.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .assistant_set_contributions_for_call(&handle, &call, kinds, enabled)
                .await
        })
    }

    fn assistant_read_transcript(
        &self,
        call: &plugins::CallContext,
        query: plugins::TranscriptQuery,
    ) -> plugins::HostFuture<'_, plugins::TranscriptPage> {
        let handle = self.handle();
        let call = call.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .assistant_read_transcript_for_call(&call, query)
                .await
        })
    }

    fn assistant_request_policy(
        &self,
        call: &plugins::CallContext,
        changes: Vec<plugins::PolicyChange>,
    ) -> plugins::HostFuture<'_, plugins::RuntimeLimits> {
        let handle = self.handle();
        let call = call.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .assistant_request_policy_for_call(&call, changes)
                .await
        })
    }

    fn assistant_set_content_selection(
        &self,
        call: &plugins::CallContext,
        selection: plugins::ContentSelection,
    ) -> plugins::HostFuture<'_, plugins::ContentSelection> {
        let handle = self.handle();
        let call = call.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .assistant_set_content_selection_for_call(&call, selection)
                .await
        })
    }

    fn assistant_surfaces_changed(
        &self,
        call: &plugins::CallContext,
    ) -> plugins::HostFuture<'_, ()> {
        let handle = self.handle();
        let call = call.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .0
                .plugins
                .assistant_surfaces_changed_for_call(&call)
                .await
        })
    }

    fn model_parameters(
        &self,
        call: &plugins::CallContext,
        model_id: String,
    ) -> plugins::HostFuture<'_, Vec<plugins::ModelParameterDescriptor>> {
        let handle = self.handle();
        let call = call.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .state()
                .available()
                .map_err(|_| cancelled_error())?;
            call.check()?;
            let binding = handle.0.plugins.binding_for_call(&call)?;
            if !binding.effective_grants().assistant_model_params() {
                return Err(permission_denied_error());
            }
            crate::adapters::plugin_model_catalog::model_parameters_for_model(
                &handle.0, &model_id,
            )
        })
    }

    fn workspace_read_text(
        &self,
        call: &plugins::CallContext,
        path: String,
        offset: u64,
        max_bytes: u32,
    ) -> plugins::HostFuture<'_, plugins::WorkspaceTextChunk> {
        let handle = self.handle();
        let call = call.clone();
        Box::pin(async move {
            let handle = handle?;
            handle
                .state()
                .available()
                .map_err(|_| cancelled_error())?;
            call.check()?;
            let binding = handle.0.plugins.binding_for_call(&call)?;
            if !binding.effective_grants().workspace_read() {
                return Err(permission_denied_error());
            }
            let (root, workspace) = {
                let state = handle.state();
                let project = state.project().map_err(|_| permission_denied_error())?;
                (project.root.clone(), project.workspace.clone())
            };
            let protected_canvases = crate::adapters::execution_host::collect_canvas_paths(
                &workspace,
                call.cancellation(),
            )
            .await
            .map_err(|error| match error {
                agent::AgentError::Cancelled => cancelled_error(),
                _ => unavailable_error(),
            })?;
            call.check()?;
            crate::adapters::plugin_workspace_read::read_workspace_text_checked(
                root.path(),
                &protected_canvases,
                &[],
                &path,
                offset,
                max_bytes,
            )
        })
    }
}

fn permission_denied_error() -> plugins::PluginError {
    plugins::PluginError::new(plugins::PluginErrorCode::PermissionDenied)
}

pub(crate) fn plugin_segment(plugin: &plugins::PluginId) -> String {
    let candidate = format!("plugins/packages/{}", plugin.as_str());
    if WorkspacePath::parse(&candidate).is_ok() {
        return plugin.as_str().to_owned();
    }
    let mut segment = String::with_capacity(1 + plugin.as_str().len() * 2);
    segment.push('~');
    for byte in plugin.as_str().bytes() {
        segment.push_str(&format!("{byte:02x}"));
    }
    segment
}

fn parse_path(path: &str) -> Result<WorkspacePath, plugins::PluginError> {
    WorkspacePath::parse(path).map_err(|_| unavailable_error())
}

pub(crate) fn storage_open_error(error: WorkspaceError) -> AppError {
    match error {
        WorkspaceError::ProjectInUse => app_error("plugins.capability_unavailable"),
        other => AppError::builder(ErrorCode::from_static("plugins.capability_unavailable"))
            .source(other)
            .build(),
    }
}

fn audio_conversion_error(error: media::audio::AudioConversionError) -> plugins::PluginError {
    let code = match error {
        media::audio::AudioConversionError::InvalidInput => {
            plugins::PluginErrorCode::PermissionDenied
        }
        media::audio::AudioConversionError::TooLarge => plugins::PluginErrorCode::ResourceLimit,
        media::audio::AudioConversionError::TimedOut => plugins::PluginErrorCode::Timeout,
        media::audio::AudioConversionError::Cancelled => plugins::PluginErrorCode::Cancelled,
        media::audio::AudioConversionError::ToolUnavailable
        | media::audio::AudioConversionError::EncodeFailed => {
            plugins::PluginErrorCode::CapabilityUnavailable
        }
    };
    plugins::PluginError::new(code)
}

pub(crate) fn storage_error(error: WorkspaceError) -> plugins::PluginError {
    match error {
        WorkspaceError::Cancelled => cancelled_error(),
        WorkspaceError::FileTooLarge => {
            plugins::PluginError::new(plugins::PluginErrorCode::ResourceLimit)
        }
        WorkspaceError::Conflict | WorkspaceError::FileChanged | WorkspaceError::AlreadyExists => {
            stale_error()
        }
        other => {
            logging::warn!(
                error.code = %other.code(),
                "app.plugin_storage_operation_failed"
            );
            unavailable_error()
        }
    }
}

pub(crate) fn unavailable_error() -> plugins::PluginError {
    plugins::PluginError::new(plugins::PluginErrorCode::CapabilityUnavailable)
}

pub(crate) fn cancelled_error() -> plugins::PluginError {
    plugins::PluginError::new(plugins::PluginErrorCode::Cancelled)
}

pub(crate) fn stale_error() -> plugins::PluginError {
    plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn plugin_segment_escapes_path_reserved_plugin_ids() {
        let plain = plugins::PluginId::parse("example.preferences").expect("plain id");
        assert_eq!(plugin_segment(&plain), "example.preferences");
        let reserved = plugins::PluginId::parse("con.plugin").expect("reserved id");
        assert_eq!(plugin_segment(&reserved), "~636f6e2e706c7567696e");
        assert!(
            WorkspacePath::parse(&format!("plugins/packages/{}", plugin_segment(&reserved)))
                .is_ok()
        );
    }

    #[tokio::test]
    async fn staging_writes_owner_only_files_under_the_task_staging_root() {
        let directory = tempfile::tempdir().expect("root");
        let root = WorkspaceRoot::open_or_create(directory.path())
            .await
            .expect("workspace root");
        let workspace = Workspace::new(root);
        let staging = PluginStaging::new(workspace.clone()).expect("staging");
        let call = plugins::CallContext::new(
            plugins::PluginId::parse("example.media").expect("plugin id"),
            plugins::PackageDigest::from_bytes(b"package"),
            plugins::PluginGeneration::new(1),
            plugins::CallPurpose::ProviderGenerate,
            Instant::now() + Duration::from_secs(5),
            CancellationToken::new(),
        );
        let bytes = vec![1_u8, 2, 3, 4];
        let file = staging
            .stage(
                &call,
                plugins::PluginMediaType::Image,
                "image/png",
                bytes.clone(),
            )
            .await
            .expect("staged file");
        assert!(file.path().starts_with(".openflow/tasks/staging/"));
        assert!(file.path().ends_with(".png"));
        assert_eq!(file.bytes(), 4);
        assert_eq!(file.media_type(), plugins::PluginMediaType::Image);
        let path = WorkspacePath::parse(file.path()).expect("staged path");
        let stored = workspace
            .read(&path, &CancellationToken::new())
            .await
            .expect("read staged file");
        assert_eq!(stored.into_parts().0, bytes);
        let second = staging
            .stage(&call, plugins::PluginMediaType::Image, "image/png", bytes)
            .await
            .expect("second staged file");
        assert_ne!(second.path(), file.path());
        let error = staging
            .stage(
                &call,
                plugins::PluginMediaType::Image,
                "image/png",
                Vec::new(),
            )
            .await
            .expect_err("empty staging file rejected");
        assert_eq!(error.code(), plugins::PluginErrorCode::ResourceLimit);
    }

    #[tokio::test]
    async fn retained_data_ignores_stray_config_files_and_selects_valid_digest_json() {
        let directory = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(directory.path().join("plugins")).expect("lock directory");
        let storage = DataPluginStorage::open(directory.path(), directory.path())
            .await
            .expect("storage");
        let workspace = storage.workspace.clone();
        let plugin = plugins::PluginId::parse("example.media").expect("plugin id");
        let digest = plugins::PackageDigest::from_bytes(b"pkg");
        let stray_path = WorkspacePath::parse(&format!(
            "plugins/config/{}/0000-stray.txt",
            plugin_segment(&plugin)
        ))
        .expect("stray path");
        let config_dir = DataPluginStorage::config_directory(&plugin).expect("config dir");
        workspace
            .create_directory(&config_dir)
            .await
            .expect("create config dir");
        workspace
            .write(&stray_path, b"not a config", WriteMode::CreateNew)
            .await
            .expect("write stray");
        let config_path = DataPluginStorage::config_path(&plugin, &digest).expect("config path");
        workspace
            .write(&config_path, br#"{"enabled":true}"#, WriteMode::CreateNew)
            .await
            .expect("write config");
        let retained =
            plugins::PluginStorage::retained_data(&storage, &plugin, &CancellationToken::new())
                .await
                .expect("retained");
        assert_eq!(
            retained.config().map(plugins::ConfigDocument::json),
            Some(r#"{"enabled":true}"#)
        );
    }

    async fn kv_storage() -> (tempfile::TempDir, DataPluginStorage) {
        let directory = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(directory.path().join("plugins")).expect("lock directory");
        let storage = DataPluginStorage::open(directory.path(), directory.path())
            .await
            .expect("storage");
        (directory, storage)
    }

    fn test_plugin(id: &str) -> plugins::PluginId {
        plugins::PluginId::parse(id).expect("plugin id")
    }

    #[tokio::test]
    async fn kv_isolates_plugins_and_round_trips_keys() {
        let (directory, storage) = kv_storage().await;
        let first = test_plugin("example.first");
        let second = test_plugin("example.second");
        let cancel = CancellationToken::new();
        assert_eq!(
            storage.kv_get(&first, "template.one", &cancel).await.expect("get"),
            None
        );
        storage
            .kv_set(&first, "template.one", "first value", &cancel)
            .await
            .expect("set");
        storage
            .kv_set(&first, "../../template two/汉", "second value", &cancel)
            .await
            .expect("set");
        assert_eq!(
            storage.kv_get(&second, "template.one", &cancel).await.expect("get"),
            None
        );
        storage
            .kv_set(&second, "template.one", "other value", &cancel)
            .await
            .expect("set");
        assert_eq!(
            storage.kv_get(&first, "template.one", &cancel).await.expect("get"),
            Some("first value".to_owned())
        );
        assert_eq!(
            storage.kv_get(&second, "template.one", &cancel).await.expect("get"),
            Some("other value".to_owned())
        );
        assert_eq!(
            storage
                .kv_get(&first, "../../template two/汉", &cancel)
                .await
                .expect("get"),
            Some("second value".to_owned())
        );
        let kv_directory = directory.path().join("plugins/kv/example.first");
        let files: Vec<_> = std::fs::read_dir(&kv_directory)
            .expect("kv directory")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert_eq!(files.len(), 2);
        assert!(files.iter().all(|name| {
            let name = name.to_string_lossy();
            name.ends_with(".kv") && name.len() == 67
        }));
        storage
            .kv_delete(&first, "missing", &cancel)
            .await
            .expect("delete missing");
        storage
            .kv_delete(&first, "template.one", &cancel)
            .await
            .expect("delete");
        assert_eq!(
            storage.kv_get(&first, "template.one", &cancel).await.expect("get"),
            None
        );
        storage
            .delete_kv(&first, &cancel)
            .await
            .expect("delete kv");
        assert!(!kv_directory.exists());
        assert_eq!(
            storage
                .kv_get(&second, "template.one", &cancel)
                .await
                .expect("other plugin kept"),
            Some("other value".to_owned())
        );
    }

    #[tokio::test]
    async fn kv_enforces_key_and_value_limits_and_atomic_overwrite() {
        let (_directory, storage) = kv_storage().await;
        let plugin = test_plugin("example.limits");
        let cancel = CancellationToken::new();
        assert_eq!(
            storage
                .kv_set(&plugin, "", "value", &cancel)
                .await
                .expect_err("empty key")
                .code(),
            plugins::PluginErrorCode::KvLimitExceeded
        );
        let long_key = "k".repeat(KV_KEY_MAX_CHARACTERS + 1);
        assert_eq!(
            storage
                .kv_set(&plugin, &long_key, "value", &cancel)
                .await
                .expect_err("long key")
                .code(),
            plugins::PluginErrorCode::KvLimitExceeded
        );
        let max_key = "键".repeat(KV_KEY_MAX_CHARACTERS);
        storage
            .kv_set(&plugin, &max_key, "value", &cancel)
            .await
            .expect("256 character key");
        let oversized = "v".repeat(KV_VALUE_MAX_BYTES + 1);
        assert_eq!(
            storage
                .kv_set(&plugin, "oversized", &oversized, &cancel)
                .await
                .expect_err("oversized value")
                .code(),
            plugins::PluginErrorCode::KvLimitExceeded
        );
        let largest = "a".repeat(KV_VALUE_MAX_BYTES);
        storage
            .kv_set(&plugin, "overwrite", &largest, &cancel)
            .await
            .expect("largest value");
        storage
            .kv_set(&plugin, "overwrite", "replacement", &cancel)
            .await
            .expect("atomic overwrite");
        assert_eq!(
            storage
                .kv_get(&plugin, "overwrite", &cancel)
                .await
                .expect("get"),
            Some("replacement".to_owned())
        );
        assert_eq!(
            storage
                .kv_list(&plugin, "overwrite", &cancel)
                .await
                .expect("list"),
            vec!["overwrite".to_owned()]
        );
    }

    #[tokio::test]
    async fn kv_enforces_total_limit_and_lists_in_order_capped_at_1000() {
        let (_directory, storage) = kv_storage().await;
        let plugin = test_plugin("example.total");
        let cancel = CancellationToken::new();
        let chunk = "x".repeat(KV_VALUE_MAX_BYTES);
        for index in 0..(KV_TOTAL_MAX_BYTES / KV_VALUE_MAX_BYTES) {
            storage
                .kv_set(&plugin, &format!("chunk-{index:02}"), &chunk, &cancel)
                .await
                .expect("within total limit");
        }
        assert_eq!(
            storage
                .kv_set(&plugin, "chunk-extra", "x", &cancel)
                .await
                .expect_err("total limit")
                .code(),
            plugins::PluginErrorCode::KvLimitExceeded
        );
        storage
            .kv_set(&plugin, "chunk-00", &chunk, &cancel)
            .await
            .expect("replacing at the limit");
        storage
            .kv_set(&plugin, "chunk-00", "small", &cancel)
            .await
            .expect("shrinking under the limit");

        let many = test_plugin("example.many");
        for key in ["b", "a", "c"] {
            storage
                .kv_set(&many, key, "v", &cancel)
                .await
                .expect("set");
        }
        assert_eq!(
            storage.kv_list(&many, "", &cancel).await.expect("list"),
            vec!["a".to_owned(), "b".to_owned(), "c".to_owned()]
        );
        assert_eq!(
            storage.kv_list(&many, "b", &cancel).await.expect("prefix"),
            vec!["b".to_owned()]
        );
        for index in 0..(KV_LIST_LIMIT + 1) {
            storage
                .kv_set(&many, &format!("item-{index:04}"), "v", &cancel)
                .await
                .expect("set");
        }
        let listed = storage.kv_list(&many, "item-", &cancel).await.expect("list");
        assert_eq!(listed.len(), KV_LIST_LIMIT);
        assert_eq!(listed.first().map(String::as_str), Some("item-0000"));
        assert_eq!(listed.last().map(String::as_str), Some("item-0999"));
    }
}
