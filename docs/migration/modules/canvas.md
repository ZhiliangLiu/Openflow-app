# `canvas`

> 状态：契约草案　优先级：P1　负责 agent：未分配　类型：业务 crate　位置：`crates/canvas/`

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

路径相对仓库根目录，用 `git show master:<路径>` 查看。画布的渲染部分（`panels/canvas/index.vue`、`canvasHost.vue`、`components/`）属于 `ui`，不在此列。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/web/src/pages/workspace/canvasFile.ts` | `isCanvasFile`：读文件头 4096 字节，匹配根对象首字段 `"openflowCanvas": true`，否则完整解析；`getCanvasAssetDirectories`：计算可清理的素材目录 | 识别规则（首字段快速路径加完整解析兜底）；素材目录清理的保守策略：只清理节点自己的目录，不把引用路径当目录归属，避免误删 `assets/generated` 等共享目录；节点 ID 合法性（无 `<>:"/\|?*`、控制字符、结尾空格点、Windows 保留名） | axios 错误处理 |
| `.../panels/canvas/canvasFiles.ts` | 读取全部画布：校验 `openflowCanvas === true`、`nodes`/`edges` 为数组、`viewport.x/y/zoom` 有限且 `zoom > 0`、节点 ID 非空且不含 `\ / \0`、不是 `.` 与 `..`、节点 ID 唯一、连线两端都存在；`remapNodeReferences`：复制节点后删除 `data.mediaTask`，并重映射 `data.referenceOrder` 与 `data.promptModel` 里自定义标签的 `data-reference-id`（URL 编码的 `[节点ID, 输出ID]`）；扫描目录跳过 `assets` 与 `.agent` | 全部校验规则与错误；引用重映射；复制不继承供应商任务身份 | 通过 HTTP 读文件 |
| `.../panels/canvas/useCanvasHistory.ts` | 撤销：最多 100 步（保存 101 个快照），快照只含节点与连线的结构字段和 `data.label`，剔除运行时字段；相同快照不重复入栈；撤销与重做期间、分组操作期间不记录；删除后恢复靠对象引用保留节点内容 | 100 步上限；"只撤销结构、不撤销节点内部内容与生成结果"的语义；去重 | Vue Flow 的运行时字段名 |
| `.../panels/canvas/selectionNodes.ts`、`selectionConnections.ts` | 选择树（含分组子节点）、选区内外连线 | 选择扩展到分组子节点；选区连线计算 | 无 |
| `.../panels/canvas/nodeClipboard.ts` | 剪贴板格式：命令串 `openflow:paste-node:<uuid>` 加条目 `{command, directory, node?, nodes?, edges?}`；跨工作区粘贴 | 命令串格式；选区与内部连线一起复制；跨画布粘贴重映射 ID | 浏览器剪贴板 API |
| `.../panels/canvas/canvasDrop.ts`、`canvasQueries.ts` | 拖放生成节点；Agent 读取视图：节点摘要、连线摘要、值的分页（`textOffset/textLimit/valueOffset/valueLimit`）、被截断处的 `omitted` 标记（路径、原因、总数、下一偏移） | 摘要字段；分页与截断标记的形状（Agent 依赖它) | 无 |
| `.../panels/canvas/arrangeCanvas.ts`、`arrangeSelection.ts` | 排版：不含父节点的顶层节点参与；要求节点尺寸已测量；`rankdir: LR`、对齐顶部；`nodesep = clamp(中位高度/4, 96, 160)`、`ranksep = clamp(中位宽度/2, 160, 320)`、`edgesep = 32`、分量间距 `max(nodesep, ranksep) * 1.5`；按连通分量独立排版后分行排布，行宽取"最宽分量与 `sqrt(总面积 × 宽高比)` 的较大值"，宽高比取视口比例并限制在 0.75 到 2；以原最小坐标为原点；不可拖动的节点报错；分组内的节点跟随其根节点 | 全部参数与分行算法（排版结果要与旧版接近）；返回快照用于撤销 | `@dagrejs/dagre`（用 Rust 排版库，见待定问题） |
| `apps/web/src/lib/canvasLayouts.ts`、`canvasShortcuts.ts` | 界面布局模式与快捷键 | — | 全部属于 `ui`（本模块不处理） |
| `packages/nodeShared/src/groupNodeModels.ts` | 按供应商给模型分组 | 无 | 属于 `ui` / `providers` |
| `patches/vueFlowCore.patch`、`vueFlowMinimap.patch` | Vue Flow 本地补丁 | 读补丁了解被修正的行为（拖动、选择、小地图） | 补丁本身 |
| `packages/tools/canvas/src/index.ts`、`runtime.ts`；`apps/web/src/pages/workspace/panels/canvas/useCanvasTools.ts`；`apps/server/src/agent/bridge/canvas.ts` | Agent 画布工具：`getCanvas`、`findCanvasNodes`、`getCanvasNodes`、`getCanvasEdges`、`getNodeTools`、`addNode`、`deleteNodes`、`moveNodes`、`renameNodes`、`connectNodes`、`deleteEdges`、`selectNodes`、`arrangeCanvas`、`fitCanvas`、`addCanvas`、`switchCanvas`、`renameCanvas`、`nodeTools`；带 `canvasId` 时可操作后台画布；读操作并行、写操作按序；画布增删切换为顺序执行 | 操作集合与参数语义，映射为 `CanvasCommand` 与查询 | 经 HTTP 桥回传，改为 `app` 里的端口 |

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
| 序列化 | `serde`、`serde_json`（开启 `preserve_order`、`raw_value` 视需要） | 键序保留，减少保存时的无谓差异；未知字段保留 |
| 图结构 | `petgraph` | 连通分量、环检测、拓扑关系 |
| 分层排版 | `rust-sugiyama`（阶段 0 验证） | 不支持节点尺寸或分组时评估自研 Dagre 移植 |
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
- `data` 与 `extra` 的键序保持；`openflowCanvas: true` 序列化时写在根对象第一个字段，以便 `isCanvasFile` 的快速路径继续成立。
- 节点 ID 是字符串，不是新类型 UUID：旧数据里是任意合法字符串。ID 是素材目录名，因此校验规则同 `workspace` 的路径片段规则。
- 分组：子节点用 `parent` 指向分组节点；子节点位置相对父节点。

### 命令与撤销

编辑只通过 `CanvasCommand` 发生。`apply` 返回 `CanvasChange`（变化的节点与连线、是否改变结构），同时把逆命令记入历史。

- 历史上限 100 步。只记录结构：节点集合、连线集合、位置、父子关系、`label`；不记录节点内部内容与生成结果。
- 连续的同类命令（拖动、缩放）合并为一步；`batch` 命令把多个命令作为一步。
- 撤销期间的新命令清除重做栈。
- 命令失败不改变文档，也不入历史。

### 校验

载入与保存都执行同一校验（见 master 参考）：根标记、数组类型、视口有限且缩放为正、节点 ID 合法且唯一、连线端点存在。载入错误是类型化错误并指出原因，不 panic，也不静默修复。

### 排版

按 master 的参数与分行算法实现。输入需要已测量尺寸，缺失返回 `MissingDimensions`。算法是纯函数：节点尺寸与连线进、位置出，不修改文档；`apply` 把结果作为一条 `batch` 命令，可撤销，并返回新视口建议。

### 引用与素材

- 复制节点时：清除 `mediaTask`；按 ID 映射重写 `referenceOrder` 与自定义标签里的引用；新节点获得新 ID，素材路径是否复制由 `app` 处理（`canvas` 只报告需要复制的相对路径）。
- 素材目录清理候选：给定节点集合，返回可删除的 `assets/<节点 ID>` 目录，规则同 master（保守）；删除本身由 `workspace` 执行并需要用户确认。

## 契约（Contracts）

状态：**草案，未冻结**。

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
    pub fn revision(&self) -> u64;
    pub fn is_modified(&self) -> bool;
    pub fn mark_saved(&mut self, revision: u64);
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
    pub fn copy(document: &CanvasDocument, selection: &[NodeId]) -> Self;
    pub fn to_text(&self) -> String;
    pub fn from_text(text: &str) -> Option<Self>;
    pub fn asset_paths(&self) -> Vec<String>;
}

#[non_exhaustive]
pub enum CanvasQuery { Overview, Nodes { ids: Vec<NodeId>, options: ValueOptions }, FindNodes { filter: NodeFilter, cursor: Option<String>, limit: u32 }, Edges { ids: Vec<EdgeId> } }

pub fn removable_asset_directories(document: &CanvasDocument, removed: &[NodeId]) -> Vec<String>;
```

- `AddNode` 不传 `id` 时由本模块生成；传入的 ID 必须通过校验且不冲突。
- `UpdateNodeData` 是节点内部数据的唯一写入口，整体替换 `data`；它入历史的方式见待定问题（默认不入结构历史）。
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
| `InvalidNodeId` | `canvas.invalid_node_id` | ID 为空、含非法字符、是 `.` 或 `..`、重复 |
| `DanglingEdge` | `canvas.dangling_edge` | 连线端点不存在 |
| `NodeNotFound` | `canvas.node_not_found` | 命令引用的节点不存在 |
| `NotMovable` | `canvas.not_movable` | 节点禁止移动 |
| `MissingDimensions` | `canvas.missing_dimensions` | 排版缺少尺寸 |
| `Json` | `canvas.json` | JSON 解析或序列化失败 |
| `ClipboardInvalid` | `canvas.clipboard_invalid` | 剪贴板内容无效 |

`CanvasChange` 是同步返回值，不是事件流；`ui` 在命令之后刷新。无长任务，无取消与进度。

### 数据格式

旧画布文件（JSON，`.json`，位于项目任意目录，`assets/` 与 `.agent/` 目录除外）：

```json
{ "openflowCanvas": true, "nodes": [], "edges": [], "viewport": { "x": 0, "y": 0, "zoom": 1 } }
```

- 节点与连线的字段是 Vue Flow 的序列化形状；本模块认识 `id`、`type`、`position`、`parentNode`、`data.label`、`source`、`target`、`sourceHandle`、`targetHandle`，其余全部放进 `extra` 或 `data` 原样保留。具体字段名需在迁移前用真实样本核对（见待定问题）。
- 往返要求：读后写回，节点与连线的 ID、端口、分组坐标、素材相对路径、未知字段、键序均不变；差异只允许来自本次的编辑。
- 文件头识别与旧版一致。

### 并发与线程

`CanvasSession` 不是线程安全的共享对象：由 `app` 持有，在单线程里串行调用（GPUI 前台线程或一个专用任务）。命令是同步的，常规命令在毫秒内完成；排版与大文档解析可能较慢，`app` 应在后台线程上执行 `parse` 与排版的纯函数部分，再把结果交给会话。`CanvasDocument` 与命令类型 `Send + Sync`。

### 稳定性

命令与查询枚举会随节点能力增加而新增变体，均为 `#[non_exhaustive]`。文件格式不变。

## 对其他模块的要求

- `ui` 把每次用户操作转换成命令，不直接改文档；撤销与重做调用会话方法，不自己维护历史。
- 保存：`ui` 触发，`app` 调 `to_bytes`，`workspace` 原子写；保存成功后 `mark_saved(revision)`，失败则保持"已修改"。
- Agent 工具通过 `app` 注册的端口转换为命令；读取操作用 `CanvasQuery`，返回摘要与截断标记，避免把大文本整块给模型。
- 节点类型插件改动节点数据只能通过 `UpdateNodeData`。

## 验收与测试

`cargo test -p canvas`，不依赖其他业务模块：

- **旧数据往返**：`tests/fixtures/` 中至少一份来自 master 的真实画布（含分组、多种节点、连线端口、`referenceOrder`、`promptModel`、`mediaTask`，已脱敏），读后写回字节级或语义级相同（用 `insta` 固定）。
- **校验**：视口缺失或缩放为零、节点 ID 重复或非法、连线端点缺失、根标记缺失各有用例，错误码正确。
- **文件头识别**：首字段快速路径、其他字段顺序的兜底、头部被截断、非 JSON、嵌套的 `openflowCanvas` 不误判。
- **命令**：每个命令的成功与失败；失败不改文档；批量命令原子。
- **撤销重做**：100 步上限；合并拖动；撤销后新命令清除重做栈；删除后恢复节点内容完整；只撤销结构。
- **复制粘贴**：粘贴到同一画布与另一画布；ID 重映射；引用重写；`mediaTask` 被清除；内部连线保留、外部连线丢弃。
- **排版**：固定输入的快照测试；与 master 对同一图的结果比较（允许数值容差，要求相对顺序与分行一致）；缺少尺寸报错；分组内节点跟随根节点；不可拖动节点报错。
- **查询**：分页与截断标记形状与旧版一致；大文本被截断且给出下一偏移。
- **素材目录清理候选**：共享目录不被误列；被其他节点引用的目录保留。
- **性能**：5000 节点文档的 `parse`、`apply(MoveNodes)`、`undo` 的耗时预算（见 `MIGRATION_PLAN.md` §1 的画布指标）。
- **日志**：命令应用在 `debug`，校验失败在 `warn`（含原因码，不含节点内容）；没有节点数据出现在 `info` 及以上。

## 待定问题

- **排版库**：`rust-sugiyama` 是否支持节点尺寸、分组与"顶部对齐"；不支持则移植 Dagre。阶段 0 验证，所有者确认"与旧版结果接近"的容差。
- **节点与连线的确切字段**：用真实样本整理成格式说明（`MIGRATION_PLAN.md` §4 已列为待办），尤其是 `dimensions`、`label`、`parentNode`、`extent`、`style` 等 Vue Flow 字段哪些由 master 写入。
- **`UpdateNodeData` 与撤销**：旧版节点内部内容不进入撤销。建议保持，除非所有者要求"文本编辑可撤销到画布层面"。
- **命令与插件**：节点类型是否需要在 `canvas` 里注册（决定 `AddNode` 如何校验 `node_type` 与初始数据），还是完全不校验。建议不校验，由 `app` 与 `plugins` 决定可用类型。
- **合并拖动的粒度**：以时间窗口还是"按住到松开"为一步。建议后者，由 `ui` 发出 `Batch` 或开始/结束标记。
- **多画布**：`addCanvas`、`switchCanvas`、`renameCanvas` 是项目级操作，应在 `app` 里实现而不是 `canvas`（涉及文件创建与重命名），本模块只处理单个文档。需要所有者确认。
