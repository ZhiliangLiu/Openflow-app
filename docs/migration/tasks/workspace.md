# workspace 施工单

## 1. 概述

`workspace` 提供项目目录能力、原子读写、编辑租约与变更提示。首条链路经 `app` 打开旧项目、编辑、撤销、保存并重开，随后交付其他文件操作、设置、项目登记和 ZIP 发布。本施工单的公开契约与验收以 [workspace 模块规格](../modules/workspace.md) 为准。

## 2. 实施规则

1. 基于 `rust` 在独立 worktree 实施。每个执行者只修改本任务文件。共享清单、锁文件、crate 根和再导出由 T1 独占。
2. 源码与签名示例禁止注释。生产代码禁止 `unwrap`、`expect`、`panic!`、`todo!`、`unreachable!` 或 `unsafe`。平台原语不足时按 T0 汇报。
3. 使用 T1 固定的依赖和特性。遇到需要增加依赖、改变锁文件或变更契约的情况，交给模块负责人处理。
4. 实现前使用 `git show master:<路径>` 阅读各任务列出的旧版符号。只迁移桌面行为与数据格式。所有磁盘测试使用临时目录，所有兼容夹具先去除真实路径、凭据和用户内容。
5. IO 由 `app` 的 Tokio 运行时调度到阻塞线程池。投递后台 IO 前取得许可，等待条件发生变化时释放并重新解析，使用安全打开的句柄执行操作。
6. 日志经 `logging` 导出接口，阻塞闭包继承调用方 span。除任务列出的事件外，错误由处理方记录一次。通过 `types::AppError` 转换稳定错误码，界面文案见 [UI 本地化](../modules/ui.md#多语言)。
7. 每项任务运行 `cargo build -p workspace --locked` 和该任务测试。T1 首次解析清单时运行一次不带 `--locked` 的构建。

## 3. 依赖图与并行批次

| 批次 | 可并行任务 | 交接 |
|---|---|---|
| 0 | T0 平台原型 | 先提供 macOS 的目录能力和发布证据；Windows/Linux 未验证。 |
| 1 | T1 脚手架 | T0 通过，`types` 提供 `AppError`、`ErrorCode`、`CancellationToken`。 |
| 2 | T2 根、路径与原语、T3 许可队列与错误 | T1。T1 给出接口表中的共同签名。 |
| 3 | T4 快照与发布、T5 编辑租约与监听 | T2、T3。T5 只依赖相同的目录原语，监听不调用 T4。 |
| 4 | T6 文件操作、T7 设置与登记、T8 ZIP 发布 | T4。T6 和 T8 共用 T2、T4 的递归与发布原语。 |
| 5 | T9 合并验收 | T1–T8，执行 macOS 验证和兼容测试。 |

`canvas` 可并行实现纯字节契约，`app` 可先用假工作区验证保存和提醒流程。真实打开与保存联调等待 T5，ZIP 的画布识别由 `app` 通过 `canvas` 测试。批次结束后由模块负责人合并并运行各检查。

## 4. 最终文件树

| 路径 | 职责 |
|---|---|
| `Cargo.lock`、`crates/workspace/Cargo.toml` | 固定直接与传递依赖。 |
| `crates/workspace/src/workspace.rs`、`crates/workspace/src/contracts.rs` | crate 根和公开再导出。 |
| `crates/workspace/src/path.rs`、`crates/workspace/src/platform.rs` | 相对路径与目录授权，句柄相对的文件原语。 |
| `crates/workspace/src/access.rs`、`crates/workspace/src/error.rs` | FIFO、相交路径许可和错误转换。 |
| `crates/workspace/src/files.rs` | `Workspace`、快照、元数据和文件发布。 |
| `crates/workspace/src/lease.rs`、`crates/workspace/src/watch.rs` | 编辑租约和活动根监听。 |
| `crates/workspace/src/operations.rs` | 目录创建、复制、移动、导入与批准删除。 |
| `crates/workspace/src/settings.rs` | 设置及项目登记。 |
| `crates/workspace/src/archive.rs` | 有界 ZIP 解包、暂存与独占发布。 |
| `crates/workspace/tests/{paths,files,lease,watch,operations,settings,archive}.rs` | 公共接口与跨进程集成测试。 |
| `crates/workspace/tests/fixtures/{legacy-settings.json,legacy-project.zip}` | 从 `master` 桌面运行生成再脱敏的设置和项目 ZIP。 |

## 5. 数据流

`WorkspacePath` 经过词法校验，`WorkspaceRoot` 的打开句柄授权平台相对 IO。`files.rs` 在 `access.rs` 许可内读取同一文件的字节、修订号和目录项键，或通过同步暂存文件和原子发布提交字节。设置和结构性操作复用该边界。租约仅协调 Openflow 进程，监听仅产生提示。

## 6. 任务

### T0 平台原型

- **目的**　验证原语满足路径、安全发布与可持久化权限契约，避免用绝对多段路径模拟已打开目录能力。
- **前置**　无。读取模块规格及 [迁移计划 §3](../MIGRATION_PLAN.md#3-模块迁移与依赖选型)。
- **文件**　在独立临时目录创建 `workspace-probe/Cargo.toml` 与 `workspace-probe/tests/platform.rs`。原型与构建产物放临时目录。
- **接口**　仅测试单段不跟随打开、同一父目录上的独占创建、覆盖、文件和目录独占改名、对象身份及用户专用权限。探针不向业务 crate 暴露接口。
- **步骤**

  1. 用 `cap-std` / `cap-fs-ext` 4.0.3 检验 `DirExt::open_dir_nofollow`、`OpenOptions` 单段不跟随、按句柄取身份、枚举、目录下打开和暂存。当前交付先在 macOS APFS 执行；Windows 文件和目录链接及 junction 留待对应平台实现。
  2. 用锁文件中的 `rustix` 1.1.6 `fs` 在 macOS 验证句柄相对 `renameat_with` 的独占标志；Linux 留待对应平台探针。Windows 的 `FILE_RENAME_INFO` 与独占标志仍缺 stable 安全封装，记为未验证依赖。检查覆盖目标和不覆盖目标两条路径，以及变更期间源和目的句柄绑定。
  3. 在 APFS 默认大小写不敏感卷和大小写敏感卷检验同一目录项名称比较。用父目录枚举和句柄身份匹配取得磁盘真实名称，硬链接再按名称区分；覆盖大小写、Unicode 等价和同父目录的不同硬链接。同一 inode 多硬链接且请求名称不是磁盘拼写时返回 `UnsupportedFilesystem`。验证原子覆盖更换文件身份后目录项键仍等价。NTFS 短名与 Linux 本地文件系统留待对应平台。
  4. 用 `std::fs::File::try_lock` 验证双进程互斥、进程退出释放及同一根别名，验证 `0600` 创建和重开。Windows ACL 留待对应平台。记录目录同步支持和断电持久性边界。
  5. 依 [迁移计划 §3](../MIGRATION_PLAN.md#3-模块迁移与依赖选型) 核对新增依赖的维护、许可证、所选特性与目标工具链。对 `sha2` 验证原始字节摘要，对 `notify` 验证目标平台后端，对 `zip` 验证旧包实用的 Stored 和 Deflate 以及解压时的限额和完整性检查。将通过的版本与最小特性清单交给 T1。

- **注意事项**　外部进程可在最终修订校验和替换之间修改同一文件，不能宣称外部比较并交换。`Dir::rename` 的覆盖语义不能充当独占目录发布。任何原语不符合约束时记录失败命令和平台并转给负责人，相关平台不以字符串检查、复制后删除或静默降级代替。无产品日志、无 i18n，探针仅输出测试结果。
- **测试**　`nofollow_is_bound_to_open_parent` 使用屏障替换根目录和中间组件。`atomic_publish_never_exposes_partial_or_overwrites_exclusive_target` 并发覆盖和独占发布文件、目录。`entry_slot_survives_replacement` 与 `native_lease_excludes_other_process` 验证步骤 3、4。
- **完成条件**　macOS APFS 默认大小写不敏感卷从 `workspace-probe/` 运行 `cargo test --test platform`，四项通过并提交平台、文件系统、测试命令、部署限制与实测结果给模块负责人。大小写敏感卷、Windows/Linux 未运行探针，按未验证记录。

### T1 脚手架

- **目的**　固定依赖、模块接口和文件归属。
- **前置**　T0 的已验证平台原语和依赖。`types` 提供上述三个公共项。
- **文件**　修改根 `Cargo.lock`、`crates/workspace/Cargo.toml`、`crates/workspace/src/workspace.rs`、`crates/workspace/src/contracts.rs`，创建最终文件树中的其余 `src/` 文件。
- **接口**　`workspace.rs` 使用私有模块声明，保留 `pub mod contracts;` 并 `pub use contracts::*;`。`contracts.rs` 从其所属文件再导出 [模块规格的全部公共类型](../modules/workspace.md#对外提供)。
- **步骤**

  1. 保持当前 `types`、`logging` 路径依赖。对已经锁定的 `tokio`、`uuid`、`serde_json`、`thiserror` 和测试用 `tempfile` 复用锁文件版本，`tokio` 使用 `rt`、`sync`、`time`、`macros`，测试另开 `rt-multi-thread`，`uuid` 使用 `v4`。平台封装使用 `cap-std` / `cap-fs-ext` 4.0.3 和 `rustix` 1.1.6（`fs`）；`sha2` 0.11.3、`notify` 9.0.0、`zip` 9.9.0 使用 `default-features = false` 与 `deflate-flate2-zlib-rs`。
  2. 依最终树创建模块、公开类型和签名，用类型化 `UnsupportedFilesystem` 返回占位的 IO 接口。只暴露能在各任务完成后编译的最小内部依赖，T2、T3 完成前以下游提供公共签名为主。
  3. 运行 `cargo build -p workspace` 与 `cargo test -p workspace --no-run` 更新锁文件并审查依赖差异。第三方依赖在 crate 清单内声明，保留锁文件中已解析的兼容版本。

- **注意事项**　无日志、无 i18n，脚手架阶段不交付任何文件操作。T0 未经确认的依赖不落入主清单。
- **测试**　`cargo build -p workspace --locked` 验证模块声明和公开再导出。
- **完成条件**　上述构建退出 0，产物可供后续子任务实现和替换占位。

### T2 根、路径与平台原语

- **目的**　建立所有 IO 共用的目录能力、路径校验和对象身份。
- **前置**　T1 的 `path.rs`、`platform.rs`，T0 实测原语。先读 `master:apps/server/src/utils/workspace/index.ts` 的 `resolveWorkspace`，以及 `master:apps/server/src/utils/workspace/files.ts` 的 `resolveWorkspacePath`。
- **文件**　整体替换 `crates/workspace/src/path.rs`、`crates/workspace/src/platform.rs` 的占位。创建 `crates/workspace/tests/paths.rs`。
- **接口**　实现 `WorkspacePath::{parse, as_str, join, parent}` 与 `WorkspaceRoot::{open, path, same_directory}`，签名依模块契约。平台文件以 crate 内私有的 `DirectoryHandle`、`EntryIdentity` 和打开后类型为输入输出，提供单段打开、元数据、枚举、创建、同步、发布及删除。记录设备或卷身份与对象编号。对文件夹、文件和特殊条目提供一致的类型判定，供 T3、T4、T5 使用。
- **步骤**

  1. 在 `path.rs` 实现规格定义的词法规则，总长度不超过 4096 字节、单段不超过 255 字节。去扩展名后识别不区分 ASCII 大小写的 Windows 保留设备名，包含 `CONIN$`、`CONOUT$` 及带上标数字 `¹²³` 的 `COM`、`LPT` 名称。`join` 只接收一个有效段，`parent` 对根返回 `None`，对顶层条目返回空根。
  2. 在 `platform.rs` 按 T0 通过的方案实现从授权根逐段打开和检查。根先规范化一次，再以已验证句柄及身份保存，所有经路径到达的叶均进行类型检查。先以不会阻塞在特殊文件上的打开方式验证类型，再执行普通文件 IO。macOS 通过父目录枚举和句柄身份匹配读取目录项真实名称，不使用 `unsafe` 或平台 FFI；Windows/Linux 平台分支暂未实现，构建目标先限定 macOS。
  3. 提供目录项槽位识别所需的父目录身份和文件系统名称判定，供 T3 用于相交路径协调，T4 用于返回 `WorkspaceEntryKey`。同名硬链接用父目录枚举保留请求名称，大小写和 Unicode 别名使用磁盘真实名称。源句柄和父句柄在原语返回前保持有效。

- **注意事项**　检查与操作之间不以路径字符串重开已验证对象。绝对根的合法性由 `WorkspaceRoot::open` 验证，应用安装目录禁止作为项目由 `app` 校验。成功打开根发 `debug`，字段 `state = "success"`、`duration_ms`，继承调用方 span。项目打开由 `app` 在取得租约后记录。直接错误由调用方记录。i18n 使用 `workspace.invalid_path`、`workspace.outside_root`、`workspace.symlink_rejected`、`workspace.unsupported_entry`、`workspace.unsupported_filesystem`、`workspace.permission_denied`、`workspace.not_found` 和 `workspace.io`。
- **测试**　在 `tests/paths.rs` 添加 `portable_paths_and_root_semantics`、`opens_root_by_identity`、`rejects_linked_components`，包含有效中文路径、保留设备名、根和路径别名及 macOS 符号链接拒绝。
- **完成条件**　`cargo test -p workspace --test paths --locked` 退出 0；macOS 身份与原语见 T9，Windows/Linux 按未验证记录。

### T3 许可队列与错误

- **目的**　将同一目录项的读写、结构性相交操作和错误转换集中处理。
- **前置**　T1 的共同签名。读取 `master:packages/file/src/access.ts` 的 `acquireFileAccess`，以及 `master:apps/server/src/utils/workspace/files.ts` 的 `lockWorkspaceFiles`。
- **文件**　整体替换 `crates/workspace/src/access.rs`、`crates/workspace/src/error.rs` 的占位。
- **接口**　实现 `WorkspaceError` 与 `impl From<WorkspaceError> for types::AppError`。`access.rs` 内部提供共享根身份登记、取得共享读和独占写许可的异步入口、相交路径立即申请入口及 RAII 许可。将目录项等价规则落在同一个协调器。
- **步骤**

  1. 以打开根身份共用协调状态，队列按目录项而非文件对象区分。读操作占一个名额，写操作独占同一目录项的 64 个名额，之后的请求不可绕过排队的写操作。释放许可后唤醒排头。对重叠层级结构操作立即检查并返回 `Busy`。
  2. 取消等待时未授予许可的请求退出队列，已授予但尚未开始的许可立即释放。取得许可再派发阻塞 IO，避免阻塞线程占用等待者配额。
  3. 按模块规格实现稳定错误码。`Io` 保存操作、路径和原始 IO 原因供进程内查验，`Display` 不显示路径或原因细节。`AppError` 构建器设置固定码及可重试标志，保存原错误为 `source`，仅 `Busy` 明确可以在状态变化后直接重试。

- **注意事项**　接入由 T4 完成，T3 在文件末尾的私有测试直接验证争用。无独立日志，错误由调用方处理。i18n 使用规格列出的码，许可争用为 `workspace.busy`，取消为 `workspace.cancelled`。
- **测试**　`access::tests::queued_writer_precedes_later_reader`、`access::tests::cancelled_wait_does_not_hold_permits`、`access::tests::overlap_is_busy`。遍历 `WorkspaceError` 所有代码并用 `ErrorCode::parse` 验证。
- **完成条件**　`cargo test -p workspace --lib --locked` 退出 0，保留许可的测试均以屏障或 pinned future 驱动，避免依赖休眠排序。

### T4 文件快照与原子发布

- **目的**　提供首条链路的文件读取和保存。
- **前置**　T2、T3。读取 `master:apps/server/src/routes/workspaces/files/read.ts`、`master:apps/server/src/routes/workspaces/files/write.ts` 的快照与 `expectedRevision` 路径、`master:apps/server/src/routes/workspaces/files/list.ts` 的枚举及 `master:packages/file/src/index.ts` 的 `writeAtomic`。保留原始字节哈希、独占创建和条件冲突语义。
- **文件**　整体替换 `crates/workspace/src/files.rs` 的占位，创建 `crates/workspace/tests/files.rs`。
- **接口**　实现 `Workspace::{new, read, read_range, list, stat, write}`，以及模块契约中的 `WriteMode`、`FileContent`、`FileRevision`、`WorkspaceEntryKey`、`FileInfo`、`DirectoryEntry`、`EntryType`。文件暂存写入原语允许受约束的调用方设置权限和取消检查点，供 T6、T7、T8 调用。
- **步骤**

  1. `read` 加共享许可，分段读取普通文件，每段检查取消，用 `Sha256` 更新摘要。将返回的字节、64 字符的小写十六进制修订字符串、稳定目录项键组装为 `FileContent`。`read_range` 先验证区间，再从指定偏移读取至多所需字节。
  2. 将 `list` 与 `stat` 绑定已打开目录能力。列表跳过无效名称、链接和特殊条目，保留可移植路径与条目类型。`stat` 仅对不存在项返回 `None`。
  3. `write` 在独占许可内打开现存父目录并创建同父目录的独占临时文件，写完并 `sync_all`。条件覆盖时在提交前重新读取并计算现有文件的 SHA-256，目标、父目录已不存在或哈希不符时返回 `Conflict`。使用平台已验收的覆盖或独占原语发布。独占遇已有目标返回 `AlreadyExists`。
  4. 仅回收经身份核对仍属本次操作的暂存文件。发布前保留原始错误，发布成功后返回新字节的修订号，即使回收暂存名或发布后的目录同步失败也报告已提交。

- **注意事项**　许可释放与暂存回收覆盖提前返回路径。普通保存在派发后由 `app` 等待实际结果。成功文件发布发 `debug`，字段 `state = "success"`、`bytes`、`duration_ms`。发布后清理或同步失败发 `warn`，字段 `state = "degraded"`、`error.code = "workspace.io"`。继承调用方 span。i18n 增用 `workspace.revision_conflict`、`workspace.already_exists`、`workspace.invalid_range`。
- **测试**　在 `tests/files.rs` 添加 `snapshot_uses_master_sha256`、`range_stops_at_eof`、`alias_key_survives_overwrite`、`external_edit_or_move_conflicts`、`exclusive_publish_has_one_winner` 和 `listing_skips_unrepresentable_entries`。在 `files.rs` 的私有测试对暂存写入、同步和提交前后注入失败。
- **完成条件**　`cargo test -p workspace --test files --locked` 与 `cargo test -p workspace --lib --locked` 退出 0。

### T5 编辑租约与监听

- **目的**　阻止同一用户的进程同时编辑同一项目，提供活动项目的文件变化提示。
- **前置**　T2、T3。`master:apps/server/src/utils/workspace/files.ts` 的 `lockWorkspaceFiles` 只作为进程内协调参考，租约和监听走新的平台契约。
- **文件**　整体替换 `crates/workspace/src/lease.rs`、`crates/workspace/src/watch.rs` 的占位，创建 `crates/workspace/tests/lease.rs`、`crates/workspace/tests/watch.rs`。
- **接口**　实现 `WorkspaceRoot::try_lock_editing`、不克隆的 `ProjectEditLease`、`Workspace::watch`、`WorkspaceWatcher::next` 和 `WorkspaceChange`。
- **步骤**

  1. 根据 `app` 提供的固定位置安全创建或打开仅当前用户可访问的普通锁目录。用打开根的卷、设备与对象身份生成键，各字段以固定宽度的端序表示，再计算小写十六进制 SHA-256。相对打开 `<键>.lock`，确保普通文件、当前用户专用权限和 `nlink == 1`，不截断、不删除或替换。
  2. 对已验证的普通锁文件句柄 `try_lock`，仅 `TryLockError::WouldBlock` 映射 `ProjectInUse`。把持锁句柄存入 `ProjectEditLease`，析构关闭句柄。
  3. 用 `notify` 对活动根开递归监听。回调通过容量 256 的通道 `try_send`，后台处理以当前根身份和路径校验提示来源。队满和后端要求重扫时用合并位保留一条 `RescanRequired`，消费者在等待前及唤醒后检查该位。根替换或后端终止时结束监听。`Drop` 停止注册和后台读取，原生监听器清理在后台执行。

- **注意事项**　锁文件存在不能说明进程仍持锁。临时扫描事件不触发文件写入。监听降级在工作区处发一次 `warn`，字段 `state = "degraded"`、`error.code = "workspace.io"`，沿用项目会话 span。i18n 使用 `workspace.project_in_use`，监听状态文案由 `app` 上报给 `ui`。
- **测试**　在 `tests/lease.rs` 添加 `same_root_excludes_two_processes_with_different_data_roots` 与 `lease_reacquired_after_process_exit`。以子进程的已持锁信号和正常退出、kill 验证。新增 `tests/watch.rs` 的 `outside_write_and_rename_are_hints`、`replaced_root_closes_watcher`。在 `watch.rs` 私有测试注入溢出事件验证 `RescanRequired`。
- **完成条件**　`cargo test -p workspace --test lease --test watch --locked` 与 `cargo test -p workspace --lib --locked` 退出 0。

### T6 其他文件操作

- **目的**　经与读写相同的安全边界操作项目树及导入素材。
- **前置**　T4。读取 `master:apps/server/src/utils/workspace/files.ts` 的 `copyWorkspaceFile`、`renameWorkspaceFile`、`protectWorkspaceRoot`，以及 `master:apps/server/src/utils/assets/index.ts` 的 `importAssetFile`。
- **文件**　整体替换 `crates/workspace/src/operations.rs` 的占位，创建 `crates/workspace/tests/operations.rs`。
- **接口**　实现 `Workspace::{create_directory, copy, rename, prepare_deletion, remove, import_external}`、`DeletionTarget::confirmed_by_user` 及一次性 `DeletionApproval`，签名按模块契约。
- **步骤**

  1. 在写入前保留源、目标及相关子树的相交路径许可。拒绝根变更及复制到自身子树。按句柄建立目录，逐文件独占发布，发生部分失败时返回带目标路径的 `CopyIncomplete`，保留已发布内容。
  2. 改名在同一文件系统用独占原语。大小写改名只在原生文件系统将新旧名认作同一原始目录项时允许。普通文件跨卷时完整复制并独占发布后才移除源。若移除源失败，仅在身份确认后回滚本次发布的目标。跨卷目录改名返回 `UnsupportedFilesystem`。
  3. 删除准备捕获根、目标路径、目标身份和递归范围。消费经确认的凭证后重新取得相交路径许可及目标句柄，复核这些字段。非递归删除目录只允许空目录。递归删除先核对整棵目标子树仅含受支持的条目，再逐项使用目录相对操作及身份复查，拒绝跟随链接或处置范围外条目。
  4. 外部素材由 `app` 传入已授权的普通文件绝对路径与目标 `WorkspacePath`。以 100 MiB 为限，在元数据及实际流量两处检查大小，分段检查取消，最终独占发布。`app` 负责生成默认的 `assets/imported/<UUID><扩展名>`。

- **注意事项**　保护最后一个可打开画布由 `app` 编排。操作成功发 `debug`，字段 `state = "success"`、`duration_ms`。导入有字节计数时加 `bytes`。调用方处理并记录错误。i18n 使用 `workspace.protected`、`workspace.copy_incomplete`、`workspace.cancelled`、`workspace.file_too_large` 等对应错误码。
- **测试**　在 `tests/operations.rs` 添加 `copy_rejects_descendant_and_retains_published_files`、`rename_does_not_overwrite_target`、`deletion_approval_rejects_other_root_and_replaced_entry`、`import_is_exclusive_and_cancel_leaves_destination`、`import_rejects_oversize_source`。
- **完成条件**　`cargo test -p workspace --test operations --locked` 退出 0。

### T7 设置与项目登记

- **目的**　原地读取、更新和重开旧设置与项目登记，保留未参与更新的数据。
- **前置**　T4。阅读 `master:apps/server/src/utils/conf/index.ts` 的 `config`、`master:apps/server/src/routes/settings/save.ts` 的 `saveQueue`、`master:apps/web/src/stores/workspace.ts` 的 `project`、`projectList` 和 `sceneList`。
- **文件**　整体替换 `crates/workspace/src/settings.rs` 的占位。创建 `crates/workspace/tests/settings.rs` 与 `crates/workspace/tests/fixtures/legacy-settings.json`。
- **接口**　实现模块契约中的 `SettingsStore::{open, get, reload, set, snapshot}`、`ProjectRegistry::{new, current, recent, register, forget}` 和 `ProjectEntry` 访问器。
- **步骤**

  1. 经 `WorkspaceRoot::open` 打开应用所选数据目录，从普通文件 `settings.json` 读取 JSON 对象与修订号。仅不存在时使用空设置并将首写标为独占创建。非对象或 JSON 解析失败返回 `SettingsCorrupt`，权限和其他 IO 失败原样转换。`reload` 重新读取文件并替换缓存；`set` 在缓存修订号与磁盘不一致时返回 `Conflict`，由调用方先 `reload` 再重试。
  2. 相同打开数据目录共用一份缓存及更新串行锁。更新的键按给定路径段处理，中间缺键时建对象，目标路径为空或已有中间值为非对象时返回 `InvalidSettingsValue`。在已提交快照的副本上合并，仅写入成功后更新缓存。每次更新按已提交的文件修订号发布。
  3. 将项目登记留在 `settings.stores["openflow.projectList"]`。保留未知根键、同层键、条目字段与 `sceneList`。只对明确给出的旧位置迁移项目项。按精确路径、旧目录和根身份去重；`register` 把登记项设为当前项目。`forget` 只更新设置并清空匹配的当前项目，未命中时不写回。
  4. 按 `master:apps/server/src/utils/conf/index.ts` 的 `conf` 结构合成两个项目和一份场景登记，路径替换为 `/Users/example/...` 等虚构目录，加入未知键后保存为 `tests/fixtures/legacy-settings.json`。保存后重新打开并核对未更新字段。

- **注意事项**　缓存锁只保护快照装配和替换，写入期间持有独立的可等待串行锁。设置文件新建和替换沿用 `0600` 或等效 Windows ACL。成功更新发 `debug`，字段 `state = "success"`、`duration_ms`，继承调用方 span。i18n 使用 `workspace.settings_corrupt`、`workspace.invalid_settings_value`、`workspace.revision_conflict` 及 IO 错误码。
- **测试**　在 `tests/settings.rs` 添加 `legacy_settings_round_trip_preserves_unknown_fields`、`corrupt_settings_remain_untouched`、`missing_settings_use_exclusive_create`、`concurrent_setting_updates_and_external_conflict`、`permissions_and_io_are_distinct_from_corruption`。
- **完成条件**　`cargo test -p workspace --test settings --locked` 退出 0。

### T8 ZIP 暂存和独占发布

- **目的**　让 `app` 先验证旧包中有可打开的画布，再发布完整项目。
- **前置**　T4。阅读 `master:apps/server/src/routes/workspaces/clone.ts` 的下载、限额、候选筛选与清理。保留限额和合法文件原字节，`app` 负责 HTTPS 与画布解析。
- **文件**　整体替换 `crates/workspace/src/archive.rs` 的占位。创建 `crates/workspace/tests/archive.rs` 与 `crates/workspace/tests/fixtures/legacy-project.zip`。
- **接口**　实现 `Workspace::stage_project_archive`、`ArchiveLimits::{new, default}`、`StagedProject::{workspace, publish, discard}`，签名按模块契约。
- **步骤**

  1. 校验压缩字节数，打开 ZIP 中央目录并校验条目数。每项使用原始名称经可移植路径规则验证，目录条目剥离单个结尾分隔符。只允许普通文件和目录，拒绝链接、未知类型、重复名和冲突。同一名称的目录占位只允许用于之后首次声明该目录。校验声明大小和分段解压实际大小，检查总量与 CRC，每个条目及分段检查取消。
  2. 在目标父目录中独占创建本次拥有的稍后发布目录，以工作区句柄分段写文件和同步。解析失败、取消或超限时检查身份并清理，本次目标保持不可见。完成后返回持有暂存、父目录与目标信息的 `StagedProject`，供 `app` 读取候选。
  3. `publish` 在相交路径许可内重验暂存目录身份，进入原子独占改名前检查取消。已发布后返回提交结果。已有目标时返回 `AlreadyExists`。`discard` 显式清理。析构只安排本次拥有的暂存目录后台清理。进程异常中断留下的目录不得仅凭名字自动回收。
  4. 按旧项目布局合成含画布及普通素材的 `tests/fixtures/legacy-project.zip`。另用少量数据和调低的 `ArchiveLimits` 构造超过实际输出上限、恶意路径、链接与别名冲突的测试包。

- **注意事项**　在目标卷暂存，发布只使用目录独占改名。`workspace` 不解释任何画布结构。成功发布发 `debug`，字段 `state = "success"`、`count`、`duration_ms`。回收失败发 `warn`，字段 `state = "degraded"`、`error.code = "workspace.io"`。按调用方 span 关联。i18n 使用 `workspace.invalid_archive`、`workspace.archive_limit`、`workspace.already_exists`、`workspace.cancelled`。
- **测试**　在 `tests/archive.rs` 添加 `legacy_archive_is_published_as_a_complete_tree`、`archive_rejects_traversal_links_and_alias_collisions`、`archive_counts_actual_bytes`、`discard_cancel_and_conflict_keep_target_intact`。测试通过直接验收 `StagedProject` 读取内容，画布规则在 `app` 集成测试证明。
- **完成条件**　`cargo test -p workspace --test archive --locked` 退出 0。

### T9 合并验收

- **目的**　证明真实契约、旧数据兼容与跨平台故障语义。
- **前置**　T1–T8 全部合并。
- **文件**　无新增文件。平台测试结果进入模块交付记录。
- **接口**　验证 `workspace::contracts` 和根再导出与模块规格一致，`app` 能通过公开接口完成首条链路。
- **步骤**

  1. 在 macOS APFS 默认大小写不敏感卷执行最终验收命令并运行 T0 平台门槛及平台分支测试。大小写敏感卷、Windows NTFS 和 Linux 本地文件系统当前未验证或未实现，记录为缺口。
  2. 用脱敏旧项目执行 `app` 的打开、编辑、撤销、保存、重开，核对原始未知字段与素材引用。以同步屏障复现外部修改、父目录替换、进程退出和发布故障。
  3. 在 macOS 记录 10 万条目录枚举和 1 GB 文件少量区间读取的耗时及峰值内存，记录目录同步和断电时的保证边界。NTFS/Linux 未实现，不记录为已验证数据。

- **注意事项**　平台无法运行按未验证报告。无新增日志和文案。
- **测试**　运行以下最终验收命令，核对模块规格验收表中的行为。
- **完成条件**　检查通过，提交 macOS 数据及未覆盖项；Windows/Linux 未交付。

## 7. 最终验收

```sh
cargo fmt --check
cargo build -p workspace --locked
cargo clippy -p workspace --all-targets --locked -- --deny warnings
cargo test -p workspace --locked
cargo metadata --locked --no-deps --format-version 1
```

| 交付条件 | 证据 |
|---|---|
| 契约与实现一致 | T1 再导出审查及所有公共集成测试。 |
| 构建、格式、lint 与测试通过 | 所列命令退出 0。 |
| 旧数据可原地处理 | T4 原字节哈希、T7 旧设置往返、T8 旧 ZIP 字节及 T9 首条集成链路通过。 |
| 内部依赖合法 | metadata 中 `workspace` 的内部边恰为 `types`、`logging`。 |
| 覆盖失败和取消 | T3–T8 的 IO 故障、竞争、取消、降级测试通过。长任务进度由 `app` 集成验收。 |
| 剩余缺口明确 | 列出 §8 实测边界与缺失证据。 |
| 迁移范围符合规则 | 检查不存在 HTTP 路由、多租户和跨业务 crate 依赖。 |

## 8. 已知缺口

- 当前交付只覆盖 macOS APFS。Windows 的文件身份、独占目录发布、叶子不跟随和 ACL 仍缺 stable 安全封装；Linux 未运行探针。两平台未交付，按未验证记录。
- macOS 名称等价使用父目录枚举和身份匹配；同一 inode 多硬链接且请求名称不是磁盘拼写时返回 `UnsupportedFilesystem`，不使用 `unsafe` 或平台 FFI。
- 数据目录发现仍由 `app` 负责；`workspace` 只接受调用方给出的数据目录。
- `app` 与 `ui` 尚未实现，T9 的首条链路联调、最后画布保护和外部变更提醒需在 `app` 交付后执行；当前证据是 workspace 的模块级集成测试。
- 复制、改名和删除的相交许可按调用方路径判断；同一目录项的大小写/Unicode 别名在结构操作之间尚未合并，读写的目录项键已使用磁盘真实名称。
- 外部进程在最后一次内容比较之后、发布之前的修改，以及不同文件系统的断电持久性，按 [模块验收](../modules/workspace.md#验收与测试) 记录。
- `master` 不跟踪用户的 `settings.json` 或项目目录。T7 和 T8 从旧版运行生成脱敏夹具。
