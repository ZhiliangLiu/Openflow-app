# app 首批施工单

## 1. 概览

`app` 持有项目租约和已打开画布的会话。首批实现无界面的打开、编辑、撤销、保存、重载和关闭，复用工作区写入和画布数据接口。公开签名、错误及行为以 [app 模块规格](../modules/app.md) 为准。

## 2. 实现约定

- 在独立 worktree 执行。只修改对应任务列出的文件，保持模块规格与 `src/contracts.rs` 一致。
- 复用仓库已有的 Tokio 和测试依赖。实现文件不可写注释，避免 `unwrap`、`panic!` 和 `unsafe`。通过 `workspace` 写用户文件。
- 使用 [Rust 约定](../../../crates/AGENTS.md) 和 [迁移依赖规则](../AGENTS.md)。对最终 diff 应用 code-review-skill，修复发现的问题后运行第 7 节命令。

## 3. 依赖图与并行顺序

| 波次 | 任务 | 前置与所有权 |
|---|---|---|
| 1 | T1 契约、T2 工作区校验 | T1 写 `app` 规格与施工单。T2 由 `workspace` 所有者负责，先在其规格定下接口。 |
| 2 | T3 保存链路、T4 集成测试 | T1 完成后可在独立文件并行。T3 引用 T2 的签名，T4 对照 T1 的公开契约编写。 |
| 3 | T5 合并验收 | T2–T4 完成后由 `app` 所有者同步根锁文件、复核接口和运行验收。 |

## 4. 文件

| 文件 | 职责 |
|---|---|
| `docs/migration/modules/app.md`、`docs/migration/tasks/app.md`、`docs/migration/tasks/README.md` | 公开契约、施工与索引 |
| `crates/app/Cargo.toml`、`Cargo.lock` | 接入首批依赖与锁定解析结果 |
| `crates/app/src/contracts.rs` | 应用公开数据、事件和相关业务重导出 |
| `crates/app/src/app.rs`、`crates/app/src/project.rs`、`crates/app/src/save.rs` | 生命周期、项目会话与画布保存 |
| `crates/app/tests/save_chain.rs` | 旧数据往返与保存行为的无界面集成测试 |
| `crates/workspace/src/files.rs`、`crates/workspace/src/settings.rs` | 校验目录项身份的写入与清除当前项目登记 |
| `crates/workspace/tests/`、`docs/migration/modules/workspace.md` | 工作区校验与对外契约 |

## 5. 数据流

```text
调用方 → AppHandle → CanvasSession → 带编辑修订号的快照
                                          ↓
                   WorkspaceEntryKey + FileRevision + 字节
                                          ↓
                 Workspace 校验并发布 → 应用记录结果 → AppEvent
```

## 6. 任务

### T1 确认契约

- **目的**　将首批交付的入口与后续业务接口明确下来。
- **前置**　读取 `master:apps/web/src/pages/workspace/panels/canvas/index.vue` 中的 `scheduleCanvasSave`、`saveCanvas`、`flushCanvasSave`，`master:apps/web/src/pages/workspace/index.vue` 的 `flushSave` 和离开守卫，`master:apps/web/src/stores/workspace.ts` 的 `useWorkspaceStore`，以及 `master:apps/server/src/routes/workspaces/files/write.ts` 的 `expectedRevision` 比较。
- **文件**　修改 `docs/migration/modules/app.md`；新增本施工单并更新 `docs/migration/tasks/README.md`。
- **接口**　见 [首批公开契约](../modules/app.md#对外提供)。确认 `CanvasId` 是进程内会话标识，`WorkspacePath` 是持久化数据所用的相对路径。
- **步骤**　记录 500 ms 尾沿保存、项目切换先保存、旧设置原地兼容和内容修订比较。将关闭失败定义为保留项目及编辑后返回原错误。
- **注意事项**　保存成功只确认该次提交的修订。日志结构和 i18n 码在规格中定义，测试直接比对状态和稳定码。
- **测试与完成条件**　逐项核对规格与上一版本源码，再运行 `git diff --check`。

### T2 将保存绑定到目录项

- **目的**　即使另一个目录中有同名且字节完全相同的文件，旧画布也不能误写到替换后的目录项。
- **前置**　`Workspace::read`、`WorkspaceEntryKey`、`WriteMode` 与 `ProjectRegistry` 的现有契约。
- **文件**　修改 `crates/workspace/src/files.rs`、`crates/workspace/src/settings.rs` 和工作区现有集成测试、模块规格。由工作区所有者负责。
- **接口**　`FileContent::path(&self) -> &WorkspacePath`、`Workspace::write_checked(&self, path: &WorkspacePath, bytes: &[u8], mode: WriteMode, expected_entry: &WorkspaceEntryKey) -> Result<FileRevision, WorkspaceError>`、`ProjectRegistry::clear_current(&self, root: &Path) -> Result<(), WorkspaceError>`。
- **步骤**　在读取快照返回规范路径。附带目录项键的写入在工作区内部校验身份及原有内容修订，目录项失配返回冲突。清除当前项目使用现有设置写入锁，只清除与传入根路径匹配的当前记录，保留最近项目、场景和未知字段。
- **注意事项**　保留既有 `write` 行为。由现有结构化写入日志记录发布结果，调用方呈现 `workspace.revision_conflict` 或映射后的 `app.conflict`。
- **测试与完成条件**　通过 `cargo test -p workspace --locked`，覆盖同内容父目录替换、目录项别名和登记字段保留。

### T3 实现应用状态与保存

- **目的**　提供项目会话、可重试关闭和可订阅的保存状态。
- **前置**　T1 的公开签名和 T2 的目录项校验入口。
- **文件**　修改 `crates/app/src/app.rs`、`crates/app/src/contracts.rs`、`crates/app/Cargo.toml`，新增私有模块 `crates/app/src/project.rs` 与 `crates/app/src/save.rs`。
- **接口**　使用 [首批公开契约](../modules/app.md#对外提供) 中的 `App`、`AppHandle`、`CanvasView`、`SaveResolution` 和事件。重载用新会话 ID 发布 `CanvasReloaded { previous, canvas }`。
- **步骤**　用目录同一性合并项目别名。获取候选项目的租约，暂停接收旧项目的写命令并等保存完成，登记成功后才切换。按 `WorkspaceEntryKey` 索引已打开画布并复用 `CanvasSession`。同一画布串行派发写入，写入期间重复编辑只更新最新待保存状态。监听复查在该文件的写入完成后比较状态，项目已切换时丢弃旧通知。快照读取、事件序号与订阅注册在同一观察边界内。
- **注意事项**　调用者停止等待后仍等待已派发写入。确认重建缺失目标使用 `CreateNew`。重载成功前核对本地编辑修订号。覆盖仅对先前观察的磁盘修订进行条件写入。记录打开与关闭的 `info` 和冲突的 `warn`，使用错误码与结构化状态，避免文件内容及完整路径。i18n 由调用方使用模块规格的稳定码。
- **测试与完成条件**　`cargo build -p app --locked` 和 T4 的集成测试通过。

### T4 覆盖旧数据、竞争与关闭失败

- **目的**　验证从正常入口调用时，旧格式和用户编辑能跨保存和关闭完整保留。
- **前置**　T1 的 `AppHandle` 接口。读取 `crates/canvas/tests/fixtures/legacy-canvas.json` 与 `crates/workspace/tests/fixtures/legacy-settings.json` 的脱敏样本。
- **文件**　新增 `crates/app/tests/save_chain.rs` 并复用现有样本。在 `app` 私有测试使用可暂停的 Tokio 时钟与受控写入顺序。
- **步骤**　覆盖打开旧项目、命令修改、撤销、保存及重开。用受控时钟检查 500 ms 尾沿和写入期间的更新。覆盖外部替换、删除、另存、确认后再修改、旧画布 ID、订阅落后、监听降级和保存失败重试。
- **注意事项**　使用临时目录，断言磁盘内容、未保存状态和稳定错误码。日志生命周期的真实初始化用隔离进程。测试本身不添加业务日志及文案。
- **测试与完成条件**　`cargo test -p app --locked` 通过。

### T5 复核

- **目的**　验证跨模块契约、依赖及文件系统行为。
- **前置**　T2–T4 完成。
- **文件**　根 `Cargo.lock` 仅更新本次依赖边，检查整个 worktree 的 diff。
- **步骤**　比较模块规格与公共实现。按 code-review-skill 复核，重点检查关闭与在途写入、目录项校验、订阅边界、数据兼容及错误处理。
- **测试与完成条件**　第 7 节命令全部通过并记录实际验证平台与跳过项。

## 7. 最终验收

```sh
cargo fmt --check
cargo build -p app --locked
cargo clippy -p app -p workspace --locked --all-targets -- --deny warnings
cargo test -p app --locked
cargo test -p workspace --locked
cargo metadata --locked --no-deps --format-version 1
git diff --check
```

所有命令退出码为 0。`app` 的首批本地依赖为 `logging`、`types`、`workspace` 和 `canvas`。无 GPUI 依赖。

## 8. 已知缺口

- 首批文件系统验收范围是 macOS 默认大小写不敏感的 APFS。其他文件系统的现状以 [workspace 施工单](workspace.md#8-已知缺口) 为准。
- 保存失败时，应用留在当前项目以便重试和处置。恢复副本与文件管理随各自后续批次交付。
