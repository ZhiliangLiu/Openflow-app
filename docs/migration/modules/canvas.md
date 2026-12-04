# `canvas`

> 状态：契约草案　优先级：P0　负责 agent：未分配　类型：业务 crate　位置：`crates/canvas/`

## 职责

画布的**文档模型与全部编辑语义**，不含渲染、不含磁盘 IO。输入输出都是字节或值。

- **文档模型**：节点、连线、分组（父子关系）、视口；节点的类型相关数据作为不透明 JSON 保存。
- **旧格式读写**：解析与序列化 `openflowCanvas` 文件，保证旧数据原样往返。
- **编辑命令**：增删节点与连线、移动、重命名、分组与解组、复制粘贴、拖放导入，全部表示为数据命令，UI、快捷键和 Agent 工具走同一入口。
- **撤销与重做**：命令级历史，上限 100 步，只记录画布结构。
- **自动排版**：分层排版，按连通分量分行排布。
- **查询**：给 Agent 与搜索用的只读视图（摘要、分页、截断标记）。
- **校验**：保存与载入时的结构校验，与旧版同一规则。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。画布视图由 [ui](ui.md) 迁移。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/web/src/pages/workspace/canvasFile.ts` | `isCanvasFile`：读文件头 4096 字节，匹配根对象首字段 `"openflowCanvas": true`，否则完整解析；`getCanvasAssetDirectories`：计算可清理的素材目录 | 识别规则（首字段快速路径加完整解析兜底）；素材目录清理的保守策略：只清理节点自己的目录，不把引用路径当目录归属，避免误删 `assets/generated` 等共享目录；只为可安全转换为单个路径段的节点 ID 计算目录 | axios 错误处理 |
| `apps/web/src/pages/workspace/panels/canvas/canvasFiles.ts` | 读取全部画布：校验 `openflowCanvas === true`、`nodes`/`edges` 为数组、`viewport.x/y/zoom` 有限且 `zoom > 0`、节点 ID 非空且不含 `\ / \0`、不是 `.` 与 `..`、节点 ID 唯一、连线两端都存在；`remapNodeReferences`：复制节点后删除 `data.mediaTask`，并重映射 `data.referenceOrder` 与 `data.promptModel` 里自定义标签的 `data-reference-id`（URL 编码的 `[节点ID, 输出ID]`）；`readCanvasFiles` 扫描跳过 `assets`，`findRemainingCanvas` 还跳过 `.agent` | 兼容校验、引用重映射、画布复制时重映射节点所属素材，扫描与最后画布保护沿用各自的目录范围 | 通过 HTTP 读文件 |
| `apps/web/src/pages/workspace/panels/canvas/useCanvasHistory.ts` | 撤销：最多 100 步（保存 101 个快照），快照只含节点与连线的结构字段和 `data.label`，剔除运行时字段；相同快照不重复入栈；撤销与重做期间、分组操作期间不记录；删除后恢复靠对象引用保留节点内容 | 100 步上限；"只撤销结构、不撤销节点内部内容与生成结果"的语义；去重 | Vue Flow 的运行时字段名 |
| `apps/web/src/pages/workspace/panels/canvas/selectionNodes.ts`、`apps/web/src/pages/workspace/panels/canvas/selectionConnections.ts` | 选择树（含分组子节点）、选区内外连线 | 选择扩展到分组子节点；选区连线计算 | 无 |
| `apps/web/src/pages/workspace/panels/canvas/nodeClipboard.ts`、`apps/web/src/pages/workspace/panels/canvas/index.vue`、`packages/nodeScaffold/src/values.ts` | `copyNodesToClipboard`、`readClipboardNodes`、`pasteClipboardNode`、`isNodeOutput` | 令牌格式和仅最近一份快照，选区与内部连线，粘贴重映射 ID。相对媒体输出限制跨项目。 | 浏览器 IndexedDB 和事件 API |
| `packages/nodes/textNode/src/index.vue` | 节点复制钩子，导出 `textSnapshot` 并清除 `textPath` | 正文随快照内嵌，避免在目标项目打开旧项目路径。 | Vue 节点生命周期 |
| `apps/web/src/pages/workspace/panels/canvas/canvasDrop.ts`、`apps/web/src/pages/workspace/panels/canvas/canvasQueries.ts` | 拖放生成节点；Agent 读取视图：节点摘要、连线摘要、值的分页（`textOffset/textLimit/valueOffset/valueLimit`）、被截断处的 `omitted` 标记（路径、原因、总数、下一偏移） | 摘要字段；分页与截断标记的形状（Agent 依赖它) | 无 |
| `apps/web/src/pages/workspace/panels/canvas/arrangeCanvas.ts`、`apps/web/src/pages/workspace/panels/canvas/arrangeSelection.ts` | `arrangeCanvas`：顶层节点参与；要求节点尺寸已测量；`rankdir: LR`、对齐顶部；`nodesep = clamp(中位高度/4, 96, 160)`、`ranksep = clamp(中位宽度/2, 160, 320)`、`edgesep = 32`、分量间距 `max(nodesep, ranksep) * 1.5`；按连通分量独立排版后分行排布，行宽取"最宽分量与 `sqrt(总面积 × 宽高比)` 的较大值"，宽高比取视口比例并限制在 0.75 到 2；以原最小坐标为原点；不可拖动的节点报错；分组内的节点跟随其根节点。`arrangeSelection` 分横向、纵向、网格，使用测量尺寸和 80 px 间距 | 对齐、间距、连通分量分行与选区整理（排版结果要与旧版接近）；返回快照用于撤销 | `@dagrejs/dagre`（用 Rust 排版库，见下文） |
| `apps/web/src/lib/canvasLayouts.ts`、`apps/web/src/lib/canvasShortcuts.ts` | 界面布局模式与快捷键 | — | 全部属于 `ui`（本模块不处理） |
| `packages/nodeShared/src/groupNodeModels.ts` | 按供应商给模型分组 | 无 | 属于 `ui` / `providers` |
| `patches/vueFlowCore.patch`、`patches/vueFlowMinimap.patch` | Vue Flow 本地补丁 | 读补丁了解被修正的行为（拖动、选择、小地图） | 补丁本身 |
| `packages/tools/canvas/src/index.ts`、`packages/tools/canvas/src/runtime.ts`；`apps/web/src/pages/workspace/panels/canvas/useCanvasTools.ts`；`apps/server/src/agent/bridge/canvas.ts` | Agent 画布工具：`getCanvas`、`findCanvasNodes`、`getCanvasNodes`、`getCanvasEdges`、`getNodeTools`、`addNode`、`deleteNodes`、`moveNodes`、`renameNodes`、`connectNodes`、`deleteEdges`、`selectNodes`、`arrangeCanvas`、`fitCanvas`、`addCanvas`、`switchCanvas`、`renameCanvas`、`nodeTools`；带 `canvasId` 时可操作后台画布；读操作并行、写操作按序；画布增删切换为顺序执行 | 操作集合与参数语义，映射为 `CanvasCommand` 与查询 | 经 HTTP 桥回传，改为 `app` 里的端口 |

画布文件由 `workspace` 读写，节点的内部数据（`data`）由各节点类型解释，本模块只保留，不解释。

## 边界（不做什么）

- **不做磁盘 IO**：保存与载入的字节经 `app` 在 `workspace` 之间传递。
- **不解释节点内部数据**：`data` 是不透明 JSON；个别需要理解的字段（`referenceOrder`、`promptModel` 中的引用、`mediaTask`、指向 `assets/` 的路径）通过窄接口处理，见契约。
- **不渲染**：位置、尺寸和视口是数据；命中检测、绘制由 `node-graph` 与 `ui` 负责。节点测量的尺寸由 `ui` 回填。
- **不决定媒体生成**：`mediaTask` 只是被保留或清除的字段。
- **不依赖其他业务 crate**。工作区路径用字符串表示，不依赖 `workspace`。
- 快捷键、界面布局模式、选择工具模式属于 `ui` 的设置。

## 允许的依赖

内部：`types`、`logging`。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| 序列化 | `serde`、`serde_json`（开启 `preserve_order`、`raw_value` 视需要） | 保留未知字段及不透明对象中的键序 |
| 图结构 | `petgraph` | 连通分量、环检测、拓扑关系 |
| 分层排版 | `rust-sugiyama`（阶段 0 验证） | 尺寸回调已核对。阶段 0 实测 Dagre 的对齐、间距与连通分量分行 |
| 稳定 ID | `uuid` | 新节点与连线 ID |
| 错误 | `thiserror` | 类型化错误 |

`petgraph` 与排版库只在内部使用，不进入公开契约。依赖规则见 [`../AGENTS.md`](../AGENTS.md)。

## 设计

### 文档模型

```
CanvasDocument { nodes, edges, viewport, extra }
Node { id, type, position, parent?, dimensions?, label?, data, extra }
Edge { id, source, target, source_handle?, target_handle?, extra }
Viewport { x, y, zoom }
```

- 每个结构保留 `extra: Map<String, Value>`（`#[serde(flatten)]`），Vue Flow 与插件写入的其他字段原样保留。
- 保留 `data` 与 `extra` 中的键序。序列化时把 `openflowCanvas: true` 放在根对象首字段，供文件头快速识别。
- `NodeId` 包装旧的原始字符串，既有 ID 保持大小写和字符。载入条件仅为非空、不含 `/`、反斜杠或 NUL、值不为 `.` 或 `..`、在画布内唯一。合法旧 ID 可能含冒号、结尾点或 Windows 保留名。
- 分组：子节点用 `parent` 指向分组节点；子节点位置相对父节点。

### 命令与撤销

编辑只通过 `CanvasCommand` 发生。`apply` 返回 `CanvasChange`（变化的节点与连线、是否改变结构），同时把逆命令记入历史。

- 历史上限 100 步。只记录结构：节点集合、连线集合、位置、父子关系、`label`；不记录节点内部内容与生成结果。
- 连续的同类命令（拖动、缩放）合并为一步；`batch` 命令把多个命令作为一步。
- 撤销后执行新的结构命令清除重做栈。恢复已删除节点时使用历史保留的节点内容。
- 命令失败保留原文档和历史。任何实际持久化变动都递增会话的编辑修订号，包括撤销、重做和不入结构历史的节点数据修改。相同快照的空操作不增加修订。

### 校验

画布读写校验根标记、数组、有限视口与正缩放、合法且唯一的节点 ID，以及已有的连线端点。格式失败返回原因码，保留原件。打开或常规保存保留旧坐标、端口和父子关系。只有显式排版命令更新排版坐标。

`is_canvas_header` 对前 4096 字节做快速候选识别。首字段是 `"openflowCanvas": true` 时命中候选。其他字段顺序需确认完整根对象上的标记，嵌套标记无效。候选可能仍有格式错误。最后画布保护由 [app](app.md#项目文件操作) 通过完整解析确认可打开的画布。

### 排版

优先试用 `rust-sugiyama`，其 `from_graph` 已提供节点宽高回调和分量结果。先将分组连线投影到根节点，再送入待测布局器，子节点保持相对坐标。用旧版固定图例比较从左到右的层级、顶部对齐、按中位节点尺寸计算的间距、分量分行及非重叠，记录接受的容差。布局输入缺失有效尺寸时返回 `MissingDimensions`。输出位置和视口建议按一次结构命令提交，支持撤销。阶段 0 比较条件见 [迁移计划 §3](../MIGRATION_PLAN.md#3-模块迁移与依赖选型) 与 [rust-sugiyama 尺寸回调](https://docs.rs/rust-sugiyama/latest/rust_sugiyama/fn.from_graph.html)。

### 引用与素材

- 素材路径单独校验。只有通过 `workspace` 单段路径规则的 ID 可用于生成 `assets/<节点 ID>`。ID 合法但无法作为目录名时仍可读取、编辑和保存画布。依赖该目录的操作返回类型化路径错误，已有不透明引用原样保留。
- 复制画布时保留原有素材归属策略。已识别的自有目录复制到新节点命名空间并更新路径，公共目录引用保留。`app` 负责校验源和目标并通过 `workspace` 完成 IO。复制与粘贴都清除 `mediaTask`，按新 ID 重写 `referenceOrder` 及 `promptModel` 自定义标签中的 `data-reference-id`。无映射的引用和值原样保留。
- 只将被移除节点的合法自有目录列为清理候选。大小写保守去重，当前文档、同项目其他画布及撤销历史中的保留节点和素材引用都排除在候选之外。由 `app` 收集保留节点、验证候选路径并取得删除确认，再交给 `workspace` 执行。扫描不完整时跳过清理。

### 剪贴板

- 旧系统剪贴板的 `openflow:paste-node:<uuid>`（小写十六进制 UUID）仅指向本地最新快照。旧快照由 WebView 在 IndexedDB 的 `openflow.nodeClipboard` 中保存，可为旧 `node` 或 `nodes` / `edges` 形状。原生版保留令牌语法，由 `app` 保存当前进程最新快照和源项目身份。找不到匹配快照的令牌提示重新复制。WebView 留下的令牌和原生应用重启前的令牌都属于此情况。真正的普通文本及媒体仍走内容导入。
- 同项目跨画布粘贴允许保留经过路径安全规则的相对素材引用，批量分配新节点和连线 ID，重映射父子关系及内部连线，保持子节点相对位置。跨项目时，无工作区文件引用的快照允许粘贴。旧版识别 `data.outputs` 中有效媒体项的相对 URL（无协议头且非 `//`）。原生版也检查仍指向工作区的已知正文路径。旧版可把正文转换成 `textSnapshot` 内嵌后复制，原生宿主保持这一行为。含相对引用的跨项目快照返回 `ClipboardProjectMismatch`，文件保持原处。文件授权仍以当前项目的已打开根目录为准。

## 契约（Contracts）

状态：**草案，未冻结**。旧版读写、复制与排版规则已从源码核对。原生实现与性能待验收。

### 对外提供

```rust
pub struct CanvasDocument { }
impl CanvasDocument {
    pub fn new() -> Self;
    pub fn parse(bytes: &[u8]) -> Result<Self, CanvasError>;
    pub fn to_bytes(&self) -> Result<Vec<u8>, CanvasError>;
    pub fn nodes(&self) -> &[Node];
    pub fn edges(&self) -> &[Edge];
    pub fn viewport(&self) -> Viewport;
    pub fn node(&self, id: &NodeId) -> Option<&Node>;
    pub fn validate(&self) -> Result<(), CanvasError>;
}

pub fn is_canvas_header(prefix: &[u8], file_is_complete: bool) -> CanvasHeader;

#[non_exhaustive]
pub enum CanvasHeader {
    Candidate,
    NeedsFullDocument,
    NotCanvas,
}

pub struct NodeId(String);
pub struct EdgeId(String);

pub struct Node { }
pub struct Edge { }
pub struct Viewport { pub x: f64, pub y: f64, pub zoom: f64 }

pub struct CanvasSession { }
impl CanvasSession {
    pub fn open(document: CanvasDocument) -> Self;
    pub fn apply(&mut self, command: CanvasCommand) -> Result<CanvasChange, CanvasError>;
    pub fn undo(&mut self) -> Option<CanvasChange>;
    pub fn redo(&mut self) -> Option<CanvasChange>;
    pub fn can_undo(&self) -> bool;
    pub fn can_redo(&self) -> bool;
    pub fn document(&self) -> &CanvasDocument;
    pub fn query(&self, request: CanvasQuery) -> Result<CanvasQueryResult, CanvasError>;
    pub fn edit_revision(&self) -> u64;
    pub fn is_modified(&self) -> bool;
    pub fn mark_saved(&mut self, edit_revision: u64);
}

#[non_exhaustive]
pub enum CanvasCommand {
    AddNode { id: Option<NodeId>, node_type: String, position: Point, data: serde_json::Value, label: Option<String>, parent: Option<NodeId> },
    DeleteNodes { ids: Vec<NodeId> },
    MoveNodes { moves: Vec<(NodeId, Point)> },
    ResizeNodes { sizes: Vec<(NodeId, Size)> },
    RenameNodes { renames: Vec<(NodeId, String)> },
    UpdateNodeData { id: NodeId, data: serde_json::Value },
    Connect { connections: Vec<NewConnection> },
    DeleteEdges { ids: Vec<EdgeId> },
    Group { ids: Vec<NodeId> },
    Ungroup { ids: Vec<NodeId> },
    Paste { payload: ClipboardPayload, at: Point },
    SetViewport { viewport: Viewport },
    Arrange { scope: ArrangeScope, measured: Vec<(NodeId, Size)> },
    Batch { commands: Vec<CanvasCommand> },
}

pub struct CanvasChange { pub added: Vec<NodeId>, pub removed: Vec<NodeId>, pub changed: Vec<NodeId>, pub edges_changed: bool, pub viewport_changed: bool }

pub struct ClipboardPayload { }
impl ClipboardPayload {
    pub fn copy(document: &CanvasDocument, selection: &[NodeId]) -> Result<Self, CanvasError>;
    pub fn has_workspace_references(&self) -> bool;
}

#[non_exhaustive]
pub enum CanvasQuery { Overview, Nodes { ids: Vec<NodeId>, options: ValueOptions }, FindNodes { filter: NodeFilter, cursor: Option<String>, limit: u32 }, Edges { ids: Vec<EdgeId> } }

pub fn removable_asset_directories(removed: &[NodeId], retained: &[Node]) -> Vec<String>;
```

- 候选文件经 `CanvasDocument::parse` 验证后才可打开。
- `CanvasSession::mark_saved` 接受同一会话已发布快照的编辑修订号。若当前编辑修订号更高，该会话仍是未保存状态。磁盘内容修订号由 [workspace](workspace.md) 提供。
- `ClipboardPayload::copy` 校验选区的节点与内部连线并保留可复制配置。令牌分配和源项目比较由 [app](app.md#项目文件操作) 完成。
- `AddNode` 不传 `id` 时由本模块生成；传入的 ID 必须通过校验且不冲突。
- `UpdateNodeData` 是节点内部数据的唯一写入口，整体替换 `data`，变更计入保存修订号。节点内部内容不进入结构历史。
- `Arrange` 的 `measured` 由 `ui` 提供，是排版的输入。
- 公开类型 `#[non_exhaustive]`，字段私有并提供访问器，按根 `AGENTS.md` 的规则。

### 需要的端口

无。画布工具的注册由 `app` 完成：`app` 把 Agent 工具调用转换为 `CanvasCommand` 或 `CanvasQuery`，调用 `CanvasSession`，把结果回给 `agent`。

### 事件与错误

`CanvasError`（`#[non_exhaustive]`，稳定码）：

| 变体 | 稳定码 | 含义 |
|---|---|---|
| `NotCanvas` | `canvas.not_canvas` | 缺少 `openflowCanvas: true` |
| `InvalidDocument` | `canvas.invalid_document` | 结构校验失败，携带原因码（视口、数组、字段类型） |
| `InvalidNodeId` | `canvas.invalid_node_id` | ID 为空、含斜杠、反斜杠或 NUL、是 `.` 或 `..`、重复 |
| `DanglingEdge` | `canvas.dangling_edge` | 连线端点不存在 |
| `NodeNotFound` | `canvas.node_not_found` | 命令引用的节点不存在 |
| `NotMovable` | `canvas.not_movable` | 节点禁止移动 |
| `MissingDimensions` | `canvas.missing_dimensions` | 排版缺少尺寸 |
| `Json` | `canvas.json` | JSON 解析或序列化失败 |
| `ClipboardInvalid` | `canvas.clipboard_invalid` | 剪贴板快照内容无效 |

剪贴板令牌过期和项目不匹配由 `app` 返回可本地化的错误。素材路径错误保留 `workspace` 的稳定码。

`CanvasChange` 是同步返回值，不是事件流；`ui` 在命令之后刷新。无长任务，无取消与进度。

### 数据格式

旧画布文件（JSON，`.json`，位于项目任意目录，`assets/` 与 `.agent/` 目录除外）：

```json
{ "openflowCanvas": true, "nodes": [], "edges": [], "viewport": { "x": 0, "y": 0, "zoom": 1 } }
```

- 节点与连线的字段是 Vue Flow 的序列化形状；本模块认识 `id`、`type`、`position`、`parentNode`、`data.label`、`source`、`target`、`sourceHandle`、`targetHandle`，其余全部放进 `extra` 或 `data` 原样保留。具体字段名需在迁移前用真实样本核对（见待定问题）。
- 往返要求：读后写回，节点与连线的 ID、端口、分组坐标、素材相对路径、未知字段和值均保留。已知根键顺序和空白可由序列化器统一。未经编辑的会话不触发自动保存。
- 目录筛选与文件头识别只生成候选列表，成功解析的文档才计入最后画布保护。

### 并发与线程

`CanvasSession` 不是线程安全的共享对象：由 `app` 持有，在单线程里串行调用（独立于 GPUI 的任务）。命令是同步的，常规命令在毫秒内完成；排版与大文档解析可能较慢，`app` 应在后台线程上执行 `parse` 与排版的纯函数部分，再把结果交给会话。`CanvasDocument` 与命令类型 `Send + Sync`。

### 稳定性

命令与查询枚举会随节点能力增加而新增变体，均为 `#[non_exhaustive]`。文件格式不变。

## 对其他模块的要求

- `ui` 把每次用户操作转换成命令，不直接改文档；撤销与重做调用会话方法，不自己维护历史。
- 保存：`ui` 触发，`app` 调 `to_bytes`，`workspace` 原子写；保存成功后 `mark_saved(edit_revision)`，失败则保持"已修改"。
- Agent 工具通过 `app` 注册的端口转换为命令；读取操作用 `CanvasQuery`，返回摘要与截断标记，避免把大文本整块给模型。
- 节点类型插件改动节点数据只能通过 `UpdateNodeData`。

## 验收与测试

以下集成验收待实现。运行 `cargo test -p canvas`，使用由 `master` 版本生成的脱敏画布样本和固定布局输入。仓库未跟踪用户项目文件。

- **旧数据往返**：`tests/fixtures/` 中至少一份来自 master 的真实画布（含分组、多种节点、连线端口、`referenceOrder`、`promptModel`、`mediaTask`，已脱敏），读后写回字节级或语义级相同（用 `insta` 固定）。
- **校验**：视口缺失或缩放为零、节点 ID 重复或含旧版拒绝字符、连线端点缺失、根标记缺失各有用例。单独验证合法旧 ID 含冒号、设备名或结尾点时往返成功，素材路径转换受限。
- **文件头识别**：首字段快速路径、其他字段顺序的兜底、头部被截断、非 JSON、嵌套的 `openflowCanvas` 不误判。
- **命令**：每个命令的成功与失败；失败不改文档；批量命令原子。
- **撤销重做**：100 步上限；合并拖动；撤销后新命令清除重做栈；删除后恢复节点内容完整；只撤销结构。
- **复制粘贴**：同画布和跨画布粘贴重映射 ID、父子和内部连线，保留不透明数据，清除 `mediaTask` 并重写节点引用。令牌过期、跨项目无引用可粘贴、含相对媒体或正文引用拒绝在 [app](app.md#验收与测试) 验收。
- **排版**：固定输入的快照测试；与 master 对同一图的结果比较（允许数值容差，要求相对顺序与分行一致）；缺少尺寸报错；分组内节点跟随根节点；不可拖动节点报错。
- **查询**：分页与截断标记形状与旧版一致；大文本被截断且给出下一偏移。
- **素材目录清理候选**：共享目录不被列为候选，其他画布和撤销记录中仍被引用的目录保留。
- **性能**：5000 节点文档的 `parse`、`apply(MoveNodes)`、`undo` 的耗时预算（见 `MIGRATION_PLAN.md` §1 的画布指标）。
- **日志**：命令应用在 `debug`，校验失败在 `warn`（含原因码，不含节点内容）；没有节点数据出现在 `info` 及以上。

## 待定问题

- **排版库选用条件**：以有异构节点尺寸、跨组连线和多个连通分量的旧例验证对齐、间距及分行。先评估 `rust-sugiyama`，若适配后仍不符合验收，再比较现有 Dagre 移植。由项目所有者确认容差并冻结。
- **节点与连线的确切字段**：用真实样本整理成格式说明（`MIGRATION_PLAN.md` §4 已列为待办），尤其是 `dimensions`、`label`、`parentNode`、`extent`、`style` 等 Vue Flow 字段哪些由 master 写入。
- **命令与插件**：节点类型是否需要在 `canvas` 里注册（决定 `AddNode` 如何校验 `node_type` 与初始数据），还是完全不校验。建议不校验，由 `app` 与 `plugins` 决定可用类型。
- **合并拖动的粒度**：以时间窗口还是"按住到松开"为一步。建议后者，由 `ui` 发出 `Batch` 或开始/结束标记。
