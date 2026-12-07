# `workspace`

> 优先级：P0　负责 agent：未分配　类型：业务 crate　位置：`crates/workspace/`

## 职责

**所有用户数据磁盘写入的唯一入口**，也是读取用户文件的唯一入口。其他 crate 只收发字节或值，不碰文件系统（`logging` 写自己的日志库除外）。

- **工作区根目录与路径校验**：从已打开的根目录句柄逐级访问相对路径，拒绝越界、符号链接、Windows reparse point 和非法路径段。
- **原子保存**：在目标目录暂存完整文件，刷盘后原子覆盖或独占发布。
- **文件操作**：读取（全部、区间或带上限）、列目录（含分页检索）、元数据、创建目录、复制、重命名、删除、导入外部文件到素材目录。
- **并发协调**：同一路径的读写排队，重叠路径的结构性操作互斥，冲突时返回明确错误。
- **编辑租约与变更提示**：同一用户同时只允许一个 Openflow 进程编辑同一项目。活动项目可订阅文件系统提示。
- **素材目录管理**：导入和移动 `assets/` 内的文件，按 [canvas](canvas.md) 提供的素材归属执行经确认的清理。全局素材库是数据目录下的 `assets/`，作为独立的 `WorkspaceRoot` 打开。
- **项目列表**：已知项目与最近场景的登记、改名、最近使用、存在性检查。
- **全局设置存取**：读写数据目录里的 `settings.json`，保留未知字段与键序，文件仅当前用户可读，外部修改后重新载入。
- **数据目录与私有临时根**：创建数据目录及其子目录，提供子进程（浏览器资料目录）使用的私有临时根，启动时清扫遗留物。
- **项目导出与可执行包**：把项目目录有界地写成 ZIP；暂存、检查并按身份删除带执行位策略的可执行包目录树。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/server/src/utils/workspace/files.ts` | `resolveWorkspacePath`、`lockWorkspaceFiles`、`copyWorkspaceFile`、`renameWorkspaceFile`、`hasCanvasFile`、`removeWorkspaceFile` | 相对路径规则、禁止修改根、相邻路径互斥、复制失败保留已发布内容，重命名不覆盖既有目标。画布删除按项目串行，保留至少一个画布。新实现补足中间路径段的校验。 | HTTP 文件链接签名、请求对象 |
| `apps/server/src/utils/workspace/index.ts` | `getWorkspaceRoot`、`resolveWorkspace` | 默认根 `<数据目录>/workspaces`，缺失时创建，权限 `0700`，必须是普通目录而非链接。工作区是绝对路径指向的普通目录，拒绝应用安装目录及其子目录。 | 服务端请求授权 |
| `apps/server/src/utils/workspace/download.ts`、`apps/server/src/utils/workspace/chatImages.ts` | `downloadPublicFile`、`importImage` | 项目包仅 HTTPS。聊天图片下载限 20 MiB、30 秒，校验实际格式后写入 `assets/chatImages`。 | HTTP 路由入口 |
| `apps/server/src/routes/workspaces/clone.ts` | 下载项目包并校验画布候选 | ZIP 下载和解压内容分别限 512 MiB，总计最多 20 000 条目。仅验证 `assets` 之外、不超过 20 MiB 的画布 JSON 候选，包内文件按字节保存。目标目录名为 `<名称>-<随机后缀>`（`mkdtemp`）：名称把 `<>:"/\|?*` 与控制字符替换为 `_`，去掉结尾的点和空格，截为 80 个字符，空名称或 Windows 保留设备名改用 `Openflow`。整个克隆（下载、解包、校验、发布）共 300 秒期限，用户取消与超时分别报告。失败时仅在身份核对一致后清理目标目录。 | 路由壳 |
| `apps/server/src/routes/workspaces/files/export.ts` | 项目导出 ZIP | 最多 10 000 个文件和目录、文件总字节与 ZIP 各最多 1 GiB。拒绝含 `\` 或 `:` 的名称、符号链接和特殊文件，打开文件后比对设备号与 inode，变化即中止，可取消。 | 整包内存缓冲、HTTP 响应与下载文件名 |
| `apps/server/src/utils/assets/index.ts` | `getAssetsDirectory`、`readAssetFile`、`writeAssetFile`、`createAssetDirectory`、`moveAsset`、`removeAsset`、`importAssetFile`、`queryAssets` | 全局素材库是 `<数据目录>/assets`，缺失时创建，以该目录为根执行读、写、建目录、移动、删除。素材编辑读写限 100 MiB，以 SHA-256 校验修订号。未指定修订号时新增素材用独占发布。导入默认位置为 `assets/imported/<UUID><扩展名>`。`queryAssets` 每页最多 50 项（默认 20）、每页最多扫描 2000 项；带检索词时递归（深度不超过 64）并按名称与路径的小写子串匹配文件；游标绑定目录与检索词，失效后重新查询。 | 路由壳、进程内迭代器缓存 |
| `packages/file/src/index.ts`、`packages/file/src/access.ts`、`packages/file/src/renameExclusive.ts` | `writeAtomic`、`acquireFileAccess`、`renameExclusive` | 先写完临时文件，再以同卷独占重命名或硬链接发布；临时名为 `.write-<UUID>.tmp`，旧版崩溃可遗留该名称。默认文件权限 `0600`。覆盖式重命名遇占用重试，总计 5 秒、间隔 100 毫秒。读写锁 FIFO，每文件最多 64 个读者，写入独占。 | Node、Bun 文件 API 的转发 |
| `apps/server/src/routes/workspaces/files/read.ts`、`apps/server/src/routes/workspaces/files/write.ts` | 文件快照的 `revision`、条件写入的 `expectedRevision` | 对原始字节计算小写十六进制 SHA-256，旧内容已变更或已被移走时返回冲突。 | HTTP 参数和编码转换，文本编码由 [text](text.md) 处理 |
| `apps/server/src/routes/workspaces/files/list.ts` | 项目目录枚举 | 枚举普通文件和目录，返回 `/` 分隔的相对路径。 | HTTP 参数和面向界面的排序 |
| `apps/server/src/utils/conf/index.ts`、`apps/server/src/routes/settings/save.ts` | `config`、`removeLegacySettings`、`saveQueue` | `OPENFLOW_DATA_DIR` 下的 `settings.json`、Unix 权限 `0600`、保存串行。根键包括 `settings`、`pluginInstalledAt`、`mediaGenerationDisabledOnce`、`disabledSkills`、`mcpServers`、`mcpBundles`、`toolConfigs`、`nodeConfigs`、`extConfigs`、`remoteConnections`、`a2a`。数据目录缺失时递归创建。`conf` 每次读取都重新读盘并以 `watch: true` 监听，外部修改立即可见。迁移保留原有数据及未知键。 | 路由壳、旧运行时的启动期清理 |
| `apps/web/src/stores/workspace.ts`、`apps/web/src/stores/settings.ts`、`apps/web/src/bootstrap/creation.ts` | `useWorkspaceStore`（`addProject`、`openProject`、`renameProject`、`removeProject`、`addScene`、`renameScene`、`removeScene`）、`settingsStorage`、`createCreationApp` | `settings.stores["openflow.projectList"]` 保存 `project`、`projectList`、`sceneList`，以规范目录去重，最近打开者置首，移除登记不删文件。改名去掉首尾空白且不得为空，当前项目同步更新。场景列表与项目列表分开，条目形状相同。 | Pinia 持久化机制及按网页来源读取旧 `localStorage` 的后备路径 |

`master` 的进程内路径锁不能协调两个桌面进程。项目编辑租约与活动项目监听使用本机原语。旧版 Unix 项目允许部分 Windows 无法表达的文件名，原生版统一执行可移植路径规则。这些文件仍保留在磁盘上，用户改成有效名称后可以打开。

## 边界（不做什么）

- **不解析文件内容**：画布、会话、文档的格式由各自的 crate 负责；本模块只处理字节、路径、元数据。`isCanvasFile` 这类"是不是画布"的判断由 `canvas` 提供，需要扫描项目时 `app` 把两者组合。
- **不决定删什么**：删除接口要求调用方给出经用户确认的凭证（见契约），本模块不自行清理素材。清理候选的计算（哪些素材目录已无引用）由 `canvas` 根据节点数据提供，`workspace` 只执行。
- 不做网络：项目包与聊天图片的下载由 `app` 经 [connectors](connectors.md) 的 `WebClient::download` 完成，本模块不含 HTTP 客户端，只接收字节并安全解包。
- 不决定导出目标：项目导出的目标目录由 `app` 经用户的保存对话框授权后交给本模块。
- 不发现数据目录位置：平台默认路径与 `OPENFLOW_DATA_DIR` 的选择归 `app`，本模块只在给定路径上创建和打开。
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
| 压缩包 | `zip` | 解包克隆项目与可执行包，限制大小与条目，拒绝越界路径和非普通条目；项目导出按流写出。 |
| 序列化 | `serde_json`，启用 `preserve_order` | 设置文件，保留未知字段及键的原样拼写与顺序。`cargo test -p workspace` 单独构建时也必须保序，因此在本 crate 的清单中声明，不依赖其他 crate 的特性合并。 |

## 设计

### 工作区与路径

- `app` 将经用户授权的绝对目录交给 `WorkspaceRoot::open`。打开时先规范化绝对路径一次，再以普通目录句柄及其身份保存；规范化后的路径用于展示与项目登记。后续读取、枚举、创建、发布、改名和删除均用句柄相对操作，不再按规范化后的字符串重新打开。设置数据目录也用同一套文件边界。
- `WorkspacePath` 是 UTF-8 相对路径，以 `/` 分隔并保留大小写与 Unicode 原样。除表示根的空串外，拒绝空段、`.`、`..`、绝对路径、反斜杠、Windows 卷前缀、控制字符、`<>:"|?*`、Windows 保留名及以点或空格结尾的段。总长度不超过 4096 字节，单段不超过 255 字节。可移植规则同时适用于既有路径。空路径只可用于目录枚举和元数据。画布节点 ID 须独立通过路径段校验才可用于素材目录。
- 逐段打开并检查目录，叶子按操作要求打开或检查。Unix 使用不跟随符号链接的目录相对操作。Windows 以父句柄为基准打开组件并拒绝带 reparse 属性的条目，包括 junction。相对打开、检查与后续操作均绑定同一对象，禁止校验绝对字符串后再按字符串重新打开。需要新建目录的操作逐层安全创建，普通 `write` 要求父目录已存在。平台或文件系统无法满足这些约束时拒绝操作。参见 [cap-fs-ext 目录接口](https://docs.rs/cap-fs-ext/latest/cap_fs_ext/trait.DirExt.html)、[Linux openat2](https://man7.org/linux/man-pages/man2/openat2.2.html) 与 [Windows reparse point 文档](https://learn.microsoft.com/en-us/windows/win32/fileio/reparse-points-and-file-operations)。
- 枚举只返回可表示为 `WorkspacePath` 的普通文件和目录。链接、特殊文件和无法表示的条目跳过，目录本身的读取失败按类型化错误返回。对已知目标发起直接操作时按相应路径、链接或类型错误返回。枚举结果可在使用前变化，使用时重新逐段校验。
- 本模块自己产生的暂存名对枚举和监听不可见：`.openflow-<UUID>.tmp`、`.openflow-<UUID>.stage`，以及旧版崩溃遗留的 `.write-<UUID>.tmp`（`<UUID>` 为小写带连字符的 36 字符）。`list`、`list_page`、`watch`、导出和项目复制都跳过这些名称；直接按名称访问不受影响。
- 遗留暂存物由 `Workspace::remove_stale_temporaries` 清理。调用方须已持有该项目的编辑租约；只处理上述名称、最后修改时间早于给定时长（`app` 取 24 小时）的普通文件和 `.stage` 目录，按身份核对后以不跟随链接的方式删除，目录内容无论类型一并移除。暂存和析构路径本身不凭名称回收目录。

### 原子写

在已打开的目标父目录中独占创建仅本次操作拥有的临时文件（名称 `.openflow-<UUID>.tmp`），写完全部字节并同步文件后再发布。条件覆盖在同一文件的写入许可内比较磁盘内容修订号，尽量靠近平台原子替换操作。目标或父目录已不存在，或当前字节不匹配时返回 `Conflict`。`write_checked` 还比对预期目录项键，并在发布前复核项目根和父目录身份。重建缺失目标时，原目录项键只有在父目录和目标名称匹配时才有效。新增文件使用同目录且不覆盖目标的原子发布原语（经验证的独占重命名或适用文件系统的硬链接）。目标名已存在时返回 `AlreadyExists`，保留已有目标。发布前失败或取消时清理仅由本次操作拥有的未发布临时文件，保留原始错误。发布后清理暂存名或同步目录失败时记录 `warn`，仍报告已提交的修订号。断电持久性及目录同步行为在各平台实测。

发布的文件在 Unix 上一律为 `0600`，覆盖既有文件后同样为 `0600`：`write`、`write_checked`、复制、素材导入和 ZIP 解包一视同仁，与旧版 `writeAtomic` 的默认权限一致。可执行包是唯一例外，见[可执行包](#可执行包)。Windows 默认沿用目录继承的 ACL。`WriteOptions::owner_only` 把“仅当前用户可访问”作为保证提出：Unix 上已由 `0600` 满足，Windows 上要求把 ACL 收窄到当前用户，无法保证时返回 `UnsupportedFilesystem`，不静默降级。设置文件、密钥文件和连接器凭据所在的文件都以 `owner_only` 写入。

Windows 上覆盖式重命名遇到共享冲突或拒绝访问（杀毒软件、索引器短暂占用）时，在 5 秒内每 100 毫秒重试，沿用旧版 `stubborn-fs` 的参数；独占发布不重试，冲突即返回 `AlreadyExists`。

`FileRevision` 是确切文件字节的 SHA-256，读取快照用同一份字节计算，成功写回后返回实际发布字节的新修订号。`Overwrite { expected: None }` 仅供明确允许无条件替换的流程，画布重试与冲突解决见 [app](app.md#保存与冲突)。素材导入沿用 100 MiB 上限，在元数据和分段读取阶段各自检查，目标使用独占发布。

### 并发

同一目录项读共享（最多 64 个读者）、写独占、FIFO。`WorkspaceEntryKey` 由已打开的父目录身份和文件系统识别的叶名称组成，作用域为本进程。等价名称以及同一目录的多个打开句柄共享一个键，原子覆盖后键保持稳定。不同名称的硬链接占用不同目录项，因为发布只替换指定目录项。别名等价以当前文件系统为准，不能用显示路径的小写转换或文件 inode 作为键。

同一 inode 有多个硬链接时，请求名称若不是任一硬链接的磁盘拼写，无法安全判断对应哪个目录项，返回 `AmbiguousAlias`。这是接受的限制：用磁盘拼写的请求总能成功，`app` 遇到 `AmbiguousAlias` 时用 `list` 返回的拼写重试，仍不唯一时请用户选择条目。

重命名、复制、删除对相交路径互斥（包括祖先与后代），争用返回 `Busy`。读写和结构操作用文件系统中的实际名称比较已有路径段。结构许可对尚不存在的路径段按“最深的已存在祖先目录身份”登记：同一祖先下任意两个含不存在路径段的结构操作互斥，后到者返回 `Busy`，因此 `Assets/New.txt` 与 `assets/new.txt` 这类别名拼写不会各得一张许可。独占发布仍负责最终仲裁。可取消的读取或导入在队列等待和 IO 检查点响应。保存时的修订号比较与发布对本进程的工作区写入串行。外部进程修改可能落在最终比较与发布之间，检测到变化即报告冲突。验收记录这个竞态窗口和各文件系统的断电持久性边界。

同卷改名使用独占原语。大小写等价但拼写不同的名称允许在同一目录项上改名。跨卷移动普通文件时先独占发布完整目标，再移除已核对身份的源。若移除源失败，仅回滚仍能确认由本次操作发布的目标。跨卷目录改名返回 `UnsupportedFilesystem`。复制目录时保留已发布的部分，拒绝将目录复制进自身。

### 编辑租约与监听

`app` 在发布已打开项目之前，以项目根句柄及本用户的[固定应用锁目录](app.md#项目打开与锁)调用 `WorkspaceRoot::try_lock_editing`。固定目录独立于项目、`OPENFLOW_DATA_DIR` 和当前工作目录。锁文件以打开根的文件系统身份为键，别名和不同进程的数据根选择不会产生两把锁。锁文件为空并长期留在原位，模式为 `0600` 或等效的仅当前用户 ACL。持有非阻塞操作系统独占锁的句柄就是租约。已有有效租约时返回 `ProjectInUse`，打开或验证锁文件失败时返回具体错误。释放租约、正常退出或进程终止均释放操作系统锁。这项策略协调同用户的本机 Openflow 实例。

活动项目使用有界监听队列。创建、写入、移走及改名转换为相对路径提示，改名的旧名和新名分别提示。溢出、后端要求重扫或无法安全定位事件时发送 `RescanRequired`。如果根的展示路径已经指向另一个对象，结束此监听并保留原根句柄语义。后端无法启动或终止时，`app` 仍可按修订号打开、保存和手动刷新。提示允许重复、合并和丢失，消费者始终通过工作区重新读取字节并用修订号区分自身保存和外部改动。

### 平台原语

| 能力 | macOS | Linux | Windows |
|---|---|---|---|
| 句柄相对打开且不跟随链接 | `cap-std`、`cap-fs-ext` 的 `open_dir_nofollow` 与不跟随的 `OpenOptions` | 同左 | 同左，`cap-primitives` 以 `FILE_FLAG_OPEN_REPARSE_POINT` 打开（`cap-primitives-4.0.3/src/windows/fs/oflags.rs`） |
| 独占发布（目标存在则失败） | `rustix::fs::renameat_with` 的 `RenameFlags::NOREPLACE`，底层为 `RENAME_EXCL` | 同一调用，底层为 `renameat2` 的 `RENAME_NOREPLACE`（`rustix-1.1.6` 的 `types.rs`） | 没有已验证的句柄相对且不覆盖的原语。`cap-primitives` 的 `rename_unchecked` 先拼接完整路径再调用 `std::fs::rename`（按路径、会覆盖），不能充当独占发布 |
| 覆盖发布 | `renameat_with` 无标志 | 同左 | 同上，且为路径式 |
| 目录项真实名称 | 父目录枚举与 `(device, inode)` 匹配 | 同左 | 卷序列号与文件索引匹配，未验证 |
| 编辑租约 | `std::fs::File::try_lock`（`flock`，自 Rust 1.89 稳定），锁文件由 `rustix` 的 `openat`、`NOFOLLOW`、`fchmod`、`geteuid` 校验属主与模式 | 同左 | `File::try_lock`（`LockFileEx`）；属主 SID 与 ACL 校验没有已验证的安全封装 |
| 活动项目监听 | `notify` 的平台后端 | 同左 | 同左 |
| 目录同步 | 对目录句柄 `sync_all` | 同左 | 不适用 |
| 文件权限 | `0600`、目录 `0700` | 同左 | 仅当前用户的 ACL，未验证 |

`platform.rs` 与 `lease.rs` 的 Unix 实现依赖 `rustix`，Windows 实现需要独立分支，且不得使用 `unsafe`。缺少已验证原语的格子在对应平台上返回 `UnsupportedFilesystem`，不用字符串检查或复制后删除代替。

### 删除

`app` 在显示确认前用 `prepare_deletion` 捕获打开项目、目标路径、目标身份和递归范围，用户明确确认本次永久删除才可将其转成一次性 `DeletionApproval`。执行时复查已批准的根、目标身份和范围，拒绝变更后的目标。目标身份来自更早的记录（例如安装记录里保存的可执行包目录身份）时，用 `prepare_deletion_expecting` 把已记录的 `DirectoryIdentity` 带入：当前目录身份不同则返回 `Conflict`，不进入确认流程。识别画布和保护最后一个画布由 [app](app.md) 调用 [canvas](canvas.md) 完成，扫描与删除按项目串行，素材和会话目录不参与计数。

### ZIP 项目发布

`app` 经 HTTPS 取得 ZIP 字节后，在目标父目录句柄中暂存整棵目录树。压缩输入和实际解压字节各最多 512 MiB，最多 20 000 条目，调用方可以收紧上限。拒绝链接、非普通条目、越界路径、重复目录项、文件与目录的同名冲突及无法表达的路径。文件内容逐段解码、计数、写入并同步。压缩包中确认合法的普通文件按原字节保留。

`app` 通过暂存工作区访问候选文件，在 `assets` 目录之外读取不超过 20 MiB 的 JSON 候选，由 `canvas` 确认至少一份可打开的画布。确认通过后在同一父目录独占发布整棵目录树。已有目标返回 `AlreadyExists`。未提交的暂存目录仅在确认仍属本次操作时清理，业务校验失败或取消不会暴露目标。提交后返回实际结果。

克隆的目标目录名由 `project_directory_name(display_name)` 生成：把 `<>:"/\|?*` 与控制字符替换为 `_`，去掉结尾的点和空格，截为 80 个字符；结果为空或其主干（首个 `.` 之前）是 Windows 保留设备名时改用 `Openflow`；再追加 `-` 与 8 位小写十六进制随机后缀。返回值是单段 `WorkspacePath`，总能通过路径校验。后缀冲突时发布返回 `AlreadyExists`，`app` 重新克隆。整个克隆（经 `connectors` 下载、`stage_project_archive`、画布校验、`publish`）的总期限为 300 秒，由 `app` 在期限到达时取消同一个 `CancellationToken`；本模块只响应取消，`app` 区分用户取消与超时并分别报告。

### 可执行包

`stage_executable_archive` 复用 ZIP 暂存与 `StagedProject::publish`，供 [connectors](connectors.md#mcpb-本地服务器包) 安装 MCPB 包。调用方给出 `executable_entries`（包内允许执行的相对路径白名单）与 `ArchiveLimits`（连接器取 50 MiB 压缩、200 MiB 解压、20 000 条目）。拒绝不在归档内、是目录、是链接或重解析点的执行条目，以及仅大小写不同的重复执行条目。Unix 上暂存目录及所有子目录为 `0700`，普通文件为 `0600`，白名单文件为 `0700`；Windows 校验目标位于仅当前用户可访问的应用私有根下，不能确认时返回 `UnsupportedFilesystem`。先校验、写入并同步，再独占发布，失败清理暂存。

`inspect_executable_archive` 以能力句柄遍历已发布的目录，返回 `ArchiveTreeInspection`：目录身份 `DirectoryIdentity`（不透明、可序列化为文本）与按路径字节序排序的 `(相对路径, 文件内容 SHA-256, 可执行位)`。拒绝链接、权限异常（目录非 `0700`、文件非 `0600`/`0700`）、超限，以及遍历期间目录身份变化。可执行位按执行位是否存在于白名单判定，不读取归档里的模式。树摘要的编码和比较由 `connectors` 负责，本模块不解释条目含义。删除走上节的 `prepare_deletion_expecting`。

### 项目导出

`export_project_archive` 把项目根目录写成一个 ZIP 文件，供用户另存。目标是 `app` 经保存对话框授权后打开的目录 `WorkspaceRoot`（`destination`）和其中的单段文件名；目标目录的规范路径不得位于项目根之内（含相等），否则返回 `InvalidPath`。上限默认且最大：条目（文件与目录）10 000、文件字节总数 1 GiB、产出 ZIP 1 GiB，调用方可以收紧。逐目录枚举，拒绝含 `\` 或 `:` 的名称、符号链接与特殊文件（返回 `InvalidPath`、`Symlink`、`UnsupportedEntry`），跳过本模块的暂存名；文件以不跟随链接的句柄打开，打开后比对设备号与对象编号与枚举时一致，不一致返回 `Conflict`；读取字节数计入上限，超限返回 `ArchiveLimit`。ZIP 按流写入暂存文件（Deflate，快速级别，与旧版 `level: 1` 相当），每个条目与每个读取分段检查取消并报告 `ArchiveProgress`。写完并同步后独占发布；目标已存在时，`overwrite` 为假返回 `AlreadyExists`，为真则原子替换（用户已在保存对话框确认）。失败或取消清理暂存且不留下目标。导出文件使用 Unix 默认新文件权限（`0666` 去掉 umask），因为它交给用户保存。

### 数据目录、素材库与私有临时根

`WorkspaceRoot::open_or_create(path)` 供 `app` 打开数据目录：路径须为绝对路径；逐级创建缺失的目录，新建目录权限为 `0700`，已存在的目录保持原权限；最终目标必须是普通目录而非链接。之后 `Workspace::create_private_directory` 以同样规则在根内逐层创建 `0700` 目录，`open_directory_root` 以句柄相对方式把根内的某个子目录作为新的 `WorkspaceRoot` 打开。默认项目根 `<数据目录>/workspaces`、全局素材库 `<数据目录>/assets`、可执行包目录 `connector-mcpb/` 都按此创建。路径的选择和旧目录发现归 `app`（见[迁移计划 §3.2](../MIGRATION_PLAN.md#32-发行与旧数据目录)）。

全局素材库以 `open_directory_root("assets")` 得到独立的 `WorkspaceRoot`，之后读、写（`WriteMode::Overwrite { expected }` 对应旧版的修订号校验）、`create_directory`、`rename`、`prepare_deletion` 都使用同一套接口。`read_limited` 在元数据和分段读取两个阶段检查字节上限（素材为 100 MiB），超限返回 `FileTooLarge`。`list_page` 分页列出或检索：每页 `limit` 最大 50，每页最多扫描 2000 个条目；带检索词时递归（深度不超过 64）并仅返回名称与路径的小写形式包含检索词的文件；条目按路径字节序深度优先排列。游标不透明，绑定根身份、起始目录和检索词，记录最后返回的路径，续页返回其后的条目；目录在翻页之间变化不会产生重复。游标与根、目录或检索词不匹配、或无法解析时返回 `StaleCursor`，调用方重新查询。

`PrivateTemporaryRoot` 是数据目录下 `tmp/`（`0700`），供浏览器资料目录等子进程私有状态使用，不属于用户数据。`create_directory(prefix)` 创建 `<prefix>-<UUID>/`（`prefix` 须为单个合法路径段），其中的 `.owner` 文件由持有者保持 `File::try_lock` 独占锁，直到 `PrivateTemporaryDirectory` 被移除或丢弃，进程退出时由系统释放。多个 Openflow 进程可同时运行，因此 `sweep_abandoned` 只删除能取得 `.owner` 锁的目录（属主已退出），以及缺少 `.owner` 且创建超过 60 秒的目录；删除不跟随链接，目录内的链接、套接字等条目直接移除。`app` 在启动时调用一次 `sweep_abandoned`，并在退出时对仍持有的目录调用 `remove`。`PrivateTemporaryDirectory::path` 交给浏览器作为 `--user-data-dir`，其内容由子进程自行管理。

### 设置文件与项目列表

数据目录下的 `settings.json` 读取为 JSON 对象。只有文件明确不存在时可从空设置开始，首写用独占发布。读取成功但文件不是有效 JSON 对象时返回 `SettingsCorrupt`，原文件保留原位，不自动改名、重建或覆盖。`app` 可以用内存中的默认值继续启动并显示原因。权限错误与其他 IO 错误分别上报，仍保留原文件。

更新设置只改目标路径，下层键按给定的路径段处理，键中的点是普通字符。合并最新已提交的对象、写回与更新缓存串行，保留各层无关字段。按文件修订号保存，失败时保留上次已提交的缓存；外部修改后由调用方先 `SettingsStore::reload` 再重试，缓存不会自行覆盖外部内容。

`SettingsStore::revision` 返回缓存对应的 `SettingsRevision`（文件不存在时为空）。`set_if` 与 `set_many_if` 在同一写锁内比较调用方修订、缓存修订和磁盘修订，任一不同即返回 `Conflict`。`set_many_if` 按给定顺序把路径和值应用到同一候选对象，全部有效后经一次带修订检查的原子写入提交。路径为空或中间段的现有值不是对象时返回 `InvalidSettingsValue`。提交失败保留原文件和上次缓存。空批次仍校验修订，校验通过后直接返回，无磁盘写入。

旧版 `conf` 每次读取都重读磁盘，外部修改立即可见。原生版用 `SettingsStore::watch` 对数据目录中的 `settings.json` 建立监听（目录级、非递归、只关注该名称，忽略自身写入引起的事件）：外部变化后在去抖间隔后自动 `reload`，成功时发出 `SettingsChange::Reloaded`，内容损坏或读取失败时保留上一份缓存并发出 `SettingsChange::ReloadFailed`。监听后端不可用时 `watch` 返回错误，`set` 与 `set_if` 仍按磁盘修订返回 `Conflict`，`app` 可手动 `reload`。

设置、密钥和项目登记以 `owner_only` 写入；数据目录首写 `settings.json` 前由 `open_or_create` 保证目录存在。

项目登记使用 `settings.stores["openflow.projectList"]` 对象。其 `project` 为当前项目（可为 `null`），`projectList` 为已知项目，`sceneList` 为独立的最近场景列表。项目条目已有字段为 `directory`（绝对路径）、`name`、`lastOpenedAt`（Unix 毫秒）。登记使用打开成功的目录，保留已有名称和未知字段，最近打开项置首，并把该项设为当前项目；项目移动后按显式指定的旧目录迁移登记。外置盘断开或目录暂时不可达时保留登记。`rename` 去掉名称首尾空白，空名称返回 `InvalidName`，目录未登记返回 `NotFound`，并同步更新同目录的当前项目。`sceneList` 条目与项目条目形状相同（`directory`、`name`、`lastOpenedAt`）：`register_scene` 以规范目录去重并置首，保留已有名称，缺省名称取目录名；`rename_scene` 与 `forget_scene` 规则同项目的改名与移除，移除只改登记不删文件。修改项目登记保留 `sceneList` 与其他设置，修改场景登记保留项目登记。该键缺失时按空列表读取，存在且结构不合法时返回 `InvalidSettingsValue` 并保留原值。`master` 的网页来源私有缓存只在旧版成功迁入该磁盘键后随设置迁移。

## 契约（Contracts）

### 对外提供

```rust
#[derive(Clone)]
pub struct WorkspaceRoot { }
impl WorkspaceRoot {
    pub async fn open(path: &Path) -> Result<Self, WorkspaceError>;
    pub async fn open_or_create(path: &Path) -> Result<Self, WorkspaceError>;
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
    pub async fn read_limited(&self, path: &WorkspacePath, max_bytes: u64, cancel: &CancellationToken) -> Result<FileContent, WorkspaceError>;
    pub async fn list(&self, path: &WorkspacePath) -> Result<Vec<DirectoryEntry>, WorkspaceError>;
    pub async fn list_page(&self, path: &WorkspacePath, request: &DirectoryPageRequest, cancel: &CancellationToken) -> Result<DirectoryPage, WorkspaceError>;
    pub async fn stat(&self, path: &WorkspacePath) -> Result<Option<FileInfo>, WorkspaceError>;
    pub async fn watch(&self) -> Result<WorkspaceWatcher, WorkspaceError>;
    pub async fn write(&self, path: &WorkspacePath, bytes: &[u8], mode: WriteMode) -> Result<FileRevision, WorkspaceError>;
    pub async fn write_checked(&self, path: &WorkspacePath, bytes: &[u8], mode: WriteMode, expected_entry: &WorkspaceEntryKey) -> Result<FileRevision, WorkspaceError>;
    pub async fn write_with_options(&self, path: &WorkspacePath, bytes: &[u8], mode: WriteMode, options: WriteOptions) -> Result<FileRevision, WorkspaceError>;
    pub async fn create_directory(&self, path: &WorkspacePath) -> Result<(), WorkspaceError>;
    pub async fn create_private_directory(&self, path: &WorkspacePath) -> Result<(), WorkspaceError>;
    pub async fn open_directory_root(&self, path: &WorkspacePath) -> Result<WorkspaceRoot, WorkspaceError>;
    pub async fn copy(&self, from: &WorkspacePath, to: &WorkspacePath) -> Result<(), WorkspaceError>;
    pub async fn rename(&self, from: &WorkspacePath, to: &WorkspacePath) -> Result<(), WorkspaceError>;
    pub async fn prepare_deletion(&self, target: &WorkspacePath, recursive: bool) -> Result<DeletionTarget, WorkspaceError>;
    pub async fn prepare_deletion_expecting(&self, target: &WorkspacePath, recursive: bool, expected: &DirectoryIdentity) -> Result<DeletionTarget, WorkspaceError>;
    pub async fn remove_stale_temporaries(&self, older_than: Duration, cancel: &CancellationToken) -> Result<u64, WorkspaceError>;
    pub async fn remove(&self, approval: DeletionApproval) -> Result<(), WorkspaceError>;
    pub async fn import_external(&self, source: &Path, target: &WorkspacePath, cancel: &CancellationToken) -> Result<FileInfo, WorkspaceError>;
    pub async fn stage_project_archive(&self, archive: &[u8], target: &WorkspacePath, limits: ArchiveLimits, cancel: &CancellationToken) -> Result<StagedProject, WorkspaceError>;
    pub async fn stage_executable_archive(&self, archive: &[u8], target: &WorkspacePath, limits: ArchiveLimits, executable_entries: &[WorkspacePath], cancel: &CancellationToken) -> Result<StagedProject, WorkspaceError>;
    pub async fn inspect_executable_archive(&self, target: &WorkspacePath, limits: ArchiveLimits, executable_entries: &[WorkspacePath], cancel: &CancellationToken) -> Result<ArchiveTreeInspection, WorkspaceError>;
    pub async fn export_project_archive(&self, destination: &WorkspaceRoot, file_name: &WorkspacePath, options: ExportOptions, cancel: &CancellationToken) -> Result<ExportSummary, WorkspaceError>;
}

pub fn project_directory_name(display_name: &str) -> WorkspacePath;

#[derive(Clone, Default)]
#[non_exhaustive]
pub struct WriteOptions { }
impl WriteOptions {
    pub fn owner_only(self) -> Self;
    pub fn with_cancel(self, cancel: CancellationToken) -> Self;
    pub fn with_expected_entry(self, entry: WorkspaceEntryKey) -> Self;
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct DirectoryIdentity(String);
impl DirectoryIdentity {
    pub fn as_str(&self) -> &str;
    pub fn parse(text: &str) -> Result<Self, WorkspaceError>;
}

pub struct ArchiveTreeInspection { }
impl ArchiveTreeInspection {
    pub fn identity(&self) -> &DirectoryIdentity;
    pub fn entries(&self) -> &[ArchiveTreeEntry];
}
pub struct ArchiveTreeEntry { }
impl ArchiveTreeEntry {
    pub fn path(&self) -> &WorkspacePath;
    pub fn sha256(&self) -> &[u8; 32];
    pub fn executable(&self) -> bool;
}

#[derive(Clone)]
pub struct ExportOptions { }
impl ExportOptions {
    pub fn new() -> Self;
    pub fn with_overwrite(self, overwrite: bool) -> Self;
    pub fn with_limits(self, max_bytes: u64, max_entries: usize) -> Self;
    pub fn with_progress(self, sink: ArchiveProgressSink) -> Self;
}
pub type ArchiveProgressSink = std::sync::Arc<dyn Fn(ArchiveProgress) + Send + Sync>;
pub struct ArchiveProgress { }
impl ArchiveProgress {
    pub fn entries(&self) -> u64;
    pub fn bytes(&self) -> u64;
}
pub struct ExportSummary { }
impl ExportSummary {
    pub fn entries(&self) -> u64;
    pub fn bytes(&self) -> u64;
    pub fn archive_bytes(&self) -> u64;
}

#[derive(Clone, Default)]
#[non_exhaustive]
pub struct DirectoryPageRequest { }
impl DirectoryPageRequest {
    pub fn new(limit: usize) -> Self;
    pub fn with_cursor(self, cursor: DirectoryCursor) -> Self;
    pub fn with_query(self, query: &str) -> Self;
}
pub struct DirectoryPage { }
impl DirectoryPage {
    pub fn entries(&self) -> &[DirectoryEntry];
    pub fn next(&self) -> Option<&DirectoryCursor>;
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DirectoryCursor(String);
impl DirectoryCursor {
    pub fn as_str(&self) -> &str;
    pub fn parse(text: &str) -> Result<Self, WorkspaceError>;
}

pub struct PrivateTemporaryRoot { }
impl PrivateTemporaryRoot {
    pub async fn open(data_directory: &WorkspaceRoot) -> Result<Self, WorkspaceError>;
    pub async fn sweep_abandoned(&self, cancel: &CancellationToken) -> Result<u64, WorkspaceError>;
    pub async fn create_directory(&self, prefix: &str) -> Result<PrivateTemporaryDirectory, WorkspaceError>;
}
pub struct PrivateTemporaryDirectory { }
impl PrivateTemporaryDirectory {
    pub fn path(&self) -> &Path;
    pub async fn remove(self) -> Result<(), WorkspaceError>;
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
    pub fn revision(&self) -> SettingsRevision;
    pub async fn reload(&self) -> Result<(), WorkspaceError>;
    pub async fn set(&self, path: &[&str], value: serde_json::Value) -> Result<(), WorkspaceError>;
    pub async fn set_if(&self, expected: &SettingsRevision, path: &[&str], value: serde_json::Value) -> Result<(), WorkspaceError>;
    pub async fn set_many_if(&self, expected: &SettingsRevision, changes: Vec<(Vec<String>, serde_json::Value)>) -> Result<(), WorkspaceError>;
    pub fn snapshot(&self) -> serde_json::Map<String, serde_json::Value>;
    pub async fn watch(&self) -> Result<SettingsWatcher, WorkspaceError>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsRevision(Option<FileRevision>);
impl SettingsRevision {
    pub fn file(&self) -> Option<&FileRevision>;
}

pub struct SettingsWatcher { }
impl SettingsWatcher {
    pub async fn next(&mut self) -> Option<SettingsChange>;
}

#[non_exhaustive]
pub enum SettingsChange {
    Reloaded(SettingsRevision),
    ReloadFailed(WorkspaceError),
}

pub struct ProjectRegistry { }
impl ProjectRegistry {
    pub fn new(settings: SettingsStore) -> Self;
    pub fn current(&self) -> Result<Option<ProjectEntry>, WorkspaceError>;
    pub fn recent(&self) -> Result<Vec<ProjectEntry>, WorkspaceError>;
    pub async fn register(&self, root: &WorkspaceRoot, name: Option<&str>, previous_directory: Option<&Path>) -> Result<ProjectEntry, WorkspaceError>;
    pub async fn clear_current(&self, root: &Path) -> Result<(), WorkspaceError>;
    pub async fn forget(&self, root: &Path) -> Result<(), WorkspaceError>;
    pub async fn rename(&self, directory: &Path, name: &str) -> Result<ProjectEntry, WorkspaceError>;
    pub fn scenes(&self) -> Result<Vec<ProjectEntry>, WorkspaceError>;
    pub async fn register_scene(&self, root: &WorkspaceRoot) -> Result<ProjectEntry, WorkspaceError>;
    pub async fn rename_scene(&self, directory: &Path, name: &str) -> Result<ProjectEntry, WorkspaceError>;
    pub async fn forget_scene(&self, directory: &Path) -> Result<(), WorkspaceError>;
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

`WriteOptions` 为 `#[non_exhaustive]` 且实现 `Default`：`owner_only` 见[原子写](#原子写)，`with_cancel` 在排队、写入与发布前检查取消，`with_expected_entry` 等同 `write_checked` 的目录项键比对。`write` 与 `write_checked` 等价于对应的默认选项。`read_limited` 与 `read` 相同，另在元数据或读取字节超过 `max_bytes` 时返回 `FileTooLarge`。`list_page` 与 `DirectoryCursor` 的语义见[数据目录、素材库与私有临时根](#数据目录素材库与私有临时根)；`DirectoryPageRequest::new` 把 `limit` 限制在 1 到 50。`open_or_create` 与 `create_private_directory` 对已存在的非目录返回 `AlreadyExists`，对链接返回 `Symlink`。`open_directory_root` 返回的 `WorkspaceRoot` 与父根共享协调器，`path()` 为父根展示路径加子路径。

`remove_stale_temporaries` 返回删除的条目数，规则见[工作区与路径](#工作区与路径)；`prepare_deletion_expecting` 在身份不符时返回 `Conflict`。`stage_executable_archive`、`inspect_executable_archive`、`export_project_archive`、`project_directory_name` 的规则见同名章节；`ExportOptions` 的上限只能收紧，`ArchiveProgress` 在每个条目和至少每 1 MiB 读取后回调，回调不得阻塞。`DirectoryIdentity::parse` 只验证文本形状，身份是否对应现有目录在 `prepare_deletion_expecting` 与 `inspect_executable_archive` 比对。

`SettingsStore::open` 经 `WorkspaceRoot::open_or_create` 打开数据目录。`SettingsRevision` 是缓存快照对应的磁盘修订，文件不存在时为空；`SettingsWatcher::next` 在后端结束时返回 `None`，丢弃即停止监听。`ProjectRegistry::rename`、`register_scene`、`rename_scene`、`forget_scene` 的规则见[设置文件与项目列表](#设置文件与项目列表)。

`PrivateTemporaryRoot::open` 在数据目录下创建或打开 `tmp/`。`create_directory` 返回的目录在 `PrivateTemporaryDirectory` 丢弃时安排后台清理，`remove` 显式清理并报告失败。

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
| `AmbiguousAlias` | `workspace.ambiguous_alias` | 请求名称不是磁盘拼写，且同一 inode 有多个硬链接，无法确定目录项；用 `list` 返回的拼写重试 |
| `InvalidName` | `workspace.invalid_name` | 项目或场景名称为空（去掉首尾空白后） |
| `StaleCursor` | `workspace.stale_cursor` | 分页游标无法解析，或与根、目录、检索词不匹配 |

`ui` 按稳定码本地化可见失败，监听降级由 `app` 作为状态上报。打开项目及保存成功由 `app` 记录 `info`，工作区记录监听失去覆盖及发布后清理失败的 `warn`。交给调用方处理的错误只在处理处记录。后台 IO 继承调用方的任务、会话或运行 span（有对应 ID 时）。字段使用 `state`、`bytes`、`duration_ms` 和 `error.code`，遵守 [logging 字段白名单](logging.md#对其他模块的要求)。

### 数据格式

- `settings.json` 保留旧顶层键和未知值，键序按原文件顺序，新键追加在所在对象末尾。Unix 文件权限为 `0600`，Windows 使用仅当前用户可访问的 ACL。键内部结构由各自的业务模块解释，项目登记格式见上文。
- 工作区目录布局：`<根>/assets/<节点 ID>/...` 是素材目录；`<根>/.agent/` 是 Agent 会话目录（会话文件格式由 `agent` 定义，读写仍经过本模块）；其他 `.json` 文件可能是画布。
- 数据目录默认值、发现与共存策略见 [迁移计划 §3.2](../MIGRATION_PLAN.md#32-发行与旧数据目录)。开发模式使用仓库 `data/`。数据目录下由本模块创建的子目录：`workspaces/`（默认项目根）、`assets/`（全局素材库）、`tmp/`（私有临时根），均为 `0700`。
- 暂存名：`.openflow-<UUID>.tmp`（文件）、`.openflow-<UUID>.stage`（目录）、旧版遗留 `.write-<UUID>.tmp`；私有临时目录 `tmp/<prefix>-<UUID>/` 内的 `.owner` 为空锁文件。这些名称不是用户数据。
- 项目租约使用固定锁目录中的 `<打开根身份的 SHA-256>.lock` 空文件。文件内容无用户数据。`WorkspaceEntryKey` 只在进程内比较，无持久化格式。

### 并发与线程

`app` 在其 Tokio 运行时轮询异步 IO，工作区将阻塞文件操作交给阻塞线程池，并在入池前等待可等待的许可。路径访问器和已提交设置快照的读取不执行 IO。`Workspace` 和 `SettingsStore` 可克隆并共享状态，与 `PrivateTemporaryRoot` 均为 `Send + Sync`；`WorkspaceWatcher` 与 `SettingsWatcher` 只需 `Send`。`ArchiveProgressSink` 在阻塞线程上被调用。带 `CancellationToken` 的操作在等待、分段读取、导入和解压阶段检查取消，进入发布后报告实际提交结果。普通保存入队后应等待完成。客户端长任务的角色、进度和终态由 [app](app.md) 通过 `types` 发布，工作区操作返回字节、值或类型化错误。

### 稳定性

读写原语与错误码稳定。素材管理（导入、清理候选）、项目登记、导出与可执行包可能增加方法，均为新增；`WriteOptions`、`DirectoryPageRequest`、`ExportOptions`、`SettingsChange`、`WorkspaceError` 为 `#[non_exhaustive]`，增加字段或变体不构成破坏。

契约增加的公开项均为新增，不破坏既有调用方。需要采用它们的消费方：[connectors](connectors.md#原生设置与权限)（`SettingsStore::revision`、`set_if`、`stage_executable_archive`、`inspect_executable_archive`、`prepare_deletion_expecting`、`PrivateTemporaryRoot`、`WebClient::download` 的结果交给 `stage_project_archive`）和 [app](app.md)（设置队列、数据目录与素材库根的创建、项目导出、改名与场景登记、克隆流程、启动清扫、`AmbiguousAlias` 重试）。

## 对其他模块的要求

- 任何 crate 不得直接调用 `std::fs` 的写函数或 `tokio::fs` 的写函数写用户数据（CI 用 `cargo deny`/`clippy::disallowed_methods` 检查）。
- 保存流程见 [app](app.md#保存与冲突)。磁盘内容修订号由本模块提供，画布编辑修订号由画布会话生成。
- `app` 负责拒绝将安装目录或其子目录作为项目打开，持有活动项目的编辑租约，在保存和监听收尾后释放。
- `app` 在启动时用 `open_or_create` 取得数据目录，创建 `workspaces/`、`assets/` 并打开 `PrivateTemporaryRoot` 调用一次 `sweep_abandoned`；打开项目并取得租约后，在后台调用 `remove_stale_temporaries`（保留时长 24 小时）。
- `app` 的克隆流程为：经 `connectors` 的 `WebClient::download` 取得字节，`project_directory_name` 生成目录名，`stage_project_archive`，经 `canvas` 校验，`publish`；全流程 300 秒期限由 `app` 取消同一个 `CancellationToken` 实现。
- `app` 在项目导出前通过保存对话框取得目标目录与文件名，打开目标目录为 `WorkspaceRoot` 再调用 `export_project_archive`；目标在项目之内的拒绝由本模块执行，用户提示由 `ui` 完成。
- `app` 遇到 `AmbiguousAlias` 时用 `list` 返回的磁盘拼写重试；`connectors` 把浏览器资料目录建在 `PrivateTemporaryDirectory::path()` 之下，浏览器退出后调用 `remove`。
- 不在日志中记录设置、完整路径或文件内容。

## 验收与测试

集成验收项如下。运行 `cargo test -p workspace`，用 `tests/fixtures/` 下的脱敏样本和临时目录。`master` 未跟踪用户设置或项目数据，设置夹具按 `master` 的 `conf` 格式合成，项目 ZIP 按旧项目布局合成，均去除真实路径、凭据及用户内容。平台项按[平台原语](#平台原语)在 macOS（APFS 大小写不敏感与敏感卷）、Linux 本地文件系统和 Windows NTFS 上各自验收。实现与执行见 [施工单](../tasks/workspace.md)。

| 场景 | 验收 |
|---|---|
| 路径安全 | 拒绝词法越界、非法和保留路径段、链接叶子、中间链接及 Windows junction 或其他 reparse point。枚举跳过不能表示的旧名称与特殊条目。用同步屏障在解析与 IO 之间替换父目录及根路径项，断言未进入替换项或改动根外目标。 |
| 覆盖与独占发布 | 在写临时文件、同步、发布各阶段注入失败。发布前中止时已有内容完整，新目标不可见。两个写入者竞争同一新文件时只一个成功，输家返回 `AlreadyExists`。成功文件只出现完整内容。 |
| 修订号与并发 | 同一目录项的路径别名、多个句柄共享键和队列，原子覆写后键不变，硬链接的不同名称不合并。保持 FIFO 与读者上限，重叠路径争用返回 `Busy`，取消释放等待许可。针对相同大小和修改时间的外部修改、目标已移动、过期修订号均返回 `Conflict`。 |
| 进程租约 | 两个子进程从不同应用数据目录、通过同一项目根的等价路径竞争，只有一个持有租约。关闭、正常退出和强制终止后可重新获得。锁文件全程保留。不可用固定目录报告错误。 |
| 监听 | 外部修改、改名、溢出、根替换与关闭。以重读结果判定对应修订号，监听断开后保存仍进行修订校验。 |
| 复制、移动、删除 | 拒绝将目录复制入自身。复制失败保留已发布部分，移动失败只回收本次可确认归属的暂存物。覆盖大小写改名和无批准、错根、根目录删除的拒绝。最后画布的并发删除在 [app](app.md#验收与测试) 验收。 |
| ZIP 和导入 | 拒绝路径穿越、链接、超限文件或条目，合法包按字节展开。暂存阶段目标不可见，独占发布整树，取消、校验失败和同名冲突保留外部内容。导入素材同名返回 `AlreadyExists`。 |
| 设置与项目列表 | 旧格式读、改、写、重开，保留 `settings.stores["openflow.projectList"]` 未知字段、`sceneList`、其他设置和根键。覆盖破损 JSON、非对象、权限失败、其他 IO 失败、缺失首次创建、并发更新与外部修改，验证原件和缓存行为。 |
| 暂存名与权限 | `list`、`list_page`、`watch`、导出不返回 `.openflow-*` 与 `.write-*` 名称；`remove_stale_temporaries` 只删除超过保留时长的此类条目，不跟随链接。Unix 上 `write`、复制、导入、ZIP 解包发布的文件均为 `0600`，覆盖既有文件后仍为 `0600`。 |
| 别名 | 硬链接的磁盘拼写成功、别名拼写返回 `AmbiguousAlias`；两个任务对 `Assets/New.txt` 与 `assets/new.txt`（不存在）发起结构操作，第二个返回 `Busy`。 |
| 设置修订与外部修改 | `revision` 随写入变化；`set_if` 在期望修订不同时返回 `Conflict` 且不写盘；外部改写 `settings.json` 后 `SettingsWatcher` 发出 `Reloaded`，损坏内容发出 `ReloadFailed` 并保留缓存；单独构建 `workspace` 时键序保持。 |
| 数据目录、素材库与临时根 | `open_or_create` 逐级创建 `0700` 目录并拒绝链接；全局素材库的读（100 MiB 上限）、写、移动、删除与分页检索（页上限、深度、游标失效）；两个进程并发时 `sweep_abandoned` 不删除对方持有锁的目录，且能清除属主已被强杀的目录（含内部符号链接与套接字）。 |
| 项目导出 | 超过条目或字节上限、含 `\` 或 `:` 的名称、符号链接与特殊文件、打开后被替换的文件、目标在项目内均被拒绝；取消与失败不留下目标；合法项目导出的 ZIP 按字节还原。 |
| 可执行包 | 目录 `0700`、文件 `0600`、白名单文件 `0700`；归档外、目录、链接、大小写重复的执行条目被拒绝；发布后替换目录树或目录身份时 `inspect_executable_archive` 与 `prepare_deletion_expecting` 报告变化。 |
| 项目与场景登记 | 改名、空名称、未登记目录、当前项目同步；场景登记的新增、改名、移除；各操作保留未知字段和另一份列表。 |
| 克隆命名 | `project_directory_name` 对非法字符、结尾点与空格、超长、保留设备名、空名称的结果，并总能通过 `WorkspacePath::parse`。 |
| 平台与性能 | 在 APFS 大小写不敏感与敏感卷、Linux 本地文件系统、NTFS 验证权限、大小写与 Unicode 别名、无链接跟随及独占发布。测量 10 万条目录枚举和 1 GB 文件少量区间读取的耗时与峰值内存，记录断电持久性支持边界。macOS 15.8.3 / Intel Core i5-8259U / release 实测：整目录 `list` 369 ms、精确名称读取 55 ms、别名读取 531 ms、1 GiB 文件 4 KiB 区间读取 0.28 ms、1000 个过期暂存清理 101 ms；10 万条 `list_page` 每页 50 条时前 20 页 3.36 s，完整 2000 页外推约 336 s（当前实现的分页每次重枚举并排序整目录，是待优化的 O(n²)）；带检索词 10 万条 7.7 s。 |

## 待定问题

- **Windows 属主与 ACL 校验（所有者问题）**：租约锁文件的属主 SID、`owner_only` 的 ACL 收窄和可执行包的“仅当前用户”校验需要不使用 `unsafe` 的安全封装。选项：（a）采用经审查的安全 ACL crate，并按 [迁移计划 §3](../MIGRATION_PLAN.md#3-模块迁移与依赖选型) 检查 Star 数、活跃度、许可证；（b）把锁文件和私有根放在 `%LOCALAPPDATA%` 下由系统赋予仅当前用户的目录并省略显式 SID 校验，同时在文档中写明保证变弱。建议先评估（a）；决定前 Windows 上相关调用返回 `UnsupportedFilesystem`。
- **Windows 独占发布原语**：没有已验证的句柄相对、不覆盖的重命名。选项：（a）NTFS 上用 `std::fs::hard_link` 发布后删除暂存名（路径式，需要父目录身份复核，FAT 与 exFAT 返回 `UnsupportedFilesystem`）；（b）采用经审查的安全封装。建议（a）并以父目录身份复核限制竞态，由 Windows 原型验证。
