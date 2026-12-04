# `workspace`

> 状态：契约草案　优先级：P0（与 `logging` 同批冻结）　负责 agent：未分配　类型：业务 crate　位置：`crates/workspace/`

## 职责

**所有用户数据磁盘写入的唯一入口**，也是读取用户文件的唯一入口。其他 crate 只收发字节或值，不碰文件系统（`logging` 写自己的日志库除外）。

- **工作区根目录与路径校验**：把相对路径解析为根目录内的真实路径，拒绝越界、`..`、符号链接、保留名、非法字符。
- **原子保存**：整文件覆盖用"写临时文件、刷盘、重命名"；新建文件用独占创建。
- **文件操作**：读取（全部或区间）、列目录、元数据、创建目录、复制、重命名、删除、导入外部文件到素材目录。
- **并发协调**：同一路径的读写排队，重叠路径的结构性操作互斥，冲突时返回明确错误。
- **素材目录管理**：`assets/` 下按节点 ID 分目录的导入、移动、清理候选计算。
- **项目列表**：已知项目的登记、最近使用、存在性检查。
- **全局设置存取**：读写数据目录里的 `settings.json`，保留未知字段，文件仅当前用户可读。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/server/src/utils/workspace/files.ts` | 写入、复制、重命名、删除、路径解析、文件锁 | 路径规则（拒绝绝对路径、`..`、非法字符；Windows 保留名与结尾空格点）；符号链接一律拒绝；`realpath` 后必须仍在根内；复制只允许普通文件与文件夹，文件夹不能复制进自身；复制中途失败**保留**已复制内容并报告"复制未完成"，不回滚删除；重命名文件用"独占复制、再删源，失败则回滚目标"，目录用 `rename`，已存在即报错；不能修改根目录本身；删除画布时单进程内串行（防止并发删最后一个画布） | `signFileLink`（HTTP 媒体地址签名）、`Request` 相关逻辑 |
| `apps/server/src/utils/workspace/index.ts` | 默认工作区根 `<数据目录>/workspaces`，目录权限 `0o700`，必须是普通目录、不是符号链接 | 默认根与权限；绝对路径才可作工作目录 | 多租户用户目录 `multiTenant/workspaces/<id>`、本机请求检测 |
| `apps/server/src/utils/workspace/download.ts`、`chatImages.ts` | 公开文件下载、聊天图片落盘 | 下载限制：大小上限、仅 HTTPS、可取消 | 以 HTTP 路由为入口的部分 |
| `apps/server/src/routes/workspaces/`（`list`、`check`、`clone`、`selectDirectory`、`files/*`） | 目录浏览、检查、克隆项目包、文件的各种操作 | 克隆：下载后在内存校验 ZIP，压缩包与解压内容各限 512 MB、2 万条目；识别画布时只解析素材目录之外、不超过 20 MB 的 JSON；包内文件原样保存 | 路由壳、`mcpControl.assertAppRequest` |
| `apps/server/src/utils/assets/index.ts`、`routes/assets/` | 素材目录的读写、导入、移动、删除、分页查询 | 导入到 `assets/<节点 ID>/`；写入带 `revision` 做冲突检测；分页游标在目录变更后失效 | 路由壳 |
| `packages/file/src/index.ts`、`access.ts` | 统一文件原语（`writeAtomic`）；同一文件最多 64 个并发读，写入独占，先进先出；Windows 路径小写作键 | 读写队列语义；`writeAtomic(path, content, { exclusive })` | Node 文件 API 的转发 |
| `apps/server/src/utils/conf/index.ts` | 基于 `conf` 的设置文件：数据目录 `OPENFLOW_DATA_DIR`（默认仓库 `data/`），文件名 `settings.json`，权限 `0o600`；顶层键 `settings`、`pluginInstalledAt`、`mediaGenerationDisabledOnce`、`disabledSkills`、`mcpServers`、`mcpBundles`、`toolConfigs`、`nodeConfigs`、`extConfigs`、`remoteConnections`、`a2a` | 全部顶层键与未知键原样保留；`removeLegacySettings` 只清已废弃字段；文件权限 0600 | `multiTenantEnabled` 等多租户字段（读到时原样保留但不使用） |
| `apps/web/src/lib/workspaceFiles.ts`、`stores/workspace.ts`、`stores/settings.ts` | 前端对文件与设置的封装 | 行为参考 | 全部属于 `ui` / `app` |
| `apps/server/src/routes/settings/` | 设置读写、个性化、系统提示词 | 设置读写的字段 | 路由壳 |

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
| 原子写 | `tempfile`（`NamedTempFile::persist`）或同目录临时文件加 `rename` | 同一文件系统内重命名才原子；写后 `fsync` 再重命名 |
| 路径与文件系统 | 标准库、`fs-err`（可选，错误带路径） | 先用标准库 |
| 文件监听 | `notify`（可选） | 外部修改检测，评估后再引入 |
| 压缩包 | `zip` | 解包克隆项目；需限制大小与条目，防 zip 炸弹与路径穿越 |
| 序列化 | `serde`、`serde_json` | 设置文件 |

## 设计

### 工作区与路径

- `WorkspaceRoot` 由 `app` 创建：给定绝对路径，`canonicalize` 后保存。所有操作接收 `WorkspacePath`（已验证的相对路径，`/` 分隔，不含 `..`、绝对前缀、非法字符、Windows 保留名），不接收裸 `String`。
- 解析：`root.join(path)`，`symlink_metadata` 检查目标不是符号链接，`canonicalize` 后必须仍在根内；目标不存在时对其最近的已存在父目录做同样检查。路径比较在 Windows 和 macOS 默认大小写不敏感文件系统上按小写比较。

### 原子写

整文件覆盖：同目录创建临时文件，写入，`sync_all`，`rename` 覆盖目标；失败不留下半成品，也不破坏旧文件。新建：`create_new`（独占）。写入附带可选的 `expected_revision`（旧内容的内容哈希或修改时间加大小），不匹配返回冲突，供 `app` 提示"文件已被外部修改"。

### 并发

按规范化路径维护读写队列：同一路径读共享、写独占、先进先出；重命名、复制、删除对涉及的两个路径与其前缀、后缀路径互斥，冲突返回 `workspace.busy`，不阻塞等待。队列等待可取消。进程内有效；多进程同时打开同一项目的情况见待定问题。

### 删除

删除是破坏性操作：接口要求传入 `DeletionApproval`，由 `app` 在用户明确确认**这一次、这一个目标**后创建，携带目标路径与是否递归，不能复用。本模块在执行前校验目标与批准一致。回收站语义见待定问题。

### 设置文件

`settings.json` 读成 `serde_json::Map`，调用方按顶层键取值；写入时合并回完整对象，**未知键原样保留**。写入走原子保存，权限 0600。读取失败（损坏）不覆盖原文件：改名为 `settings.json.corrupt-<时间>` 并以空设置启动，同时返回降级信息。

## 契约（Contracts）

状态：**草案，未冻结**。

### 对外提供

```rust
pub struct WorkspaceRoot { }
impl WorkspaceRoot {
    pub fn open(path: &Path) -> Result<Self, WorkspaceError>;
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

pub struct FileRevision(String);
pub struct FileInfo { pub path: WorkspacePath, pub kind: EntryKind, pub size: u64, pub modified: SystemTime, pub revision: FileRevision }
pub struct DirectoryEntry { pub name: String, pub path: WorkspacePath, pub kind: EntryKind }
pub enum EntryKind { File, Directory }
pub struct DeletionApproval { }
impl DeletionApproval {
    pub fn confirmed_by_user(target: WorkspacePath, recursive: bool) -> Self;
}

pub struct SettingsStore { }
impl SettingsStore {
    pub fn open(data_directory: &Path) -> Result<(Self, Option<SettingsDegraded>), WorkspaceError>;
    pub fn get(&self, key: &str) -> Option<serde_json::Value>;
    pub async fn set(&self, key: &str, value: serde_json::Value) -> Result<(), WorkspaceError>;
    pub fn snapshot(&self) -> serde_json::Map<String, serde_json::Value>;
}

pub struct ProjectRegistry { }
impl ProjectRegistry {
    pub fn recent(&self) -> Vec<ProjectEntry>;
    pub async fn register(&self, root: &Path) -> Result<ProjectEntry, WorkspaceError>;
    pub async fn forget(&self, root: &Path) -> Result<(), WorkspaceError>;
}
```

`DeletionApproval::confirmed_by_user` 只应在 UI 的确认对话框回调之后由 `app` 调用；它是"写明意图"的标记，不是安全边界，评审时必须检查所有调用点。

### 需要的端口

无。目录选择、确认对话框、回收站属于 `ui` / `app`。

### 事件与错误

`WorkspaceError`（`#[non_exhaustive]`，稳定码给 `ui` 本地化）：

| 变体 | 稳定码 | 含义 |
|---|---|---|
| `InvalidPath` | `workspace.invalid_path` | 绝对路径、`..`、非法字符、保留名 |
| `OutsideRoot` | `workspace.outside_root` | 解析后越出根目录 |
| `Symlink` | `workspace.symlink_rejected` | 目标或其祖先是符号链接 |
| `NotFound` | `workspace.not_found` | 不存在 |
| `AlreadyExists` | `workspace.already_exists` | 独占创建或重命名目标已存在 |
| `Busy` | `workspace.busy` | 路径被其他操作占用 |
| `Conflict` | `workspace.revision_conflict` | 文件被外部修改，`expected` 不匹配 |
| `CopyIncomplete` | `workspace.copy_incomplete` | 复制中途失败，已复制部分保留，错误携带目标路径 |
| `Protected` | `workspace.protected` | 试图修改根目录本身 |
| `ArchiveLimit` | `workspace.archive_limit` | 压缩包超过大小或条目限制 |
| `PermissionDenied` | `workspace.permission_denied` | 无权限 |
| `Io` | `workspace.io` | 其他 IO 错误，携带操作与路径 |
| `Cancelled` | `workspace.cancelled` | 被取消 |

`SettingsDegraded` 说明设置文件损坏已被改名保存。

### 数据格式

- `settings.json`：与 master 相同的位置与顶层键（见上表），JSON 对象，未知键保留，权限 0600。键的内部结构由对应模块解释，本模块不校验。
- 工作区目录布局：`<根>/assets/<节点 ID>/...` 是素材目录；`<根>/.agent/` 是 Agent 会话目录（会话文件格式由 `agent` 定义，读写仍经过本模块）；其他 `.json` 文件可能是画布。
- 数据目录默认值：macOS `~/Library/Application Support/Openflow`；Windows 与 Linux 见待定问题。开发模式使用仓库 `data/`。

### 并发与线程

全部方法是 `async`，内部用阻塞线程池做文件 IO，不阻塞调用线程（含 UI 线程）。方法接受 `CancellationToken` 的在检查点响应；写入一旦开始重命名就不可取消，取消只在写临时文件阶段生效且会清理临时文件。`Workspace` 可克隆（内部共享状态），`Send + Sync`。

### 稳定性

读写原语与错误码稳定。素材管理（导入、清理候选）与项目登记可能增加方法，均为新增。

## 对其他模块的要求

- 任何 crate 不得直接调用 `std::fs` 的写函数或 `tokio::fs` 的写函数写用户数据（CI 用 `cargo deny`/`clippy::disallowed_methods` 检查）。
- 保存流程：`ui` 触发，`app` 从 `canvas` 取字节，交给本模块写；失败时 `app` 保留未保存内容并通知 `ui`。
- 不在日志中记录工作区外的完整路径，也不记录文件内容；记录相对路径、大小、耗时。

## 验收与测试

`cargo test -p workspace`，全部使用临时目录，不碰真实用户数据：

- **路径安全**：`..`、绝对路径、非法字符、保留名、符号链接（文件与祖先目录）、`realpath` 越界、大小写差异。
- **原子写**：写入中途失败不破坏旧文件；崩溃模拟（在重命名前中止）后旧内容完整；独占创建遇到已存在失败；`expected` 不匹配返回冲突。
- **并发**：同一文件并发读写按序；重叠路径的重命名与删除互斥返回 `Busy`；等待可取消；高并发读不超过上限。
- **复制与重命名**：目录复制进自身被拒；复制失败保留已复制内容并返回 `CopyIncomplete`；重命名失败回滚目标；大小写仅变化的重命名。
- **删除**：没有 `DeletionApproval` 无法删除；批准与目标不一致被拒；不能删根目录。
- **压缩包**：路径穿越条目、符号链接条目、超大小、超条目被拒；合法包原样展开。
- **设置**：旧 `settings.json` 样本（来自 master 的真实文件，已脱敏）读后写回，未知键不丢；损坏文件被改名并降级；文件权限 0600。
- **导入素材**：外部文件导入到 `assets/<节点 ID>/`，同名处理，取消时清理临时文件。
- **性能**：10 万文件目录的 `list`、1 GB 文件的 `read_range` 不占用大量内存。
- 平台：Windows 保留名与结尾空格、macOS 大小写不敏感与 NFD 文件名，需要在对应平台验证。

## 待定问题

- **数据目录**（仅项目所有者可决定）：Windows `%APPDATA%\Openflow`、Linux `$XDG_DATA_HOME/openflow` 的建议；macOS 从旧 PKG 版数据目录迁移到 `~/Library/Application Support/` 的方式（复制、移动、提示）。
- **删除是否进回收站**：建议默认移到系统回收站（`trash` crate），失败再询问是否永久删除；需要所有者确认。
- **多进程同时打开同一项目**：旧版单进程。建议用锁文件（`fs4`/`fd-lock`）提示"项目已在另一个窗口打开"，需要确认是否要支持多窗口。
- **文件监听**：是否监听外部修改并提示重新载入，以及与 `expected_revision` 的关系。
- **修订号**：用内容哈希（准确、要读全文）还是"大小加修改时间"（快但可能漏检），建议后者加可选哈希。
- **`ProjectRegistry` 的存放**：与 `settings.json` 合并还是独立文件；旧版如何记录最近项目需要进一步阅读 `apps/web/src/stores/workspace.ts`。
