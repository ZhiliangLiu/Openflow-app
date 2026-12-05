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
| F | T5 完整命令接线 | 合并 T4、T6、T8 的编辑计划；T8 未完成时先接非 `Arrange` 命令。 |
| G | T9 验收 | 核对源码、契约、依赖、测试与集成边界。 |

T1 执行者独占 `canvas.rs` 与 `contracts.rs`；`contracts.rs` 用 glob 重导出六个模块后，后续任务不需要再改这两个文件。T1 和 T8 对画布清单与 `Cargo.lock` 的修改串行，并与 `workspace` 中更新锁文件的任务串行。T3、T5 串行写 `session.rs`。T7 在 `query.rs` 为会话增加独立的查询实现，中间待接入的内部函数可出现未使用警告，合入后清除。画布模块无消费方端口；`app` 先用工作区端口替身验证保存状态，再用真实 `workspace` 及临时项目运行集成验收。

## 4. 最终文件树

| 文件 | 作用 |
|---|---|
| `Cargo.lock` | 锁定依赖。 |
| `crates/canvas/Cargo.toml` | 库与依赖。 |
| `crates/canvas/src/canvas.rs` | 私有模块声明及 `contracts` 的根重导出。 |
| `crates/canvas/src/contracts.rs` | 对 `error` 与六个实现模块的 glob 重导出。 |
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
| `crates/canvas/tests/fixtures/legacy-canvas.json` | 按旧格式合成的脱敏画布；真实旧文件待提供后替换。 |
| `crates/canvas/tests/fixtures/legacy-layout.json` | 合成布局输入与旧 Dagre 算法生成的几何输出；真实旧结果待提供后替换。 |
| `crates/canvas/tests/snapshots/query__legacy_query_pages.snap` | 测试生成的查询响应快照。 |

## 5. 数据流

`workspace` 返回字节与磁盘修订号，`app` 调用 `CanvasDocument::parse` 打开会话。会话输出变更和编辑修订号。`app` 捕获同一修订的字节，提交条件写入并在成功后调用 `mark_saved`。布局读取几何快照。查询与复制只返回纯数据，实际 IO 由 `app` 编排。

## 6. 任务

### T1 契约与错误

- **目的**　集中定义画布公开面与稳定错误码，供后续任务和 UI 消费。
- **前置**　`types` 和 `logging` 的公开面。
- **文件**　修改 `crates/canvas/Cargo.toml`、`Cargo.lock`、`crates/canvas/src/canvas.rs`、`crates/canvas/src/contracts.rs`。创建 `crates/canvas/src/error.rs` 和文件树内的六个私有模块。在 `session.rs` 留下 `CanvasCommand`、`CanvasChange`、`CanvasSession` 空壳，在 `structure.rs`、`clipboard.rs`、`layout.rs` 留下 `NewConnection`、`ClipboardPayload`、`Arrangement` 类型，其字段随各自实现补齐。
- **接口**　按规格定义 `CanvasError`、`CanvasError::code(&self) -> ErrorCode` 和 `From<CanvasError> for AppError`。`InvalidDocument(&'static str)` 携带固定原因码 `nodes`、`edges` 或 `viewport`，`Json(serde_json::Error)` 携带底层错误，其余变体无负载。
- **步骤**　1. 在清单保留工作区 `logging`、`types`，声明 `serde`、`serde_json`、`uuid`、`sha2`、`thiserror` 和开发依赖 `insta`，使用锁定的兼容版本和规格特性；`serde_json` 启用 `preserve_order`（不启用会改变全工作区 `to_value` 数字形状的 `arbitrary_precision`），`insta` 启用 `json` 与 `redactions`。2. 在 `canvas.rs` 声明 `error` 与六个私有模块，并 `pub use contracts::*`。3. 在 `contracts.rs` 用 glob 重导出 `error` 与六个模块；六个模块先创建为空文件，后续任务只向自己的模块添加公开项，不再改 `contracts.rs`。4. 在 `error.rs` 实现错误并从 `contracts.rs` 重导出。加完依赖后运行 `cargo test --workspace --locked`，确认 serde_json 特性统一没有改变现有行为；只跑 `-p logging -p types` 不会启用 canvas 的特性，无法发现统一影响。
- **注意**　稳定码使用固定字面量。错误转换不携带节点 ID、路径或不透明文本，不打日志。旧本地化键见 `master:packages/i18n/src/locales/{en,zhCn}.json` 的 `画布文件格式无效`、`节点不存在`、`节点不允许移动：{0}`、`节点剪贴数据格式错误，请重新复制`、`节点尚未完成尺寸测量，请稍后重试`。按 UI 表交接新键。
- **测试**　在 `crates/canvas/src/error.rs` 新增 `canvas_error_codes_are_stable`，检查每个码可解析、转换后相同且错误源可访问。
- **完成条件**　`cargo test -p canvas --lib canvas_error_codes_are_stable` 通过，`cargo test --workspace --locked` 通过，`cargo build -p canvas` 成功。

### T2 文档、文件头与夹具

- **目的**　打开旧文件并使未参与编辑的字面字段得以保存。
- **前置**　T1 的错误类型、依赖和模块声明。
- **文件**　修改 `crates/canvas/src/document.rs`。创建 `crates/canvas/tests/document.rs` 和 `crates/canvas/tests/fixtures/legacy-canvas.json`。
- **接口**　实现规格的 `CanvasHeader`、`is_canvas_header`、`CanvasDocument` 基础方法、`NodeId`、`EdgeId`、`Node`、`Edge`、`Point`、`Size`、`Viewport`。`copy_with_remap`、`arrangement_input` 留给 T6/T8。文档持有有序根字段、视口字段、节点向量、连线向量、`HashMap<NodeId, usize>` 和解析时的原始字节。节点、连线均保留有序原对象及可借出的已知 ID，并实现 `Clone` 供历史保存离场内容。内部提供：
```rust
impl CanvasDocument {
    pub(crate) fn root_fields(&self) -> &serde_json::Map<String, serde_json::Value>;
    pub(crate) fn node_index(&self, id: &NodeId) -> Option<usize>;
    pub(crate) fn node_mut(&mut self, id: &NodeId) -> Option<&mut Node>;
    pub(crate) fn insert_node(&mut self, index: usize, node: Node) -> Result<(), CanvasError>;
    pub(crate) fn remove_node_at(&mut self, index: usize) -> Option<Node>;
    pub(crate) fn edge_at(&self, index: usize) -> Option<&Edge>;
    pub(crate) fn insert_edge(&mut self, index: usize, edge: Edge);
    pub(crate) fn remove_edge_at(&mut self, index: usize) -> Option<Edge>;
    pub(crate) fn set_viewport(&mut self, viewport: &Viewport);
    pub(crate) fn from_parts(
        root: serde_json::Map<String, serde_json::Value>,
        nodes: Vec<Node>,
        edges: Vec<Edge>,
    ) -> Result<Self, CanvasError>;
    pub(crate) fn invalidate_original_bytes(&mut self);
}
impl Node {
    pub(crate) fn from_fields(fields: serde_json::Map<String, serde_json::Value>) -> Result<Self, CanvasError>;
    pub(crate) fn fields_mut(&mut self) -> &mut serde_json::Map<String, serde_json::Value>;
}
impl Edge {
    pub(crate) fn from_fields(fields: serde_json::Map<String, serde_json::Value>) -> Result<Self, CanvasError>;
}
```
文档辅助方法只修改内容，不自动作废原始字节；`node_mut`、`fields_mut` 只借出内容。T3 在提交非空 `Edit` 或实际改变值的 `SetViewport` 后调用 `invalidate_original_bytes`，无变化批次保留原始字节。`from_parts` 不保留原始字节。
- **步骤**　1. 读 `master:apps/web/src/pages/workspace/canvasFile.ts` 的 `isCanvasFile`、`master:apps/web/src/pages/workspace/panels/canvas/canvasFiles.ts` 的 `readCanvasFiles`，以及同目录 `components/canvasMenu.vue` 的 `applyCanvas`、`createCanvasFile`。2. 在 `document.rs` 先判根标记和根数组，再建立节点索引和连线端点校验。输出标记放首键，位置、视口、节点和边保留未知数据。3. 在 `document.rs` 实现 4096 字节范围的首键快速路径。完整输入的其他键序走根对象确认，被截断的对象前缀交由完整读取；嵌套标记不算。4. 按旧格式手写含节点、分组、连线端口、运行态字段与引用字段的脱敏合成夹具；真实旧文件由项目负责人后续提供后替换。移除个人内容、凭证和绝对路径，留下可移植的相对路径。
- **注意**　缺失或重复旧连线 ID 不补写；旧坐标的可投影性与旧文档的可读取性分开。`NodeId::parse` 只校验单个 ID 形状，文档内唯一性在 `CanvasDocument::parse` 检查。数字使用 `serde_json` 默认表示，异常大数或特殊字面量允许归一化；测试坐标时先转 `f64` 或使用快照，不要对编辑过的整棵树做 `assert_eq!`。返回业务错误，`app` 处理错误日志，i18n 见 T1。
- **测试**　在 `crates/canvas/tests/document.rs` 添加 `legacy_canvas_round_trips`、`legacy_edge_identifiers_round_trip`、`unedited_document_returns_original_bytes`、`new_document_has_empty_shape`、`constructors_reject_invalid_values`、`headers_require_root_marker`、`invalid_structure_is_rejected`。比较语义树与嵌套键序，覆盖坏视口、非法及重复 ID、悬空边、截断和未编辑字节。使用夹具派生异常输入。
- **完成条件**　`cargo test -p canvas --test document` 通过，`cargo build -p canvas` 成功。

### T3 核心编辑、历史和保存修订

- **目的**　首条链路能够移动、重命名、撤销、捕获保存快照和重新打开。
- **前置**　T2 文档、字段投影、节点索引及 T1 错误。
- **文件**　修改 `crates/canvas/src/session.rs`。创建 `crates/canvas/tests/session.rs`。
- **接口**　实现规格的 `CanvasSession`（除 `query`）、`CanvasChange`、`CanvasCommand` 的全部变体，在本批接通 `MoveNodes`、`RenameNodes`、`SetViewport`。T1 在结构、复制和布局模块留下对应载荷类型的私有字段占位，T4、T6、T8 分别补充定义。内部 `Edit` 是唯一的历史记录，保存受影响字段的绝对前后值、离场对象和列表位置：
```rust
pub(crate) struct Edit {
    operations: Vec<EditOperation>,
}
impl Edit {
    pub(crate) fn new() -> Self;
    pub(crate) fn is_empty(&self) -> bool;
    pub(crate) fn set_node_field(
        &mut self,
        document: &CanvasDocument,
        id: &NodeId,
        path: &[&str],
        value: Option<serde_json::Value>,
    ) -> Result<(), CanvasError>;
    pub(crate) fn insert_node(&mut self, index: usize, node: Node);
    pub(crate) fn remove_node(&mut self, document: &CanvasDocument, id: &NodeId) -> Result<(), CanvasError>;
    pub(crate) fn insert_edge(&mut self, index: usize, edge: Edge);
    pub(crate) fn remove_edge(&mut self, document: &CanvasDocument, index: usize) -> Result<(), CanvasError>;
    pub(crate) fn set_viewport(&mut self, before: Viewport, after: Viewport);
    pub(crate) fn append(&mut self, other: Edit);
    pub(crate) fn apply(&mut self, document: &mut CanvasDocument, forward: bool) -> CanvasChange;
}
impl CanvasSession {
    pub(crate) fn query_session_id(&self) -> uuid::Uuid;
    pub(crate) fn content_revision(&self) -> u64;
}
```
`set_node_field` 在节点不存在或路径无法创建时返回 `InvalidCommand`；路径指向名称时只改 `data.label`，不替换其余数据；路径以 `id` 开头时返回 `InvalidCommand`，节点 ID 不通过字段编辑改变。节点或连线离场时 `Edit` 保存当下完整内容；再次离场前用当前文档内容更新该记录。`apply` 在 `Edit` 非空时恢复或前向应用记录，节点或连线被替换但保留同一 ID 时计入 `changed`。`content_revision` 在除视口外的持久变动、撤销和重做后递增；视口更新只递增编辑修订号。
- **步骤**　1. 读 `master:apps/web/src/pages/workspace/panels/canvas/useCanvasHistory.ts` 的 `capture`、`commit`、`restore` 和拖动回调，同目录 `index.vue` 的 `saveCanvas` 及视口观察，和 `useCanvasTools.ts` 的 `moveNodes`、`renameNodes`。2. 在 `session.rs` 先验证所有目标再修改已知位置键、`data.label` 或已知视口键。坐标以当前父级为参照；由调用方在松手时一次提交。3. 在 `session.rs` 维护 100 步结构历史、编辑修订、内容修订、已保存修订和净变更。只对实际结构变动推入历史且清除重做；恢复数据的缺省状态与当前内容兼容。4. 在 `session.rs` 提交、撤销、重做时记录 `debug` 固定消息 `canvas command applied`、`canvas undo applied`、`canvas redo applied`；复用调用方会话 span，仅含 `count` 和 `duration_ms`。
- **注意**　视口仅持久化，结构撤销不回退视口。重命名撤销只删除完全由本次创建且当前无其他内容的数据壳。普通移动不深拷贝整图或大型节点内容。较早的保存标记不清除新编辑。`Edit` 删除节点或连线时按记录的对象身份重新定位，插入位置在应用时按当前列表校正；同一批次先合并同一对象的字段变化，再按文档顺序生成列表操作，避免原始下标失效。未接线的命令变体在 T5 前返回 `InvalidCommand`，不要使用 `todo!()` 或 `unimplemented!()`。无取消或进度，i18n 见 T1。
- **测试**　在 `crates/canvas/tests/session.rs` 增加 `drag_undo_and_viewport_are_independent`、`bulk_move_is_atomic`、`undo_history_keeps_one_hundred_edits`、`saved_snapshot_does_not_clear_newer_edits`、`rename_writes_only_data_label`；在 `session.rs` 单元测试增加 `content_revision_ignores_viewport_updates`；用 T2 的样本对照写回后重开。
- **完成条件**　`cargo test -p canvas --test session` 通过，`cargo build -p canvas` 成功。公开命令、变更访问器和保存标记交给 `app`。

### T4 结构命令、选区与分组

- **目的**　规划其他结构编辑，保持连线、组坐标、历史和未知数据。
- **前置**　T2 文档、T3 字段历史和 `Edit`。
- **文件**　修改 `crates/canvas/src/structure.rs`。创建 `crates/canvas/tests/structure.rs`。
- **接口**　实现 `NewConnection::new` 和内部函数。T3 已声明全部命令变体，接线由 T5 完成：
```rust
pub(crate) fn selection_roots(document: &CanvasDocument, selection: &[NodeId]) -> Result<Vec<NodeId>, CanvasError>;
pub(crate) fn selection_tree(document: &CanvasDocument, selection: &[NodeId]) -> Result<Vec<NodeId>, CanvasError>;
pub(crate) fn world_position(document: &CanvasDocument, id: &NodeId) -> Result<Point, CanvasError>;
pub(crate) fn fit_group_bounds(
    document: &CanvasDocument,
    groups: &std::collections::HashSet<NodeId>,
    measured: &std::collections::HashMap<NodeId, Size>,
    edit: &mut Edit,
) -> Result<(), CanvasError>;
pub(crate) fn plan_structure(document: &CanvasDocument, command: CanvasCommand) -> Result<Edit, CanvasError>;
```
选区根按选择顺序过滤祖先已选中的节点；选区树根先于后代，子节点按文档顺序深度优先。`world_position` 遇到缺失父节点、父链成环或节点不在文档中返回 `InvalidCommand`。`fit_group_bounds` 由 T8 复用，先处理深层组，把组和直接子节点的位置变化及组尺寸写入 `edit`。`plan_structure` 只处理新增、删除、缩放、连接、删边、分组、解组、合并和拖动结束；`Paste`、`Arrange` 返回 `InvalidCommand`，由 T5 分派。
- **步骤**　1. 读 `master:apps/web/src/pages/workspace/panels/canvas/selectionNodes.ts`、`selectionConnections.ts`、`components/selectionToolbar.vue` 的分组命令，及同目录 `useCanvasTools.ts` 的增删和连线命令。2. 在 `structure.rs` 制定新增、删除、缩放、连接和删边计划。旧边按位置记录全部数据，指定 ID 匹配零条或多条分别报错。新连线使用唯一 UUID，重复端点四元组去重。删除节点之前检查所有直接子节点均在批次中、相关节点和连线允许删除。3. 在 `structure.rs` 实现选择树、世界坐标、贴合、归组计划。边界左右及底边留 24 px，顶部 40 px，深层组先贴合；贴合同时写组位置、直接子节点相对位置和组尺寸。归组按松手时的矩形，优先可见组的较深层级和较小面积。4. 在 `structure.rs` 实现各组命令，保持世界坐标和端点，重新归组时删除 `extent` 键并写入 `expandParent: false`。
- **注意**　路径与端口授权在调用方。位置和尺寸是输入，持久字段用旧形状。日志随 T5 的命令提交记录，失败由调用方处理，i18n 见 T1。
- **测试**　在 `crates/canvas/tests/structure.rs` 添加 `ambiguous_edge_edit_is_atomic`、`deleting_node_restores_edges_without_ids`、`group_operations_keep_world_positions`、`group_drop_is_one_edit`。
- **完成条件**　`cargo build -p canvas --lib` 成功；T5 接入后 `cargo test -p canvas --test structure` 通过。

### T5 完整命令与事务

- **目的**　让全部命令共用同一套持久化变更和历史规则。
- **前置**　T3 的会话、T4 的结构计划、T6 的粘贴计划、T8 的布局结果。
- **文件**　修改 `crates/canvas/src/session.rs`、`crates/canvas/tests/session.rs`。
- **接口**　补齐规格的 `CanvasCommand` 变体和 `CanvasSession::retained_nodes`。公开方法签名保持 T3 的形状。
- **步骤**　1. 在 `session.rs` 接入结构、粘贴和排版。核对排版编辑修订，同一会话身份由 `app` 核对。T8 未完成时先接入非 `Arrange` 命令，`Arrange` 最后接线。2. 在 `session.rs` 实现 `UpdateNodeData`；整体替换数据，历史只记录名称字段变化，非名称字段由 `Edit` 之外的当前数据跨撤销保留。3. 在 `session.rs` 顺序暂存并验证批次：对暂存副本调用同一计划函数，后续子命令可见前序状态；失败丢弃副本和 `Edit`。成功时先把数据替换应用到批次开始时就存在的节点，以便离场快照捕获当时的值，再提交合并后的净结构 `Edit`，最后把数据替换应用到最终仍存在的节点；数据替换不进入历史，撤销批次保留届时的数据值。4. 在 `session.rs` 为历史中的离场和恢复对象保存完整内容及列表位置，重做前捕获实际对象的新数据。由 `retained_nodes` 迭代当前与两个历史方向中可恢复的节点。
- **注意**　保存状态只受实际持久变动影响。不能用旧的整图替换当前数据；批次暂存可以使用副本，但提交的历史必须是 `Edit`。日志沿用 T3，错误及 i18n 沿用 T1。
- **测试**　在 `crates/canvas/tests/session.rs` 添加 `failed_batch_keeps_document_and_history`、`nested_batch_is_one_edit`、`net_zero_batch_is_ignored`、`net_zero_data_batch_is_ignored`、`net_zero_field_is_not_reported_as_changed`、`batch_rejects_arrange_after_content_change`、`batch_data_before_delete_is_restored`、`undo_preserves_later_node_data`、`redo_reuses_current_node_data`、`content_and_viewport_keep_redo_available`、`retained_nodes_include_removed_history`。运行其余命令目标的测试。
- **完成条件**　`cargo test -p canvas --test session --test structure --test clipboard --test layout` 通过，`cargo build -p canvas` 成功。

### T6 剪贴板、复制与素材候选

- **目的**　复制选区或整个文档，保持配置、嵌套位置和素材归属。
- **前置**　T2 字段访问器、T4 选择树、T3 编辑记录。
- **文件**　修改 `crates/canvas/src/clipboard.rs`。创建 `crates/canvas/tests/clipboard.rs`。
- **接口**　实现规格的 `ClipboardPayload`（实现 `Clone`）、`CanvasDocument::copy_with_remap`、`removable_asset_directories`。提供内部 `plan_paste(document: &CanvasDocument, payload: ClipboardPayload, at: Point) -> Result<Edit, CanvasError>`，给 T5 提供新对象和插入位置。`copy_with_remap` 的节点映射必须与源文档节点集合一一对应；缺少节点、额外 ID、重复目标 ID、空素材前缀或空素材目标返回 `InvalidCommand`。
- **步骤**　1. 读 `master:apps/web/src/pages/workspace/panels/canvas/nodeClipboard.ts`、同目录 `index.vue` 的 `pasteClipboardNode` 和 `canvasFiles.ts` 的 `copyCanvasFiles`、`remapNodeReferences`，以及 `master:apps/web/src/pages/workspace/canvasFile.ts` 的 `getCanvasAssetDirectories`、`master:packages/nodeScaffold/src/values.ts` 的 `isNodeOutput`、`master:packages/nodes/textNode/src/index.vue` 的复制钩子。2. 在 `clipboard.rs` 生成持久剪贴板数据，按规格表统一移除节点和连线的运行态字段以及节点的 `data.mediaTask`，保留未知字段，只保留端点在选区内部的连线。选区根脱离外部父关系，删除 `extent` 键、写 `expandParent: false`，换算世界坐标。复制钩子提供的正文写入 `data.textSnapshot` 并删除 `data.textPath`。3. 在 `clipboard.rs` 构造目标位置和 UUID 映射，重写父关系和端点、已知引用及映射素材路径。4. 在 `clipboard.rs` 识别有效媒体输出和已知正文引用。保留数据树中指向 `assets/<目录>` 的引用，大小写保守去重并仅产生候选。`copy_with_remap` 同样清除运行态字段，但保留共享素材路径。
- **注意**　路径不授予读取权限。未映射的引用、公共素材和源文档保持不变。`extent` 清除是删除键，不写 `null`。令牌和源项目身份由调用方维护，本任务无 IO、进度或单独日志。失败由调用方处理，i18n 见 T1。
- **测试**　在 `crates/canvas/tests/clipboard.rs` 添加 `clipboard_remaps_groups_ports_and_references`、`clipboard_flags_relative_media_and_text`、`clipboard_rejects_parent_cycles`、`clipboard_detaches_external_parent`、`copy_clears_runtime_fields`、`copy_preserves_root_and_viewport_fields`、`copy_requires_complete_node_mapping`、`copy_keeps_shared_assets`、`copy_remaps_references_and_edges`、`cleanup_keeps_referenced_or_retained_directories`；在 `clipboard.rs` 单元测试增加 `html_reference_remap_skips_bad_attributes`。使用合成夹具与精简派生数据。
- **完成条件**　`cargo test -p canvas --test clipboard` 通过；T5 接入后验证粘贴可以撤销。`cargo build -p canvas` 成功。

### T7 画布查询

- **目的**　为工具提供兼容旧格式的有界读取、摘要和续页。
- **前置**　T2 文档投影、T3 会话标识、编辑修订及内容修订。
- **文件**　修改 `crates/canvas/src/query.rs`。创建 `crates/canvas/tests/query.rs`，由 `insta` 生成 `crates/canvas/tests/snapshots/query__legacy_query_pages.snap`。
- **接口**　实现 `CanvasQuery`、`CanvasQueryContext`、`CanvasQueryResult` 和 `impl CanvasSession::query`。按旧工具参数解析请求并返回旧响应 JSON；游标内部形状对调用方不公开。
- **步骤**　1. 读 `master:apps/web/src/pages/workspace/panels/canvas/canvasQueries.ts` 的 `createCanvasQueries`、`projectValue`、`canvasNodeSummary`、`canvasEdgeSummary` 和 `master:packages/tools/canvas/src/runtime.ts` 的四种画布查询 schema。2. 在 `query.rs` 验证旧入参、范围、默认值、投影和分页上限。节点和边按源顺序，选区按当前页状态；统计总项、已扫描项和实际结果。概览只页化被请求的画布与节点类型。节点摘要按 `data.label`、顶层 `label`、ID 依次回退；缺失的旧连线 ID、句柄和节点坐标按旧 JSON 语义省略，明确 `null` 仍输出 `null`。3. 在 `query.rs` 以 36 KiB 节点值预算、256 访问项和对象深度 6 投影节点数据。保留 `text`、`entries`、`budget`、`depth`、`keyTooLong`、`pathBytesLimit`、`pathDepthLimit` 理由及续读位置。若 `textLimit=1` 会裁出半个代理对，允许 2 个码元以输出完整字符，仍受字节预算。4. 在 `query.rs` 把旧 schema 解析后的参数按固定字段顺序序列化，与外部元数据一起计算 SHA-256 摘要；游标绑定会话、画布、操作、参数摘要、内容修订号。视口变化和选区变化不使游标失效。各页输出之前检查原有 64 KiB 全响应预算。
- **注意**　查询不复制整图。无查询内容日志。`getNodeTools` 和权限由 `app` 编排，选区也来自 `app`。i18n 见 T1。
- **测试**　在 `crates/canvas/tests/query.rs` 添加 `legacy_query_pages`、`empty_type_filter_matches_all_nodes`、`sparse_page_can_continue`、`cursor_rejects_changed_document_or_filters`、`cursor_survives_viewport_change`、`value_projection_reports_utf16_offsets`、`query_respects_serialized_budget`。快照规范化游标，另以原游标验证续页。
- **完成条件**　`cargo test -p canvas --test query` 通过且快照经审核，`cargo build -p canvas` 成功。

### T8 排版输入与计算

- **目的**　在后台计算旧版约束下的几何变更，避免过期结果污染会话。
- **前置**　T2 文档和 T4 组几何。[选型门槛](../MIGRATION_PLAN.md#3-模块迁移与依赖选型) 是全图布局的依赖前置，选区算法可并行实现。
- **文件**　修改 `crates/canvas/src/layout.rs`、`crates/canvas/Cargo.toml` 和 `Cargo.lock`。创建 `crates/canvas/tests/layout.rs` 及 `crates/canvas/tests/fixtures/legacy-layout.json`。
- **接口**　实现规格的 `ArrangeScope`、`CanvasDocument::arrangement_input`、`ArrangementInput::compute` 和 `Arrangement`。`Arrangement` 保存根节点位置、受影响组及其直接子节点的位置、受影响组尺寸，不保存整份文档。提供内部 `Arrangement::into_edit(self, document: &CanvasDocument) -> Result<Edit, CanvasError>`，供 T5 将计算产物提交为一条编辑。
- **步骤**　1. 读 `master:apps/web/src/pages/workspace/panels/canvas/arrangeCanvas.ts`、`arrangeSelection.ts`、`selectionNodes.ts` 的 `fitGroupBounds`。先用手写几何夹具，并在临时目录安装 `@dagrejs/dagre`，运行旧 `arrangeCanvas.ts` 的同一算法生成布局结果；生成脚本和临时依赖不提交，真实旧文件由项目负责人后续提供后替换。2. 在 `layout.rs` 从文档、测量和可用空间建立独立输入，先验证位置、测量、可移动性与相关父关系；`measured` 覆盖规格要求的根、可见组和受影响组直接子节点，缺少返回 `MissingDimensions`。选区按规格的三种模式和贴合算法实现，组和直接子节点的位置变更全部进入 `Arrangement`。3. 核对 `rust-sugiyama` 在三平台的构建与尺寸回调；使用 `from_vertices_and_edges` 提供尺寸和连通分量，`layout.rs` 内部按源文档顺序排序分量并分行，不直接增加 `petgraph` 依赖。达到约束后再锁定对应依赖；未达到时按规格的替代流程处理。对全图投影根边、稳定遍历分量、布局后分行，使用规格的间距和原点。4. 在 `layout.rs` 返回完整位置变更及受影响组尺寸；后台计算完成记录 `debug` 固定消息 `canvas arrangement completed`，复用 span，仅含 `count`、`duration_ms`。`app` 在会话替换、请求取消或修订变化时弃用结果。T8 未完成时 T5 先接入非 `Arrange` 命令。
- **注意**　验收比较几何约束，允许逐点坐标不同。视口适配由 `ui` 计算并单独保存。失败由调用方处理，i18n 见 T1。
- **测试**　在 `crates/canvas/tests/layout.rs` 添加 `layout_preserves_rank_and_component_rules`、`selection_layout_preserves_parent_links_and_group_bounds`、`layout_refuses_missing_dimensions_or_immovable_nodes`、`layout_fixture_is_usable`，以及 T5 合并时启用 `stale_layout_cannot_be_applied`。
- **完成条件**　布局库符合门槛，`cargo test -p canvas --test layout` 的计算用例通过，`cargo build -p canvas` 成功。过期提交用例在 T5 接入后验证。记录三平台结果及实际锁定依赖。

### T9 依赖与交付验收

- **目的**　确认所有已实现能力可构建、可验证，首条保存路径仍兼容旧项目。
- **前置**　T1 到 T8。
- **文件**　无。若有错误，交回对应文件负责人修正。
- **接口**　无新增。逐项核对公开签名与错误码。
- **步骤**　1. 运行 §7 检查测试和依赖边。2. 用同一设备和项目数据记录旧版及原生版的 2k／5k 节点解析、移动、撤销耗时与内存；真实旧数据未提供时先记录合成数据结果并标注差距。3. 与 `app` 核对打开、编辑、撤销、保存、重开，以及过期快照、冲突、过期排版和取消路径。
- **注意**　性能门槛以基线为依据。测试无真实用户数据。无新增日志或 i18n。
- **测试**　全量运行模块测试，并对照 `app` 保存链路的临时目录集成测试。
- **完成条件**　§7 通过并记录现场结果，明确注明未验收平台和适用原因。

## 7. 最终验收

- `cargo fmt --check`、`cargo build -p canvas`、`cargo clippy -p canvas --all-targets -- --deny warnings`、`cargo test -p canvas` 成功。
- `cargo metadata --locked --no-deps --format-version 1` 的 `canvas` 包仅有 `logging`、`types` 两个工作区依赖。
- 规格中的公开签名、错误码、旧格式、结构和历史、几何、剪贴板、复制、查询和失败路径都有对应测试。合成旧格式和布局结果先与 `master` 算法对照通过；真实脱敏夹具提供后替换并重跑。
- 应用层通过临时目录验证首条保存路径、冲突、并发编辑和布局取消；画布同步操作无需任务事件。
- 记录三平台构建和性能基线，注明未测目标。项目可离线编辑与保存，业务画布测试无真实用户数据。
- 完成 [迁移规则的独立交付验收](../AGENTS.md#definition-of-done-independent-delivery)，检查剩余缺口与模块边界。

## 8. 未决项与已知缺口

- `master` 不提交项目数据。T2 与 T8 先提交合成夹具和 Dagre 生成的几何结果；真实旧应用脱敏文件由项目负责人提供后替换，并重跑对应验收。
- 全图布局底层依赖的选择以三平台和旧图约束验收为准，见 [规格待定问题](../modules/canvas.md#待定问题)。`rust-sugiyama` 只提供统一的 `vertex_spacing`，不能分别表达 `nodesep`、`ranksep` 和 `edgesep`；排版验收按层级、间距下限和无重叠比较，不比逐点坐标。
- `FinishGroupDrag` 不重排整份节点列表，文档顺序保持编辑前；`app` 和 `ui` 按 `parentNode` 构造层级。若界面依赖旧版扁平顺序，需要补充重排编辑。
- `serde_json` 的 `arbitrary_precision` 未启用，因为特性统一会把 `types::AppError` 等全工作区 `to_value` 数字改成私有数字对象；异常大数或特殊数字字面量按默认表示归一化。
- `workspace` 和 `app` 尚未交付，T9 的保存链路、磁盘冲突、取消等待和临时项目集成验收未运行；由对应模块完成后补跑。
- GPUI 操作和测量、真实剪贴板令牌、磁盘冲突与取消等待由 `app` 或 `ui` 联调覆盖。
