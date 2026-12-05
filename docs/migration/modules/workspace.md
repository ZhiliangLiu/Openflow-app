# `workspace`

> 优先级：P0　负责 agent：未分配　类型：业务 crate　位置：`crates/workspace/`

## 职责

**所有用户数据磁盘写入的唯一入口**，也是读取用户文件的唯一入口。其他 crate 只收发字节或值，不碰文件系统（`logging` 写自己的日志库除外）。

- **工作区根目录与路径校验**：从已打开的根目录句柄逐级访问相对路径，拒绝越界、符号链接、Windows reparse point 和非法路径段。
- **原子保存**：在目标目录暂存完整文件，刷盘后原子覆盖或独占发布。
- **文件操作**：读取（全部或区间）、列目录、元数据、创建目录、复制、重命名、删除、导入外部文件到素材目录。
- **并发协调**：同一路径的读写排队，重叠路径的结构性操作互斥，冲突时返回明确错误。
- **编辑租约与变更提示**：同一用户同时只允许一个 Openflow 进程编辑同一项目。活动项目可订阅文件系统提示。
- **素材目录管理**：导入和移动 `assets/` 内的文件，按 [canvas](canvas.md) 提供的素材归属执行经确认的清理。
- **项目列表**：已知项目的登记、最近使用、存在性检查。
- **全局设置存取**：读写数据目录里的 `settings.json`，保留未知字段，文件仅当前用户可读。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/server/src/utils/workspace/files.ts` | `resolveWorkspacePath`、`lockWorkspaceFiles`、`copyWorkspaceFile`、`renameWorkspaceFile`、`hasCanvasFile`、`removeWorkspaceFile` | 相对路径规则、禁止修改根、相邻路径互斥、复制失败保留已发布内容，重命名不覆盖既有目标。画布删除按项目串行，保留至少一个画布。新实现补足中间路径段的校验。 | HTTP 文件链接签名、请求对象 |
| `apps/server/src/utils/workspace/index.ts` | `getWorkspaceRoot`、`resolveWorkspace` | 默认根 `<数据目录>/workspaces`，新建目录权限 `0700`。工作区是绝对路径指向的普通目录，拒绝应用安装目录及其子目录。 | 服务端请求授权 |
| `apps/server/src/utils/workspace/download.ts`、`apps/server/src/utils/workspace/chatImages.ts` | `downloadPublicFile`、`importImage` | 项目包仅 HTTPS。聊天图片下载限 20 MiB、30 秒，校验实际格式后写入 `assets/chatImages`。 | HTTP 路由入口 |
| `apps/server/src/routes/workspaces/clone.ts` | 下载项目包并校验画布候选 | ZIP 下载和解压内容分别限 512 MiB，总计最多 20 000 条目。仅验证 `assets` 之外、不超过 20 MiB 的画布 JSON 候选，包内文件按字节保存。 | 路由壳 |
| `apps/server/src/utils/assets/index.ts` | `readAssetFile`、`writeAssetFile`、`importAssetFile`、`queryAssets` | 素材编辑读写限 100 MiB，以 SHA-256 校验修订号。未指定修订号时新增素材用独占发布。导入默认位置为 `assets/imported/<UUID><扩展名>`，目录变动后失效的分页游标重新查询。 | 路由壳 |
| `packages/file/src/index.ts`、`packages/file/src/access.ts`、`packages/file/src/renameExclusive.ts` | `writeAtomic`、`acquireFileAccess`、`renameExclusive` | 先写完临时文件，再以同卷独占重命名或硬链接发布。读写锁 FIFO，每文件最多 64 个读者，写入独占。 | Node、Bun 文件 API 的转发 |
| `apps/server/src/routes/workspaces/files/read.ts`、`apps/server/src/routes/workspaces/files/write.ts` | 文件快照的 `revision`、条件写入的 `expectedRevision` | 对原始字节计算小写十六进制 SHA-256，旧内容已变更或已被移走时返回冲突。 | HTTP 参数和编码转换，文本编码由 [text](text.md) 处理 |
| `apps/server/src/routes/workspaces/files/list.ts` | 项目目录枚举 | 枚举普通文件和目录，返回 `/` 分隔的相对路径。 | HTTP 参数和面向界面的排序 |
| `apps/server/src/utils/conf/index.ts`、`apps/server/src/routes/settings/save.ts` | `config`、`removeLegacySettings`、`saveQueue` | `OPENFLOW_DATA_DIR` 下的 `settings.json`、Unix 权限 `0600`、保存串行。根键包括 `settings`、`pluginInstalledAt`、`mediaGenerationDisabledOnce`、`disabledSkills`、`mcpServers`、`mcpBundles`、`toolConfigs`、`nodeConfigs`、`extConfigs`、`remoteConnections`、`a2a`。迁移保留原有数据及未知键。 | 路由壳、旧运行时的启动期清理 |
| `apps/web/src/stores/workspace.ts`、`apps/web/src/stores/settings.ts`、`apps/web/src/bootstrap/creation.ts` | `useWorkspaceStore`、`settingsStorage`、`createCreationApp` | `settings.stores["openflow.projectList"]` 保存 `project`、`projectList`、`sceneList`，以规范目录去重，最近打开者置首，移除登记不删文件。 | Pinia 持久化机制及按网页来源读取旧 `localStorage` 的后备路径 |

`master` 的进程内路径锁不能协调两个桌面进程。项目编辑租约与活动项目监听使用本机原语。旧版 Unix 项目允许部分 Windows 无法表达的文件名，原生版统一执行可移植路径规则。这些文件仍保留在磁盘上，用户改成有效名称后可以打开。

## 边界（不做什么）

- **不解析文件内容**：画布、会话、文档的格式由各自的 crate 负责；本模块只处理字节、路径、元数据。`isCanvasFile` 这类"是不是画布"的判断由 `canvas` 提供，需要扫描项目时 `app` 把两者组合。
- **不决定删什么**：删除接口要求调用方给出经用户确认的凭证（见契约），本模块不自行清理素材。清理候选的计算（哪些素材目录已无引用）由 `canvas` 根据节点数据提供，`workspace` 只执行。
- 不做网络：克隆项目包的下载由 `app` 完成（通过 `connectors` 或自带 HTTP 客户端），本模块只接收字节并安全解包。
- 不做界面：目录选择对话框在 `ui`。
- 不写日志数据库：`logging` 自己写日志目录。

## 允许的依赖

内部：`types`、`logging`。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| 根目录能力与原子发布 | 先验证 `cap-std` / `cap-fs-ext` 及平台文件原语 | 需验证逐段拒绝符号链接与 reparse point，以及全程相对句柄操作。只接受能在目标父目录句柄下发布的暂存方案。macOS 的目录项真实名称通过父目录枚举和句柄身份匹配安全取得，不使用 `unsafe` 或平台 FFI。 |
| 内容修订号 | SHA-256，优先复用已有实现 | 精确匹配旧版快照修订号，算法与版本选型见 [迁移计划 §3](../MIGRATION_PLAN.md#3-模块迁移与依赖选型)。 |
| 阻塞 IO、队列和通知 | `tokio` 1 | 复用 `app` 持有的运行时，使用 `spawn_blocking` 和同步原语。 |
| 编辑租约 | `std::fs::File::try_lock` | 使用已验证的同一锁文件句柄，由操作系统在关闭或进程退出时释放。 |
| 文件监听 | `notify` | 活动项目的外部变化提示。平台限制按验收测试确认。 |
| 压缩包 | `zip` | 解包克隆项目，限制大小与条目，拒绝越界路径和非普通条目。 |
| 序列化 | `serde_json` | 设置文件，保留未知字段及键的原样拼写。 |

## 设计

### 工作区与路径

- `app` 将经用户授权的绝对目录交给 `WorkspaceRoot::open`。打开时先规范化绝对路径一次，再以普通目录句柄及其身份保存；规范化后的路径用于展示与项目登记。后续读取、枚举、创建、发布、改名和删除均用句柄相对操作，不再按规范化后的字符串重新打开。设置数据目录也用同一套文件边界。
- `WorkspacePath` 是 UTF-8 相对路径，以 `/` 分隔并保留大小写与 Unicode 原样。除表示根的空串外，拒绝空段、`.`、`..`、绝对路径、反斜杠、Windows 卷前缀、控制字符、`<>:"|?*`、Windows 保留名及以点或空格结尾的段。总长度不超过 4096 字节，单段不超过 255 字节。可移植规则同时适用于既有路径。空路径只可用于目录枚举和元数据。画布节点 ID 须独立通过路径段校验才可用于素材目录。
- 逐段打开并检查目录，叶子按操作要求打开或检查。Unix 使用不跟随符号链接的目录相对操作。Windows 以父句柄为基准打开组件并拒绝带 reparse 属性的条目，包括 junction。相对打开、检查与后续操作均绑定同一对象，禁止校验绝对字符串后再按字符串重新打开。需要新建目录的操作逐层安全创建，普通 `write` 要求父目录已存在。平台或文件系统无法满足这些约束时拒绝操作。参见 [cap-fs-ext 目录接口](https://docs.rs/cap-fs-ext/latest/cap_fs_ext/trait.DirExt.html)、[Linux openat2](https://man7.org/linux/man-pages/man2/openat2.2.html) 与 [Windows reparse point 文档](https://learn.microsoft.com/en-us/windows/win32/fileio/reparse-points-and-file-operations)。
- 枚举只返回可表示为 `WorkspacePath` 的普通文件和目录。链接、特殊文件和无法表示的条目跳过，目录本身的读取失败按类型化错误返回。对已知目标发起直接操作时按相应路径、链接或类型错误返回。枚举结果可在使用前变化，使用时重新逐段校验。

### 交付顺序

首条链路由 `app` 打开用户选定的旧项目，取得编辑租约，枚举和读取画布，通过 `workspace` 条件保存并重开。该链路先验收目录能力、路径、文件快照、发布、编辑租约和活动项目监听。设置与项目登记、其他文件操作、素材导入和 ZIP 项目发布随后交付，使用同一套文件边界。

### 原子写

在已打开的目标父目录中独占创建仅本次操作拥有的临时文件，写完全部字节并同步文件后再发布。条件覆盖在同一文件的写入许可内比较磁盘内容修订号，尽量靠近平台原子替换操作。目标或父目录已不存在，或当前字节不匹配时返回 `Conflict`。`write_checked` 还比对预期目录项键，并在发布前复核项目根和父目录身份。重建缺失目标时，原目录项键只有在父目录和目标名称匹配时才有效。新增文件使用同目录且不覆盖目标的原子发布原语（经验证的独占重命名或适用文件系统的硬链接）。目标名已存在时返回 `AlreadyExists`，保留已有目标。发布前失败或取消时清理仅由本次操作拥有的未发布临时文件，保留原始错误。发布后清理暂存名或同步目录失败时记录 `warn`，仍报告已提交的修订号。断电持久性及目录同步行为在各平台实测。

`FileRevision` 是确切文件字节的 SHA-256，读取快照用同一份字节计算，成功写回后返回实际发布字节的新修订号。`Overwrite { expected: None }` 仅供明确允许无条件替换的流程，画布重试与冲突解决见 [app](app.md#保存与冲突)。素材导入沿用 100 MiB 上限，在元数据和分段读取阶段各自检查，目标使用独占发布。

### 并发

同一目录项读共享（最多 64 个读者）、写独占、FIFO。`WorkspaceEntryKey` 由已打开的父目录身份和文件系统识别的叶名称组成，作用域为本进程。等价名称以及同一目录的多个打开句柄共享一个键，原子覆盖后键保持稳定。不同名称的硬链接占用不同目录项，因为发布只替换指定目录项。别名等价以当前文件系统为准，不能用显示路径的小写转换或文件 inode 作为键。

重命名、复制、删除对相交路径互斥（包括祖先与后代），争用返回 `Busy`。读写和结构操作用文件系统中的实际名称比较已有路径段，尚未创建的名称由独占发布仲裁。可取消的读取或导入在队列等待和 IO 检查点响应。保存时的修订号比较与发布对本进程的工作区写入串行。外部进程修改可能落在最终比较与发布之间，检测到变化即报告冲突。验收记录这个竞态窗口和各文件系统的断电持久性边界。

同卷改名使用独占原语。大小写等价但拼写不同的名称允许在同一目录项上改名。跨卷移动普通文件时先独占发布完整目标，再移除已核对身份的源。若移除源失败，仅回滚仍能确认由本次操作发布的目标。跨卷目录改名返回 `UnsupportedFilesystem`。复制目录时保留已发布的部分，拒绝将目录复制进自身。

### 编辑租约与监听

`app` 在发布已打开项目之前，以项目根句柄及本用户的[固定应用锁目录](app.md#项目打开与锁)调用 `WorkspaceRoot::try_lock_editing`。固定目录独立于项目、`OPENFLOW_DATA_DIR` 和当前工作目录。锁文件以打开根的文件系统身份为键，别名和不同进程的数据根选择不会产生两把锁。锁文件为空并长期留在原位，模式为 `0600` 或等效的仅当前用户 ACL。持有非阻塞操作系统独占锁的句柄就是租约。已有有效租约时返回 `ProjectInUse`，打开或验证锁文件失败时返回具体错误。释放租约、正常退出或进程终止均释放操作系统锁。这项策略协调同用户的本机 Openflow 实例。

活动项目使用有界监听队列。创建、写入、移走及改名转换为相对路径提示，改名的旧名和新名分别提示。溢出、后端要求重扫或无法安全定位事件时发送 `RescanRequired`。如果根的展示路径已经指向另一个对象，结束此监听并保留原根句柄语义。后端无法启动或终止时，`app` 仍可按修订号打开、保存和手动刷新。提示允许重复、合并和丢失，消费者始终通过工作区重新读取字节并用修订号区分自身保存和外部改动。

### 删除

`app` 在显示确认前用 `prepare_deletion` 捕获打开项目、目标路径、目标身份和递归范围，用户明确确认本次永久删除才可将其转成一次性 `DeletionApproval`。执行时复查已批准的根、目标身份和范围，拒绝变更后的目标。识别画布和保护最后一个画布由 [app](app.md) 调用 [canvas](canvas.md) 完成，扫描与删除按项目串行，素材和会话目录不参与计数。

### ZIP 项目发布

`app` 经 HTTPS 取得 ZIP 字节后，在目标父目录句柄中暂存整棵目录树。压缩输入和实际解压字节各最多 512 MiB，最多 20 000 条目，调用方可以收紧上限。拒绝链接、非普通条目、越界路径、重复目录项、文件与目录的同名冲突及无法表达的路径。文件内容逐段解码、计数、写入并同步。压缩包中确认合法的普通文件按原字节保留。

`app` 通过暂存工作区访问候选文件，在 `assets` 目录之外读取不超过 20 MiB 的 JSON 候选，由 `canvas` 确认至少一份可打开的画布。确认通过后在同一父目录独占发布整棵目录树。已有目标返回 `AlreadyExists`。未提交的暂存目录仅在确认仍属本次操作时清理，业务校验失败或取消不会暴露目标。提交后返回实际结果。

### 设置文件与项目列表

数据目录下的 `settings.json` 读取为 JSON 对象。只有文件明确不存在时可从空设置开始，首写用独占发布。读取成功但文件不是有效 JSON 对象时返回 `SettingsCorrupt`，原文件保留原位，不自动改名、重建或覆盖。`app` 可以用内存中的默认值继续启动并显示原因。权限错误与其他 IO 错误分别上报，仍保留原文件。

更新设置只改目标路径，下层键按给定的路径段处理，键中的点是普通字符。合并最新已提交的对象、写回与更新缓存串行，保留各层无关字段。按文件修订号保存，失败时保留上次已提交的缓存；外部修改后由调用方先 `SettingsStore::reload` 再重试，缓存不会自行覆盖外部内容。

项目登记使用 `settings.stores["openflow.projectList"]` 对象。其 `project` 为当前项目（可为 `null`），`projectList` 为已知项目，`sceneList` 为独立的最近场景列表。项目条目已有字段为 `directory`（绝对路径）、`name`、`lastOpenedAt`（Unix 毫秒）。登记使用打开成功的目录，保留已有名称和未知字段，最近打开项置首，并把该项设为当前项目；项目移动后按显式指定的旧目录迁移登记。外置盘断开或目录暂时不可达时保留登记。修改项目登记保留 `sceneList` 与其他设置。该键缺失时按空列表读取，存在且结构不合法时返回 `InvalidSettingsValue` 并保留原值。`master` 的网页来源私有缓存只在旧版成功迁入该磁盘键后随设置迁移。

## 契约（Contracts）

### 对外提供

```rust
#[derive(Clone)]
pub struct WorkspaceRoot { }
impl WorkspaceRoot {
    pub async fn open(path: &Path) -> Result<Self, WorkspaceError>;
    pub fn path(&self) -> &Path;
    pub fn same_directory(&self, other: &WorkspaceRoot) -> bool;
    pub async fn try_lock_editing(&self, lock_directory: &Path) -> Result<ProjectEditLease, WorkspaceError>;
}

pub struct ProjectEditLease { }

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct WorkspacePath(String);
impl WorkspacePath {
    pub fn parse(text: &str) -> Result<Self, WorkspaceError>;
    pub fn as_str(&self) -> &str;
    pub fn join(&self, segment: &str) -> Result<Self, WorkspaceError>;
    pub fn parent(&self) -> Option<WorkspacePath>;
}

#[derive(Clone)]
pub struct Workspace { }
impl Workspace {
    pub fn new(root: WorkspaceRoot) -> Self;
    pub async fn read(&self, path: &WorkspacePath, cancel: &CancellationToken) -> Result<FileContent, WorkspaceError>;
    pub async fn read_range(&self, path: &WorkspacePath, range: Range<u64>, cancel: &CancellationToken) -> Result<Vec<u8>, WorkspaceError>;
    pub async fn list(&self, path: &WorkspacePath) -> Result<Vec<DirectoryEntry>, WorkspaceError>;
    pub async fn stat(&self, path: &WorkspacePath) -> Result<Option<FileInfo>, WorkspaceError>;
    pub async fn watch(&self) -> Result<WorkspaceWatcher, WorkspaceError>;
    pub async fn write(&self, path: &WorkspacePath, bytes: &[u8], mode: WriteMode) -> Result<FileRevision, WorkspaceError>;
    pub async fn write_checked(&self, path: &WorkspacePath, bytes: &[u8], mode: WriteMode, expected_entry: &WorkspaceEntryKey) -> Result<FileRevision, WorkspaceError>;
    pub async fn create_directory(&self, path: &WorkspacePath) -> Result<(), WorkspaceError>;
    pub async fn copy(&self, from: &WorkspacePath, to: &WorkspacePath) -> Result<(), WorkspaceError>;
    pub async fn rename(&self, from: &WorkspacePath, to: &WorkspacePath) -> Result<(), WorkspaceError>;
    pub async fn prepare_deletion(&self, target: &WorkspacePath, recursive: bool) -> Result<DeletionTarget, WorkspaceError>;
    pub async fn remove(&self, approval: DeletionApproval) -> Result<(), WorkspaceError>;
    pub async fn import_external(&self, source: &Path, target: &WorkspacePath, cancel: &CancellationToken) -> Result<FileInfo, WorkspaceError>;
    pub async fn stage_project_archive(&self, archive: &[u8], target: &WorkspacePath, limits: ArchiveLimits, cancel: &CancellationToken) -> Result<StagedProject, WorkspaceError>;
}

pub struct WorkspaceWatcher { }
impl WorkspaceWatcher {
    pub async fn next(&mut self) -> Option<WorkspaceChange>;
}

#[non_exhaustive]
pub enum WorkspaceChange {
    PathChanged(WorkspacePath),
    RescanRequired,
}

#[non_exhaustive]
pub enum WriteMode {
    Overwrite { expected: Option<FileRevision> },
    CreateNew,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileRevision(String);
impl FileRevision {
    pub fn as_str(&self) -> &str;
}
pub struct FileContent { }
impl FileContent {
    pub fn path(&self) -> &WorkspacePath;
    pub fn entry_key(&self) -> &WorkspaceEntryKey;
    pub fn into_parts(self) -> (Vec<u8>, FileRevision);
}

#[derive(Clone, Eq, PartialEq, Hash)]
pub struct WorkspaceEntryKey { }

pub struct FileInfo { }
impl FileInfo {
    pub fn path(&self) -> &WorkspacePath;
    pub fn entry_type(&self) -> EntryType;
    pub fn size(&self) -> u64;
    pub fn modified(&self) -> SystemTime;
}

pub struct DirectoryEntry { }
impl DirectoryEntry {
    pub fn path(&self) -> &WorkspacePath;
    pub fn entry_type(&self) -> EntryType;
}

#[non_exhaustive]
pub enum EntryType { File, Directory }
pub struct DeletionTarget { }
impl DeletionTarget {
    pub fn confirmed_by_user(self) -> DeletionApproval;
}
pub struct DeletionApproval { }

#[derive(Clone, Copy)]
pub struct ArchiveLimits { }
impl ArchiveLimits {
    pub fn new(max_archive_bytes: u64, max_unpacked_bytes: u64, max_entries: usize) -> Self;
}
impl Default for ArchiveLimits { }

pub struct StagedProject { }
impl StagedProject {
    pub fn workspace(&self) -> &Workspace;
    pub async fn publish(self, cancel: &CancellationToken) -> Result<(), WorkspaceError>;
    pub async fn discard(self) -> Result<(), WorkspaceError>;
}

pub struct SettingsStore { }
impl SettingsStore {
    pub async fn open(data_directory: &Path) -> Result<Self, WorkspaceError>;
    pub fn get(&self, key: &str) -> Option<serde_json::Value>;
    pub async fn reload(&self) -> Result<(), WorkspaceError>;
    pub async fn set(&self, path: &[&str], value: serde_json::Value) -> Result<(), WorkspaceError>;
    pub fn snapshot(&self) -> serde_json::Map<String, serde_json::Value>;
}

pub struct ProjectRegistry { }
impl ProjectRegistry {
    pub fn new(settings: SettingsStore) -> Self;
    pub fn current(&self) -> Result<Option<ProjectEntry>, WorkspaceError>;
    pub fn recent(&self) -> Result<Vec<ProjectEntry>, WorkspaceError>;
    pub async fn register(&self, root: &WorkspaceRoot, name: Option<&str>, previous_directory: Option<&Path>) -> Result<ProjectEntry, WorkspaceError>;
    pub async fn clear_current(&self, root: &Path) -> Result<(), WorkspaceError>;
    pub async fn forget(&self, root: &Path) -> Result<(), WorkspaceError>;
}

pub struct ProjectEntry { }
impl ProjectEntry {
    pub fn directory(&self) -> &Path;
    pub fn name(&self) -> &str;
    pub fn last_opened_at(&self) -> u64;
}
```

`WorkspaceRoot::path` 提供登记与展示路径。`same_directory` 比较两份已打开根的文件系统身份，供 `app` 复用现有项目会话。`try_lock_editing` 返回随句柄释放的独占租约。`Workspace::read` 返回同一打开文件的实际相对路径、目录项键、字节与对应修订号。`read_range` 从 `start` 读取至 `end` 之前，短文件以 EOF 为准，起点在 EOF 或区间为空时返回空字节，起点大于终点返回 `InvalidRange`。`stat` 仅在路径不存在时返回 `None`。条目类型不支持、权限不足或读取失败时返回对应的类型化错误。

`WorkspaceWatcher::next` 等待下一条提示，后端结束时返回 `None`。丢弃监听句柄结束订阅。消费者重新读取提示涉及的文件，`RescanRequired` 触发重新枚举及核对常驻会话。

`DeletionTarget::confirmed_by_user` 只能在对应的 UI 确认后调用。`remove` 消费凭证，拒绝不匹配的根、目标或范围。`ProjectRegistry` 从共享的 `SettingsStore` 读取和更新项目登记，`register` 优先使用非空指定名称，否则沿用现有名称或目录名，并把登记项设为当前项目。`clear_current` 只清空与指定项目根匹配的当前项，保留最近列表、场景列表和未知字段。`forget` 仅移除登记，若对应当前项目则清空 `project`，未命中时不写回设置。`reload` 在外部修改后重新读取磁盘并替换缓存，供 `set` 返回冲突后重试。

`ArchiveLimits::default` 使用 ZIP 上限，`new` 将调用方给出的每个值限制在相应上限以内。`StagedProject::workspace` 仅用于 `app` 的读取校验。发布与放弃消费暂存凭证。显式放弃时报告清理失败，未消费的凭证析构时安排后台清理。发布前失败也清理暂存，仍返回原始错误。

### 需要的端口

无。外部文件导入由 `app` 传入经用户选取或授权的普通文件。该输入只用于读取，目标通过工作区写入契约发布。目录选择、确认对话框与回收站由 `ui` / `app` 编排。

### 事件与错误

`WorkspaceError` 为 `#[non_exhaustive]` 枚举。`CopyIncomplete` 携带 `target: WorkspacePath` 与 `source: Box<WorkspaceError>`，`Io` 携带 `operation: &'static str`、`path: Option<PathBuf>` 与 `source: std::io::Error`。其余变体无载荷。`WorkspaceError::code(&self) -> types::ErrorCode` 返回稳定码。`impl From<WorkspaceError> for types::AppError` 以固定码构造错误，保留原错误作为进程内 `source`。错误显示不输出路径、原始 IO 原因或用户内容。

| 变体 | 稳定码 | 含义 |
|---|---|---|
| `InvalidPath` | `workspace.invalid_path` | 绝对路径、`..`、非法字符、保留名 |
| `OutsideRoot` | `workspace.outside_root` | 解析后越出根目录 |
| `Symlink` | `workspace.symlink_rejected` | 目标或其间的路径段是符号链接或 Windows reparse point |
| `UnsupportedFilesystem` | `workspace.unsupported_filesystem` | 当前平台或文件系统缺少要求的能力 |
| `UnsupportedEntry` | `workspace.unsupported_entry` | 目标为当前操作不支持的类型，例如设备文件 |
| `NotFound` | `workspace.not_found` | 不存在 |
| `AlreadyExists` | `workspace.already_exists` | 独占创建或重命名目标已存在 |
| `Busy` | `workspace.busy` | 路径被其他操作占用 |
| `ProjectInUse` | `workspace.project_in_use` | 固定锁目录中的项目编辑租约已由另一打开句柄持有 |
| `Conflict` | `workspace.revision_conflict` | 文件被外部修改，`expected` 不匹配 |
| `CopyIncomplete` | `workspace.copy_incomplete` | 复制中途失败，已复制部分保留，错误携带目标路径 |
| `Protected` | `workspace.protected` | 试图修改根目录本身或删除目标、根、批准范围不符 |
| `SettingsCorrupt` | `workspace.settings_corrupt` | 已读取的设置字节无法解析为 JSON 对象，原件仍在 |
| `InvalidSettingsValue` | `workspace.invalid_settings_value` | 项目登记或待更新的设置路径有不兼容的结构，保留旧值 |
| `ArchiveLimit` | `workspace.archive_limit` | 压缩包超过大小或条目限制 |
| `InvalidArchive` | `workspace.invalid_archive` | ZIP 损坏、含不支持的条目、路径不安全或条目相互冲突 |
| `InvalidRange` | `workspace.invalid_range` | 读取区间的起点大于终点 |
| `FileTooLarge` | `workspace.file_too_large` | 导入文件超过大小上限 |
| `PermissionDenied` | `workspace.permission_denied` | 无权限 |
| `Io` | `workspace.io` | 其他 IO 错误，携带操作与路径 |
| `Cancelled` | `workspace.cancelled` | 被取消 |

`ui` 按稳定码本地化可见失败，监听降级由 `app` 作为状态上报。打开项目及保存成功由 `app` 记录 `info`，工作区记录监听失去覆盖及发布后清理失败的 `warn`。交给调用方处理的错误只在处理处记录。后台 IO 继承调用方的任务、会话或运行 span（有对应 ID 时）。字段使用 `state`、`bytes`、`duration_ms` 和 `error.code`，遵守 [logging 字段白名单](logging.md#对其他模块的要求)。

### 数据格式

- `settings.json` 保留旧顶层键和未知值。Unix 文件权限为 `0600`，Windows 使用仅当前用户可访问的 ACL。键内部结构由各自的业务模块解释，项目登记格式见上文。
- 工作区目录布局：`<根>/assets/<节点 ID>/...` 是素材目录；`<根>/.agent/` 是 Agent 会话目录（会话文件格式由 `agent` 定义，读写仍经过本模块）；其他 `.json` 文件可能是画布。
- 数据目录默认值、发现与共存策略见 [迁移计划 §3.2](../MIGRATION_PLAN.md#32-发行与旧数据目录)。开发模式使用仓库 `data/`。
- 项目租约使用固定锁目录中的 `<打开根身份的 SHA-256>.lock` 空文件。文件内容无用户数据。`WorkspaceEntryKey` 只在进程内比较，无持久化格式。

### 并发与线程

`app` 在其 Tokio 运行时轮询异步 IO，工作区将阻塞文件操作交给阻塞线程池，并在入池前等待可等待的许可。路径访问器和已提交设置快照的读取不执行 IO。`Workspace` 和 `SettingsStore` 可克隆并共享状态，均为 `Send + Sync`。带 `CancellationToken` 的操作在等待、分段读取、导入和解压阶段检查取消，进入发布后报告实际提交结果。普通保存入队后应等待完成。客户端长任务的角色、进度和终态由 [app](app.md) 通过 `types` 发布，工作区操作返回字节、值或类型化错误。

### 稳定性

读写原语与错误码稳定。素材管理（导入、清理候选）与项目登记可能增加方法，均为新增。

## 对其他模块的要求

- 任何 crate 不得直接调用 `std::fs` 的写函数或 `tokio::fs` 的写函数写用户数据（CI 用 `cargo deny`/`clippy::disallowed_methods` 检查）。
- 保存流程见 [app](app.md#保存与冲突)。磁盘内容修订号由本模块提供，画布编辑修订号由画布会话生成。
- `app` 负责拒绝将安装目录或其子目录作为项目打开，持有活动项目的编辑租约，在保存和监听收尾后释放。
- 不在日志中记录设置、完整路径或文件内容。

## 验收与测试

集成验收项如下。运行 `cargo test -p workspace`，用 `tests/fixtures/` 下的脱敏样本和临时目录。`master` 未跟踪用户设置或项目数据。设置夹具按 `master` 的 `conf` 格式合成，项目 ZIP 按旧项目布局合成，均去除真实路径、凭据及用户内容。表中 macOS 项由 [施工单](../tasks/workspace.md) 实现及执行；NTFS/Linux 项待对应平台实现。

| 场景 | 验收 |
|---|---|
| 路径安全 | 拒绝词法越界、非法和保留路径段、链接叶子、中间链接及 Windows junction 或其他 reparse point。枚举跳过不能表示的旧名称与特殊条目。用同步屏障在解析与 IO 之间替换父目录及根路径项，断言未进入替换项或改动根外目标。当前 macOS 实现以规范化后的根和句柄相对操作满足；Windows/Linux 分支未交付。 |
| 覆盖与独占发布 | 在写临时文件、同步、发布各阶段注入失败。发布前中止时已有内容完整，新目标不可见。两个写入者竞争同一新文件时只一个成功，输家返回 `AlreadyExists`。成功文件只出现完整内容。 |
| 修订号与并发 | 同一目录项的路径别名、多个句柄共享键和队列，原子覆写后键不变，硬链接的不同名称不合并。保持 FIFO 与读者上限，重叠路径争用返回 `Busy`，取消释放等待许可。针对相同大小和修改时间的外部修改、目标已移动、过期修订号均返回 `Conflict`。 |
| 进程租约 | 两个子进程从不同应用数据目录、通过同一项目根的等价路径竞争，只有一个持有租约。关闭、正常退出和强制终止后可重新获得。锁文件全程保留。不可用固定目录报告错误。 |
| 监听 | 外部修改、改名、溢出、根替换与关闭。以重读结果判定对应修订号，监听断开后保存仍进行修订校验。 |
| 复制、移动、删除 | 拒绝将目录复制入自身。复制失败保留已发布部分，移动失败只回收本次可确认归属的暂存物。覆盖大小写改名和无批准、错根、根目录删除的拒绝。最后画布的并发删除在 [app](app.md#验收与测试) 验收。 |
| ZIP 和导入 | 拒绝路径穿越、链接、超限文件或条目，合法包按字节展开。暂存阶段目标不可见，独占发布整树，取消、校验失败和同名冲突保留外部内容。导入素材同名返回 `AlreadyExists`。 |
| 设置与项目列表 | 旧格式读、改、写、重开，保留 `settings.stores["openflow.projectList"]` 未知字段、`sceneList`、其他设置和根键。覆盖破损 JSON、非对象、权限失败、其他 IO 失败、缺失首次创建、并发更新与外部修改，验证原件和缓存行为。 |
| 平台与性能 | 在 APFS、NTFS、Linux 本地文件系统验证权限、大小写与 Unicode 别名、无链接跟随及独占发布。测量 10 万条目录枚举和 1 GB 文件少量区间读取的耗时与峰值内存，记录断电持久性支持边界。当前只在 macOS APFS 默认大小写不敏感卷完成 T0 探针与集成测试；大小写敏感 APFS、NTFS、Linux 及性能测量仍是缺口。 |

## 待定问题

- **平台原语验收**：当前只交付 macOS。`cap-std` 4.0.3 与 `rustix` 1.1.6 的逐段不跟随、文件和目录独占改名、`File::try_lock`、`0600` 权限已在 macOS APFS 默认大小写不敏感卷实测；大小写敏感卷未实测。Windows 的文件身份、独占目录发布、叶子不跟随和 ACL 仍缺 stable API；Linux 未运行探针。两平台尚未提供构建和平台分支，等待所有者确定支持范围与依赖。
- **名称等价与硬链接**：目录项真实名称通过父目录枚举和句柄身份匹配取得，不使用 `unsafe` 或平台 FFI。大小写和 Unicode 别名映射到磁盘真实名称；同一 inode 有多个硬链接且请求名称不是磁盘拼写时，安全实现无法确定对应目录项，返回 `UnsupportedFilesystem`，正常拼写的硬链接按名称处理。
- **数据目录发现**：`SettingsStore::open` 只接受调用方给出的数据目录。旧目录发现与可写根选择仍按 [迁移计划 §3.2](../MIGRATION_PLAN.md#32-发行与旧数据目录) 由 `app` 负责；`workspace` 未提供默认路径发现 API。
- **`app` 首条链路联调**：`app` 与 `ui` 仍在占位阶段。workspace 的模块级测试已覆盖公开契约、旧设置/旧项目包和跨进程租约；打开旧项目、编辑保存重开、最后画布保护与外部变更提醒需在 `app` 交付后按 [T9](../tasks/workspace.md#t9-合并验收) 联调。
