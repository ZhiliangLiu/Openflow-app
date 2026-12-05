# `canvas`

> 优先级：P0　类型：业务 crate　位置：`crates/canvas/`

本规格定义旧画布文件、画布命令与查询、撤销语义，以及 `app` 保存画布所需的契约。实现顺序见 [canvas 施工单](../tasks/canvas.md)。

## 职责

- 解析、校验和序列化旧 `openflowCanvas` JSON。保留节点、连线、视口、分组和扩展字段。
- 按命令更新会话，维护结构撤销、重做及编辑修订号。
- 计算选区、排版、剪贴板和画布副本，生成素材清理候选。提供有界的节点与连线查询。

## master 参考

使用 `git show master:<路径>` 查看旧行为。项目文件由旧应用从脱敏的临时测试项目生成。仓库未提交画布数据样本。

| 路径 | 行为与数据 |
|---|---|
| `apps/web/src/pages/workspace/canvasFile.ts` | `isCanvasFile` 读取 4096 字节快速识别根标记；其他顺序完整解析。`getCanvasAssetDirectories` 只将节点自有目录作为清理候选，排除其他节点或引用中的目录。 |
| `apps/web/src/pages/workspace/panels/canvas/canvasFiles.ts` | `readCanvasFiles` 校验根标记、数组、视口、节点 ID 与连线端点；`findRemainingCanvas` 跳过 `assets`、`.agent` 和待删子树；`copyCanvasFiles` 保留共享路径，复制自有目录与正文，重映射 ID、引用和素材路径后发布；`remapNodeReferences` 清除 `mediaTask` 并重映射引用。 |
| `apps/web/src/pages/workspace/panels/canvas/components/canvasMenu.vue` | `applyCanvas` 载入文件且避免初始化触发写入。视图忽略旧 `edge.interactionWidth` 和 `remote-videoNode.data.exportProgress`。`createCanvasFile` 独占创建，空视口为 `(0, 0, 1)`。 |
| `apps/web/src/pages/workspace/panels/canvas/index.vue`、`useCanvasHistory.ts`、`useMediaToolResults.ts` | `saveCanvas` 写持久图和视口，500 ms 防抖，旧写完成后仍保留更新的未保存编辑。`getSnapshot` 排除未完成的媒体节点与关联连线。`capture`、`restore`、`onNodeDragStart/Stop` 维护 100 步结构历史，一次拖动记一步，视口单独保存。 |
| `apps/web/src/pages/workspace/panels/canvas/selectionNodes.ts`、`selectionConnections.ts`、`components/selectionToolbar.vue` | `getSelectionRoots`、`getSelectionTree`、`getSelectionConnections` 保留选择根、后代与连线语义。`groupNodes`、`ungroupNodes`、`mergeGroups`、`finishGroupDrag` 保留原位置、相对坐标、贴合边界和组归属。 |
| `apps/web/src/pages/workspace/panels/canvas/nodeClipboard.ts`、`index.vue`、`packages/nodeScaffold/src/values.ts`、`packages/nodes/textNode/src/index.vue` | `copyNodesToClipboard`、`readClipboardNodes`、`pasteClipboardNode`、`isNodeOutput` 保留令牌、最新快照和相对媒体引用的项目限制；文本节点复制钩子将正文放入 `textSnapshot` 并清除 `textPath`。 |
| `apps/web/src/pages/workspace/panels/canvas/canvasDrop.ts` | `getCanvasFileType`、`importCanvasSource`、`importCanvasFiles` 区分实际导入类型，并在素材成功写入后新增节点。浏览器拖放转换由 `ui` 替代，应用内编排由 `app` 完成。 |
| `apps/web/src/pages/workspace/panels/canvas/arrangeCanvas.ts`、`arrangeSelection.ts` | `arrangeCanvas` 将连线投影到顶层节点并分量排版；`arrangeSelection` 使用实际尺寸和 80 px 间距，按模式排列、贴合原父组。保留几何规则，坐标允许随布局库变化。 |
| `apps/web/src/pages/workspace/panels/canvas/canvasQueries.ts`、`useCanvasTools.ts`、`packages/tools/canvas/src/runtime.ts` | `createCanvasQueries`、`projectValue`、`canvasSchemas` 定义查询、分页、预算与参数；`moveNodes`、`renameNodes` 先校验全部目标，名称写入 `data.label`。画布和节点工具的注册、权限、切换和执行由 `app` 负责。 |

旧版的 HTTP、WebView、IndexedDB 与 Vue Flow 响应式状态由原生进程内接口替代。

## 边界（不做什么）

- `workspace` 负责文件读写和路径验证，`app` 编排读写、保存冲突、选择状态、确认、任务副作用和副本发布。
- `ui` 和 [node-graph](node-graph.md) 负责渲染、命中、拖放反馈、焦点与瞬时拖动预览。测量结果由调用方提供，`canvas` 计算业务位置。
- 节点业务与工具权限由调用方或插件注册方处理。节点数据对本模块为不透明 JSON，协议明确的名称、端口、路径与引用字段按各操作读取。新节点允许任何非空类型名，插件是否可用由 `app` 核对。

## 允许的依赖

内部依赖为 `types`、`logging`。第三方依赖的选用和锁定按 [迁移计划 §3](../MIGRATION_PLAN.md#3-模块迁移与依赖选型)。

| 用途 | 依赖 |
|---|---|
| 文件与查询格式 | `serde`、`serde_json`。后者启用 `preserve_order`，保留嵌套键序；数字使用 `serde_json` 默认表示。 |
| 新节点、连线、查询会话标识 | 复用工作区锁定的 `uuid` v4。 |
| 兼容查询游标签名 | `sha2`，按标准化的操作名、参数与外部元数据计算 SHA-256。 |
| 分层排版 | 按迁移计划验证 `rust-sugiyama` 及其图类型。图索引、组件枚举与布局调用留在内部。 |
| 错误和快照测试 | `thiserror`、开发依赖 `insta`（启用 `json` 与 `redactions`）。 |

`serde_json` 的特性在整个 workspace 的同一构建中统一生效；启用 `preserve_order` 后要回归 `logging` 和 `types` 的既有 JSON 行为。`arbitrary_precision` 会改变全工作区 `serde_json::to_value` 的数字表示（`types::AppError` 的整数参数会变成私有数字对象），因此不启用；异常大数或特殊数字字面量允许按默认表示归一化。

## 设计

### 文档模型

文件的名字、目录和 ID 的文件系统等价关系归 `app` 和 `workspace`。文档中的节点 ID 保持原始字符串。旧节点、连线、根对象、视口和位置对象的未知字段及嵌套值都随文档保存。类型化访问器只投影可理解的值。节点名称读写 `data.label`，旧顶层 `label` 仅作为显示回退，始终独立保留；`Node::label` 只返回 `data.label`，查询摘要需要回退时自行读取 `fields`。合法旧 ID 可含冒号、结尾点或 Windows 设备名，转成素材目录前另经 `WorkspacePath` 单段校验。

`CanvasDocument` 持有按文件顺序保存的节点及连线，和按节点 ID 查找位置的索引。类型化坐标投影允许旧节点缺失或含有无法使用的 `position`，使旧内容仍可原样读取。无位置时由视图给出展示退路，需真实几何的操作报告错误。分组坐标相对 `parentNode`，打开和普通保存保持原值。渲染投影忽略旧交互宽度和已断开的导出进度，原字段留在磁盘数据内。

`CanvasDocument` 保存解析时的原始字节。在会话产生首个持久改动前，`to_bytes` 校验后原样返回这些字节；首次实际改动后丢弃原始字节并改为序列化。克隆保留原始字节；`copy_with_remap` 产生的新文档不继承源字节。接受带 UTF-8 BOM 的画布。JavaScript 写出的未配对 UTF-16 代理项在字符串值的读取和编辑后重写中以 U+FFFD 表示。字段名含未配对代理项时返回 JSON 错误，以保留不同字段名的区别。

### 命令与撤销

- 每个实际改变持久数据的操作递增一次会话编辑修订号。等值更新无变化，空批次成功且无变化。失败、空操作都保留修订号和历史。一个批次先顺序验证子命令的结果，然后原子提交；嵌套批次遵循同一规则。
- 撤销只恢复结构变更，包括成员、连线、顺序、位置、尺寸操作写入的持久样式、父子关系及节点名称。内部数据更新保留届时的值，撤销名称只改变 `data.label`。批次中的数据替换只保留最终值，不进入撤销记录；撤销批次保留届时的数据值。删除时使用该对象当下的全部内容保存离场状态，再进入历史；撤销期间恢复相同的对象内容及附带连线，重做也保留对象在再次移除前的更新。
- 历史保留最近 100 次实际结构变动。新结构命令截断重做，视口和普通节点内容更新保留重做。拖动的每次按下到松开由 `ui` 提交一次命令，涉及入组或出组时与位移作为一次结构变更。两次拖动始终是两步。缩放和平移递增编辑修订号并保存，撤销结构操作时保留当前视口。
- 结构变更以受影响字段、节点或连线为单位保存前后数据。普通移动不深拷贝整个文档或全图不透明数据。支持批量操作而避免逐帧提交。第一条原生链路的命令子集为移动、重命名和视口更新，随后补齐其他命令。
- 会话另维护内容修订号：除视口更新外的实际持久变动、撤销和重做各递增一次，视口更新不改变它。查询游标绑定内容修订号，避免平移缩放使翻页失效。
- `mark_saved` 接受同一会话已发布快照的编辑修订号。修订号小于当前已保存修订号或超过当前编辑修订号时忽略。尚未保存的新编辑保持未保存。撤销回到同样内容仍有新的编辑修订号。会话开立时编辑、内容与已保存修订均为 0；`mark_saved` 只比较编辑修订与已保存修订。
- 删除节点同时移除涉及的连线；缺少任何待删节点的直接子节点、节点或关联连线禁止删除时拒绝整个命令。分组保留世界位置，以选区根的共同父组为父级，有多个父组时使用根。组节点类型为 `canvasGroup`，`connectable` 与 `expandParent` 为假，使用调用方提供的名称；组插在文档顺序中第一个选区根之前。解组只移除所选组，将保留子节点提升到最近未解组的祖先。合并至少需要两个选择根组，使用第一组的 ID、名称和现有样式，把各组子节点移入共同边界，保留世界位置。新父关系通过旧 `parentNode` 写入，重新归组时清除 `extent`（删除键，不写 `null`）、将 `expandParent` 设为假。组尺寸写入旧 `style.width/height` 尺寸字符串，测量数据不落盘。

### 校验

- 旧文件读写要求根标记为 `true`，`nodes`、`edges` 为数组。视口三项有限且 `zoom > 0`。节点 ID 非空、不含斜杠、反斜杠或 NUL、不等于 `.` 或 `..` 且在文档内唯一。连线端点必须指向该文档已有节点。旧连线 ID 缺失、空、非字符串或重复仍可往返。`NodeId::parse` 只校验单个旧 ID 形状；文档内唯一性由 `CanvasDocument::parse` 检查。
- 解析错误按固定原因码区分，`InvalidDocument` 只携带 `nodes`、`edges` 或 `viewport`：

| 输入 | 错误 |
|---|---|
| 根不是 JSON 对象，或 `openflowCanvas` 缺失、不为 `true` | `NotCanvas` |
| `nodes` 或 `edges` 不是数组；视口缺失、类型错误或数值非法 | `InvalidDocument`（`nodes`、`edges` 或 `viewport`） |
| 节点条目不是对象；节点 ID 缺失、非字符串、空、含 `/`、`\`、NUL、等于 `.` 或 `..` 或重复 | `InvalidNodeId` |
| 连线条目不是对象；端点缺失、非字符串或不在节点集合 | `DanglingEdge` |
| JSON 语法或 UTF-8 解码失败 | `Json` |

- 新编辑的坐标、尺寸、连线、分组和数据必须符合本模块的命令约束。新连线 ID 唯一，端口非空且由调用方先经实际节点能力校验。新增节点需要合法且唯一的 ID、非空类型和对象数据；新增节点撞上文档已有 ID 返回 `InvalidCommand`，旧文件中的重复 ID 返回 `InvalidNodeId`。编辑通过 ID 指定连线时，无匹配返回 `EdgeNotFound`，多个匹配返回 `AmbiguousEdgeId`。由节点删除移除的附带连线按位置处理，可原样恢复无 ID 或重复 ID 的旧连线。旧字段问题只阻止需要其有效值的命令。
- 批量命令的空列表成功且无变化。移动、重命名、删除、缩放和删边中出现重复目标 ID 时返回 `InvalidCommand`；`Connect` 的重复端点四元组按无变化处理。`Group` 的空选择成功且无变化；`MergeGroups` 少于两个选择根组返回 `InvalidCommand`。
- `is_canvas_header` 检查至多 4096 字节。首键和真值边界完全匹配时为候选；其他顺序只在完整根对象上判定。不完整的对象前缀返回 `NeedsFullDocument`，确定不是对象或完整无有效根标记时返回 `NotCanvas`。嵌套标记不算。候选始终还需完整 `parse`。发现流程和最后画布保护见 [app](app.md#项目文件操作)。

### 排版

- 全图排版仅提交根节点的位置，子节点保持相对坐标。把跨根的边投影到根节点，按源文档顺序稳定遍历分量，内部采用从左到右的分层与顶部对齐。`nodesep = clamp(上中位高度 / 4, 96, 160)`、`ranksep = clamp(上中位宽度 / 2, 160, 320)`、`edgesep = 32`。分量间距为两种节点间距较大值的 1.5 倍，按未缩放的可用区域宽高比（限制在 0.75 到 2，缺失时 1.6）及含间距的分量面积计算行宽。行宽下限为最宽分量，原点为原节点坐标的逐轴最小值。
- 选区横向、纵向和网格按旧版位置顺序、每列最大宽度、每行最大高度和 80 px 间距排列。横向在行内垂直居中，纵向在列内水平居中，网格列数为 `ceil(sqrt(根数))`。还原到父组坐标并贴合受影响祖先；不因排版而改变归属。少于两个选区根时无变化。贴合会同时改变受影响组的 `position` 和其直接子节点的相对坐标，排版结果必须包含这些位置变更，不能只提交组尺寸。
- `measured` 必须覆盖参与排版的节点：全图排版为全部根节点；选区排版的每个根节点及被贴合组的直接子节点；分组为各选择根；合并为各选择根组；拖动结束为移动根、所有可见 `canvasGroup` 及受影响组的直接子节点。缺少所需尺寸返回 `MissingDimensions`。
- 在后台准备布局前核对已测尺寸与可移动性。输入只包含待排版的几何和必要的分组、连线数据。计算产物提交时核对同一会话和编辑修订号，变化后丢弃。取消时 `app` 停止等待并丢弃结果；布局器无需承诺中止正在计算的调用。整次排版进入一条结构历史，适应视图按视口更新另行保存。

### 剪贴板

- `app` 保留旧的 `openflow:paste-node:<uuid>` 令牌语法，仅保存当前进程最近一次的快照及源项目身份。重启前和旧 WebView 的令牌无匹配快照时提示重新复制。模板和普通文本或媒体仍交由各自入口处理。
- 复制展开选区内分组的后代和内部连线。若选区根原有父节点未复制，则脱离该父节点且保持原世界位置：删除 `extent` 键并将 `expandParent` 设为假。剪贴副本保留节点类型、用户配置和持久样式；`ClipboardPayload` 可克隆，供调用方在失败后重试。粘贴按目标点和选区根包围盒左上角的差值平移根节点，批量生成新的节点和连线 ID，重映射 `parentNode` 与内部端点。
- 剪贴板和整画布复制统一清除下列运行态字段，不写入 `selected: false` 等替代值。未知字段不受影响。

| 对象 | 清除字段 |
|---|---|
| 节点 | `computedPosition`、`handleBounds`、`selected`、`dimensions`、`isParent`、`resizing`、`dragging`、`events`、`initialized` |
| 连线 | `selected`、`sourceNode`、`targetNode`、`sourceX`、`sourceY`、`targetX`、`targetY`、`events` |
| 节点数据 | `mediaTask` |

- 同项目可以保留经 `app` 验证的相对文件引用。跨项目时，若副本含相对媒体输出或已知的工作区正文路径，`app` 拒绝粘贴。相对媒体输出沿用 `isNodeOutput` 与非协议、非 `//` URL 的判定。文本复制钩子由 `app` 提供 `textSnapshot` 并移除该副本的 `textPath` 后，可像其他内嵌数据一样粘贴。任何引用本身均不授予文件访问权限。

### 引用与素材

- 粘贴和复制画布移除 `data.mediaTask`，重写 `referenceOrder` 中的引用与 `promptModel` 自定义标签的 `data-reference-id`。解码为严格的 URL 编码 JSON 二元组 `[旧节点 ID, 输出 ID]`，只重写存在映射的节点 ID，其余字面值保留。
- 复制整份画布由 `app` 为每个源节点分配目标 ID、准备经验证的自有目录和正文路径映射，按 [app](app.md#项目文件操作) 写入素材并发布。节点映射必须与源文档节点集合一一对应；缺少节点、额外 ID、重复目标 ID、空素材前缀或空素材目标返回 `InvalidCommand`。业务文档在副本中重映射节点、连线、分组和相关路径，并按剪贴板同一张表清除运行态字段。路径前缀只在段边界匹配，保留其余值。未归属本画布节点的共享目录保留。
- 删除候选仅来自被移除的节点自有目录。使用大小写保守去重，排除当前文档、同项目其他画布、撤销及重做仍持有的节点与素材引用。扫描不完整时由 `app` 跳过清理。路径经 `workspace` 验证，实际删除需要 `app` 取得针对该操作的确认。回滚画布编辑只改变图数据。

### 查询

维持 `getCanvas`、`findCanvasNodes`、`getCanvasNodes`、`getCanvasEdges` 的旧参数和响应字段。选区、画布列表和节点类型由 `app` 提供；实际注册的节点工具和权限信息由 `app` 编排。节点查询保留名称回退、端口投影、指定数据键、嵌套路径和分页。连线查询保留方向筛选和原端点 ID，缺失的旧连线 ID 不补造。

正常页数据最多 52 KiB，完整响应最多 64 KiB，查找节点或连线每页最多扫描 2000 项。保持 `hasMore` 和可空 `nextCursor`，过滤后的空页仍可有后续页。游标绑定会话、画布、操作、查询参数、外部元数据和内容修订号；视口变化不使游标失效，选区变化也不失效。旧进程游标直接要求重新查询。选区状态按当前页读取。值投影保留 `path`、`reason`、`total` 和 `nextOffset`，对象和数组的偏移为条目、字符串为 UTF-16 码元。遇代理对边界时只输出完整的 Unicode 字符，并令 `nextOffset` 指向实际续读点。节点摘要保留名称回退；连线或节点源字段缺失时按旧 JSON 语义省略字段，不补造 `null`，明确为 `null` 的值仍输出 `null`。

## 契约（Contracts）

### 对外提供

公开面由 `src/contracts.rs` 重导出。下列私有字段类型以签名展示。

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
    pub fn copy_with_remap(
        &self,
        node_ids: &std::collections::HashMap<NodeId, NodeId>,
        asset_prefixes: &[(String, String)],
        text_paths: &std::collections::HashMap<NodeId, String>,
    ) -> Result<Self, CanvasError>;
    pub fn arrangement_input(
        &self,
        scope: ArrangeScope,
        measured: &[(NodeId, Size)],
        available: Option<Size>,
    ) -> Result<ArrangementInput, CanvasError>;
}

#[non_exhaustive]
pub enum CanvasHeader { Candidate, NeedsFullDocument, NotCanvas }
pub fn is_canvas_header(prefix: &[u8], file_is_complete: bool) -> CanvasHeader;

pub struct NodeId(String);
impl NodeId {
    pub fn parse(text: &str) -> Result<Self, CanvasError>;
    pub fn new() -> Self;
    pub fn as_str(&self) -> &str;
}

pub struct EdgeId(String);
impl EdgeId {
    pub fn parse(text: &str) -> Result<Self, CanvasError>;
    pub fn as_str(&self) -> &str;
}

pub struct Node { }
impl Node {
    pub fn id(&self) -> &NodeId;
    pub fn node_type(&self) -> Option<&str>;
    pub fn position(&self) -> Option<Point>;
    pub fn parent(&self) -> Option<&str>;
    pub fn label(&self) -> Option<&str>;
    pub fn data(&self) -> Option<&serde_json::Value>;
    pub fn fields(&self) -> &serde_json::Map<String, serde_json::Value>;
}

pub struct Edge { }
impl Edge {
    pub fn id(&self) -> Option<&EdgeId>;
    pub fn source(&self) -> &NodeId;
    pub fn target(&self) -> &NodeId;
    pub fn source_handle(&self) -> Option<&str>;
    pub fn target_handle(&self) -> Option<&str>;
    pub fn fields(&self) -> &serde_json::Map<String, serde_json::Value>;
}

pub struct Point { }
impl Point {
    pub fn new(x: f64, y: f64) -> Result<Self, CanvasError>;
    pub fn x(&self) -> f64;
    pub fn y(&self) -> f64;
}

pub struct Size { }
impl Size {
    pub fn new(width: f64, height: f64) -> Result<Self, CanvasError>;
    pub fn width(&self) -> f64;
    pub fn height(&self) -> f64;
}

pub struct Viewport { }
impl Viewport {
    pub fn new(x: f64, y: f64, zoom: f64) -> Result<Self, CanvasError>;
    pub fn x(&self) -> f64;
    pub fn y(&self) -> f64;
    pub fn zoom(&self) -> f64;
}

pub struct CanvasSession { }
impl CanvasSession {
    pub fn open(document: CanvasDocument) -> Self;
    pub fn apply(&mut self, command: CanvasCommand) -> Result<CanvasChange, CanvasError>;
    pub fn undo(&mut self) -> Option<CanvasChange>;
    pub fn redo(&mut self) -> Option<CanvasChange>;
    pub fn can_undo(&self) -> bool;
    pub fn can_redo(&self) -> bool;
    pub fn document(&self) -> &CanvasDocument;
    pub fn retained_nodes(&self) -> impl Iterator<Item = &Node>;
    pub fn query(&self, request: &CanvasQuery, context: &CanvasQueryContext) -> Result<CanvasQueryResult, CanvasError>;
    pub fn edit_revision(&self) -> u64;
    pub fn is_modified(&self) -> bool;
    pub fn mark_saved(&mut self, edit_revision: u64);
}

#[non_exhaustive]
pub enum CanvasCommand {
    MoveNodes { moves: Vec<(NodeId, Point)> },
    RenameNodes { renames: Vec<(NodeId, String)> },
    SetViewport { viewport: Viewport },
    AddNode { id: Option<NodeId>, node_type: String, position: Point, data: serde_json::Value, parent: Option<NodeId> },
    DeleteNodes { ids: Vec<NodeId> },
    ResizeNodes { sizes: Vec<(NodeId, Size)> },
    UpdateNodeData { id: NodeId, data: serde_json::Value },
    Connect { connections: Vec<NewConnection> },
    DeleteEdges { ids: Vec<EdgeId> },
    Group { ids: Vec<NodeId>, measured: Vec<(NodeId, Size)>, label: String },
    Ungroup { ids: Vec<NodeId> },
    MergeGroups { ids: Vec<NodeId>, measured: Vec<(NodeId, Size)> },
    FinishGroupDrag { moves: Vec<(NodeId, Point)>, measured: Vec<(NodeId, Size)> },
    Paste { payload: ClipboardPayload, at: Point },
    Arrange { arrangement: Arrangement, expected_revision: u64 },
    Batch { commands: Vec<CanvasCommand> },
}

pub struct NewConnection { }
impl NewConnection {
    pub fn new(source: NodeId, source_handle: String, target: NodeId, target_handle: String) -> Result<Self, CanvasError>;
}

pub struct CanvasChange { }
impl CanvasChange {
    pub fn added(&self) -> &[NodeId];
    pub fn removed(&self) -> &[NodeId];
    pub fn changed(&self) -> &[NodeId];
    pub fn edges_changed(&self) -> bool;
    pub fn viewport_changed(&self) -> bool;
    pub fn is_empty(&self) -> bool;
}

#[non_exhaustive]
pub enum ArrangeScope {
    All,
    Horizontal(Vec<NodeId>),
    Vertical(Vec<NodeId>),
    Grid(Vec<NodeId>),
}
pub struct ArrangementInput { }
impl ArrangementInput {
    pub fn compute(self) -> Result<Arrangement, CanvasError>;
}
pub struct Arrangement { }

pub struct ClipboardPayload { }
impl ClipboardPayload {
    pub fn copy(
        document: &CanvasDocument,
        selection: &[NodeId],
        text_snapshots: &std::collections::HashMap<NodeId, String>,
    ) -> Result<Self, CanvasError>;
    pub fn has_workspace_references(&self) -> bool;
    pub fn nodes(&self) -> &[Node];
}

pub fn removable_asset_directories(removed: &[NodeId], retained: &[&Node]) -> Vec<String>;

#[non_exhaustive]
pub enum CanvasQuery {
    Overview(serde_json::Value),
    FindNodes(serde_json::Value),
    Nodes(serde_json::Value),
    Edges(serde_json::Value),
}
pub type CanvasQueryResult = serde_json::Value;

pub struct CanvasQueryContext { }
impl CanvasQueryContext {
    pub fn new(canvas_id: String) -> Self;
    pub fn with_selection(self, selected: Vec<NodeId>) -> Self;
    pub fn with_canvases(self, canvases: Vec<(String, String)>) -> Self;
    pub fn with_node_types(self, node_types: Vec<(String, String)>) -> Self;
}
```

- `CanvasDocument::new` 和 `Default` 创建空画布。`parse` 保留原始字节；在会话产生首个持久改动前，`to_bytes` 校验后原样返回这些字节，之后改为序列化。克隆保留原始字节；`copy_with_remap` 产生的新文档不继承源字节。`validate` 在完整旧格式校验失败时返回类型化错误。`node` 按 ID 原值查找。文档可克隆，调用方对同一会话和编辑修订号捕获保存数据。
- `NodeId`、`EdgeId` 实现克隆、比较和哈希。`NodeId::new` 和 `Default` 生成小写 UUID v4；`parse` 只校验单个旧 ID 形状，文档内唯一性由 `CanvasDocument::parse` 检查。`EdgeId::parse` 接受非空字符串。访问器只借用源字段或返回数值投影。`Node::label` 只返回 `data.label`，查询摘要的名称回退在查询实现内完成。圆整前的未知 JSON、异常旧字段以及缺失与 `null` 的差异通过 `fields` 保留。`Point`、`Size`、`Viewport` 可复制比较，构造拒绝非有限值；尺寸和缩放必须为正。
- `apply` 由 `app` 调用；所有节点命令先核对目标存在、参数有效、批量目标不冲突。移动尊重 `draggable: false`，以节点当前父坐标系为准。重命名接受非空名称，修改现有 `data` 对象或为缺失的数据创建对象。非对象旧值在重命名时返回 `InvalidCommand` 并保持原值。
- `UpdateNodeData` 只接受对象，整体替换节点数据。与 `RenameNodes` 一样，名称实质变化进入结构历史，其他数据字段不进入。撤销重做返回净变更，栈空时返回 `None`。`CanvasChange` 实现 `Default`，未发生持久变动时为空；节点列表互斥，按相应的文档顺序去重。节点被替换并保留同一 ID 时报告 `changed`。
- `NewConnection::new` 要求端口非空。`Connect` 提交多个新端点，按端点与端口的四元组去重，已有连线和批次内重复连接为无变化。节点或连线显式禁止该操作时返回 `InvalidCommand`。在业务调用前由 `app` 判断输入和输出端口可连及权限。`Group` 与 `MergeGroups` 根据给定尺寸计算边界；组命令保持未选节点的关系。`FinishGroupDrag` 使用松手时的父坐标系位置及测量结果，合并位移、重新归组和边界贴合。
- `copy_with_remap` 由 `app` 调用。节点映射必须与源文档节点集合一一对应；缺少节点、额外 ID 或重复目标 ID 返回 `InvalidCommand`，新 ID 需唯一；`text_paths` 以原节点 ID 为键；`asset_prefixes` 按最长整段前缀匹配，空源或空目标返回 `InvalidCommand`。副本为每条边重发 ID，保留画布视口和未知数据，并按剪贴板同一张表清除运行态字段。`ClipboardPayload` 可克隆；`copy` 复制非空有效选区，`text_snapshots` 以原节点 ID 为键且只作用于该选区。错误返回 `ClipboardInvalid` 或 `NodeNotFound`。`retained_nodes` 同时访问现有和历史中仍能恢复的节点。`removable_asset_directories` 只提供保守建议，`app` 汇集保留对象并校验候选。
- `arrangement_input` 校验参与排版的测量、位置和父关系；失败见错误表。`compute` 拥有输入，可在后台读取和输出计划，保持原文档稳定。`Arrangement` 包含根节点、受影响组及其直接子节点的全部位置变更和组尺寸，应用时不能只提交组尺寸。把记录的编辑修订传给 `Arrange`，同一会话由 `app` 验证；修订不同返回 `StaleArrangement`。
- 查询变体的 JSON 参数使用旧工具的参数名称、默认值和范围。`CanvasQueryContext` 的列表项分别为 `(id, name)` 和 `(type, label)`，默认无选区或列表。`query` 将上下文和当前会话投影为已验证的旧响应 JSON。`app` 只向询问者返回被请求的页。

### 需要的端口

无。本模块借助字节和纯数据接收外部输入。`app` 调用本模块并适配 Agent 工具、节点能力、文本复制、工作区、磁盘修订和用户确认。

### 事件与错误

`CanvasError` 为 `#[non_exhaustive]` 错误枚举，公开 `pub fn code(&self) -> types::ErrorCode`，实现 `From<CanvasError> for types::AppError` 并保留原错误为 `source`。错误转换使用固定码，文本、路径和节点 ID 不写入日志或本地化参数。`CanvasChange` 为同步结果，业务使用方无进度流。

| 变体 | 稳定码 | 条件 |
|---|---|---|
| `NotCanvas` | `canvas.not_canvas` | 根不是对象，或根标记缺失、不为真 |
| `InvalidDocument` | `canvas.invalid_document` | 结构校验失败，携带固定原因码 `nodes`、`edges` 或 `viewport` |
| `InvalidNodeId` | `canvas.invalid_node_id` | 旧节点 ID 形状无效或重复 |
| `DanglingEdge` | `canvas.dangling_edge` | 旧连线端点不存在或形状无效 |
| `NodeNotFound` | `canvas.node_not_found` | 操作引用的节点不存在 |
| `EdgeNotFound` | `canvas.edge_not_found` | 通过 ID 编辑连线但没有匹配项 |
| `AmbiguousEdgeId` | `canvas.ambiguous_edge_id` | 通过 ID 编辑时查到多个匹配 |
| `NotMovable` | `canvas.not_movable` | 移动或排版命中禁止移动的节点 |
| `MissingDimensions` | `canvas.missing_dimensions` | 排版或组操作缺少所需尺寸 |
| `InvalidCommand` | `canvas.invalid_command` | 命令的几何、位置、父关系、名称、连接、对象数据或批量目标无效 |
| `StaleArrangement` | `canvas.stale_arrangement` | 布局计算后编辑修订失效 |
| `InvalidQuery` | `canvas.invalid_query` | 参数、范围或投影路径无效 |
| `InvalidQueryCursor` | `canvas.invalid_query_cursor` | 游标外形无效 |
| `StaleQueryCursor` | `canvas.stale_query_cursor` | 游标与当前会话、修订或查询不匹配 |
| `QueryBudget` | `canvas.query_budget` | 单项或完整响应超过预算 |
| `Json` | `canvas.json` | JSON 解码或编码失败，携带 `serde_json::Error` |
| `ClipboardInvalid` | `canvas.clipboard_invalid` | 剪贴板选区或快照格式无效 |

`app` 在错误处理处记一次结构化事件。命令提交、撤销重做及排版完成在 `debug` 记录固定操作名、数量和耗时；复用调用方提供的会话 span。没有失败的重试或降级时直接返回错误，日志不影响命令结果。业务 crate 不产出界面文本，错误码对应的文案见 [ui](ui.md#多语言)。

### 数据格式

目标文件保持旧版 UTF-8 JSON 和项目内相对路径。空画布形状如下。

```json
{ "openflowCanvas": true, "nodes": [], "edges": [], "viewport": { "x": 0, "y": 0, "zoom": 1 } }
```

序列化将标记写在根对象首键。其余对象保留键序，已知根键顺序和空白可统一。节点与连线依旧使用 `type`、`position`、`parentNode`、`sourceHandle`、`targetHandle` 等旧键。节点位置和视口更新只替换已知坐标键。首次打开且未编辑的会话保留原文件字节；`CanvasDocument` 在首个持久改动前由 `to_bytes` 原样返回解析输入。编辑后 JSON 往返保持未参与编辑的内容及嵌套未知字段，允许统一文本转义和数字表示。命令、历史和剪贴板快照留在进程内。

### 并发与线程

`app` 串行修改会话，数据快照和几何输入可送到后台线程。大画布的解析、序列化、布局和值投影由后台调用。工作区 IO、取消等待和保存队列由 `app` 管理。常规命令同步返回，画布实现无平台专用路径或文件访问。

### 稳定性

业务命令、错误、查询和排版范围枚举可新增变体。持久格式沿用旧字段与 ID，原生内部句柄和查询游标不落盘。

## 对其他模块的要求

- `ui` 提交一次完成的手势，按 `CanvasChange` 更新投影。保存状态由 `app` 从修订号判定。节点 UI 测量、临时媒体节点和视口预览与持久数据分离。
- `app` 绑定画布会话身份、编辑修订号和工作区磁盘修订号。快照写入成功后只标记对应编辑修订。未修改的会话跳过写入即可保留原文件字节。另见 [保存与冲突](app.md#保存与冲突)。
- `app` 在执行复制、粘贴、排版、删除与工具查询时提供已验证的权限与输入。`Connect` 后按四元组从会话文档读取新连线 ID，`DeleteNodes` 前按被删节点读取关联连线 ID；`CanvasChange` 只报告连线是否变化。清理素材和旧渲染字段的运行态处理均保持模块边界。

## 验收与测试

| 场景 | 验收 |
|---|---|
| 旧数据往返 | 先使用按旧格式合成的脱敏夹具，含分组、节点样式、端口、`referenceOrder`、`promptModel`、`mediaTask`；真实旧文件由项目负责人提供后替换。覆盖嵌套未知字段、异常但可往返的旧 ID 与连线字段，验证编辑只改变命令指定的数据，未编辑时 `to_bytes` 返回原字节。 |
| 结构与文件头 | 拒绝非画布、无效视口、非法或重复节点 ID 与悬空连线。覆盖根键换序、文件头截断和嵌套假标记。 |
| 命令与历史 | 覆盖原子批量编辑、失败回退、100 步上限、一次拖动一步、视口只保存、内容更新跨撤销保留、删除及恢复连线。 |
| 剪贴板与复制 | 覆盖父子和内部边重映射、运行态字段清除、临时任务清除、引用改写、粘贴位置、相对引用及清理候选；`app` 测跨项目、令牌和删除授权。 |
| 排版 | 对异构尺寸、跨组连线和多个分量，比较旧图的层级、顶部对齐、间距、分行及无重叠，不比逐点坐标。覆盖选区三种排列、组位置与子节点位置贴合、过期提交与缺尺寸。 |
| 查询 | 固定旧格式响应快照。覆盖空分页、过期和坏游标、视口变化后游标仍有效、限定端口、嵌套值、文本分段、数组和对象预算及截断信息。 |
| 保存与性能 | 在 `app` 联调打开、编辑、撤销、保存、重开，以及旧保存结果和磁盘冲突。记录同一设备上 2k／5k 节点的解析、移动和撤销耗时及内存，按 [迁移计划](../MIGRATION_PLAN.md#12-指标先测基线再定目标) 对照旧版基线。 |

旧版提供格式、编辑、查询与测试输入的行为参考。Rust 实现和所有验收由 [施工单](../tasks/canvas.md) 执行。

仓库不提交旧项目数据。T2/T8 先提交合成夹具；真实脱敏旧文件和布局结果由项目负责人后续提供后替换，并在 T9 记录未覆盖项。

## 待定问题

- **全图排版依赖**。先以 `rust-sugiyama` 验证结构约束。如果其分层结果无法达到要求，再评估现成的 Dagre 移植，并按 [依赖选型](../MIGRATION_PLAN.md#3-模块迁移与依赖选型) 更新选择；需要项目负责人确认替代依赖。`rust-sugiyama` 的 `vertex_spacing` 不能分别表达 `nodesep`、`ranksep` 和 `edgesep`，验收按层级、间距下限和无重叠比较，不比逐点坐标。其余批次可在布局验证期间交付。
