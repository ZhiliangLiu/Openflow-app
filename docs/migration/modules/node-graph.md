# `node-graph`

> 优先级：P1（轨道 A）　负责 agent：未分配　类型：library（自研控件）　位置：`library/node-graph/`

## 职责

GPUI 无限画布**控件**：视口（平移、缩放）、节点与连线的布局承载、框选、命中检测、连线绘制与拖拽连线、小地图、虚拟化。不含任何节点业务，不认识 Openflow 的数据格式。

- **视口**：世界坐标与屏幕坐标换算、平移、以光标为中心缩放、适配内容、范围限制。
- **节点承载**：节点是调用方提供的 GPUI 元素，控件负责定位、尺寸测量回传、拖动、缩放手柄、层级。
- **连线**：端口（handle）位置、贝塞尔与折线路径、拖拽创建连线、连线命中、选中与高亮；连接合法性由调用方的校验回调决定。
- **选择**：点选、框选、加选，多选整体拖动；选择状态可由调用方受控。
- **虚拟化**：视口外的节点与连线不创建元素、不绘制；大画布（5k 节点）帧耗时是首要指标。
- **小地图与背景网格**。

使用方：`ui`（`app` 不依赖）。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。旧版用 Vue Flow。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `patches/vueFlowCore.patch` | `createHandleIndex` 只索引有效尺寸和位置的端口；`getClosestHandle` 查询近邻 | 端口方向、连接有效性和同距时的稳定顺序。命中查询随附近候选数量扩展 | Vue Flow 实现 |
| `patches/vueFlowMinimap.patch` | 小地图：节点按插槽或默认矩形渲染，带 `color`、`stroke-color`、`border-radius`、点击与双击、悬停事件 | 小地图交互（点击与双击节点、悬停） | Vue 渲染 |
| `apps/web/src/pages/workspace/panels/canvas/canvasHost.vue` | 画布宿主：已打开的画布保留到退出工作区（不卸载后台节点任务），大量画布时可按任务引用回收；重命名与移动画布时包含撤销历史并保守合并大小写，节点资源仍被运行时持有时拒绝移动 | 视图状态（视口）与节点生命周期解耦的原则（属于 `ui` 与 `app`，本包只保证"隐藏不销毁"可行） | Vue 生命周期 |
| `apps/web/src/pages/workspace/panels/canvas/index.vue` 的 `panOnDrag`、`persistentNodes`、`pastePosition`；`apps/web/src/pages/workspace/panels/canvas/arrangeSelection.ts` 的 `arrangeSelection` | 平移、框选、拖放、布局、剪贴板定位 | 缩放范围 `0.2–8`，吸附开启时 16×16，部分相交即入选，移动／抓手／选择模式及其修饰键 | Vue Flow 状态与 DOM；布局和剪贴板由 `canvas`、`ui`、`app` 协作 |
| `apps/web/src/pages/workspace/panels/canvas/components/canvasControls.vue`、`apps/web/src/pages/workspace/panels/canvas/components/selectionToolbar.vue` | 视口与选择工具 | 视口控制、浮动工具定位与行为 | Vue 视图 |

## 边界（不做什么）

- **不认识节点类型、端口语义、画布文件格式**：节点内容由调用方作为 GPUI 元素提供；数据在 `canvas`，装配在 `ui`。
- **不修改数据**：所有变更（移动、连接、删除）以**事件**上报，调用方转换为 `CanvasCommand`，控件在收到新状态后重绘；控件内部只持有瞬态交互状态（拖动中、框选矩形、连线预览）。
- **不做撤销**（`canvas`）、不做自动排版（`canvas`）。
- 不依赖 `crates/` 与 `types`（规则 6）；不依赖 `logging`，使用 `tracing`。

## 允许的依赖

内部：[theme](theme.md)，提供画布网格、连线、端口与节点表面的令牌。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| UI | 使用 [ui](ui.md) 的 GPUI Kit 同源 GPUI | 控件与 `ui` 交换同源 GPUI 类型 |
| 几何 | 自带轻量 `Point`、`Rect`（`f32`） | 不引入额外库 |
| 日志 | `tracing` | 只记录创建与降级，高频事件用 `trace` |

## 设计

### 实现参考

本包自研，不依赖第三方图控件。可参考的开源实现与许可证规则见 [迁移计划 §3.3](../MIGRATION_PLAN.md#33-自研控件的参考项目)；行为以本文件的 master 参考与契约为准。

### 坐标与视口

世界坐标 `f32`，视口含偏移量与缩放值。Openflow 适配器设定旧版缩放范围 `0.2–8`，以及启用吸附时的 16 逻辑单位网格。光标锚点下的世界位置在缩放前后保持不变。节点位置用世界坐标，尺寸来自测量。

### 受控模式

调用方持有已确认的常驻图投影，按画布变更提交节点、端口或连线更新。视口与选择单独更新。平移、缩放和框选复用该投影、世界坐标索引和未变化的连线几何。拖动用本地偏移预览，松手时发出一次最终位置事件；被拒绝后复位。调用方经 `app` 把事件提交为 `CanvasCommand`，[canvas](canvas.md) 管理业务数据与撤销。

### 虚拟化与命中

- 节点与连线放入世界坐标空间索引；平移与缩放只查询视口相交的项，不触发图投影、索引或连线几何重建。图几何变化后更新受影响的索引项。
- 端口命中使用独立的端口网格（对应旧补丁的 `createHandleIndex`），连线拖拽时只查半径内的端口，同距离按稳定顺序。连接吸附半径按 `connection_radius / zoom` 换算到世界坐标，屏幕上的吸附距离不随缩放变化；网格查询把世界半径限制在 1024 单位内，异常配置不会遍历海量单元。
- 连线命中用路径采样的包围盒加距离阈值；连线数很大时只对视口相交的连线测试。
- 缓存：路径几何随端点变化才重算。

### 渲染

节点元素由调用方构建；控件用一个自定义 GPUI 元素绘制背景网格、连线与选择框（`paint` 阶段直接画路径），节点元素按世界到屏幕的变换定位。拖动与缩放预览同时作用于节点框、端口圆点与连线端点。大缩小（低于阈值）时可让调用方切换到"简化节点"（`LevelOfDetail` 回调）。

### 性能预算

5k 节点、20k 连线的画布：记录平移与缩放的帧耗时及端口查询耗时，和同机旧版基线比较（目标见 [迁移计划 §1.2](../MIGRATION_PLAN.md#12-指标先测基线再定目标)）。验证命中、布局与构建视图的工作量随可见范围与近邻候选扩展。

## 契约（Contracts）

### 对外提供

```rust
#[non_exhaustive]
pub struct NodeGraph { }

impl NodeGraph {
    pub fn new(id: impl Into<ElementId>, graph: Entity<GraphData>) -> Self;
    pub fn selection(self, selection: &Selection) -> Self;
    pub fn viewport(self, viewport: Viewport) -> Self;
    pub fn config(self, config: GraphConfig) -> Self;
    pub fn on_event(self, handler: impl Fn(GraphEvent, &mut Window, &mut App) + 'static) -> Self;
    pub fn validate_connection(self, validator: impl Fn(&PortRef, &PortRef) -> bool + 'static) -> Self;
    pub fn detail_level(self, resolver: impl Fn(f32) -> DetailLevel + 'static) -> Self;
    pub fn node_renderer(self, renderer: impl Fn(&NodeId, DetailLevel, &mut Window, &mut App) -> AnyElement + 'static) -> Self;
}

pub struct GraphData { }
impl GraphData {
    pub fn new(nodes: Vec<GraphNode>, edges: Vec<GraphEdge>) -> Self;
    pub fn replace(&mut self, nodes: Vec<GraphNode>, edges: Vec<GraphEdge>);
}

pub struct GraphNode { pub id: NodeId, pub position: Point, pub size: Option<Size>, pub layer: i32, pub ports: Vec<GraphPort>, pub resizable: bool, pub draggable: bool }
pub struct GraphPort { pub id: PortId, pub side: PortSide, pub direction: PortDirection, pub offset: f32 }
pub struct GraphEdge { pub id: EdgeId, pub from: PortRef, pub to: PortRef, pub style: EdgeStyle }
pub struct PortRef { pub node: NodeId, pub port: PortId }
pub struct Viewport { pub offset: Point, pub zoom: f32 }
pub struct Selection { }

#[non_exhaustive]
pub enum GraphEvent {
    NodesMoved(Vec<(NodeId, Point)>),
    NodeResized(NodeId, Size),
    NodeMeasured(NodeId, Size),
    Connected { from: PortRef, to: PortRef },
    ConnectionDropped { from: PortRef, position: Point },
    EdgeRemoveRequested(Vec<EdgeId>),
    SelectionChanged(Selection),
    ViewportChanged(Viewport),
    NodeActivated(NodeId),
    EdgeActivated(EdgeId),
    ContextMenu { target: GraphTarget, position: Point },
    Drop { position: Point, payload: DropPayload },
    MiniMapNodeClicked(NodeId),
    MiniMapNodeActivated(NodeId),
    MiniMapNodeHovered(Option<NodeId>),
}

pub struct GraphController { }
impl GraphController {
    pub fn new() -> Self;
    pub fn fit(&self, nodes: Option<&[NodeId]>, padding: f32, window: &mut Window);
    pub fn center_on(&self, point: Point, zoom: Option<f32>, window: &mut Window);
    pub fn screen_to_world(&self, point: Point) -> Point;
    pub fn world_to_screen(&self, point: Point) -> Point;
}

impl NodeGraph {
    pub fn controller(self, controller: &GraphController) -> Self;
}

pub struct MiniMap { }
impl MiniMap {
    pub fn new(id: impl Into<ElementId>, graph: Entity<GraphData>, controller: &GraphController) -> Self;
}
pub struct GraphConfig { pub min_zoom: f32, pub max_zoom: f32, pub snap: Option<f32>, pub grid: GridStyle, pub connection_radius: f32, pub tool: GraphTool }
```

- `NodeId`、`PortId`、`EdgeId` 是本包自己的字符串新类型；`ui` 与 `canvas` 的 ID 之间由 `ui` 转换。
- `GraphData::new` 构造每个打开图的投影，`replace` 只在已确认的图数据变化时提交，复用未变化项的索引和几何。
- 调用方传入重复 ID、不存在的端口或连线引用：控件忽略该项并以 `warn` 记录（每个原因每个会话一次），不 panic。
- 所有事件处理在前台线程调用。
- `GraphPort.direction` 为 `Input` 或 `Output`；`Connect` 的合法性由校验回调裁决，回调未判断方向时控件允许任意方向。
- `GraphConfig.tool` 为 `Select`、`Pan`、`Marquee`，缺省 `Select`。调用方每帧传入当前工具；`Space`、修饰键与工具切换按键由 `ui` 处理，`Shift`/`Cmd` 追加选择由控件按事件修饰键处理。
- 选区含连线时按 `Delete` 或 `Backspace` 发出一次 `EdgeRemoveRequested`；其余删除、复制、撤销快捷键由 `ui` 处理。
- `GraphController::new` 创建可复制的句柄，经 `NodeGraph::controller` 挂到画布；`screen_to_world` 与 `world_to_screen` 使用窗口坐标。`fit` 的 `padding` 按旧版比例语义。控制器未挂接时按原点与缺省视口换算，`fit` 与 `center_on` 不发事件。
- `MiniMap::new` 接收画布实体与控制器。单击居中、拖动平移、滚轮缩放；单击节点同时发 `MiniMapNodeClicked`，双击发 `MiniMapNodeActivated`，悬停进出发 `MiniMapNodeHovered`。小地图不调用节点渲染回调。

### 需要的端口

无（回调即扩展点）。测试里用脚本化的事件接收器代替 `ui`。

### 事件与错误

无错误类型：控件不返回 `Result`；非法输入被忽略并记录。交互事件如上。无长任务。

### 数据格式

无持久化格式；视口与选择的保存由调用方决定（旧画布保存视口时沿用其字段）。

### 并发与线程

只在前台线程使用；空间索引在数据变化时增量更新，不在渲染中重建全部；不开后台线程。

### 稳定性

`GraphEvent`、`GraphConfig`、`NodeGraph` 为 `#[non_exhaustive]`，新增事件与配置项向后兼容。

## 对其他模块的要求

- `ui` 把 `GraphEvent` 转成 `CanvasCommand`，并按已确认的 `CanvasDocument` 变更维护 `GraphData`。节点重内容在详细度回调中按缩放降级。
- 日志（`tracing`）：控件创建、降级（索引重建耗时超阈值）、非法输入；拖动、缩放、命中等高频事件仅 `trace`。
- i18n：控件没有文字；无障碍标签由调用方通过节点元素提供。

## 验收与测试

验收项如下。控件测试运行 `cargo test -p node-graph`，宿主交互验收在 `ui` 跑同一组行为。GPUI 测试用 `TestAppContext` 或 `VisualTestContext`，计时用 GPUI 执行器。

- **坐标**：屏幕与世界往返、以光标为锚点缩放不漂移、范围夹取。
- **命中**：端口索引与暴力扫描在随机数据上结果一致（含同距离稳定顺序）；连线命中；框选相交与包含规则。
- **交互**：拖动节点只在松手发出一次 `NodesMoved`；多选整体拖动；拖拽连线并通过与拒绝校验；点击空白取消选择；右键与双击事件。
- **受控**：调用方不应用事件时，控件回到原位置；传入非法数据被忽略并有 `warn`。
- **虚拟化**：5k 节点场景断言只创建视口或 overscan 内的元素。对纯视口更新计数，断言零全图投影、零索引重建、零未变化路径重算；移动一个节点后验证相关节点、端口和连线的索引正确更新。
- **性能与依赖**：同机测 2k、5k 节点场景的平移、缩放和端口查询，与旧版基线对照。分别用真实 macOS、Windows、Linux 窗口核查输入和渲染，用 `cargo metadata --locked` 排除同时解析两份 GPUI。
- **旧版对照**：用一组固定坐标的小画布，对照旧版的吸附半径与选择规则（阶段 0 记录基准值）。

## 待定问题

- **连线绘制方式**：GPUI `paint_path` 的曲线精度与性能；超大连线数可能需要合并路径或自定义着色器（阶段 0 验证）。
- **节点元素的测量回传时机**：避免布局循环，建议"首帧用提示尺寸，测量后下一帧更新"。
- **边缘自动平移**：旧版 Vue Flow 在拖动节点或连线接近边缘时自动平移视口，当前未实现，是否加入由性能测量结果决定。
- **复杂图数据的增量投影**：当前 `replace` 逐项比较；超大图的差异算法是否足够，由 5k 节点计时结果决定。
