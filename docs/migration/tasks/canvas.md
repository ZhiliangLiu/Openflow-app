# canvas 任务拆解

## 1. 概述

`canvas` 将旧画布字节转换为可编辑的进程内文档。先交付打开、移动、重命名、撤销、保存和重开的接口，再交付其余命令、复制、查询与排版。行为、数据格式和公开签名以 [canvas 规格](../modules/canvas.md) 为准。

## 2. 实施规则

- 只改当前任务列出的文件。代码无注释，无 `unwrap`、`panic!` 或 `unsafe`，测试除外。只使用 T1 列出的依赖。全图布局依赖由 T8 验证后接入。
- 用 `git show master:<路径>` 读取各项指定的旧行为。保留规格所述行为和数据形状，HTTP、Vue Flow 状态、WebView 和磁盘 IO 留给各自边界。
- 按规格重导出契约，错误经 `ErrorCode` 转为 `AppError`，保留 `source`。由 [ui 多语言](../modules/ui.md#多语言) 提供 `error.canvas.*` 文案，业务 crate 不含文案。
- 各项运行列出的验收命令。测试只使用临时目录、脱敏夹具和进程内替身。

## 3. 依赖图与并行批次

T1 → T2 → T3；T3 → {T4, T7}；T4 → {T6, T8}；{T4, T6, T8} → T5；{T5, T7} → T9。

| 批次 | 同批可并行 | 前置与交接 |
|---|---|---|
| A | T1 脚手架与错误 | 提供文件声明、依赖和错误转换。 |
| B | T2 文档、文件头与夹具 | 提供旧格式和类型化访问器。 |
| C | T3 核心编辑与修订 | 提供首条保存链路可接入的文档、命令和会话接口。 |
| D | T4 结构与分组、T7 查询 | 两项读取已交付的文档和会话，分别写自己的文件。 |
| E | T6 复制与素材、T8 排版 | 两项读取 T4 的选区及边界计算。 |
| F | T5 完整命令接线 | 合并 T4、T6、T8 的编辑计划。 |
| G | T9 验收 | 核对源码、契约、依赖、测试与集成边界。 |

T1 执行者独占 `canvas.rs` 与 `contracts.rs`，在各批次合并和测试前补齐实装类型的重导出。T1 和 T8 对画布清单与 `Cargo.lock` 的修改串行，并与 `workspace` 中更新锁文件的任务串行。T3、T5 串行写 `session.rs`。T7 在 `query.rs` 为会话增加独立的查询实现，中间待接入的内部函数可出现未使用警告，合入后清除。画布模块无消费方端口；`app` 先用工作区端口替身验证保存状态，再用真实 `workspace` 及临时项目运行集成验收。

## 4. 最终文件树

| 文件 | 作用 |
|---|---|
| `Cargo.lock` | 锁定依赖。 |
| `crates/canvas/Cargo.toml` | 库与依赖。 |
| `crates/canvas/src/canvas.rs` | 私有模块声明及公开契约的根重导出。 |
| `crates/canvas/src/contracts.rs` | 所有公开项的集中重导出。 |
| `crates/canvas/src/error.rs` | 类型化错误、稳定码及错误转换。 |
| `crates/canvas/src/document.rs` | 文档、兼容校验、索引和编解码。 |
| `crates/canvas/src/session.rs` | 命令事务、变更、历史和修订号。 |
| `crates/canvas/src/structure.rs` | 结构编辑、选择树及组几何。 |
| `crates/canvas/src/clipboard.rs` | 选区、文档复制与素材候选。 |
| `crates/canvas/src/query.rs` | 查询投影、预算与分页。 |
| `crates/canvas/src/layout.rs` | 排版输入、计算与布局适配。 |
| `crates/canvas/tests/document.rs` | 旧格式往返、校验和识别。 |
| `crates/canvas/tests/session.rs` | 核心命令、修订和事务。 |
| `crates/canvas/tests/structure.rs` | 组、连线及结构命令。 |
| `crates/canvas/tests/clipboard.rs` | 剪贴板、文档复制和素材候选。 |
| `crates/canvas/tests/query.rs` | 工具参数、响应、游标与预算。 |
| `crates/canvas/tests/layout.rs` | 布局约束与过期提交。 |
| `crates/canvas/tests/fixtures/legacy-canvas.json` | 旧应用生成的脱敏画布。 |
| `crates/canvas/tests/fixtures/legacy-layout.json` | 固定布局输入与旧应用的几何输出。 |
| `crates/canvas/tests/snapshots/query__legacy_query_pages.snap` | 测试生成的查询响应快照。 |

## 5. 数据流

`workspace` 返回字节与磁盘修订号，`app` 调用 `CanvasDocument::parse` 打开会话。会话输出变更和编辑修订号。`app` 捕获同一修订的字节，提交条件写入并在成功后调用 `mark_saved`。布局读取几何快照。查询与复制只返回纯数据，实际 IO 由 `app` 编排。

## 6. 任务

### T1 契约与错误

- **目的**　集中定义画布公开面与稳定错误码，供后续任务和 UI 消费。
- **前置**　`types` 和 `logging` 的公开面。
- **文件**　修改 `crates/canvas/Cargo.toml`、`Cargo.lock`、`crates/canvas/src/canvas.rs`、`crates/canvas/src/contracts.rs`。创建 `crates/canvas/src/error.rs` 和文件树内的六个私有模块。在 `structure.rs`、`clipboard.rs`、`layout.rs` 留下 `NewConnection`、`ClipboardPayload`、`Arrangement` 类型，其字段随各自实现补齐。
- **接口**　按规格定义 `CanvasError`、`CanvasError::code(&self) -> ErrorCode` 和 `From<CanvasError> for AppError`。`InvalidDocument(&'static str)` 携带固定原因码，`Json(serde_json::Error)` 携带底层错误，其余变体无负载。
- **步骤**　1. 在清单保留工作区 `logging`、`types`，声明 `serde`、`serde_json`、`uuid`、`sha2`、`thiserror` 和开发依赖 `insta`，使用锁定的兼容版本和规格特性。2. 在 `canvas.rs` 声明私有模块和命令载荷类型，从库根重导出 `contracts` 的接口。3. 在 `error.rs` 实现错误并从 `contracts.rs` 重导出。后续各批次对实际存在的定义补齐重导出。
- **注意**　稳定码使用固定字面量。错误转换不携带节点 ID、路径或不透明文本，不打日志。旧本地化键见 `master:packages/i18n/src/locales/{en,zhCn}.json` 的 `画布文件格式无效`、`节点不存在`、`节点不允许移动：{0}`、`节点剪贴数据格式错误，请重新复制`、`节点尚未完成尺寸测量，请稍后重试`。按 UI 表交接新键。
- **测试**　在 `crates/canvas/src/error.rs` 新增 `canvas_error_codes_are_stable`，检查每个码可解析、转换后相同且错误源可访问。
- **完成条件**　`cargo test -p canvas --lib canvas_error_codes_are_stable` 通过，`cargo build -p canvas` 成功。

### T2 文档、文件头与夹具

- **目的**　打开旧文件并使未参与编辑的字面字段得以保存。
- **前置**　T1 的错误类型、依赖和模块声明。
- **文件**　修改 `crates/canvas/src/document.rs`。创建 `crates/canvas/tests/document.rs` 和 `crates/canvas/tests/fixtures/legacy-canvas.json`。
- **接口**　实现规格的 `CanvasHeader`、`is_canvas_header`、`CanvasDocument` 基础方法、`NodeId`、`EdgeId`、`Node`、`Edge`、`Point`、`Size`、`Viewport`。`copy_with_remap`、`arrangement_input` 留给 T6/T8。文档持有有序根和视口字段、节点向量、连线向量与 `HashMap<NodeId, usize>`。节点、连线均保留有序原对象及可借出的已知 ID。内部提供 `node_index(&self, id: &NodeId) -> Option<usize>` 与 `reindex(&mut self)`。
- **步骤**　1. 读 `master:apps/web/src/pages/workspace/canvasFile.ts` 的 `isCanvasFile`、`master:apps/web/src/pages/workspace/panels/canvas/canvasFiles.ts` 的 `readCanvasFiles`，以及同目录 `components/canvasMenu.vue` 的 `applyCanvas`、`createCanvasFile`。2. 在 `document.rs` 先判根标记和根数组，再建立节点索引和连线端点校验。输出标记放首键，位置、视口、节点和边保留未知数据。3. 在 `document.rs` 实现 4096 字节范围的首键快速路径。完整输入的其他键序走根对象确认，被截断的对象前缀交由完整读取；嵌套标记不算。4. 用旧应用在隔离项目生成含节点、分组、连线端口与引用字段的夹具，移除个人内容、凭证和绝对路径，留下可移植的相对路径。
- **注意**　缺失或重复旧连线 ID 不补写；旧坐标的可投影性与旧文档的可读取性分开。返回业务错误，`app` 处理错误日志，i18n 见 T1。
- **测试**　在 `crates/canvas/tests/document.rs` 添加 `legacy_canvas_round_trips`、`legacy_edge_identifiers_round_trip`、`headers_require_root_marker`、`invalid_structure_is_rejected`。比较语义树与嵌套键序，覆盖坏视口、非法及重复 ID、悬空边和截断。使用夹具派生异常输入。
- **完成条件**　`cargo test -p canvas --test document` 通过，`cargo build -p canvas` 成功。

### T3 核心编辑、历史和保存修订

- **目的**　首条链路能够移动、重命名、撤销、捕获保存快照和重新打开。
- **前置**　T2 文档、字段投影、节点索引及 T1 错误。
- **文件**　修改 `crates/canvas/src/session.rs`。创建 `crates/canvas/tests/session.rs`。
- **接口**　实现规格的 `CanvasSession`（除 `query`）、`CanvasChange`、`CanvasCommand` 的全部变体，在本批接通 `MoveNodes`、`RenameNodes`、`SetViewport`。T1 在结构、复制和布局模块留下对应载荷类型的私有字段占位，T4、T6、T8 分别补充定义。内部 `Edit` 保存受影响字段前后值及离场对象。`apply_edit(&mut self, edit: &mut Edit, forward: bool) -> CanvasChange` 还原或前向应用已验证记录。会话内部生成唯一 UUID，给 T7 暴露 `pub(crate) fn query_session_id(&self) -> uuid::Uuid`。
- **步骤**　1. 读 `master:apps/web/src/pages/workspace/panels/canvas/useCanvasHistory.ts` 的 `capture`、`commit`、`restore` 和拖动回调，同目录 `index.vue` 的 `saveCanvas` 及视口观察，和 `useCanvasTools.ts` 的 `moveNodes`、`renameNodes`。2. 在 `session.rs` 先验证所有目标再修改已知位置键、`data.label` 或已知视口键。坐标以当前父级为参照；由调用方在松手时一次提交。3. 在 `session.rs` 维护 100 步结构历史、编辑修订、已保存修订和净变更。只对实际结构变动推入历史且清除重做；恢复数据的缺省状态与当前内容兼容。4. 在 `session.rs` 提交、撤销、重做时记录 `debug` 固定消息 `canvas command applied`、`canvas undo applied`、`canvas redo applied`；复用调用方会话 span，仅含 `count` 和 `duration_ms`。
- **注意**　视口仅持久化，结构撤销不回退视口。重命名撤销只删除完全由本次创建且当前无其他内容的数据壳。普通移动不深拷贝整图或大型节点内容。较早的保存标记不清除新编辑。无取消或进度，i18n 见 T1。
- **测试**　在 `crates/canvas/tests/session.rs` 增加 `drag_undo_and_viewport_are_independent`、`bulk_move_is_atomic`、`undo_history_keeps_one_hundred_edits`、`saved_snapshot_does_not_clear_newer_edits`、`rename_writes_only_data_label`；用 T2 的样本对照写回后重开。
- **完成条件**　`cargo test -p canvas --test session` 通过，`cargo build -p canvas` 成功。公开命令、变更访问器和保存标记交给 `app`。

### T4 结构命令、选区与分组

- **目的**　规划其他结构编辑，保持连线、组坐标、历史和未知数据。
- **前置**　T2 文档、T3 字段历史和 `Edit`。
- **文件**　修改 `crates/canvas/src/structure.rs`。创建 `crates/canvas/tests/structure.rs`。
- **接口**　实现 `NewConnection::new` 和内部 `selection_tree(document: &CanvasDocument, selection: &[NodeId]) -> Result<Vec<NodeId>, CanvasError>`、`plan_structure(document: &CanvasDocument, command: CanvasCommand) -> Result<Edit, CanvasError>`。T3 已声明全部命令变体，接线由 T5 完成。选区树按选择顺序与文档内的子节点顺序遍历，根先于后代。
- **步骤**　1. 读 `master:apps/web/src/pages/workspace/panels/canvas/selectionNodes.ts`、`selectionConnections.ts`、`components/selectionToolbar.vue` 的分组命令，及同目录 `useCanvasTools.ts` 的增删和连线命令。2. 在 `structure.rs` 制定新增、删除、缩放、连接和删边计划。旧边按位置记录全部数据，指定 ID 匹配零条或多条分别报错。新连线使用唯一 UUID，重复端点四元组去重。删除节点之前检查所有直接子节点均在批次中、相关节点和连线允许删除。3. 在 `structure.rs` 实现选择树、世界坐标、贴合、归组计划。边界左右及底边留 24 px，顶部 40 px，深层组先贴合。归组按松手时的矩形，优先可见组的较深层级和较小面积。4. 在 `structure.rs` 实现各组命令，保持世界坐标和端点。
- **注意**　路径与端口授权在调用方。位置和尺寸是输入，持久字段用旧形状。日志随 T5 的命令提交记录，失败由调用方处理，i18n 见 T1。
- **测试**　在 `crates/canvas/tests/structure.rs` 添加 `ambiguous_edge_edit_is_atomic`、`deleting_node_restores_edges_without_ids`、`group_operations_keep_world_positions`、`group_drop_is_one_edit`。
- **完成条件**　`cargo build -p canvas --lib` 成功；T5 接入后 `cargo test -p canvas --test structure` 通过。

### T5 完整命令与事务

- **目的**　让全部命令共用同一套持久化变更和历史规则。
- **前置**　T3 的会话、T4 的结构计划、T6 的粘贴计划、T8 的布局结果。
- **文件**　修改 `crates/canvas/src/session.rs`、`crates/canvas/tests/session.rs`。
- **接口**　补齐规格的 `CanvasCommand` 变体和 `CanvasSession::retained_nodes`。公开方法签名保持 T3 的形状。
- **步骤**　1. 在 `session.rs` 接入结构、粘贴和排版。核对排版编辑修订，同一会话身份由 `app` 核对。2. 在 `session.rs` 实现 `UpdateNodeData`；整体替换数据，历史只记录名称字段变化。3. 在 `session.rs` 顺序暂存并验证批次，后续子命令可见前序暂存状态。失败恢复原数据和历史，成功一次提交净变更。4. 在 `session.rs` 为历史中的离场和恢复对象保存完整内容及列表位置，重做前捕获实际对象的新数据。由 `retained_nodes` 迭代当前与两个历史方向中可恢复的节点。
- **注意**　保存状态只受实际持久变动影响。不能用旧的整图替换当前数据。日志沿用 T3，错误及 i18n 沿用 T1。
- **测试**　在 `crates/canvas/tests/session.rs` 添加 `failed_batch_keeps_document_and_history`、`undo_preserves_later_node_data`、`redo_reuses_current_node_data`、`content_and_viewport_keep_redo_available`。运行其余命令目标的测试。
- **完成条件**　`cargo test -p canvas --test session --test structure --test clipboard --test layout` 通过，`cargo build -p canvas` 成功。

### T6 剪贴板、复制与素材候选

- **目的**　复制选区或整个文档，保持配置、嵌套位置和素材归属。
- **前置**　T2 字段访问器、T4 选择树、T3 编辑记录。
- **文件**　修改 `crates/canvas/src/clipboard.rs`。创建 `crates/canvas/tests/clipboard.rs`。
- **接口**　实现规格的 `ClipboardPayload`、`CanvasDocument::copy_with_remap`、`removable_asset_directories`。提供内部 `plan_paste(document: &CanvasDocument, payload: ClipboardPayload, at: Point) -> Result<Edit, CanvasError>`，给 T5 提供新对象和插入位置。
- **步骤**　1. 读 `master:apps/web/src/pages/workspace/panels/canvas/nodeClipboard.ts`、同目录 `index.vue` 的 `pasteClipboardNode` 和 `canvasFiles.ts` 的 `copyCanvasFiles`、`remapNodeReferences`，以及 `master:apps/web/src/pages/workspace/canvasFile.ts` 的 `getCanvasAssetDirectories`、`master:packages/nodeScaffold/src/values.ts` 的 `isNodeOutput`、`master:packages/nodes/textNode/src/index.vue` 的复制钩子。2. 在 `clipboard.rs` 生成持久剪贴板数据，移除旧运行态字段和不属于选区内部的连线。选区根脱离外部父关系，换算世界坐标。复制钩子提供的正文只替换副本的正文引用。3. 在 `clipboard.rs` 构造目标位置和 UUID 映射，重写父关系和端点、已知引用及映射素材路径，清除 `mediaTask`。4. 在 `clipboard.rs` 识别有效媒体输出和已知正文引用。保留数据树中指向 `assets/<目录>` 的引用，大小写保守去重并仅产生候选。
- **注意**　路径不授予读取权限。未映射的引用、公共素材和源文档保持不变。令牌和源项目身份由调用方维护，本任务无 IO、进度或单独日志。失败由调用方处理，i18n 见 T1。
- **测试**　在 `crates/canvas/tests/clipboard.rs` 添加 `clipboard_remaps_groups_ports_and_references`、`clipboard_flags_relative_media_and_text`、`copy_keeps_shared_assets`、`cleanup_keeps_referenced_or_retained_directories`。使用旧夹具与精简派生数据。
- **完成条件**　`cargo test -p canvas --test clipboard` 通过；T5 接入后验证粘贴可以撤销。`cargo build -p canvas` 成功。

### T7 画布查询

- **目的**　为工具提供兼容旧格式的有界读取、摘要和续页。
- **前置**　T2 文档投影、T3 会话标识及编辑修订。
- **文件**　修改 `crates/canvas/src/query.rs`。创建 `crates/canvas/tests/query.rs`，由 `insta` 生成 `crates/canvas/tests/snapshots/query__legacy_query_pages.snap`。
- **接口**　实现 `CanvasQuery`、`CanvasQueryContext`、`CanvasQueryResult` 和 `impl CanvasSession::query`。按旧工具参数解析请求并返回旧响应 JSON；游标内部形状对调用方不公开。
- **步骤**　1. 读 `master:apps/web/src/pages/workspace/panels/canvas/canvasQueries.ts` 的 `createCanvasQueries`、`projectValue`、`canvasNodeSummary`、`canvasEdgeSummary` 和 `master:packages/tools/canvas/src/runtime.ts` 的四种画布查询 schema。2. 在 `query.rs` 验证旧入参、范围、默认值、投影和分页上限。节点和边按源顺序，选区按当前页状态；统计总项、已扫描项和实际结果。概览只页化被请求的画布与节点类型。3. 在 `query.rs` 以 36 KiB 节点值预算、256 访问项和对象深度 6 投影节点数据。保留 `text`、`entries`、`budget`、`depth`、`keyTooLong`、`pathBytesLimit`、`pathDepthLimit` 理由及续读位置。若 `textLimit=1` 会裁出半个代理对，允许 2 个码元以输出完整字符，仍受字节预算。4. 在 `query.rs` 用语义化参数和相关外部元数据的 SHA-256 摘要绑定游标；游标还绑定会话、编辑修订、画布和操作。各页输出之前检查原有 64 KiB 全响应预算。
- **注意**　查询不复制整图。无查询内容日志。`getNodeTools` 和权限由 `app` 编排，选区也来自 `app`。i18n 见 T1。
- **测试**　在 `crates/canvas/tests/query.rs` 添加 `legacy_query_pages`、`sparse_page_can_continue`、`cursor_rejects_changed_document_or_filters`、`value_projection_reports_utf16_offsets`、`query_respects_serialized_budget`。快照规范化游标，另以原游标验证续页。
- **完成条件**　`cargo test -p canvas --test query` 通过且快照经审核，`cargo build -p canvas` 成功。

### T8 排版输入与计算

- **目的**　在后台计算旧版约束下的几何变更，避免过期结果污染会话。
- **前置**　T2 文档和 T4 组几何。[选型门槛](../MIGRATION_PLAN.md#3-模块迁移与依赖选型) 是全图布局的依赖前置，选区算法可并行实现。
- **文件**　修改 `crates/canvas/src/layout.rs`、`crates/canvas/Cargo.toml` 和 `Cargo.lock`。创建 `crates/canvas/tests/layout.rs` 及 `crates/canvas/tests/fixtures/legacy-layout.json`。
- **接口**　实现规格的 `ArrangeScope`、`CanvasDocument::arrangement_input`、`ArrangementInput::compute` 和 `Arrangement`。提供内部 `Arrangement::into_edit(self, document: &CanvasDocument) -> Result<Edit, CanvasError>`，供 T5 将计算产物提交为一条编辑。
- **步骤**　1. 读 `master:apps/web/src/pages/workspace/panels/canvas/arrangeCanvas.ts`、`arrangeSelection.ts`、`selectionNodes.ts` 的 `fitGroupBounds`。用旧应用导出异构尺寸、多个分量及跨组连线的固定布局样本。2. 在 `layout.rs` 从文档、测量和可用空间建立独立输入，先验证位置、测量、可移动性与相关父关系。选区按规格的三种模式和贴合算法实现。3. 核对 `rust-sugiyama` 在三平台的构建与尺寸回调，达到约束后再锁定对应依赖；未达到时按规格的替代流程处理。对全图投影根边、稳定遍历分量、布局后分行，使用规格的间距和原点。4. 在 `layout.rs` 返回位置及受影响组的尺寸；后台计算完成记录 `debug` 固定消息 `canvas arrangement completed`，复用 span，仅含 `count`、`duration_ms`。`app` 在会话替换、请求取消或修订变化时弃用结果。
- **注意**　验收比较几何约束，允许逐点坐标不同。视口适配由 `ui` 计算并单独保存。失败由调用方处理，i18n 见 T1。
- **测试**　在 `crates/canvas/tests/layout.rs` 添加 `layout_preserves_rank_and_component_rules`、`selection_layout_preserves_parent_links`、`layout_refuses_missing_dimensions_or_immovable_nodes`，以及 T5 合并时启用 `stale_layout_cannot_be_applied`。
- **完成条件**　布局库符合门槛，`cargo test -p canvas --test layout` 的计算用例通过，`cargo build -p canvas` 成功。过期提交用例在 T5 接入后验证。记录三平台结果及实际锁定依赖。

### T9 依赖与交付验收

- **目的**　确认所有已实现能力可构建、可验证，首条保存路径仍兼容旧项目。
- **前置**　T1 到 T8。
- **文件**　无。若有错误，交回对应文件负责人修正。
- **接口**　无新增。逐项核对公开签名与错误码。
- **步骤**　1. 运行 §7 检查测试和依赖边。2. 用同一设备和项目数据记录旧版及原生版的 2k／5k 节点解析、移动、撤销耗时与内存。3. 与 `app` 核对打开、编辑、撤销、保存、重开，以及过期快照、冲突、过期排版和取消路径。
- **注意**　性能门槛以基线为依据。测试无真实用户数据。无新增日志或 i18n。
- **测试**　全量运行模块测试，并对照 `app` 保存链路的临时目录集成测试。
- **完成条件**　§7 通过并记录现场结果，明确注明未验收平台和适用原因。

## 7. 最终验收

- `cargo fmt --check`、`cargo build -p canvas`、`cargo clippy -p canvas --all-targets -- --deny warnings`、`cargo test -p canvas` 成功。
- `cargo metadata --locked --no-deps --format-version 1` 的 `canvas` 包仅有 `logging`、`types` 两个工作区依赖。
- 规格中的公开签名、错误码、旧格式、结构和历史、几何、剪贴板、复制、查询和失败路径都有对应测试。旧格式和布局结果与 `master` 夹具对照通过。
- 应用层通过临时目录验证首条保存路径、冲突、并发编辑和布局取消；画布同步操作无需任务事件。
- 记录三平台构建和性能基线，注明未测目标。项目可离线编辑与保存，业务画布测试无真实用户数据。
- 完成 [迁移规则的独立交付验收](../AGENTS.md#definition-of-done-independent-delivery)，检查剩余缺口与模块边界。

## 8. 未决项与已知缺口

- `master` 不提交项目数据。旧应用生成的脱敏文件和几何样本由 T2 与 T8 获取。
- 全图布局底层依赖的选择以三平台和旧图约束验收为准，见 [规格待定问题](../modules/canvas.md#待定问题)。
- GPUI 操作和测量、真实剪贴板令牌、磁盘冲突与取消等待由 `app` 或 `ui` 联调覆盖。
