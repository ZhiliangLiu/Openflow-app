# `workspace`

> 状态：契约草案　优先级：P0　负责 agent：未分配　类型：业务 crate　位置：`crates/workspace/`

## 职责

**所有用户数据磁盘写入的唯一入口**，也是读取用户文件的唯一入口。其他 crate 只收发字节或值，不碰文件系统（`logging` 写自己的日志库除外）。

- **工作区根目录与路径校验**：从已打开的根目录句柄逐级访问相对路径，拒绝越界、符号链接、Windows reparse point 和非法路径段。
- **原子保存**：在目标目录暂存完整文件，刷盘后原子覆盖或独占发布。
- **文件操作**：读取（全部或区间）、列目录、元数据、创建目录、复制、重命名、删除、导入外部文件到素材目录。
- **并发协调**：同一路径的读写排队，重叠路径的结构性操作互斥，冲突时返回明确错误。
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
| `apps/server/src/utils/conf/index.ts`、`apps/server/src/routes/settings/save.ts` | `config`、`removeLegacySettings`、`saveQueue` | `OPENFLOW_DATA_DIR` 下的 `settings.json`、Unix 权限 `0600`、保存串行。根键包括 `settings`、`pluginInstalledAt`、`mediaGenerationDisabledOnce`、`disabledSkills`、`mcpServers`、`mcpBundles`、`toolConfigs`、`nodeConfigs`、`extConfigs`、`remoteConnections`、`a2a`。迁移保留原有数据及未知键。 | 路由壳、旧运行时的启动期清理 |
| `apps/web/src/stores/workspace.ts`、`apps/web/src/stores/settings.ts`、`apps/web/src/bootstrap/creation.ts` | `useWorkspaceStore`、`settingsStorage`、`createCreationApp` | `settings.stores["openflow.projectList"]` 保存 `project`、`projectList`、`sceneList`，以规范目录去重，最近打开者置首，移除登记不删文件。 | Pinia 持久化机制及按网页来源读取旧 `localStorage` 的后备路径 |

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
| 根目录能力与原子发布 | 先验证 `cap-std` / `cap-fs-ext` 及平台文件原语 | 需验证逐段拒绝符号链接与 reparse point，以及全程相对句柄操作。只接受能在目标父目录句柄下发布的暂存方案。 |
| 内容修订号 | SHA-256，优先复用已有实现 | 精确匹配旧版快照修订号，算法与版本选型见 [迁移计划 §3](../MIGRATION_PLAN.md#3-模块迁移与依赖选型)。 |
| 文件监听 | `notify`（可选） | 外部修改检测，评估后再引入 |
| 压缩包 | `zip` | 解包克隆项目；需限制大小与条目，防 zip 炸弹与路径穿越 |
| 序列化 | `serde`、`serde_json` | 设置文件 |

## 设计

### 工作区与路径

- `app` 将经用户授权的绝对目录交给 `WorkspaceRoot::open`，该对象持有已打开的普通目录句柄及其身份。根的展示路径只用于展示与项目登记。后续读取、枚举、创建、发布、改名和删除均用句柄相对操作。设置数据目录也用同一套文件边界。
- `WorkspacePath` 是以 `/` 分隔的相对路径。拒绝绝对路径、卷前缀、`..`、非法字符和 Windows 保留名及结尾点、空格。空路径只表示根，用于读取目录及元数据。画布节点 ID 即使可以出现在旧数据中，也须单独验证过路径段才可用于素材目录。
- 逐段打开并检查目录，叶子按操作要求打开或检查。Unix 使用不跟随符号链接的目录相对操作。Windows 以父句柄为基准打开组件并拒绝带 reparse 属性的条目，包括 junction。相对打开、检查与后续操作均绑定同一对象，禁止校验绝对字符串后再按字符串重新打开。缺失父目录逐层安全创建。平台或文件系统无法满足这些约束时拒绝操作。参见 [cap-fs-ext 目录接口](https://docs.rs/cap-fs-ext/latest/cap_fs_ext/trait.DirExt.html)、[Linux openat2](https://man7.org/linux/man-pages/man2/openat2.2.html) 与 [Windows reparse point 文档](https://learn.microsoft.com/en-us/windows/win32/fileio/reparse-points-and-file-operations)。

### 原子写

在已打开的目标父目录中独占创建仅本次操作拥有的临时文件，写完全部字节并同步文件后再发布。条件覆盖在同一文件的写入许可内比较磁盘内容修订号，尽量靠近平台原子替换操作。目标已删除或当前字节不匹配均返回 `Conflict`。新增文件使用同目录且不覆盖目标的原子发布原语（经验证的独占重命名或适用文件系统的硬链接）。目标名已存在时返回 `AlreadyExists`，保留已有目标。发布前失败或取消时清理仅由本次操作拥有的未发布临时文件，保留原始错误。发布后清理暂存名失败记录 `warn`，仍报告已提交的修订号。断电持久性及目录同步行为在各平台实测。

`FileRevision` 是确切文件字节的 SHA-256，读取快照用同一份字节计算，成功写回后返回实际发布字节的新修订号。`Overwrite { expected: None }` 仅供明确允许无条件替换的流程，画布重试与冲突解决见 [app](app.md#保存与冲突)。

### 并发

同一文件读共享（最多 64 个读者）、写独占、FIFO。基于打开的目录身份和文件系统名称等价规则共享队列，包括同一根的多个 `Workspace` 及同一文件的大小写别名。重命名、复制、删除对相交路径互斥（包括祖先与后代），争用返回 `Busy`。可取消的读取或导入在队列等待和 IO 检查点响应。保存时的修订号比较与发布对本进程的工作区写入串行。外部进程修改若发生在最终比较与发布之间，文件系统一般不提供基于内容哈希的原子比较并交换。检测到变化即报告冲突；验收记录这个竞态窗口和适用的文件系统边界。

### 删除

`app` 在用户明确确认本次操作后才能签发绑定已打开项目、目标路径与递归范围的一次性 `DeletionApproval`。执行时复查批准的根与路径。识别画布和保护最后一个画布由 [app](app.md) 调用 [canvas](canvas.md) 完成，扫描与删除按项目串行，素材和会话目录不参与计数。普通文件删除仍要求批准。

### 设置文件与项目列表

数据目录下的 `settings.json` 读取为 JSON 对象。只有文件明确不存在时可从空设置开始，首写用独占发布。读取成功但文件不是有效 JSON 对象时返回 `SettingsCorrupt`，原文件保留原位，不自动改名、重建或覆盖。`app` 可以用内存中的默认值继续启动并显示原因。权限错误与其他 IO 错误分别上报，仍保留原文件。

更新设置只改目标路径，下层键按给定的路径段处理，键中的点是普通字符。合并最新已提交的对象、写回与更新缓存串行，保留各层无关字段。按文件修订号保存，失败时保留上次已提交的缓存，外部修改需重新读取后处理。

项目登记使用 `settings.stores["openflow.projectList"]` 对象。其 `project` 为当前项目（可为 `null`），`projectList` 为已知项目，`sceneList` 为独立的最近场景列表。项目条目已有字段为 `directory`（绝对路径）、`name`、`lastOpenedAt`（Unix 毫秒）。登记使用打开成功的目录，保留已有名称和未知字段，最近打开项置首；项目移动后按显式指定的旧目录迁移登记。外置盘断开或目录暂时不可达时保留登记。修改项目登记保留 `sceneList` 与其他设置。该键缺失时按空列表读取，存在且结构不合法时返回 `InvalidSettingsValue` 并保留原值。`master` 的网页来源私有缓存只在旧版成功迁入该磁盘键后随设置迁移。

## 契约（Contracts）

状态：**草案，未冻结**。已核对旧版源码。原生实现、并发和文件系统行为按[验收项](#验收与测试)验证。

### 对外提供

```rust
#[derive(Clone)]
pub struct WorkspaceRoot { }
impl WorkspaceRoot {
    pub async fn open(path: &Path) -> Result<Self, WorkspaceError>;
    pub fn path(&self) -> &Path;
}

pub struct WorkspacePath(String);
impl WorkspacePath {
    pub fn parse(text: &str) -> Result<Self, WorkspaceError>;
    pub fn as_str(&self) -> &str;
    pub fn join(&self, segment: &str) -> Result<Self, WorkspaceError>;
    pub fn parent(&self) -> Option<WorkspacePath>;
}

pub struct Workspace { }
impl Workspace {
    pub fn new(root: WorkspaceRoot) -> Self;
    pub async fn read(&self, path: &WorkspacePath, cancel: &CancellationToken) -> Result<FileContent, WorkspaceError>;
    pub async fn read_range(&self, path: &WorkspacePath, range: Range<u64>, cancel: &CancellationToken) -> Result<Vec<u8>, WorkspaceError>;
    pub async fn list(&self, path: &WorkspacePath) -> Result<Vec<DirectoryEntry>, WorkspaceError>;
    pub async fn stat(&self, path: &WorkspacePath) -> Result<Option<FileInfo>, WorkspaceError>;
    pub async fn write(&self, path: &WorkspacePath, bytes: &[u8], mode: WriteMode) -> Result<FileRevision, WorkspaceError>;
    pub async fn create_directory(&self, path: &WorkspacePath) -> Result<(), WorkspaceError>;
    pub async fn copy(&self, from: &WorkspacePath, to: &WorkspacePath) -> Result<(), WorkspaceError>;
    pub async fn rename(&self, from: &WorkspacePath, to: &WorkspacePath) -> Result<(), WorkspaceError>;
    pub async fn remove(&self, approval: DeletionApproval) -> Result<(), WorkspaceError>;
    pub async fn import_external(&self, source: &Path, target: &WorkspacePath, cancel: &CancellationToken) -> Result<FileInfo, WorkspaceError>;
    pub async fn extract_archive(&self, archive: &[u8], target: &WorkspacePath, limits: ArchiveLimits, cancel: &CancellationToken) -> Result<Vec<WorkspacePath>, WorkspaceError>;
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
    pub fn into_parts(self) -> (Vec<u8>, FileRevision);
}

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
pub struct DeletionApproval { }
impl DeletionApproval {
    pub fn confirmed_by_user(root: &WorkspaceRoot, target: WorkspacePath, recursive: bool) -> Self;
}

pub struct SettingsStore { }
impl SettingsStore {
    pub async fn open(data_directory: &Path) -> Result<Self, WorkspaceError>;
    pub fn get(&self, key: &str) -> Option<serde_json::Value>;
    pub async fn set(&self, path: &[&str], value: serde_json::Value) -> Result<(), WorkspaceError>;
    pub fn snapshot(&self) -> serde_json::Map<String, serde_json::Value>;
}

pub struct ProjectRegistry { }
impl ProjectRegistry {
    pub fn new(settings: SettingsStore) -> Self;
    pub fn current(&self) -> Result<Option<ProjectEntry>, WorkspaceError>;
    pub fn recent(&self) -> Result<Vec<ProjectEntry>, WorkspaceError>;
    pub async fn register(&self, root: &WorkspaceRoot, name: Option<&str>, previous_directory: Option<&Path>) -> Result<ProjectEntry, WorkspaceError>;
    pub async fn forget(&self, root: &Path) -> Result<(), WorkspaceError>;
}

pub struct ProjectEntry { }
impl ProjectEntry {
    pub fn directory(&self) -> &Path;
    pub fn name(&self) -> &str;
    pub fn last_opened_at(&self) -> u64;
}
```

`WorkspaceRoot::path` 提供登记与展示路径。`Workspace::read` 返回同一快照的字节与修订号，`read_range` 只返回指定区间。`stat` 仅在路径不存在时返回 `None`。条目类型不支持、权限不足或读取失败时返回对应的类型化错误。

`DeletionApproval::confirmed_by_user` 只能在对应的 UI 确认后调用，`remove` 消费凭证。批准范围不一致时拒绝。`ProjectRegistry` 从共享的 `SettingsStore` 读取和更新项目登记，`register` 保留现有名称或使用目录名，`forget` 仅移除登记，若对应当前项目则清空 `project`。

### 需要的端口

无。外部文件导入由 `app` 传入经用户选取或授权的普通文件。该输入只用于读取，目标通过工作区写入契约发布。目录选择、确认对话框与回收站由 `ui` / `app` 编排。

### 事件与错误

`WorkspaceError`（`#[non_exhaustive]`，稳定码给 `ui` 本地化）：

| 变体 | 稳定码 | 含义 |
|---|---|---|
| `InvalidPath` | `workspace.invalid_path` | 绝对路径、`..`、非法字符、保留名 |
| `OutsideRoot` | `workspace.outside_root` | 解析后越出根目录 |
| `Symlink` | `workspace.symlink_rejected` | 根、目标或其间的路径段是符号链接或 Windows reparse point |
| `UnsupportedFilesystem` | `workspace.unsupported_filesystem` | 当前平台或文件系统缺少要求的能力 |
| `UnsupportedEntry` | `workspace.unsupported_entry` | 目标为当前操作不支持的类型，例如设备文件 |
| `NotFound` | `workspace.not_found` | 不存在 |
| `AlreadyExists` | `workspace.already_exists` | 独占创建或重命名目标已存在 |
| `Busy` | `workspace.busy` | 路径被其他操作占用 |
| `Conflict` | `workspace.revision_conflict` | 文件被外部修改，`expected` 不匹配 |
| `CopyIncomplete` | `workspace.copy_incomplete` | 复制中途失败，已复制部分保留，错误携带目标路径 |
| `Protected` | `workspace.protected` | 试图修改根目录本身或删除批准范围不符 |
| `SettingsCorrupt` | `workspace.settings_corrupt` | 已读取的设置字节无法解析为 JSON 对象，原件仍在 |
| `InvalidSettingsValue` | `workspace.invalid_settings_value` | 项目登记或待更新的设置路径有不兼容的结构，保留旧值 |
| `ArchiveLimit` | `workspace.archive_limit` | 压缩包超过大小或条目限制 |
| `PermissionDenied` | `workspace.permission_denied` | 无权限 |
| `Io` | `workspace.io` | 其他 IO 错误，携带操作与路径 |
| `Cancelled` | `workspace.cancelled` | 被取消 |

`ui` 按稳定码提示，包括受保护的操作、冲突、设置损坏和普通 IO 失败。成功的打开和保存记录 `info`。发布后清理失败和冲突在处理处记录 `warn`。操作跨任务时沿用 `task_id` span，只记录操作、字节数、耗时与错误码。

### 数据格式

- `settings.json` 保留旧顶层键和未知值。Unix 文件权限为 `0600`，Windows 使用仅当前用户可访问的 ACL。键内部结构由各自的业务模块解释，项目登记格式见上文。
- 工作区目录布局：`<根>/assets/<节点 ID>/...` 是素材目录；`<根>/.agent/` 是 Agent 会话目录（会话文件格式由 `agent` 定义，读写仍经过本模块）；其他 `.json` 文件可能是画布。
- 数据目录默认值：macOS `~/Library/Application Support/Openflow`；Windows 与 Linux 见待定问题。旧数据目录的发现及共存策略见 [迁移计划 §3](../MIGRATION_PLAN.md#3-模块迁移与依赖选型)。开发模式使用仓库 `data/`。

### 并发与线程

文件 IO 在异步方法内交给阻塞线程池。路径访问器和已提交设置快照的读取不执行 IO。`Workspace` 和 `SettingsStore` 可克隆并共享状态，均为 `Send + Sync`。接受 `CancellationToken` 的操作在等待和暂存阶段响应取消，进入单文件发布后报告实际提交结果。已入队的普通保存等待结果，不通过丢弃等待者来取消写入。

### 稳定性

读写原语与错误码稳定。素材管理（导入、清理候选）与项目登记可能增加方法，均为新增。

## 对其他模块的要求

- 任何 crate 不得直接调用 `std::fs` 的写函数或 `tokio::fs` 的写函数写用户数据（CI 用 `cargo deny`/`clippy::disallowed_methods` 检查）。
- 保存流程见 [app](app.md#保存与冲突)。磁盘内容修订号由本模块提供，画布编辑修订号由画布会话生成。
- 不在日志中记录设置、完整路径或文件内容。

## 验收与测试

以下为待实现的集成验收。运行 `cargo test -p workspace`，用 `tests/fixtures/` 下的脱敏样本和临时目录。旧版 `data/` 未纳入 Git，设置样本须取自 `master` 版本生成的测试目录，写入前去除真实路径、凭据及用户内容。

| 场景 | 验收 |
|---|---|
| 路径安全 | 拒绝词法越界、非法和保留路径段、链接叶子、中间链接及 Windows junction 或其他 reparse point。用同步屏障在解析与 IO 之间替换父目录及根路径项，断言未进入替换项或改动根外目标。 |
| 覆盖与独占发布 | 在写临时文件、同步、发布各阶段注入失败。发布前中止时已有内容完整，新目标不可见。两个写入者竞争同一新文件时只一个成功，输家返回 `AlreadyExists`。成功文件只出现完整内容。 |
| 修订号与并发 | 同一文件的路径别名、多个句柄共享队列。保持 FIFO 与读者上限，重叠路径争用返回 `Busy`，取消释放等待许可。针对相同大小和修改时间的外部修改、目标已移动、过期修订号均返回 `Conflict`。 |
| 复制、移动、删除 | 拒绝将目录复制入自身。复制失败保留已发布部分，移动失败只回收本次可确认归属的暂存物。覆盖大小写改名和无批准、错根、根目录删除的拒绝。最后画布的并发删除在 [app](app.md#验收与测试) 验收。 |
| ZIP 和导入 | 拒绝路径穿越、链接、超限文件或条目，合法包按字节展开。导入素材同名返回 `AlreadyExists`，取消只清理本次暂存物。 |
| 设置与项目列表 | 旧格式读、改、写、重开，保留 `settings.stores["openflow.projectList"]` 未知字段、`sceneList`、其他设置和根键。覆盖破损 JSON、非对象、权限失败、其他 IO 失败、缺失首次创建、并发更新与外部修改，验证原件和缓存行为。 |
| 平台与性能 | 在 APFS、NTFS、Linux 本地文件系统验证权限、大小写与 Unicode 别名、无链接跟随及独占发布。测量 10 万条目录枚举和 1 GB 文件少量区间读取的耗时与峰值内存，记录断电持久性支持边界。 |

## 待定问题

- **数据目录**（仅项目所有者可决定）：Windows `%APPDATA%\Openflow`、Linux `$XDG_DATA_HOME/openflow` 的建议。旧新目录同时存在时保留两份，采用哪个由用户选择。
- **删除是否进回收站**：建议默认移到系统回收站（`trash` crate），失败再询问是否永久删除；需要所有者确认。
- **多进程同时打开同一项目**：旧版单进程。建议用锁文件（`fs4`/`fd-lock`）提示"项目已在另一个窗口打开"，需要确认是否要支持多窗口。
- **文件监听**：是否监听外部修改并提示重新载入，以及与 `expected_revision` 的关系。
- **目录句柄方案**：先试用能力目录库，对 Windows reparse point 及各平台独占发布有缺口时评估安全的系统接口封装。等三平台故障注入通过后由项目所有者冻结。
