# node-graph 施工单

## 1. 概览

`node-graph` 是自研的 GPUI 无限画布控件，负责视口（平移、缩放）、节点承载、连线绘制与拖拽连线、选择、命中检测、虚拟化和小地图。它不认识节点业务和画布文件格式：节点内容由调用方以 GPUI 元素提供，所有变更以 `GraphEvent` 上报，控件只持有拖动预览、框选矩形、连线预览等瞬态交互状态。契约、边界与验收以 [node-graph 模块规格](../modules/node-graph.md) 为准，令牌以 [theme 模块规格](../modules/theme.md) 为准。

## 2. 实施者规则

1. 在独立 git worktree 中基于 `rust` 分支实施。每个执行者只修改本任务「文件」栏列出的路径，不改其他模块的代码、文档或根 `Cargo.toml`。
2. 任何源文件都不写注释（`//`、`/* */`、`///`、`//!` 都不允许）。代码草图同样无注释。
3. 生产代码不出现 `unwrap`、`expect`、`panic!`、`todo!`、`unimplemented!`、`unreachable!`、`unsafe` 和 `let _ =` 丢弃可失败结果；测试代码可以用 `unwrap`。
4. 只使用 T1 写入 `library/node-graph/Cargo.toml` 的依赖：`gpui-kit`、`theme`、`tracing`，开发依赖为带 `test-support` 特性的 `gpui-kit`。不新增依赖；需要新依赖时停下并交给模块负责人。不直接依赖 `gpui`、`gpui-pre`、`gpui-component`，也不依赖 `crates/` 下任何 crate 或 `types`。
5. GPUI 一律经 `gpui_kit` 取得。不要在本 crate 的任何文件里写 `use gpui_kit::*;`：GPUI 的 `Point`、`Size` 与本包同名类型会冲突，`test-support` 下的 glob 还会把 GPUI 的 `test` 宏引入作用域并遮蔽 Rust 的 `#[test]`。按名导入，并用别名区分，例如 `use gpui_kit::{Point as PixelPoint, Size as PixelSize}`。
6. 日志直接用 `tracing`，不用 `logging`；默认 target 不覆盖；高频事件（逐帧、逐拖动、逐命中）最多 `trace`。控件不产生任何界面文字，因此没有 i18n 键；无障碍标签由调用方在节点元素里提供。
7. 用 `git show master:<路径>` 阅读任务列出的旧行为，只用文字和测试迁移行为，不把 TypeScript 搬进 Rust。
8. 每个任务结束时运行该任务「完成条件」中的命令。T1 第一次构建不带 `--locked` 以写入 `Cargo.lock`，其余命令一律带 `--locked`。
9. 中间警告：T1 的桩和 T2–T6 的 crate 内函数在调用方任务合入前没有调用者，会产生 `dead_code` 警告（例如 `fit_viewport`、`center_viewport`、`content_bounds` 要到 T8 才被调用）。这是唯一允许的中间警告，不得用 `#[allow]`、`#[expect]`、下划线前缀字段或 `pub` 可见性压制；T1 桩函数的未用参数可临时加 `_` 前缀，由实现该函数的任务去掉。检查命令为 `cargo clippy -p node-graph --all-targets --locked 2>&1 | grep -E '^(warning|error)' | grep -v -E 'never (used|read|constructed)|generated [0-9]+ warnings?'`，预期无输出。T8 合入后改用 `--deny warnings`，届时不得再有任何警告。

## 3. 依赖图与并行

### 3.1 跨模块前置

- **theme 施工单任务 1（脚手架）**：在根 `[workspace.dependencies]` 提供 `gpui-kit = { version = "=0.12.0", default-features = false, features = ["gpui-pre", "component", "x11"] }`、`theme = { path = "library/theme" }`、`node-graph = { path = "library/node-graph" }` 和 `tracing`，创建可构建的 `library/theme` 包，并定义 `AppTheme`、`Elevation`、`impl gpui_kit::Global for AppTheme` 等契约类型。本施工单的 T1 依赖它。
- **theme 施工单中提供画布令牌的任务**：theme 的 T3 风格令牌（`style.canvas.grid_size`、`style.canvas.grid_dot`、`style.canvas.edge_width`、`style.canvas.edge_active_width`、`style.space.node_padding`、`style.border.width`、`style.radius.md`）、T4 内置调色板（`colors.surface.{canvas,node}`、`colors.border.default`、`colors.state.selected`、`colors.canvas.{grid,edge,edge_active,port}`）和 T7 主题合成（`AppTheme::resolve`、`AppTheme::shadow`）。本施工单的 T5 依赖它们。
- **theme 施工单中提供 `ThemeRegistry::with_builtins` 与 `ThemeRegistry::resolve` 的任务**：theme 的 T8 注册表。T5 的缺省主题回退、T5 起的测试宿主与 T9 示例依赖它。

theme 的风格令牌类型为 `Pixels`，本包作为世界单位使用时用 `f32::from(pixels)` 转换。

### 3.2 本模块依赖图

- T2 需要 T1。
- T3 需要 T1。
- T4 需要 T1、T3。
- T5 需要 T2、T4，以及 theme 的 T3、T7、T8。
- T6 需要 T5。
- T7 需要 T4、T5、T6。
- T8 需要 T6。
- T9 需要 T6。
- T10 需要 T7、T8。

### 3.3 并行分组

| 波次 | 同时进行 | 开始条件 | 交接物 |
|---|---|---|---|
| 1 | T1 脚手架与契约 | theme 任务 1 已合入 | crate 根、全部模块桩、公共类型、测试入口 |
| 2 | T2 视口计算、T3 空间索引与连线几何 | T1 已合入 | 纯计算函数及单元测试 |
| 3 | T4 `GraphData` 受控投影 | T3 已合入 | 投影、增量索引、非法输入处理 |
| 4 | T5 元素与绘制 | T2、T4 与 theme T3、T7、T8 已合入 | `NodeGraph` 元素、绘制、测试宿主 |
| 5 | T6 交互与事件 | T5 已合入 | 交互状态机与事件 |
| 6 | T7 虚拟化与计数测试、T8 `GraphController` 与小地图、T9 示例 | T6 已合入 | 虚拟化与零重算证明；控制器、小地图；2k/5k 示例与人工计时 |
| 7 | T10 宿主交互与连线表现扩展 | T7、T8 已合入 | 空白双击、节点悬停、`EdgePresentation` 与虚线流动动画、`fit_with_max_zoom` |
| 8 | 最终验收（模块负责人） | T1–T10 已合入 | §7 的全部命令结果与人工记录 |

### 3.4 文件归属与合并

| 任务 | 独占路径 |
|---|---|
| T1 | `library/node-graph/Cargo.toml`、`Cargo.lock`、`library/node-graph/src/node_graph.rs`、`library/node-graph/src/contracts.rs`、`library/node-graph/tests/integration/main.rs`；创建全部空文件和桩 |
| T2 | `library/node-graph/src/viewport.rs` |
| T3 | `library/node-graph/src/spatial.rs`、`library/node-graph/src/edge_path.rs` |
| T4 | `library/node-graph/src/data.rs`、`library/node-graph/tests/integration/support.rs`、`library/node-graph/tests/integration/data.rs` |
| T5 | `library/node-graph/src/element.rs`、`library/node-graph/src/render.rs`、`library/node-graph/tests/integration/support_host.rs`、`library/node-graph/tests/integration/render.rs` |
| T6 | `library/node-graph/src/interaction.rs`、`library/node-graph/tests/integration/interaction.rs` |
| T7 | `library/node-graph/tests/integration/virtualization.rs` |
| T8 | `library/node-graph/src/controller.rs`、`library/node-graph/src/minimap.rs`、`library/node-graph/tests/integration/controller.rs`；在第 6 波修改 `library/node-graph/src/element.rs` 的两处（见 T8） |
| T9 | `library/node-graph/examples/large_graph.rs` |
| T10 | 在第 7 波修改 `library/node-graph/src/{contracts,viewport,data,controller,render,interaction,element}.rs` 与 `library/node-graph/tests/integration/{support_host,interaction,render,virtualization,controller}.rs` |

- T8 在第 6 波修改 `element.rs` 时 T5 已合入且同波次无其他任务编辑它；T10 在第 7 波独立运行，此时 T1–T8 均已合入，不与其他任务并发修改同一文件。
- `Cargo.lock` 只由 T1 修改。T1 与 theme、rich-text 施工单中更新锁文件的任务串行：后合入的一方先把已合入的 `Cargo.lock` 同步到自己的分支，再运行 `cargo build -p node-graph` 解析本包依赖，最后提交。
- 每个执行者只修改自己任务的文件。模块负责人按波次合并，并在第 8 波运行最终验收。

## 4. 最终文件树

| 文件 | 负责内容 |
|---|---|
| `Cargo.lock` | 锁定 T1 引入的依赖解析结果 |
| `library/node-graph/Cargo.toml` | 包清单、`[lib] path`、依赖与开发依赖 |
| `library/node-graph/src/node_graph.rs` | 私有模块声明，`pub use contracts::*;` |
| `library/node-graph/src/contracts.rs` | 全部公共数据类型，并重导出 `NodeGraph`、`GraphData`、`GraphController`、`MiniMap` |
| `library/node-graph/src/viewport.rs` | 屏幕与世界坐标换算、锚点缩放、夹取、吸附、适配、配置净化 |
| `library/node-graph/src/edge_path.rs` | 端口锚点、贝塞尔与折线控制点、采样、包围盒、点到路径距离 |
| `library/node-graph/src/spatial.rs` | 世界坐标空间索引、端口网格、框选规则 |
| `library/node-graph/src/data.rs` | `GraphData` 受控投影、增量更新、非法输入过滤与告警 |
| `library/node-graph/src/element.rs` | `NodeGraph` 构建器、`IntoElement`、自定义元素 `GraphCanvas`、虚拟化、节点布局与测量 |
| `library/node-graph/src/render.rs` | 背景、网格、连线（实线、焦点降权与虚线流动）、节点外框、端口、预览、框选的绘制 |
| `library/node-graph/src/interaction.rs` | 指针、滚轮、捏合、拖放的交互状态机与事件产出 |
| `library/node-graph/src/controller.rs` | `GraphController` |
| `library/node-graph/src/minimap.rs` | `MiniMap` |
| `library/node-graph/tests/integration/main.rs` | 唯一的集成测试入口，只含 `mod` 行 |
| `library/node-graph/tests/integration/support.rs` | 计数用的 `tracing` 订阅者与图夹具 |
| `library/node-graph/tests/integration/support_host.rs` | GPUI 测试宿主视图与窗口辅助 |
| `library/node-graph/tests/integration/data.rs` | 投影、增量与告警的集成测试 |
| `library/node-graph/tests/integration/render.rs` | 定位、缩放、测量、主题回退 |
| `library/node-graph/tests/integration/interaction.rs` | 拖动、选择、连线、视口、右键、双击、拖放 |
| `library/node-graph/tests/integration/virtualization.rs` | 5k 节点虚拟化与纯视口更新零重算 |
| `library/node-graph/tests/integration/controller.rs` | 控制器与小地图 |
| `library/node-graph/examples/large_graph.rs` | 2k/5k 节点窗口示例与计时模式 |

集成测试放在 `tests/integration/` 目录并只有一个测试二进制，原因有二：各测试模块共享 `support.rs` 与 `support_host.rs`；分散成多个 `tests/*.rs` 时，每个二进制只用到部分辅助函数，会产生 `dead_code` 警告而违反 `--deny warnings`。按模块过滤测试的写法是 `cargo test -p node-graph --test integration data::`。

## 5. 架构草图

```text
ui 视图
  ├─ Entity<GraphData> ── GraphData::new / replace（已确认的图）
  ├─ Viewport、Selection、GraphConfig、EdgePresentation（每帧传入）
  └─ NodeGraph::new(id, graph)…on_event(handler)
        │ IntoElement
        ▼
  div(id) ── on_drop::<ExternalPaths>
    └─ GraphCanvas（自定义 Element）
         request_layout：占满父容器
         prepaint：净化配置 → 计算可见世界矩形（含 overscan）
                   → GraphData 查询可见节点与连线 → 调用 node_renderer 只构建可见节点
                   → 以缩放后的 rem 布局节点并定位 → 收集测量结果（window.defer 上报）
                   → 插入命中区，登记交互监听（interaction）
         paint：背景 → 网格 → 连线 → 节点外框与内容 → 端口 → 连线预览 → 框选
        │
        ▼
  interaction 状态机 ── 用 GraphData 的索引做命中 ── 产出 GraphEvent
        │（释放 RefCell 借用后）
        ▼
  handler(GraphEvent, window, cx) → ui → app → CanvasCommand → canvas → 新的 GraphData
```

- 平移、缩放、框选与连线表现更新只改变传入的 `Viewport`、`Selection`、`EdgePresentation` 或瞬态预览，不触发 `GraphData` 的投影、索引或连线几何重算。
- 坐标约定：世界坐标为 `f32`；`Viewport { offset, zoom }` 表示 `元素内屏幕坐标 = 世界坐标 × zoom + offset`，`offset` 以元素左上角为原点、单位为逻辑像素，与旧版 Vue Flow 视口的 `{x, y, zoom}` 一一对应。所有 `GraphEvent` 中的 `Point` 都是世界坐标。

## 6. 任务

### T1 脚手架与公共契约

- **目的**：一次写好 crate 根、全部模块桩、公共类型和测试入口，使 T2–T9 可以并行，且没有任务再需要编辑共享文件。
- **前置**：theme 施工单任务 1（脚手架）已合入，根清单中有 `gpui-kit`、`theme`、`tracing` 的工作区依赖。
- **文件**：
  | 路径 | 操作 | 用途 |
  |---|---|---|
  | `library/node-graph/Cargo.toml` | 修改 | 加入依赖，完整内容见代码草图 |
  | `Cargo.lock` | 修改 | 由 `cargo build` 生成 |
  | `library/node-graph/src/node_graph.rs` | 修改 | 整个文件替换为模块声明与重导出 |
  | `library/node-graph/src/contracts.rs` | 修改 | 写入全部公共类型 |
  | `library/node-graph/src/viewport.rs`、`edge_path.rs`、`spatial.rs`、`render.rs` | 创建 | 空文件 |
  | `library/node-graph/src/data.rs` | 创建 | `GraphData` 桩 |
  | `library/node-graph/src/element.rs` | 创建 | `NodeGraph` 构建器与回调类型别名 |
  | `library/node-graph/src/interaction.rs` | 创建 | 交互接口桩 |
  | `library/node-graph/src/controller.rs`、`minimap.rs` | 创建 | 空公共结构体 |
  | `library/node-graph/tests/integration/main.rs` | 创建 | 7 个 `mod` 声明 |
  | `library/node-graph/tests/integration/{support,support_host,data,render,interaction,virtualization,controller}.rs` | 创建 | 空文件 |
- **接口**：
  - ID 新类型 `NodeId`、`PortId`、`EdgeId`：内部为 `Arc<str>`，派生 `Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord`；提供 `new(id: impl Into<Arc<str>>) -> Self`、`as_str(&self) -> &str`、`From<&str>`、`From<String>`、`Display`。`ui` 负责与 `canvas` 的 ID 互转。
  - 几何值类型 `Point { x, y }`、`Size { width, height }`、`Rect { origin, size }`：`f32` 公共字段，派生 `Clone, Copy, Debug, Default, PartialEq`，提供 `const fn new`。`Rect` 另提供 `from_corners(a, b)`（任意两角，宽高非负）、`right()`、`bottom()`、`center()`、`contains(Point)`（闭区间）、`intersects(&Rect)`（闭区间）、`intersection_area(&Rect)`（无重叠为 0）、`contains_rect(&Rect)`、`inflate(f32)`、`union(&Rect)`。这三个类型是不会增字段的值类型，不加 `#[non_exhaustive]`。
  - 带公共字段的图数据类型 `GraphNode`、`GraphPort`、`GraphEdge`、`PortRef`、`Viewport`、`GraphConfig` 按 `crates/AGENTS.md` 规则加 `#[non_exhaustive]` 并实现 `Default`；调用方用 `let mut node = GraphNode::default();` 后逐字段赋值。缺省值：`GraphNode` 的 `draggable` 为 `true`、`resizable` 为 `false`、`layer` 为 0、`size` 为 `None`；`GraphPort` 的 `direction` 为 `Output`；`Viewport` 为 `offset (0, 0)`、`zoom 1.0`；`GraphConfig` 为 `min_zoom 0.2`、`max_zoom 8.0`、`snap None`、`grid GridStyle::Dots`、`connection_radius 20.0`、`tool GraphTool::Select`（旧版缩放范围与 Vue Flow 1.48.2 的缺省吸附半径）。
  - `GraphPort.offset`：端口中心沿所在边、距该边起点（左上角）的世界距离。`Left`、`Right` 从顶边向下量，`Top`、`Bottom` 从左边向右量。`direction` 取 `Input` 或 `Output`，校验回调未判断方向时控件允许任意方向。
  - `Selection`：私有字段，派生 `Clone, Debug, Default, PartialEq, Eq`；内部保存按插入顺序去重的 `Vec<NodeId>`、`Vec<EdgeId>` 和对应 `HashSet`，使 5k 节点逐个判断选中时不是平方复杂度。方法 `new(nodes: impl IntoIterator<Item = NodeId>, edges: impl IntoIterator<Item = EdgeId>) -> Self`、`nodes(&self) -> &[NodeId]`、`edges(&self) -> &[EdgeId]`、`contains_node(&self, &NodeId) -> bool`、`contains_edge(&self, &EdgeId) -> bool`、`is_empty(&self) -> bool`。
  - 枚举 `PortSide { Top, Right, Bottom, #[default] Left }`、`PortDirection { #[default] Output, Input }`、`EdgeStyle { #[default] Bezier, Polyline }`、`GridStyle { #[default] Dots, Hidden }`、`DetailLevel { #[default] Full, Simplified }`、`GraphTool { #[default] Select, Pan, Marquee }` 派生 `Clone, Copy, Debug, Default, PartialEq, Eq, Hash`；`GraphTarget { Canvas, Node(NodeId), Edge(EdgeId) }` 与 `DropPayload { Files(Vec<PathBuf>) }` 派生 `Clone, Debug, PartialEq, Eq`。除 `PortSide` 外全部 `#[non_exhaustive]`。`PortRef` 另派生 `Eq, Hash`。这些形状与字段由模块规格的契约固定。
  - `GraphEvent` 与规格逐字一致，加 `#[non_exhaustive]`，派生 `Clone, Debug, PartialEq`。
  - `element.rs`：`NodeGraph` 全部字段私有，构建器方法签名与规格一致，后调用覆盖先调用；`impl IntoElement for NodeGraph`（`type Element = Stateful<Div>`），T1 版本只返回 `div().id(self.id)`，T5 换成完整实现。四个回调以 `Rc<dyn Fn…>` 保存，类型别名为 `pub(crate)`。
  - `data.rs`：`GraphData` 桩带私有占位字段，`new` 返回空图，`replace` 不做事；参数名加下划线前缀以免未使用警告，T4 去掉前缀。
  - `interaction.rs`：见代码草图，函数体为空或返回缺省值，参数名加下划线前缀；`preview` 返回 `&self.preview`。T6 可以再加字段。
  - `controller.rs`、`minimap.rs`：`#[non_exhaustive] pub struct GraphController {}`、`#[non_exhaustive] pub struct MiniMap {}`，不加方法；方法由 T8 按模块规格的契约添加。
- **步骤**：
  1. 把 `library/node-graph/Cargo.toml` 替换为代码草图中的内容，保留现有 `[package]` 与 `[lib] path = "src/node_graph.rs"`。
  2. 把 `src/node_graph.rs` 整体替换为私有模块声明：`mod contracts; mod controller; mod data; mod edge_path; mod element; mod interaction; mod minimap; mod render; mod spatial; mod viewport;`，再加 `pub use contracts::*;`。原来的 `pub mod contracts;` 删除，使公共面只经重导出暴露。
  3. 在 `src/contracts.rs` 写入上面「接口」列出的全部类型，末尾加 `pub use crate::{controller::GraphController, data::GraphData, element::NodeGraph, minimap::MiniMap};`。
  4. 创建 `element.rs`、`data.rs`、`interaction.rs`、`controller.rs`、`minimap.rs` 的桩，内容见「接口」与代码草图；创建其余空文件。
  5. 创建 `tests/integration/main.rs`，只写 `mod controller; mod data; mod interaction; mod render; mod support; mod support_host; mod virtualization;`，并创建 7 个空模块文件。
  6. 运行 `cargo build -p node-graph`（不带 `--locked`）写入 `Cargo.lock`，再按完成条件运行带 `--locked` 的命令。
- **代码草图**：

```toml
[package]
name = "node-graph"
version.workspace = true
edition.workspace = true
license.workspace = true
publish.workspace = true

[lib]
path = "src/node_graph.rs"

[dependencies]
gpui-kit.workspace = true
theme.workspace = true
tracing.workspace = true

[dev-dependencies]
gpui-kit = { workspace = true, features = ["test-support"] }
```

```rust
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct GraphNode {
    pub id: NodeId,
    pub position: Point,
    pub size: Option<Size>,
    pub layer: i32,
    pub ports: Vec<GraphPort>,
    pub resizable: bool,
    pub draggable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Viewport {
    pub offset: Point,
    pub zoom: f32,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct GraphConfig {
    pub min_zoom: f32,
    pub max_zoom: f32,
    pub snap: Option<f32>,
    pub grid: GridStyle,
    pub connection_radius: f32,
    pub tool: GraphTool,
}

#[derive(Clone, Debug, PartialEq)]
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
```

```rust
pub(crate) type EventHandler = Rc<dyn Fn(GraphEvent, &mut Window, &mut App)>;
pub(crate) type ConnectionValidator = Rc<dyn Fn(&PortRef, &PortRef) -> bool>;
pub(crate) type DetailResolver = Rc<dyn Fn(f32) -> DetailLevel>;
pub(crate) type NodeRenderer = Rc<dyn Fn(&NodeId, DetailLevel, &mut Window, &mut App) -> AnyElement>;

#[non_exhaustive]
pub struct NodeGraph {
    id: ElementId,
    graph: Entity<GraphData>,
    selection: Selection,
    viewport: Viewport,
    config: GraphConfig,
    on_event: Option<EventHandler>,
    validator: Option<ConnectionValidator>,
    detail_level: Option<DetailResolver>,
    node_renderer: Option<NodeRenderer>,
}
```

```rust
#[derive(Default)]
pub(crate) struct Interaction {
    preview: Preview,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Preview {
    pub(crate) moved: HashMap<NodeId, Point>,
    pub(crate) resized: Option<(NodeId, Size)>,
    pub(crate) connection: Option<ConnectionPreview>,
    pub(crate) marquee: Option<Rect>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ConnectionPreview {
    pub(crate) from: PortRef,
    pub(crate) end: Point,
    pub(crate) target: Option<PortRef>,
    pub(crate) valid: bool,
}

pub(crate) struct FrameInputs {
    pub(crate) graph: Entity<GraphData>,
    pub(crate) selection: Selection,
    pub(crate) viewport: Viewport,
    pub(crate) config: GraphConfig,
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) on_event: Option<EventHandler>,
    pub(crate) validator: Option<ConnectionValidator>,
}

impl Interaction {
    pub(crate) fn preview(&self) -> &Preview;
}

pub(crate) fn register_listeners(
    interaction: Rc<RefCell<Interaction>>,
    hitbox: Hitbox,
    inputs: Rc<FrameInputs>,
    window: &mut Window,
);
```

- **注意事项与陷阱**：
  - `#[non_exhaustive]` 结构体在 crate 外不能用结构体字面量构造，连 `..Default::default()` 也不行；测试和示例都先 `default()` 再赋字段。
  - `Arc<str>` 的 `Default` 是空串；`NodeId::default()` 只为满足 `Default` 派生，`GraphData` 把空 ID 当普通 ID 处理。
  - `NodeGraph` 不实现 `Element`，只实现 `IntoElement`；GPUI 有 `impl<T: Element> IntoElement for T` 的覆盖实现，本地类型不实现 `Element` 时可以单独实现 `IntoElement`。不使用 `#[derive(IntoElement)]`，避免宏展开依赖名为 `gpui` 的路径。
  - 桩阶段的 `dead_code` 警告是预期的：`NodeGraph` 的未读字段、`interaction` 的未使用项、`data.rs` 的占位字段。按实施者规则第 9 条处理，不得压制；T5、T6 合入后这些桩被调用，警告随之消失。
- **日志与 i18n**：无日志，本任务只有类型与桩。无 i18n，控件没有文字。
- **测试**：无新增测试。`tests/integration/main.rs` 与空模块必须能编译。
- **完成条件**：
  - `cargo build -p node-graph` 成功并更新 `Cargo.lock`；随后 `cargo build -p node-graph --locked` 成功。
  - `cargo test -p node-graph --locked` 报告 0 个测试且成功。
  - 实施者规则第 9 条的中间警告检查命令无输出。
  - `cargo fmt --check` 无输出。

### T2 视口计算

- **目的**：把坐标换算、锚点缩放、夹取、吸附和适配写成不依赖 GPUI 的纯函数，交互、控制器和测试都调用同一份实现，避免缩放漂移和舍入差异。
- **前置**：T1 的 `Point`、`Size`、`Rect`、`Viewport`、`GraphConfig`。
- **文件**：修改 `library/node-graph/src/viewport.rs`（T1 创建的空文件），写入下列函数与文件末尾的 `#[cfg(test)] mod tests`。
- **接口**（全部 `pub(crate)`，调用者为 T5、T6、T8）：

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ZoomRange {
    min: f32,
    max: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConfigIssue {
    ZoomRange,
    Snap,
    ConnectionRadius,
    Viewport,
}

pub(crate) fn sanitize_config(config: &GraphConfig) -> (GraphConfig, Vec<ConfigIssue>);
pub(crate) fn sanitize_viewport(viewport: Viewport, range: ZoomRange) -> (Viewport, Option<ConfigIssue>);
impl ZoomRange {
    pub(crate) fn from_config(config: &GraphConfig) -> ZoomRange;
    pub(crate) fn clamp(self, zoom: f32) -> f32;
}
pub(crate) fn world_to_screen(viewport: Viewport, world: Point) -> Point;
pub(crate) fn screen_to_world(viewport: Viewport, screen: Point) -> Point;
pub(crate) fn pan_by(viewport: Viewport, delta: Point) -> Viewport;
pub(crate) fn zoom_at(viewport: Viewport, anchor: Point, factor: f32, range: ZoomRange) -> Viewport;
pub(crate) fn visible_world_rect(viewport: Viewport, view: Size, overscan: f32) -> Rect;
pub(crate) fn snap_point(point: Point, grid: Option<f32>) -> Point;
pub(crate) fn wheel_zoom_factor(pixel_delta_y: Option<f32>, line_delta_y: Option<f32>) -> f32;
pub(crate) fn pinch_zoom_factor(delta: f32) -> Option<f32>;
pub(crate) fn fit_viewport(bounds: Rect, view: Size, padding: f32, range: ZoomRange) -> Viewport;
pub(crate) fn center_viewport(center: Point, zoom: f32, view: Size, range: ZoomRange) -> Viewport;
```

- **步骤**：
  1. 阅读 `git show master:apps/web/src/pages/workspace/panels/canvas/index.vue` 第 26–29 行（`snap-grid="[16, 16]"`、`min-zoom="0.2"`、`max-zoom="8"`）和函数 `zoomCanvas`。
  2. 在 `viewport.rs` 实现 `sanitize_config`：`min_zoom`、`max_zoom` 任一非有限、`min_zoom <= 0` 或 `min_zoom > max_zoom` 时两者都换成 0.2 与 8.0 并记 `ZoomRange`；`snap` 为 `Some(g)` 且 `g` 非有限或 `<= 0` 时换成 `None` 并记 `Snap`；`connection_radius` 非有限或 `< 0` 时换成 0 并记 `ConnectionRadius`。
  3. 实现 `sanitize_viewport`：`zoom` 非有限或 `<= 0` 时先取 1.0，再夹到范围内；`offset` 任一分量非有限时取 0；有任何替换就返回 `Some(ConfigIssue::Viewport)`。
  4. 实现坐标换算：`screen = world × zoom + offset`，`world = (screen − offset) / zoom`。
  5. 实现 `zoom_at`：`new_zoom = range.clamp(zoom × factor)`，`offset' = anchor − (anchor − offset) × (new_zoom / zoom)`。`factor` 非有限或 `<= 0` 时原样返回。这样锚点下的世界坐标在缩放前后不变。
  6. 实现 `visible_world_rect`：把元素矩形 `(0, 0, view)` 换到世界坐标，再向四周扩 `overscan / zoom`。
  7. 实现 `snap_point`：每个分量取 `g × floor(v / g + 0.5)`，与 JavaScript 的 `Math.round` 一致（Vue Flow `snapPosition`）。
  8. 实现 `wheel_zoom_factor`：像素增量为 `2^(dy × 0.002)`，行增量为 `2^(dy × 0.05)`，两者都缺省时为 1.0。系数来自 `zoomCanvas` 中 `deltaMode` 为 0 与 1 的两支。GPUI 的滚轮 `dy` 为正表示内容向下移动，与浏览器 `deltaY` 符号相反，所以这里不再取负。
  9. 实现 `pinch_zoom_factor`：返回 `1.0 + delta`；结果非有限或 `<= 0` 时返回 `None`。
  10. 实现 `fit_viewport`，公式取自 master 依赖的 `@vue-flow/core` 1.48.2 中 `getTransformForBounds` 与 `parsePadding`（数值参数视为比例）：每边留白 `pad_x = floor((w − w / (1 + padding)) × 0.5)`、`pad_y` 同理；`zoom = clamp(min((w − 2·pad_x) / bounds_width, (h − 2·pad_y) / bounds_height))`，`bounds_width` 或 `bounds_height` 为 0 时该轴取正无穷；`offset = (w/2 − center_x·zoom, h/2 − center_y·zoom)`，`(center_x, center_y)` 为 `bounds` 中心。`padding` 非有限或 `< 0` 时按 0 处理。
  11. 实现 `center_viewport`：`zoom` 先夹取，`offset = view/2 − center × zoom`。
- **注意事项与陷阱**：
  - 不要用 `f32::round`：它对 `-0.5` 得 `-1`，而 `Math.round(-0.5)` 得 `-0`。
  - 缩放连续进行时，每一步都从当前 `Viewport` 计算，不要累计因子后一次换算；测试用 1000 次往返验证漂移。
  - 函数不依赖 GPUI，不读全局状态，不记日志；日志由调用方（T5）在拿到 `ConfigIssue` 后统一记录。
- **日志与 i18n**：无日志，纯函数，问题以 `ConfigIssue` 返回给 T5 记录。无 i18n。
- **测试**：在 `viewport.rs` 末尾的 `#[cfg(test)] mod tests` 添加：
  - `screen_world_round_trip`：缩放取 0.2、1、8，偏移取正负值，100 个点往返误差不超过 `1e-3 × max(1, |坐标|)`。
  - `zoom_at_keeps_anchor_world_point`：同一锚点交替放大、缩小 1000 次，锚点下世界坐标漂移不超过 `1e-2`。
  - `zoom_is_clamped_to_range`：因子 1000 与 0.0001 后缩放分别等于 8 与 0.2，锚点世界坐标仍不变。
  - `invalid_config_falls_back`：`min_zoom = 0`、`max_zoom = NaN`、`snap = Some(-1)`、`connection_radius = NaN` 时返回缺省值和三条 `ConfigIssue`；`sanitize_viewport` 处理 `zoom = 0` 与 `offset.x = NaN`。
  - `snap_matches_master_rounding`：网格 16 时 `7.9 → 0`、`8 → 16`、`-8 → 0`、`-8.1 → -16`。
  - `fit_matches_master_padding_formula`：`bounds (0, 0, 1000, 500)`、视图 `800 × 600`、`padding 0.1` 得 `zoom 0.728`、`offset (36, 118)`；零宽 `bounds` 得最大缩放。
  - `wheel_and_pinch_factors_match_master`：像素 `dy = 100` 得 `2^0.2`，行 `dy = 1` 得 `2^0.05`，捏合 `0.1` 得 1.1，捏合 `-1` 得 `None`。
  - `center_viewport_clamps_zoom`：给定中心落在视图中心，缩放 20 被夹到 8。
- **完成条件**：`cargo test -p node-graph --lib --locked viewport::` 报告 8 passed；`cargo build -p node-graph --locked` 成功；实施者规则第 9 条的中间警告检查无输出。

### T3 空间索引、端口网格与连线几何

- **目的**：给虚拟化、命中、框选和端口吸附提供按近邻扩展的查询，并用暴力扫描对照证明结果一致；连线路径几何在这里定义一次，绘制和命中共用。
- **前置**：T1 的 `Point`、`Rect`、`NodeId`、`EdgeId`、`PortRef`、`PortSide`、`EdgeStyle`。
- **文件**：修改 `library/node-graph/src/edge_path.rs` 与 `library/node-graph/src/spatial.rs`（T1 创建的空文件），各自末尾带 `#[cfg(test)] mod tests`。
- **接口**（全部 `pub(crate)`，调用者为 T4）：

```rust
pub(crate) fn port_anchor(node_position: Point, node_size: Size, side: PortSide, offset: f32) -> Point;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EdgeGeometry {
    pub(crate) style: EdgeStyle,
    pub(crate) from: Point,
    pub(crate) from_side: PortSide,
    pub(crate) to: Point,
    pub(crate) to_side: PortSide,
    pub(crate) points: Vec<Point>,
    pub(crate) samples: Vec<Point>,
    pub(crate) bounds: Rect,
}

impl EdgeGeometry {
    pub(crate) fn compute(style: EdgeStyle, from: Point, from_side: PortSide, to: Point, to_side: PortSide) -> EdgeGeometry;
    pub(crate) fn distance_to(&self, point: Point) -> f32;
}

pub(crate) struct SpatialIndex<K> { }
impl<K: Clone + Eq + Hash> SpatialIndex<K> {
    pub(crate) fn new() -> Self;
    pub(crate) fn insert(&mut self, key: K, rect: Rect, order: u32);
    pub(crate) fn update(&mut self, key: &K, rect: Rect, order: u32);
    pub(crate) fn remove(&mut self, key: &K);
    pub(crate) fn query(&self, area: Rect) -> Vec<K>;
    pub(crate) fn rect(&self, key: &K) -> Option<Rect>;
    pub(crate) fn len(&self) -> usize;
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PortHit {
    pub(crate) port: PortRef,
    pub(crate) position: Point,
    pub(crate) side: PortSide,
}

pub(crate) struct PortGrid { }
impl PortGrid {
    pub(crate) fn new() -> Self;
    pub(crate) fn set_node_ports(&mut self, node: &NodeId, ports: Vec<(PortRef, Point, PortSide, (u32, u32))>);
    pub(crate) fn remove_node(&mut self, node: &NodeId);
    pub(crate) fn nearest(&self, point: Point, radius: f32, exclude: Option<&PortRef>) -> Option<PortHit>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MarqueeRule {
    Partial,
    Contain,
}

pub(crate) fn marquee_selects(node: Rect, marquee: Rect, rule: MarqueeRule) -> bool;
```

- **步骤**：
  1. 阅读 `git show master:patches/vueFlowCore.patch` 中新增的 `createHandleIndex`、`getClosestHandle`，以及 `git show master:apps/web/src/pages/workspace/panels/canvas/index.vue` 末尾的 `defaultEdgeOptions`（`type: "simplebezier"`、`interactionWidth: 40`）。
  2. 在 `edge_path.rs` 实现 `port_anchor`：`Left (x, y + offset)`，`Right (x + w, y + offset)`，`Top (x + offset, y)`，`Bottom (x + offset, y + h)`。
  3. 在 `edge_path.rs` 实现 `EdgeStyle::Bezier`，与 Vue Flow `getSimpleBezierPath` 相同：源控制点在源边为 `Left`/`Right` 时为 `((sx + tx) / 2, sy)`，为 `Top`/`Bottom` 时为 `(sx, (sy + ty) / 2)`；目标控制点以目标边按同一规则、交换源与目标求得。`points` 依次存 `[from, 源控制点, 目标控制点, to]`。`samples` 为三次贝塞尔在 `t = 0, 1/24, …, 1` 的 25 个点。
  4. 在 `edge_path.rs` 实现 `EdgeStyle::Polyline`：源边为 `Left`/`Right` 时 `points = [from, (mx, from.y), (mx, to.y), to]`，`mx = (from.x + to.x) / 2`；为 `Top`/`Bottom` 时 `points = [from, (from.x, my), (to.x, my), to]`。`samples = points`。
  5. `bounds` 取 `samples` 的包围盒；`distance_to` 取点到相邻采样点线段的最小距离。
  6. 在 `spatial.rs` 实现 `SpatialIndex`：均匀网格，单元边长常量 `INDEX_CELL_SIZE = 256.0`，单元键 `(i32, i32)`；一个项覆盖超过 64 个单元时改放进「超大项」列表，每次查询都检查它。`query` 返回与查询矩形闭区间相交（含零面积矩形贴边）的项，去重后按 `order` 升序，`order` 相同时按插入先后。
  7. 在 `spatial.rs` 实现 `PortGrid`：单元边长常量 `PORT_CELL_SIZE = 32.0`；`nearest` 遍历覆盖 `[point − radius, point + radius]` 的全部单元，跳过 `exclude`，候选条件为距离平方 `<= radius²`，取距离平方最小者，相等时取 `(节点序号, 端口序号)` 字典序较小者。查询前把 `radius` 夹到 `PORT_QUERY_MAX_RADIUS = 1024.0` 世界单位（约 65×65 个单元），巨大有限半径不会遍历海量单元。`radius` 非有限或 `< 0` 时返回 `None`。
  8. 在 `spatial.rs` 实现 `marquee_selects`：`Partial` 要求 `intersection_area > 0`，`Contain` 要求 `marquee.contains_rect(node)`。零尺寸节点在 `Partial` 下永不入选，在 `Contain` 下位于框内即入选。
- **注意事项与陷阱**：
  - 旧补丁按吸附半径设格宽、只查九宫格；这里改为固定格宽、按半径覆盖单元，查询结果相同，但端口网格不必随 `GraphConfig.connection_radius` 重建。旧补丁的 `reach = radius + 250` 节点包围盒过滤对边上的端口不起作用，丢弃。
  - 旧版在同距时优先「与起点类型相反」的端口；本包的端口有 `direction`，合法性由校验回调判断，同距只按稳定顺序。
  - 旧版 `getNodesInside` 会把未测量的节点一律算入框选；这里有意改为零尺寸节点不随部分相交入选，因为旧行为会选中框外的未测量节点。
  - 坐标转单元用 `floor` 后转 `i32`，转换前把值夹到 `i32` 可表示范围，避免极端坐标溢出。
  - 去重不要用每次分配的 `HashSet`：查询结果先收集再排序去重即可。
- **日志与 i18n**：无日志，纯数据结构，计数日志由 T4 在调用处发出。无 i18n。
- **测试**：用测试内 20 行左右的 xorshift 生成器（固定种子），不引入随机数依赖。
  - `edge_path.rs`：`simple_bezier_controls_match_master`（源 `(0, 0) Right`、目标 `(100, 50) Left` 的控制点为 `(50, 0)`、`(50, 50)`）、`polyline_points_follow_source_side`、`port_anchor_per_side`、`distance_to_path_respects_samples`。
  - `spatial.rs`：
    - `spatial_query_matches_brute_force`：2000 个随机矩形，含 50 个覆盖超过 64 个单元的超大项，500 个随机查询结果与暴力扫描逐项相同（含顺序）。
    - `spatial_update_and_remove_keep_results_consistent`：随机移动、删除 500 次后再对照。
    - `port_grid_matches_brute_force`：2000 个节点、每节点 0–4 个端口，坐标量化为 4 的倍数以制造同距；半径取 0、8、20、50；5000 个查询的结果（端口与位置）与暴力扫描逐项相同。
    - `port_tie_prefers_lower_order`：两个端口重叠时返回序号较小者。
    - `excluded_port_is_skipped`。
    - `invalid_radius_returns_none`：半径 `NaN` 与 `-1`。
    - `huge_radius_is_bounded`：半径 `f32::MAX` 在 1 秒内返回并命中端口。
    - `marquee_partial_and_contain_rules`：贴边零面积不入选，重叠 1 单位入选，`Contain` 要求完全包含，零尺寸节点的两种规则。
    - `port_query_timing_report`：标 `#[ignore]`，5000 个节点各 4 个端口，10000 次查询，把平均与 p95 耗时（微秒）用 `writeln!` 写到 `std::io::stderr()`，写入失败时测试失败；供 T9 的人工计时使用。
- **完成条件**：`cargo test -p node-graph --lib --locked edge_path::` 报告 4 passed；`cargo test -p node-graph --lib --locked spatial::` 报告 8 passed、1 ignored；`cargo build -p node-graph --locked` 成功；实施者规则第 9 条的中间警告检查无输出。

### T4 `GraphData` 受控投影

- **目的**：实现调用方持有的常驻图投影，`replace` 只更新变化项的索引和几何，平移、缩放与框选因此可以复用它；非法输入被忽略且不 panic。
- **前置**：T1 的公共类型与 `GraphData` 桩；T3 的 `SpatialIndex`、`PortGrid`、`EdgeGeometry`、`port_anchor`、`marquee_selects`。
- **文件**：
  | 路径 | 操作 | 用途 |
  |---|---|---|
  | `library/node-graph/src/data.rs` | 修改（整体替换桩） | `GraphData` 实现与 `#[cfg(test)] mod tests` |
  | `library/node-graph/tests/integration/support.rs` | 修改（T1 的空文件） | `EventLog` 计数订阅者与图夹具 |
  | `library/node-graph/tests/integration/data.rs` | 修改（T1 的空文件） | 集成测试 |
- **接口**：公共签名与规格一致：`GraphData::new(nodes: Vec<GraphNode>, edges: Vec<GraphEdge>) -> Self`、`GraphData::replace(&mut self, nodes: Vec<GraphNode>, edges: Vec<GraphEdge>)`。crate 内接口（调用者为 T5、T6、T8）：

```rust
pub(crate) fn node(&self, id: &NodeId) -> Option<&GraphNode>;
pub(crate) fn node_rect(&self, id: &NodeId) -> Option<Rect>;
pub(crate) fn node_sequence(&self, id: &NodeId) -> Option<u32>;
pub(crate) fn nodes_in(&self, area: Rect) -> Vec<NodeId>;
pub(crate) fn node_at(&self, point: Point, selection: &Selection) -> Option<NodeId>;
pub(crate) fn nodes_in_marquee(&self, marquee: Rect) -> Vec<NodeId>;
pub(crate) fn edge(&self, id: &EdgeId) -> Option<&GraphEdge>;
pub(crate) fn edge_geometry(&self, id: &EdgeId) -> Option<&EdgeGeometry>;
pub(crate) fn edges_in(&self, area: Rect) -> Vec<EdgeId>;
pub(crate) fn edges_of_node(&self, id: &NodeId) -> &[EdgeId];
pub(crate) fn edge_at(&self, point: Point, tolerance: f32) -> Option<EdgeId>;
pub(crate) fn port(&self, port: &PortRef) -> Option<PortHit>;
pub(crate) fn nearest_port(&self, point: Point, radius: f32, exclude: Option<&PortRef>) -> Option<PortHit>;
pub(crate) fn content_bounds(&self, nodes: Option<&[NodeId]>) -> Option<Rect>;
pub(crate) fn draw_order(&self, nodes: &mut [NodeId], selection: &Selection);
pub(crate) fn node_count(&self) -> usize;
pub(crate) fn edge_count(&self) -> usize;
```

  - 节点矩形：`size` 为 `Some` 时为 `(position, size)`，为 `None` 时为位于 `position` 的零尺寸矩形。
  - 绘制顺序键为 `(layer, 是否选中, 输入序号)` 升序；`node_at` 返回包含该点的节点中键最大的一个。
  - `edge_at` 在 `edges_in(point ± tolerance)` 的候选中取 `distance_to <= tolerance` 的最近者，距离相同取输入序号小者。
  - `nodes_in_marquee` 用 `MarqueeRule::Partial`，结果按输入序号。
  - `content_bounds(None)` 为全部节点矩形的并集，`Some(ids)` 只并集存在的节点；没有节点时为 `None`。
  - 未测量（`size` 为 `None`）的节点不登记端口，其连线没有几何，不绘制也不参与命中，与旧补丁只索引有尺寸节点一致。
- **步骤**：
  1. 阅读 `git show master:patches/vueFlowCore.patch` 的 `createGraphNodes` 改动（重复 ID 保留第一个）与 `createHandleIndex`（只索引有尺寸的节点），以及 `git show master:apps/web/src/pages/workspace/panels/canvas/canvasHost.vue`：画布隐藏时不销毁；本包的对应保证是 `GraphData` 是调用方持有的实体，与 `NodeGraph` 元素的挂载无关。
  2. 在 `data.rs` 定义私有记录：节点记录（`GraphNode`、输入序号、矩形）、连线记录（`GraphEdge`、输入序号、`Option<EdgeGeometry>`）、`HashMap<NodeId, usize>`、`HashMap<EdgeId, usize>`、节点到连线的反查表、节点索引 `SpatialIndex<NodeId>`、连线索引 `SpatialIndex<EdgeId>`、`PortGrid`、已告警原因集合、是否已发过慢更新告警。
  3. 写一个过滤函数，按输入顺序接受节点与连线：重复节点 ID 保留第一个（原因 `duplicate_node`）；同一节点内重复端口 ID 保留第一个（`duplicate_port`）；位置、尺寸、端口偏移含非有限值或尺寸为负的节点整体丢弃（`invalid_geometry`）；重复连线 ID 保留第一个（`duplicate_edge`）；端点节点不存在（`missing_node`）或端口不存在（`missing_port`）的连线丢弃。
  4. 实现 `new`：过滤后一次建立全部记录、索引与几何，记录 `trace` 事件 `graph projection built` 和 `spatial index rebuilt`，每算一条几何记录一次 `edge geometry computed`。
  5. 实现 `replace`：过滤新输入后与现有记录逐项比较。节点 `GraphNode` 与输入序号都相等时完全复用；只有序号变化时只更新索引中的 `order`；位置、尺寸或端口变化时更新节点索引项和端口网格，并把它的连线标记为需重算。删除消失的节点和连线。连线本身相等且两端节点都未标记时复用几何，否则重算。结束时记录一次 `graph projection updated`，字段为变化与删除的节点数和连线数。
  6. 用 `std::time::Instant` 计时 `replace`，超过常量 `REPLACE_BUDGET = 16 ms` 时：本实例第一次记 `warn`，之后记 `debug`。
  7. 在 `data.rs` 的 `#[cfg(test)] mod tests` 写单元测试；在 `support.rs` 写计数订阅者与夹具；在 `tests/integration/data.rs` 写集成测试。
- **代码草图**（`support.rs` 的公共辅助）：

```rust
pub struct RecordedEvent {
    pub level: tracing::Level,
    pub message: String,
    pub fields: Vec<(String, String)>,
}

pub fn capture<R>(run: impl FnOnce() -> R) -> (R, Vec<RecordedEvent>);
pub fn count(events: &[RecordedEvent], message: &str) -> usize;
pub fn grid_graph(columns: usize, rows: usize, spacing: f32, size: Option<Size>) -> (Vec<GraphNode>, Vec<GraphEdge>);
```

`grid_graph` 生成 `columns × rows` 个节点，ID 为 `n-<行>-<列>`，位置为 `(列 × spacing, 行 × spacing)`；每个节点有 `Left` 端口 `in` 与 `Right` 端口 `out`，偏移为尺寸高度的一半（`size` 为 `None` 时为 0）；每个节点的 `out` 连到同行右侧邻居的 `in`，连线 ID 为 `e-<行>-<列>`，共 `(columns − 1) × rows` 条。

- **注意事项与陷阱**：
  - 「每个原因每个会话一次」在本施工单中解释为每个 `GraphData` 实例一次（每个打开的图）；同一原因在同一次 `replace` 中出现多次，也只记一次。
  - `replace` 绝不重建整张索引；即便所有节点都变了，也逐项更新，只是数量多。T7 依赖「纯视口更新零重建」的计数，所以「`spatial index rebuilt`」只能出现在 `new` 里。
  - 节点被删除后，引用它的连线在同一次 `replace` 的过滤中就会因 `missing_node` 被丢弃，不要在删除阶段再单独处理。
  - 不在 `info` 及以上记录节点或连线 ID；`warn` 只带原因与计数。
  - `GraphData` 不持有 GPUI 类型，不读主题，不发 `GraphEvent`。
  - `support.rs` 的计数订阅者自己实现 `tracing::Subscriber`（`enabled` 返回 `true`，`max_level_hint` 返回 `TRACE`，`event` 里用 `Visit` 读取 `message` 与其他字段，`new_span` 返回递增 ID，其余方法空实现），用 `tracing::subscriber::with_default` 安装在当前线程，不引入 `tracing-subscriber`。GPUI 测试在同一线程运行，因此能捕获元素里的事件。
- **日志与 i18n**：

  | 级别 | 消息 | 字段 | 时机 |
  |---|---|---|---|
  | `debug` | `graph data created` | `nodes`、`edges`、`duration_us` | `new` 结束 |
  | `trace` | `graph projection built` | `nodes`、`edges` | `new` 内 |
  | `trace` | `spatial index rebuilt` | `items` | `new` 内 |
  | `trace` | `graph projection updated` | `changed_nodes`、`removed_nodes`、`changed_edges`、`removed_edges` | 每次 `replace` |
  | `trace` | `edge geometry computed` | 无 | 每算一条几何 |
  | `warn` | `ignored invalid graph input` | `reason`、`ignored` | 每个实例每个原因一次 |
  | `warn`，之后 `debug` | `graph projection update exceeded budget` | `duration_ms`、`nodes`、`edges` | `replace` 超过 16 ms |

  无 i18n：没有用户可见文字。
- **测试**：
  - `data.rs` 单元测试：`duplicate_ids_keep_first`、`dangling_edges_are_ignored`、`moved_node_updates_node_port_and_edge_index`（移动后 `node_at`、`nearest_port`、`edge_at` 在新位置命中、旧位置不命中）、`reordered_nodes_update_draw_order`、`unsized_node_has_no_ports_or_edge_geometry`。
  - `tests/integration/data.rs`：
    - `new_builds_projection_once`：`grid_graph(100, 1, 200.0, Some(…))` 的 100 个节点、99 条连线，`graph projection built` 与 `spatial index rebuilt` 各 1 次，`edge geometry computed` 99 次。
    - `identical_replace_does_no_work`：以相同数据 `replace`，几何计算 0 次、`spatial index rebuilt` 0 次，`graph projection updated` 的变化计数全为 0。
    - `moving_one_node_recomputes_only_its_edges`：只移动中间一个有 2 条连线的节点，几何计算恰好 2 次。
    - `invalid_input_warns_once_per_reason`：两次 `replace` 都含重复节点和悬空连线，`ignored invalid graph input` 共 2 条，`reason` 分别为 `duplicate_node` 与 `missing_node`，过程不 panic。
- **完成条件**：`cargo test -p node-graph --lib --locked data::` 报告 5 passed；`cargo test -p node-graph --test integration --locked data::` 报告 4 passed；`cargo build -p node-graph --locked` 成功；实施者规则第 9 条的中间警告检查无输出。

### T5 GPUI 元素与绘制

- **目的**：把投影画到屏幕：只为可见节点调用渲染回调，按视口变换定位并缩放节点内容，绘制网格、连线、端口和预览，并把测量结果回传；交互监听在这里登记，由 T6 实现。
- **前置**：T2 全部函数；T4 的 crate 内接口；T1 的 `interaction` 接口桩；theme 施工单中提供画布令牌的任务与提供 `ThemeRegistry::resolve` 的任务。
- **文件**：
  | 路径 | 操作 | 用途 |
  |---|---|---|
  | `library/node-graph/src/element.rs` | 修改 | 完整的 `IntoElement`、`GraphCanvas`、元素状态 |
  | `library/node-graph/src/render.rs` | 修改（T1 空文件） | 绘制函数与 `#[cfg(test)] mod tests` |
  | `library/node-graph/tests/integration/support_host.rs` | 修改（T1 空文件） | 测试宿主 |
  | `library/node-graph/tests/integration/render.rs` | 修改（T1 空文件） | 集成测试 |
- **接口**：
  - 公共：`NodeGraph` 的全部构建器方法行为生效；`node_renderer` 未设置时节点只画外框；`detail_level` 未设置时总是 `DetailLevel::Full`。
  - crate 内：

```rust
pub(crate) struct GraphCanvas { }
impl Element for GraphCanvas {
    type RequestLayoutState = ();
    type PrepaintState = CanvasFrame;
}

pub(crate) struct CanvasFrame { }

pub(crate) const OVERSCAN_PX: f32 = 200.0;
pub(crate) const PORT_DIAMETER_PX: f32 = 8.0;
pub(crate) const MIN_GRID_SPACING_PX: f32 = 12.0;

pub(crate) fn grid_spacing(grid_size: f32, zoom: f32) -> f32;
pub(crate) fn grid_dots(view: Size, viewport: Viewport, spacing_world: f32) -> Vec<Point>;
pub(crate) fn paint_background(bounds: Bounds<Pixels>, viewport: Viewport, grid: GridStyle, theme: &AppTheme, window: &mut Window);
pub(crate) fn paint_edge(geometry: &EdgeGeometry, viewport: Viewport, origin: PixelPoint, width: Pixels, color: Hsla, window: &mut Window) -> bool;
pub(crate) fn paint_node_frame(bounds: Bounds<Pixels>, zoom: f32, selected: bool, theme: &AppTheme, window: &mut Window);
pub(crate) fn paint_ports(ports: &[PixelPoint], theme: &AppTheme, window: &mut Window);
pub(crate) fn paint_connection_preview(from: &PortHit, preview: &ConnectionPreview, target: Option<&PortHit>, viewport: Viewport, origin: PixelPoint, theme: &AppTheme, window: &mut Window) -> bool;
pub(crate) fn paint_marquee(marquee: Rect, viewport: Viewport, origin: PixelPoint, theme: &AppTheme, window: &mut Window);
```

  - `paint_connection_preview` 额外接收源端口与目标端口的 `PortHit`：源端点在 `ConnectionPreview` 中没有位置，目标端的边也必须从投影解析，二者由 `element.rs` 在绘制前从 `GraphData` 取得。只有合法目标才传入 `Some`，否则终点用 `preview.end`、目标边取源边的对边。

  - 元素状态 `CanvasState`（经 `window.with_element_state` 按 `GraphCanvas` 的全局 ID 保存）：`Rc<RefCell<Interaction>>`、已上报测量 `HashMap<NodeId, Size>`、已告警原因集合、缺省主题缓存 `Option<Rc<AppTheme>>`、是否已记创建日志。
- **步骤**：
  1. 在 `element.rs` 把 `into_element` 改为返回 `div().id(id).size_full().relative().overflow_hidden().on_drop::<ExternalPaths>(…).child(GraphCanvas { … })`。拖放回调把 `window.mouse_position()` 减去元素原点再换成世界坐标，原点经一个 `Rc<Cell<PixelPoint>>` 从 `GraphCanvas` 的 `prepaint` 传给回调，回调发出 `GraphEvent::Drop { position, payload: DropPayload::Files(paths) }`。
  2. `GraphCanvas::id` 返回 `Some(ElementId::Name("node-graph-canvas".into()))`；`request_layout` 请求 `size_full` 的布局。
  3. `prepaint`：读取 `graph.read(cx)`；用 `sanitize_config` 与 `sanitize_viewport` 净化输入，新问题按原因记一次 `warn`；用 `visible_world_rect(viewport, 元素尺寸, OVERSCAN_PX)` 查询可见节点与连线；用 `draw_order` 排序；先 `window.insert_hitbox(bounds, HitboxBehavior::Normal)`，再处理节点，使节点内容的命中区在画布之上。
  4. 对每个可见节点：调用解析器 `detail_level(zoom)`，调用 `node_renderer(&id, level, window, cx)`；在 `window.with_rem_size(Some(基准 rem × zoom), …)` 内调用 `layout_as_root`，有尺寸时可用空间为 `(size − 2 × node_padding) × zoom` 的确定值，无尺寸时为 `MinContent`；再在同一 rem 下 `prepaint_at(内容原点)`。拖动预览中的节点用 `Preview.moved` 的位置，缩放预览中的节点用 `Preview.resized` 的尺寸，端口圆点用同一预览位置与尺寸计算。
  5. 测量：内容布局尺寸除以 `zoom` 再加 `2 × node_padding` 得外框世界尺寸。与 `GraphNode.size` 在任一维相差超过 0.5，且与上次上报值不同，就记入状态并用 `window.defer(cx, …)` 发出 `NodeMeasured`。
  6. `prepaint` 末尾构造 `Rc<FrameInputs>`（净化后的配置、视口、选择、图实体、元素边界和两个回调），连同命中区、已布局的节点元素、可见连线列表放进 `CanvasFrame` 返回。
  7. `paint`：先调用 `interaction::register_listeners(状态.interaction, hitbox, frame.inputs, window)` 登记监听（`Window::on_mouse_event` 只能在 paint 阶段调用）；再在 `window.with_content_mask(Some(ContentMask { bounds }), …)` 内依次画背景与网格、可见连线、节点（外框 → 在同一 rem 下 `paint` 内容 → 端口）、选中且可缩放节点右下角 10 px 方形手柄、连线预览、框选矩形。
  8. 主题：`cx.try_global::<AppTheme>()`；缺失时用 `ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)` 生成并缓存在元素状态，首次记 `warn`。每帧都读全局，不跨帧缓存全局主题的副本（theme 规格要求）。
  9. 在 `render.rs` 实现绘制：
     - 背景：`surface.canvas` 填满。网格（`GridStyle::Dots`）：世界间距取 `style.canvas.grid_size`，`grid_spacing` 在屏幕间距小于 `MIN_GRID_SPACING_PX` 时把世界间距连续乘 2；点为直径 `style.canvas.grid_dot` 的圆形 `paint_quad`，颜色 `canvas.grid`，位于世界间距整数倍处。`GridStyle::Hidden` 只画背景。
     - 连线：常规为 `style.canvas.edge_width` 宽的 `canvas.edge`；连线被选中、或任一端节点被选中或正在拖动时为 `style.canvas.edge_active_width` 宽的 `canvas.edge_active`（对应旧版 `edgeNodeActive`）。用 `PathBuilder::stroke(px(width))`，`move_to` 后贝塞尔用 `cubic_bezier_to`、折线用 `line_to`，`build()` 失败时跳过该边并返回 `false`。连到拖动中节点的连线用预览位置临时计算几何，不写回 `GraphData`。
     - 节点外框：先 `paint_drop_shadows(theme.shadow(Elevation::Node))`，再画 `surface.node` 填充；填充后调用 `window.paint_inset_shadows(bounds, corners, &shadows)` 画 Tactile 的顶部内高光（`paint_drop_shadows` 会跳过 inset 项）；然后画 `style.border.width` 宽的 `border.default` 边框（选中时边框换成 `canvas.edge_active`，并叠一层 `state.selected` 填充），圆角 `style.radius.md × zoom`。
     - 端口：直径 `PORT_DIAMETER_PX` 的 `canvas.port` 圆点。
     - 连线预览：起点为源端口，终点为预览的 `end`；有合法目标时用目标端口的边，否则用源边的对边；颜色与宽度同激活连线。
     - 框选：`state.selected` 填充，1 px `canvas.edge_active` 边框。
  10. 在 `support_host.rs` 写测试宿主：`Host` 视图持有 `Entity<GraphData>`、`Selection`、`Viewport`、`GraphConfig`、事件记录 `Rc<RefCell<Vec<GraphEvent>>>`、渲染记录 `Rc<RefCell<Vec<NodeId>>>`、是否应用事件 `apply_events`、校验器返回值 `accept_connections`、细节阈值；`render` 返回 `div().size_full().child(NodeGraph…)`。渲染回调返回 `div().size_full().debug_selector(…"node-{id}"…)` 并记录 ID。事件回调经 `WeakEntity<Host>` 记录事件；`apply_events` 为真时按受控方式应用 `NodesMoved`、`NodeResized`、`NodeMeasured`（改写 `GraphData`）、`ViewportChanged`、`SelectionChanged`。提供 `open_host(cx: &mut TestAppContext, nodes, edges) -> (Entity<Host>, &mut VisualTestContext)`：先 `cx.set_global` 缺省主题，再 `add_window_view`，`simulate_resize` 到 `1000 × 800`，`run_until_parked`。
- **代码草图**：

```rust
impl IntoElement for NodeGraph {
    type Element = Stateful<Div>;
    fn into_element(self) -> Stateful<Div>;
}
```

- **注意事项与陷阱**：
  - `PathBuilder::cubic_bezier_to(to, control_a, control_b)` 的第一个参数是终点，不是控制点。
  - `Window::with_rem_size` 只能在 prepaint 或 paint 阶段调用；先在外层读出基准 `window.rem_size()`，嵌套调用里读到的是被覆盖的值。节点内容的布局、prepaint、paint 三个阶段都要包在同一个 rem 下，否则文字大小在 paint 时不一致。调用方必须用 rem 单位写节点内容才会随缩放（见 Q7）。
  - 调用用户回调前释放对 `graph` 的读借用和对状态 `RefCell` 的借用；用户回调可能更新 `GraphData` 或调用控制器，持有借用会 panic。prepaint 里不直接调用事件回调，统一用 `window.defer`。
  - `insert_hitbox` 只能在 prepaint 阶段调用，且必须在节点 `prepaint_at` 之前；`on_mouse_event` 与所有 `paint_*` 只能在 paint 阶段调用。
  - 不要为不可见节点调用渲染回调，也不要为它们创建 `AnyElement`；T7 用渲染记录核对这一点。
  - `layer`、选中状态只影响绘制顺序，不改变 `GraphData`。
  - 测量回传遵循「首帧用提示尺寸，测量后下一帧更新」：首帧按 `GraphNode.size`（或内容本身尺寸）布局，事件在帧后发出，调用方更新数据后下一帧生效（规格待定问题之一，见 Q8）。
- **日志与 i18n**：

  | 级别 | 消息 | 字段 | 时机 |
  |---|---|---|---|
  | `debug` | `node graph created` | `nodes`、`edges` | 元素状态首次创建 |
  | `warn` | `invalid graph config` | `reason`（`zoom_range`、`snap`、`connection_radius`、`viewport`） | 每个元素状态每个原因一次 |
  | `warn` | `theme global missing` | 无 | 每个元素状态一次 |
  | `warn` | `edge path skipped` | `count` | 每个元素状态首次出现 `PathBuilder::build` 失败时一次 |
  | `trace` | `node graph frame` | `visible_nodes`、`visible_edges`、`zoom` | 每帧 |

  无 i18n：画布不画文字，节点无障碍标签由调用方在节点元素中提供。
- **测试**：
  - `render.rs` 单元测试：`grid_spacing_doubles_below_minimum`（16 在缩放 0.2 时变为 64）、`grid_dots_align_to_world_multiples`。
  - `tests/integration/render.rs`（`#[gpui_kit::test]`，`cx: &mut TestAppContext`）：
    - `node_elements_follow_viewport_transform`：`cx.debug_bounds("node-a")` 的原点等于 `世界位置 × zoom + offset + node_padding × zoom`，尺寸等于 `(size − 2 × padding) × zoom`。
    - `node_content_scales_with_zoom`：渲染回调里放一个 `w(rems(4.))` 的子元素，缩放 2 时宽度为缩放 1 时的 2 倍。
    - `detail_level_resolver_receives_zoom`：解析器在缩放低于 0.5 时返回 `Simplified`，渲染回调收到的级别随之变化。
    - `unmeasured_node_reports_measured_size_once`：`size` 为 `None` 的节点产生一次 `NodeMeasured`，宿主应用后再次渲染不再产生。
    - `missing_theme_warns_once_and_renders`：不设全局主题，渲染两帧，`theme global missing` 恰好 1 次，节点仍被渲染。
- **完成条件**：`cargo test -p node-graph --lib --locked render::` 报告 2 passed；`cargo test -p node-graph --test integration --locked render::` 报告 5 passed；实施者规则第 9 条的中间警告检查无输出，且 `element.rs`、`render.rs` 没有任何警告；`cargo fmt --check` 无输出。

### T6 交互与事件

- **目的**：把指针、滚轮、捏合和拖放转换成 `GraphEvent`，并在受控模式下只用本地预览表现拖动；松手时才上报最终结果，调用方不应用时节点自然回到原位。
- **前置**：T5 的元素、`FrameInputs` 的填充与监听登记；T4 的命中接口；T2 的视口函数。
- **文件**：修改 `library/node-graph/src/interaction.rs`（替换 T1 的桩体，保留桩中的全部签名）；修改 `library/node-graph/tests/integration/interaction.rs`（T1 的空文件）写入测试。
- **接口**：保持 T1 的 `Interaction`、`Preview`、`ConnectionPreview`、`FrameInputs`、`register_listeners` 签名不变。新增 crate 内常量：

```rust
pub(crate) const DRAG_THRESHOLD_PX: f32 = 1.0;
pub(crate) const PORT_HIT_RADIUS_PX: f32 = 8.0;
pub(crate) const EDGE_HIT_TOLERANCE_PX: f32 = 20.0;
pub(crate) const RESIZE_HANDLE_PX: f32 = 10.0;
pub(crate) const MIN_NODE_SIZE: f32 = 10.0;
```

- **行为表**（`GraphConfig.tool` 决定左键拖动行为；`Space` 等按键由 `ui` 切换传入的 `Pan`；`Shift`/Cmd 追加选择由控件处理）：

  | 输入 | 命中顺序与条件 | 结果 |
  |---|---|---|
  | 左键按下 | 端口（`PORT_HIT_RADIUS_PX / zoom` 内）> 选中的可缩放节点的右下角手柄 > 最上层节点 > 连线（`EDGE_HIT_TOLERANCE_PX / zoom` 内）> 空白 | 进入对应的「按下」状态，尚不发事件 |
  | 左键拖过 `DRAG_THRESHOLD_PX` | 按下在节点上 | 节点已选中时拖动全部选中且 `draggable` 的节点，否则只拖该节点（`selectNodesOnDrag = false`）；`draggable = false` 的节点不动；预览位置为 `snap_point(起点 + 指针位移 / zoom)`，逐节点吸附 |
  | 左键松开 | 节点拖动中 | 发出一次 `NodesMoved`，含全部被拖节点的最终位置；清空预览 |
  | 左键拖动并松开 | 按下在端口上 | 预览随指针；`nearest_port(指针世界坐标, connection_radius / viewport.zoom, Some(起点))` 命中且校验器返回 `true`（未设置校验器视为 `true`）时为合法目标。松开时合法则发出 `Connected { from, to }`；不合法且指针下没有节点时发出 `ConnectionDropped { from, position }`；不合法且指针在节点上时不发事件 |
  | 左键拖动并松开 | 按下在缩放手柄上 | 预览尺寸为起始尺寸加位移 / zoom，每维不小于 `MIN_NODE_SIZE`；松开时发出一次 `NodeResized` |
  | 左键拖动 | 按下在空白、`tool == Marquee` | 框选：预览矩形为起点与当前点的世界矩形，`nodes_in_marquee` 结果变化时发出 `SelectionChanged`（旧版框选实时更新选择） |
  | 左键拖动 | `tool == Pan` | 平移：视口为起始视口加总位移，每次移动发出 `ViewportChanged` |
  | 左键单击（未超过阈值） | 节点 / 连线 / 空白 | 选择变为仅该节点 / 仅该连线 / 清空；`Shift` 或 `Cmd` 时改为追加或移除；与当前选择相同时不发事件 |
  | Delete / Backspace | 选区含连线 | 发出一次 `EdgeRemoveRequested`，携带全部选中连线 |
  | 左键双击（`click_count == 2`） | 节点 / 连线 / 空白 | `NodeActivated` / `EdgeActivated` / `CanvasDoubleClicked`（空白双击由 T10 接入） |
  | 中键拖动 | 任意位置 | 平移：视口为起始视口加总位移，每次移动发出 `ViewportChanged` |
  | 右键按下 | 节点 > 连线 > 空白 | `ContextMenu { target, position }`，`target` 为 `Node`、`Edge` 或 `Canvas` |
  | 滚轮，无 `control` 修饰 | 指针在画布命中区内 | 平移，位移为 `delta.pixel_delta(window.line_height())`，发出 `ViewportChanged` |
  | 滚轮，按住 `control` | 同上 | 以指针为锚点按 `wheel_zoom_factor` 缩放，发出 `ViewportChanged` |
  | 捏合 | 同上 | 以捏合中心为锚点按 `pinch_zoom_factor` 缩放 |
  | 文件拖放 | 画布区域 | `Drop { position, payload: DropPayload::Files }`（T5 已接线） |
  | 移动事件中 `pressed_button` 为 `None` 而交互仍在进行 | 任意 | 取消：清空预览，不发事件 |

- **步骤**：
  1. 阅读 master：`apps/web/src/pages/workspace/panels/canvas/index.vue` 的模板属性（`panOnDrag`、`selectionKeyCode`、`:selectionMode="SelectionMode.Partial"`、`:selectNodesOnDrag="false"`、`:zoom-on-double-click="false"`、`:panOnScroll`、`connection-mode` 为 `Strict`）、函数 `zoomCanvas`、`updateCanvasSelection`、`dragFilesOver`、`dropFiles`；`apps/web/src/lib/canvasShortcuts.ts` 的 `defaultCanvasShortcuts`（`zoom: "Ctrl"`、`pan: "Space"`、`selection: "None"`、`multiSelection: ""`）；`apps/web/src/pages/workspace/panels/canvas/components/nodeMenu.vue` 的 `flow.onConnectEnd`（只在未连成且松手处是空白画布时打开菜单）。Vue Flow 1.48.2 的缺省值 `nodeDragThreshold: 1`、`connectionRadius: 20` 已写进常量与 `GraphConfig::default`。
  2. 在 `interaction.rs` 定义私有状态枚举：空闲、按下（目标、按钮、起点屏幕坐标、起始视口）、拖动节点（被拖节点及其起始位置）、缩放节点、连线、框选（起点世界坐标、上次发出的选择）、平移（起点、起始视口）。
  3. 实现 `register_listeners`：用 `window.on_mouse_event` 登记 `MouseDownEvent`、`MouseMoveEvent`、`MouseUpEvent`、`ScrollEvent`、`PinchEvent` 的监听，只处理 `DispatchPhase::Bubble`。按下、滚轮、捏合要求 `hitbox.is_hovered(window)`；移动与松开在交互进行中不检查悬停，使指针拖出画布后仍能完成。
  4. 每个监听在 `interaction.borrow_mut()` 内只更新状态并把要发的事件收集进 `Vec<GraphEvent>`，借用结束后再逐个调用 `inputs.on_event`；状态变化后调用 `window.refresh()` 以重绘预览。
  5. 指针坐标先减去 `inputs.bounds.origin` 得元素内屏幕坐标，再用 `screen_to_world`。
  6. 平移与缩放都以手势开始时的视口为基准计算：中键平移的视口为 `pan_by(起始视口, 总位移)`；滚轮和捏合以 `inputs.viewport` 为基准。这样调用方晚一帧应用视口也不会累积误差。
  7. 在 `tests/integration/interaction.rs` 写下列测试，使用 T5 的 `open_host` 与 `VisualTestContext` 的 `simulate_mouse_down`、`simulate_mouse_move`、`simulate_mouse_up`、`simulate_event`（双击用 `MouseDownEvent { click_count: 2, .. }`，滚轮用 `ScrollEvent { position, delta, modifiers, ..Default::default() }`，捏合用 `PinchEvent`，拖放用 `FileDropEvent::Entered` 后接 `FileDropEvent::Submit`）。
- **注意事项与陷阱**：
  - 文件拖放提交时 GPUI 会合成一次左键 `MouseUpEvent`；状态为空闲时的松开一律忽略。
  - 拖动中不要修改 `GraphData`，也不要发出 `NodesMoved`；只在松开时发一次。宿主不应用事件时，下一帧节点按 `GraphData` 中的原位置绘制，这就是「被拒绝后复位」。
  - 连线校验器只在候选端口变化时调用，并缓存当前候选的结果；松开时对最终候选再调用一次，以使用最新业务规则（旧补丁的 `finish` 同样在松手时重新校验）。
  - 除 Delete 与 Backspace 外不处理键盘：复制、撤销等快捷键由 `ui` 处理，旧版也把 `delete-key-code` 设为 `null`。Delete 与 Backspace 经 `App::observe_keystrokes` 观察，只在选区含连线且最后一次指针位置落在画布命中区内时发出一次 `EdgeRemoveRequested`；控件没有 `FocusHandle`，因此以指针位置限定作用域，其余按键保持未处理。
  - 节点内容自己处理滚轮并调用 `cx.stop_propagation()` 时，画布不会收到该滚轮事件，这是预期行为。
  - 不实现边缘自动平移（规格待定问题）。
- **日志与 i18n**：每个发出的事件记 `trace`，消息 `graph event emitted`，字段 `event`（变体的蛇形名称，如 `nodes_moved`）与 `count`（涉及的节点或连线数）；取消记 `trace` 消息 `graph interaction cancelled`。不在任何级别记录 ID 以外的内容。无 i18n。
- **测试**（`tests/integration/interaction.rs`，均为 `#[gpui_kit::test]`）：
  - `drag_emits_single_nodes_moved_on_release`：8 步移动期间没有 `NodesMoved`，松开后恰好 1 个，位置为起点加位移 / zoom。
  - `rejected_move_restores_position`：`apply_events = false`，拖动中 `debug_bounds` 跟随指针，松开后回到原位。
  - `multi_selection_drag_moves_selected_draggable_nodes`：选中 a、b、d（d 不可拖动），拖 a，事件含 a、b，不含 c、d。
  - `drag_snaps_each_node_to_grid`：`snap = Some(16.0)`，最终位置都是 16 的倍数。
  - `click_node_selects_it`、`click_blank_clears_selection`、`click_edge_selects_it`。
  - `marquee_selects_partially_overlapping_nodes`：框只覆盖节点一角也入选；拖动中选择事件随框变化。
  - `connection_accepted_by_validator_emits_connected`。
  - `connection_snap_radius_is_screen_constant_at_min_zoom`、`connection_snap_radius_is_screen_constant_at_max_zoom`：缩放 0.2 与 8 时，距目标端口 10 px 松手都连成、30 px 都不连成，吸附距离以屏幕像素计。
  - `huge_connection_radius_is_bounded`：`connection_radius = 1e30` 时拖动连线能完成并连成，不遍历海量端口网格单元。
  - `connection_rejected_or_released_on_blank_emits_dropped`：校验器返回 `false` 且松手处为空白时得到 `ConnectionDropped`；松手处在节点上时没有事件。
  - `right_click_reports_context_target`：节点、连线、空白三种目标。
  - `double_click_activates_node_and_edge`。
  - `wheel_pans_and_ctrl_wheel_zooms_at_cursor`：缩放后指针下的世界坐标不变。
  - `pinch_zooms_at_cursor`。
  - `middle_drag_pans`。
  - `pan_tool_drag_pans_canvas`：`GraphConfig.tool = Pan` 时左键在空白处拖动按 `ViewportChanged` 平移。
  - `resize_emits_single_node_resized`：尺寸不小于 10。
  - `file_drop_reports_world_position`。
  - `delete_emits_edge_remove_requested`：选中连线后 Delete 与 Backspace 各发出一次，携带全部选中连线。
  - `lost_button_cancels_drag`：移动事件的 `pressed_button` 为 `None` 后松开，没有 `NodesMoved`，预览清空。
- **完成条件**：`cargo test -p node-graph --test integration --locked interaction::` 报告 23 passed；实施者规则第 9 条的中间警告检查无输出，剩余警告只能来自 T8 才调用的 `fit_viewport`、`center_viewport`、`content_bounds`；`cargo fmt --check` 无输出。

### T7 虚拟化与计数测试

- **目的**：用可复现的计数证明大图只构建可见元素，纯视口更新不触发投影、索引和未变化路径的重算，并证明节点移动后索引同步更新。
- **前置**：T4（`support.rs` 的 `capture`、`count`、`grid_graph`）、T5（宿主 `open_host` 与渲染记录、`OVERSCAN_PX`）、T6（点击选择，用于 `moved_node_is_hit_at_new_position`）。
- **文件**：修改 `library/node-graph/tests/integration/virtualization.rs`（T1 的空文件）。不修改任何 `src/` 文件；测试失败时把问题交回 T4 或 T5 的负责人修复。
- **接口**：无新增；只使用公共 API、`support.rs` 与 `support_host.rs`。
- **步骤**：
  1. 用 `grid_graph(100, 50, 200.0, Some(Size::new(160.0, 80.0)))` 生成 5000 个节点（每个节点左右各一个端口）和 4950 条连线。
  2. 在 `1000 × 800` 窗口、`zoom 1`、`offset (0, 0)` 下渲染一帧。测试里用公开的几何手算期望：可见世界矩形为元素矩形换到世界坐标后四周各扩 `200 / zoom`（与 `OVERSCAN_PX` 相同的数值写成测试常量），节点矩形与它闭区间相交即期望渲染；用暴力扫描得到集合，与宿主渲染记录比较。
  3. 在 `capture` 内依次把视口改为平移 500 px、缩放 0.5、缩放 4，每次 `cx.notify` 后 `run_until_parked`，然后统计事件。
  4. 在 `capture` 内只移动一个节点并 `replace`，统计几何计算次数，再点击它的新位置。
- **注意事项与陷阱**：
  - 只用 `trace` 事件计数，不为测试增加公共 API 或特性开关。
  - 渲染记录每帧开始前清空；断言比较集合，不比较顺序。
  - 5000 节点的调试构建较慢，不要在测试里循环渲染上百帧。
- **日志与 i18n**：无新增日志，测试读取 T4、T5 的事件。无 i18n。
- **测试**：
  - `five_thousand_nodes_render_only_visible_and_overscan`：每个视口下渲染记录等于暴力期望集合，且数量少于 200。
  - `viewport_only_updates_do_no_graph_work`：三次视口变化中 `graph projection built`、`graph projection updated`、`spatial index rebuilt`、`edge geometry computed` 都为 0。
  - `moved_node_is_hit_at_new_position`：移动一个有 2 条连线的节点后几何计算恰好 2 次；点击新位置得到只含该节点的 `SelectionChanged`，点击旧位置得到清空选择。
- **完成条件**：`cargo test -p node-graph --test integration --locked virtualization::` 报告 3 passed。

### T8 `GraphController` 与小地图

- **目的**：给调用方提供适配内容、居中和坐标换算，并提供旧版就有的小地图；二者都依赖已有的投影与索引。
- **前置**：T6 已合入；模块规格的契约已包含 `GraphController`、`MiniMap` 与小地图事件。下面的接口照抄规格；规格变更时在同一变更中更新本任务。
- **文件**：
  | 路径 | 操作 | 用途 |
  |---|---|---|
  | `library/node-graph/src/controller.rs` | 修改 | `GraphController` |
  | `library/node-graph/src/minimap.rs` | 修改 | `MiniMap` |
  | `library/node-graph/src/element.rs` | 修改两处 | 在 `NodeGraph` 结构体加 `controller: Option<GraphController>` 字段并在 `impl` 块末尾加入 `controller` 构建器方法；在 `GraphCanvas::prepaint` 末尾构造 `FrameInputs` 之后，把本帧的元素边界、净化后的视口与配置、事件回调和图实体写入控制器状态 |
  | `library/node-graph/tests/integration/controller.rs` | 修改（T1 空文件） | 集成测试 |
- **接口**（建议形状，规格定稿后照抄）：

```rust
#[derive(Clone, Default)]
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
```

  - `GraphController` 内部是 `Rc<RefCell<…>>`，保存最近一帧的元素边界（窗口坐标）、视口、配置、事件回调和图实体。派生 `Default`（clippy 的 `new_without_default`），`new` 返回 `Self::default()`。
  - `screen_to_world` 与 `world_to_screen` 的「屏幕」指窗口坐标：先减去或加上元素原点，再用 T2 的换算。控制器尚未挂到任何已绘制的 `NodeGraph` 时，按原点 `(0, 0)`、缺省视口换算。
  - `fit` 用 `content_bounds(nodes)` 与 T2 的 `fit_viewport` 计算新视口，`padding` 按旧版比例语义；`center_on` 用 `center_viewport`，`zoom` 为 `None` 时保持当前缩放。二者都用 `window.on_next_frame` 调用事件回调发出 `ViewportChanged`，不直接改视口（视口受控）。没有内容或未挂接时不发事件。
  - `MiniMap` 实现 `IntoElement`，尺寸由父容器决定。它把 `content_bounds(None)` 与当前可见世界矩形的并集等比映射进自身边界，节点画为 `surface.node` 填充、`border.default` 描边的矩形，当前视口画为 `canvas.edge_active` 描边的矩形。左键单击把视图中心移到对应世界点并保持缩放（旧版 `setCenter(x, y, { zoom: viewport.zoom })`），同时发 `MiniMapNodeClicked`；双击发 `MiniMapNodeActivated`；指针进入或离开节点时发 `MiniMapNodeHovered(Some/None)`；左键拖动平移，滚轮缩放（旧版 `pannable`、`zoomable`）。
- **步骤**：
  1. 阅读 `git show master:apps/web/src/pages/workspace/panels/canvas/components/canvasControls.vue` 的 `<mini-map>` 属性与 `@click`、`fitView`、`zoomTo`；`git show master:patches/vueFlowMinimap.patch`（节点点击、双击、悬停回调）；`git show master:apps/web/src/pages/workspace/panels/canvas/components/selectionToolbar.vue` 的 `selectionBounds` 与 `--selectionTop` 计算，确认 `ui` 定位浮动工具只需要 `world_to_screen`。
  2. 在 `controller.rs` 实现控制器状态与四个方法。
  3. 在 `element.rs` 的两处插入控制器挂接，不改其他代码。
  4. 在 `minimap.rs` 实现小地图元素：它自己是一个 `GraphCanvas` 之外的独立自定义元素，读取 `graph.read(cx)` 的节点矩形，通过控制器取视口和发事件。
  5. 写集成测试。
- **注意事项与陷阱**：
  - 旧版 `fitView` 与小地图点击带 250 ms 动画；视口受控，动画由 `ui` 决定，本包只发目标视口。
  - 控制器方法可能在事件回调里被调用，此时控制器状态不得处于借用中；所有方法只做短借用。
  - 小地图节点的事件与其他 `GraphEvent` 一样经事件回调发出；5k 节点只画矩形，不调用节点渲染回调。
- **日志与 i18n**：`fit` 与 `center_on` 发事件时记 `trace` 消息 `graph event emitted`（`event = "viewport_changed"`）；未挂接时调用记 `debug` 消息 `graph controller not attached`。无 i18n。
- **测试**（`tests/integration/controller.rs`）：
  - `screen_world_conversion_uses_element_origin`：把 `NodeGraph` 放在距窗口左上 `(100, 50)` 的容器里，换算结果含该偏移。
  - `fit_emits_viewport_matching_master_formula`：与 T2 的 `fit_matches_master_padding_formula` 用同一组数据。
  - `center_on_keeps_zoom_when_none`。
  - `minimap_click_centers_view`、`minimap_drag_pans`、`minimap_wheel_zooms`。
  - `minimap_node_events_report_click_double_click_and_hover`。
- **完成条件**：`cargo test -p node-graph --test integration --locked controller::` 报告 7 passed；`cargo clippy -p node-graph --all-targets --locked -- --deny warnings` 通过；模块规格的契约与代码一致。

### T9 大图示例与人工验收

- **目的**：在真实窗口里人工核查输入与渲染，并按同机条件记录 2k、5k 节点的平移、缩放与端口查询耗时，与阶段 0 的旧版基线对照。
- **前置**：T6 已合入；theme 施工单中提供 `ThemeRegistry::resolve` 的任务已合入。不依赖 T8，也不依赖 `ui`。
- **文件**：创建 `library/node-graph/examples/large_graph.rs`。Cargo 自动发现示例，不改 `Cargo.toml`。
- **接口**：命令行参数 `--nodes <n>`（缺省 2000）、`--edges <m>`（缺省 `4 × n`）、`--bench`。不新增库接口。
- **步骤**：
  1. `main` 中 `gpui_kit::application().run(|cx| { … })`：`gpui_kit::init(cx)`；用 `ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)` 设全局主题；`gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| cx.new(…))` 打开 `Demo` 视图，返回 `Err` 时调用 `cx.quit()`。参数解析失败时使用缺省值。
  2. `Demo` 生成确定性的网格图：每行 `ceil(sqrt(n))` 个节点，间距 240 × 160，尺寸 160 × 80，左右各两个端口；连线连接相邻与隔行节点，直到 `m` 条，样式交替为贝塞尔与折线。节点内容为带编号的 `div`，`Simplified` 级别只画纯色块；细节解析器在缩放低于 0.4 时返回 `Simplified`。
  3. `Demo` 受控地应用 `NodesMoved`、`NodeResized`、`NodeMeasured`、`Connected`（追加一条连线）、`ViewportChanged`、`SelectionChanged`，然后 `GraphData::replace` 并 `cx.notify()`。
  4. `--bench` 模式：先平移 240 帧（每帧 `offset += (6, 3)`），再以视图中心为锚点缩放 240 帧（因子 1.01，前 120 帧放大、后 120 帧缩小），每帧通过 `window.request_animation_frame()` 推进，用 `Instant` 记录相邻帧间隔；结束后把两段的 p50、p95、最大值（毫秒）和节点、连线数用 `writeln!` 写到 `std::io::stdout().lock()`，写入失败就结束；然后 `cx.quit()`。
- **注意事项与陷阱**：
  - 提交的代码不用 `println!`、`eprintln!`、`dbg!`；示例输出走 `std::io::Write`。
  - 计时用 release 构建，属于允许的性能测量；功能核查用 debug 构建。
  - 帧间隔受垂直同步限制，读数等于刷新周期时记为「不超过一个刷新周期」，同时记录刷新率。
  - 示例只用公共 API，不访问 crate 内部函数。
- **日志与 i18n**：示例不发日志，库内日志无订阅者时不输出。示例中的编号文字是演示内容，不需要 i18n。
- **测试**：`cargo build -p node-graph --examples --locked` 成功（`cargo test` 也会编译示例）。人工步骤如下，结果记录到 [§7.3](#73-人工验收记录)：
  1. macOS、Windows、Linux（X11；有 Wayland 环境时另测一次）各运行 `cargo run -p node-graph --example large_graph --locked -- --nodes 2000`，逐项核查：拖动单个与多个节点、框选、单击与双击、右键、中键平移、滚轮平移、`Ctrl` + 滚轮缩放、触控板捏合、拖拽连线吸附、调整节点尺寸、把文件拖入窗口、在 1× 与 2× 缩放的显示器之间移动窗口后点阵与连线清晰。
  2. 同一台机器上运行 `cargo run -p node-graph --example large_graph --release --locked -- --nodes 2000 --bench` 与 `--nodes 5000 --edges 20000 --bench`，各记录 3 次。
  3. 运行 `cargo test -p node-graph --lib --release --locked spatial::tests::port_query_timing_report -- --ignored --nocapture` 记录端口查询耗时。
  4. 在同一台机器上按 [迁移计划 §1.2](../MIGRATION_PLAN.md#12-指标先测基线再定目标) 与阶段 0 的方法测得旧版 2k/5k 画布的拖动与缩放帧耗时，与上面的数值对照。旧版基线不存在时，在记录中写明缺失。
- **完成条件**：`cargo build -p node-graph --examples --locked` 成功；§7.3 的表格对三个平台都已填写，或注明未验收的平台与原因。

### T10 宿主交互与连线表现扩展

- **目的**：补齐画布控件的通用宿主交互与受控连线表现能力——空白画布双击、节点悬停变化事件、按帧传入且零 `GraphData::replace` 的 `EdgePresentation`（显隐、活动色覆写、外部高亮集合、焦点降权、遵守零空闲重绘与平移缩放暂停的虚线流动动画），以及带最大缩放上限的 `GraphController::fit_with_max_zoom`，同时保持 `library/node-graph` 100% 通用且不含任何宿主产品概念或设置键。
- **前置**：T7、T8 已合入；`library/node-graph/src/{contracts,viewport,data,controller,render,interaction,element}.rs` 与 `library/node-graph/tests/integration/{support_host,interaction,render,virtualization,controller}.rs` 已存在并全部通过测试；[node-graph 模块规格](../modules/node-graph.md#对外提供) 已包含本任务全部公开签名。
- **文件**：
  | 路径 | 操作 | 用途 |
  |---|---|---|
  | `library/node-graph/src/contracts.rs` | 修改（在 `Selection` 之后与 `GraphEvent` 内） | 新增 `EdgePresentation` 结构体（私有字段、`Default`、`new`、`with_*` 构建器与读取器），并在 `GraphEvent` 中新增 `NodeHovered(Option<NodeId>)` 与 `CanvasDoubleClicked { position: Point }`（由 `src/node_graph.rs` 的 `pub use contracts::*;` 自动重导出） |
  | `library/node-graph/src/viewport.rs` | 修改（在 `impl ZoomRange` 内及末尾 `tests`） | 新增 `ZoomRange::with_max_zoom(self, max_zoom: f32) -> ZoomRange` 与 2 个单元测试 |
  | `library/node-graph/src/data.rs` | 修改（在 `edge_at` 处） | 抽出 `edge_at_if` 供隐藏非活动连线时过滤命中，`edge_at` 改为委托给它 |
  | `library/node-graph/src/controller.rs` | 修改（在 `impl GraphController` 的 `fit` 处） | 新增 `fit_with_max_zoom(&self, nodes: Option<&[NodeId]>, padding: f32, max_zoom: f32, window: &mut Window)`，`fit` 改为调用它 |
  | `library/node-graph/src/render.rs` | 修改（在 `paint_edge` 之后及末尾 `tests`） | 新增连线降权与虚线流动常量、`dash_segments`、`paint_edge_dashed` 与 2 个单元测试 |
  | `library/node-graph/src/interaction.rs` | 修改（`Interaction`、`FrameInputs`、`register_listeners`、`handle_mouse_down`、`handle_mouse_move`、`handle_scroll`、`handle_pinch`、`begin_gesture`、`hit_target`、`event_name`、`event_count`） | 空白双击发出 `CanvasDoubleClicked`、节点悬停变化发出 `NodeHovered` 并在离区／离窗／开始手势时清空、隐藏非活动连线时跳过其命中、新增 `is_gesture_active` 与 `clear_hovered_if_missing` |
  | `library/node-graph/src/element.rs` | 修改（`NodeGraph`、`GraphCanvas`、`CanvasFrame`、`CanvasState`、`prepaint_canvas`、`paint` 及末尾 `tests`） | 新增 `NodeGraph::edge_presentation`、连线显隐／降权／活动色／分层绘制、视口移动静置检测与零空闲重绘虚线动画调度、被删悬停节点清理与 2 个单元测试 |
  | `library/node-graph/tests/integration/support_host.rs` | 修改（`Host` 结构体、`Host::new`、`Host::render`） | 在 `Host` 增加 `pub edge_presentation: EdgePresentation` 字段并传入 `NodeGraph::edge_presentation` |
  | `library/node-graph/tests/integration/interaction.rs` | 修改（文件末尾） | 新增空白双击、节点悬停、隐藏连线命中过滤与删除悬停节点 4 个集成测试 |
  | `library/node-graph/tests/integration/render.rs` | 修改（文件末尾） | 新增连线显隐与高亮、虚线动画帧请求条件、平移缩放拖拽暂停与恢复 3 个集成测试 |
  | `library/node-graph/tests/integration/virtualization.rs` | 修改（文件末尾） | 新增更新 `EdgePresentation` 零图投影／索引／路径重算 1 个集成测试 |
  | `library/node-graph/tests/integration/controller.rs` | 修改（文件末尾） | 新增 `fit_with_max_zoom` 上下界夹取与非法 `max_zoom` 回退 2 个集成测试 |
- **接口**：
  - 公共接口（与 [node-graph 模块规格](../modules/node-graph.md#对外提供) 逐字一致）：

```rust
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct EdgePresentation {
    visible: bool,
    active_color: Option<Hsla>,
    highlighted_edges: Arc<HashSet<EdgeId>>,
    animated: bool,
    reduced_motion: bool,
}

impl Default for EdgePresentation {
    fn default() -> Self {
        Self {
            visible: true,
            active_color: None,
            highlighted_edges: Arc::new(HashSet::new()),
            animated: false,
            reduced_motion: false,
        }
    }
}

impl EdgePresentation {
    pub fn new() -> Self;
    pub fn with_visible(self, visible: bool) -> Self;
    pub fn with_active_color(self, color: Option<Hsla>) -> Self;
    pub fn with_highlighted_edges(self, edges: Arc<HashSet<EdgeId>>) -> Self;
    pub fn with_animated(self, animated: bool) -> Self;
    pub fn with_reduced_motion(self, reduced_motion: bool) -> Self;
    pub fn visible(&self) -> bool;
    pub fn active_color(&self) -> Option<Hsla>;
    pub fn highlighted_edges(&self) -> &Arc<HashSet<EdgeId>>;
    pub fn animated(&self) -> bool;
    pub fn reduced_motion(&self) -> bool;
}

impl NodeGraph {
    pub fn edge_presentation(self, presentation: EdgePresentation) -> Self;
}

impl GraphController {
    pub fn fit_with_max_zoom(
        &self,
        nodes: Option<&[NodeId]>,
        padding: f32,
        max_zoom: f32,
        window: &mut Window,
    );
}
```

  - `GraphEvent` 新增两个变体：
    - `NodeHovered(Option<NodeId>)`：悬停节点 ID 变化时发出；离开画布命中区、离开窗口、开始任意拖拽／平移／框选／连线／缩放手势或悬停节点从 `GraphData` 移除时发出 `None`。
    - `CanvasDoubleClicked { position: Point }`：左键在空白画布双击（`click_count >= 2`）时发出，`position` 为世界坐标。
  - crate 内部接口：

```rust
impl ZoomRange {
    pub(crate) fn with_max_zoom(self, max_zoom: f32) -> ZoomRange;
}

impl GraphData {
    pub(crate) fn edge_at_if(
        &self,
        point: Point,
        tolerance: f32,
        predicate: impl Fn(&GraphEdge) -> bool,
    ) -> Option<EdgeId>;
}

impl Interaction {
    pub(crate) fn is_gesture_active(&self) -> bool;
    pub(crate) fn clear_hovered_if_missing(&mut self, exists: impl Fn(&NodeId) -> bool) -> bool;
}

pub(crate) const DIMMED_EDGE_OPACITY: f32 = 0.35;
pub(crate) const EDGE_FLOW_DASH_PX: f32 = 8.0;
pub(crate) const EDGE_FLOW_GAP_PX: f32 = 6.0;
pub(crate) const EDGE_FLOW_PERIOD_PX: f32 = EDGE_FLOW_DASH_PX + EDGE_FLOW_GAP_PX;
pub(crate) const EDGE_FLOW_SPEED_PX_PER_SEC: f32 = 28.0;
pub(crate) const VIEWPORT_SETTLE_DURATION: Duration = Duration::from_millis(120);

pub(crate) fn dash_segments(
    samples: &[Point],
    viewport: Viewport,
    dash_px: f32,
    gap_px: f32,
    phase_px: f32,
) -> Vec<Vec<Point>>;

pub(crate) fn paint_edge_dashed(
    geometry: &EdgeGeometry,
    viewport: Viewport,
    origin: PixelPoint,
    width: Pixels,
    color: Hsla,
    phase_px: f32,
    window: &mut Window,
) -> bool;

pub(crate) fn should_animate_edges(
    presentation: &EdgePresentation,
    is_viewport_moving: bool,
    has_visible_active_edges: bool,
) -> bool;

pub(crate) fn resolve_edge_colors(
    presentation: &EdgePresentation,
    focus_active: bool,
    theme: &AppTheme,
) -> (Hsla, Hsla);
```

- **步骤**：
  1. 在 `library/node-graph/src/contracts.rs` 导入 `gpui_kit::Hsla`，在 `Selection` 之后添加 `EdgePresentation`（私有字段、`Default`、`new` 委托 `Self::default()`、五个 `with_*` 构建器与五个读取器），并在 `GraphEvent` 中加入 `NodeHovered(Option<NodeId>)` 与 `CanvasDoubleClicked { position: Point }`。
  2. 在 `library/node-graph/src/viewport.rs` 的 `impl ZoomRange` 中实现 `with_max_zoom`：若 `!max_zoom.is_finite() || max_zoom <= 0.0` 返回 `self`，否则返回 `ZoomRange { min: self.min, max: max_zoom.min(self.max).max(self.min) }`，确保 `min <= max` 绝不在 `clamp` 中触发 panic。
  3. 在 `library/node-graph/src/controller.rs` 实现 `GraphController::fit_with_max_zoom`：读取 `self.inputs()`，未挂接时记 `debug!("graph controller not attached")` 并返回；在 `window.on_next_frame` 内通过 `ZoomRange::from_config(&inputs.config).with_max_zoom(max_zoom)` 调用 `fit_viewport` 并发出 `GraphEvent::ViewportChanged`。将原有 `fit` 改为读取 `inputs.config.max_zoom`（未挂接时同样记一次 `debug` 并返回）后直接委托给 `self.fit_with_max_zoom(nodes, padding, max_zoom, window)`。
  4. 在 `library/node-graph/src/data.rs` 将 `edge_at` 拆为 `edge_at_if(point, tolerance, predicate)`，在计算距离前按 `predicate(&record.edge)` 过滤，保留原有的最近距离与输入序号稳定顺序；`edge_at` 改为调用 `self.edge_at_if(point, tolerance, |_| true)`。
  5. 在 `library/node-graph/src/render.rs` 新增常量 `DIMMED_EDGE_OPACITY`、`EDGE_FLOW_DASH_PX`、`EDGE_FLOW_GAP_PX`、`EDGE_FLOW_PERIOD_PX`、`EDGE_FLOW_SPEED_PX_PER_SEC` 与 `dash_segments`、`paint_edge_dashed`：`dash_segments` 将 `EdgeGeometry.samples` 用 `world_to_screen` 映射为屏幕折线，按屏幕像素弧长与 `phase_px.rem_euclid(period)` 切出沿源到目标方向推进的虚线子折线，跨采样顶点处于同一实线段内时连续拼接；`paint_edge_dashed` 将各子折线以 `PathBuilder::stroke(width)` 的多组 `move_to`/`line_to` 一次构建绘制，虚线列表为空时回退调用 `paint_edge`，`build()` 失败返回 `false`。
  6. 在 `library/node-graph/src/interaction.rs` 更新 `Interaction`、`FrameInputs` 与交互逻辑：
     - 在 `Interaction` 增加 `hovered_node: Option<NodeId>`，实现 `is_gesture_active(&self) -> bool`（`!matches!(self.state, GestureState::Idle | GestureState::Pressed(_))`）与 `clear_hovered_if_missing(&mut self, exists: impl Fn(&NodeId) -> bool) -> bool`（若当前悬停节点不再存在则清空为 `None` 并返回 `true`）。
     - 在 `FrameInputs` 增加 `pub(crate) edge_presentation: EdgePresentation`。
     - 在 `register_listeners` 中将 `move_hitbox = hitbox.clone()` 传入 `MouseMoveEvent` 监听，并新增 `MouseExitEvent` 监听（参照 `minimap.rs` 第 351–365 行）：在 `phase.bubble()` 时若 `hovered_node.take().is_some()`，释放借用后发出 `GraphEvent::NodeHovered(None)`。
     - 在 `handle_mouse_down` 的 `MouseButton::Left` 且 `event.click_count >= 2` 分支（原第 273 行 `PressTarget::Canvas => None`）改为产出 `Some(GraphEvent::CanvasDoubleClicked { position: world })`；在 `MouseButton::Middle` 进入 `Panning` 时若 `hovered_node.take().is_some()`，释放借用后发出 `GraphEvent::NodeHovered(None)`。
     - 在 `handle_mouse_move` 中接收 `inside: bool`（`move_hitbox.is_hovered(window)`）；当 `event.pressed_button.is_none()` 时，在既有取消检查之后计算 `next = if inside { inputs.graph.read(cx).node_at(world, &inputs.selection) } else { None }`，仅当 `state.hovered_node != next` 时更新字段、释放借用并发出 `GraphEvent::NodeHovered(next)`，避免同节点内重复发事件或无谓刷新。
     - 在 `begin_gesture` 中每次进入非空闲手势（`DraggingNodes`、`ResizingNode`、`Connecting`、`Marquee`、`Panning`）前清空 `hovered_node`，若原为 `Some` 则释放借用后发出 `GraphEvent::NodeHovered(None)`。
     - 在 `register_listeners` 中也把交互状态传给 `handle_scroll` 与 `handle_pinch`。滚轮平移、Ctrl + 滚轮缩放或捏合实际改变视口时，先清空悬停节点，释放借用后仅在原值为 `Some` 时发出 `NodeHovered(None)`，再发出 `ViewportChanged`。
     - 在 `hit_target` 中当 `inputs.edge_presentation.visible()` 为 `true` 时继续调用 `graph.edge_at`；为 `false` 时调用 `graph.edge_at_if`，仅放行被选中、任一端节点被选中或位于 `inputs.edge_presentation.highlighted_edges()` 中的连线。
     - 在 `event_name` 与 `event_count` 中补全 `NodeHovered`（`"node_hovered"`、`usize::from(node.is_some())`）与 `CanvasDoubleClicked`（`"canvas_double_clicked"`、`0`）的穷举匹配分支。
  7. 在 `library/node-graph/src/element.rs` 接入 `EdgePresentation`、焦点降权与动画调度：
     - 在 `NodeGraph` 与 `GraphCanvas` 增加 `edge_presentation: EdgePresentation` 字段（`NodeGraph::new` 设为 `EdgePresentation::default()`），在 `impl NodeGraph` 增加 `pub fn edge_presentation(mut self, presentation: EdgePresentation) -> Self`。
     - 在 `CanvasState` 增加 `last_viewport: Option<Viewport>`、`last_viewport_change: Option<Instant>`、`viewport_settle_task: Option<gpui_kit::Task<()>>`、`edge_flow_phase_px: f32`、`last_flow_tick: Option<Instant>`。
     - 实现纯函数 `should_animate_edges`（返回 `presentation.animated() && !presentation.reduced_motion() && !is_viewport_moving && has_visible_active_edges`）与 `resolve_edge_colors`（返回 `(inactive_color, active_color)`，其中 `active_color = presentation.active_color().unwrap_or(theme.colors.canvas.edge_active)`，`inactive_color` 在 `focus_active` 为真时将 `theme.colors.canvas.edge.a` 乘以 `render::DIMMED_EDGE_OPACITY`）。
     - 在 `prepaint_canvas` 中：持有 `data = self.graph.read(cx)` 期间先调用 `state.interaction.borrow_mut().clear_hovered_if_missing(|id| data.node(id).is_some())`，若返回 `true` 则在释放借用后经 `window.defer` 发出 `GraphEvent::NodeHovered(None)` 并记 `trace` 事件；构造可见连线列表时将 `self.edge_presentation.highlighted_edges().contains(&edge.id)` 纳入 `active` 判定，且在 `!self.edge_presentation.visible() && !active` 时直接跳过，避免克隆隐藏连线的 `EdgeGeometry`。
     - 计算 `has_visible_active_edges = edges.iter().any(|edge| edge.active)`。在 `prepaint_canvas` 中检测 `viewport_changed = state.last_viewport.is_some_and(|previous| previous != viewport)` 并更新 `state.last_viewport = Some(viewport)`。视口改变时用 `cx.background_executor().now()` 记录 `last_viewport_change`，从该时刻计算 `VIEWPORT_SETTLE_DURATION` 的剩余时间。仅在已开启动画、未开启 `reduced_motion`、存在可见活动连线、没有进行中的手势且剩余时间大于零时安排一次恢复帧。视口再变时替换定时任务，其余重绘复用已有任务；失去恢复条件时丢弃任务。到期后经 `cx.update_window(window_handle, |_, window, _| window.refresh())` 刷新一次；窗口已关闭时只记 `trace`。
     - 视口本帧有变化、还有静置时间或有进行中的手势时，`is_viewport_moving` 为真。计算 `animate_edges = should_animate_edges(&self.edge_presentation, is_viewport_moving, has_visible_active_edges)`。当 `animate_edges` 为真时用 `state.last_flow_tick` 计算 `elapsed.min(0.1)` 推进 `state.edge_flow_phase_px`，记录 `state.last_flow_tick = Some(Instant::now())`，发出 `trace!(phase_px = state.edge_flow_phase_px, active_edges = visible_active_edges, "edge flow frame requested")`；为假时将 `state.last_flow_tick = None`，不请求动画帧。
     - 将 `edge_presentation: self.edge_presentation.clone()` 写入 `FrameInputs`；调用 `resolve_edge_colors(&self.edge_presentation, focus_active, &theme)` 得到 `(inactive_color, active_color)`，连同 `edge_visible`、`animate_edges`、`edge_flow_phase_px` 一并写入 `CanvasFrame`。
     - 在 `GraphCanvas::paint` 中分两遍绘制连线：第一遍仅在 `frame.edge_visible` 为真时绘制全部 `!edge.active` 连线（使用 `inactive_color` 与 `edge_width`）；第二遍绘制全部 `edge.active` 连线（`frame.animate_edges` 为真时调用 `render::paint_edge_dashed`，否则调用 `render::paint_edge`，使用 `active_color` 与 `active_width`），使活动连线始终位于非活动连线之上。绘制结束后仅在 `frame.animate_edges` 为真时调用 `window.request_animation_frame()`。
  8. 更新 `library/node-graph/tests/integration/support_host.rs`（为 `Host` 增加 `pub edge_presentation: EdgePresentation` 并传给 `NodeGraph::edge_presentation`），并在 `viewport.rs`、`render.rs`、`element.rs` 及 `tests/integration/{interaction,render,virtualization,controller}.rs` 中补齐下述全部单元测试与集成测试。
- **注意事项与陷阱**：
  - `GraphController::fit_with_max_zoom` 必须接收 `window: &mut Window`（与现有 `fit`、`center_on` 一致），因为 `window.on_next_frame` 需要 `&mut Window`。
  - `ZoomRange::with_max_zoom` 必须在 `max_zoom < self.min` 时将上界夹回 `self.min`，否则后续 `f32::clamp(self.min, self.max)` 会因 `min > max` panic；对 `NaN`、`<= 0.0` 或正无穷回退到 `self.max`。
  - 严禁在 `EdgePresentation` 变化时调用 `GraphData::replace`、修改 `SpatialIndex` 或重算 `EdgeGeometry`；所有表现状态都只在 `prepaint_canvas`、`paint` 与 `hit_target` 中按帧读取。
  - `window.request_animation_frame()` 只在 `animate_edges == true` 时调用；`animated == false`、`reduced_motion == true`、`is_viewport_moving == true` 或 `has_visible_active_edges == false` 时必须请求零帧，且暂停时必须将 `last_flow_tick` 置为 `None`，防止恢复后相位大幅跳变。
  - 静置定时任务必须使用 `cx.background_executor().timer(remaining)`，不得使用 `std::thread::sleep` 或 `smol::Timer`，以便 `VisualTestContext` 通过 `cx.background_executor().advance_clock(VIEWPORT_SETTLE_DURATION)` 确定性推进；刷新窗口的 `Result` 用 `if cx.update_window(...).is_err()` 处理并记 `trace`，不得用 `let _ =` 吞错。
  - `VisualTestContext` 中验证多帧流动动画时，先确认 `run_until_parked()` 正常返回，再用与 `tests/integration/controller.rs` 相同的 `window.simulate_next_frame(cx)` + `window.render_frame(cx)` 推进单帧。
  - 释放对 `state.interaction`（`RefCell`）和 `inputs.graph`（`Entity`）的借用之后再调用 `inputs.on_event`，防止宿主回调在收到 `NodeHovered` 或 `CanvasDoubleClicked` 时重入更新图数据或读取控制器导致借用 panic。
  - `library/node-graph` 必须保持 100% 与具体宿主产品无关：代码、测试与日志中不得出现任何产品名称、业务节点类型或设置键名。
  - 所有源文件与代码草图不得含任何注释；`event_name`、`event_count` 等 `match` 保持穷举无 `_` 分支。
- **日志**：

  | 级别 | 消息 | 字段 | 时机 |
  |---|---|---|---|
  | `trace` | `graph event emitted` | `event`（新增 `"node_hovered"`、`"canvas_double_clicked"`）、`count`（悬停为 `0` 或 `1`，空白双击为 `0`） | 发出对应 `GraphEvent` 时 |
  | `trace` | `edge flow frame requested` | `phase_px`、`active_edges` | 仅当 `animate_edges == true` 准备请求下一动画帧时 |
  | `trace` | `edge flow settle refresh skipped` | 无 | 视口静置定时器到期时窗口已关闭 |
  | `debug` | `graph controller not attached` | 无 | 未挂接时调用 `fit` 或 `fit_with_max_zoom`（复用现有消息） |

  不在 `info` 及以上级别记录高频悬停、双击或逐帧动画事件。
- **i18n**：无 i18n。`node-graph` 是通用图形控件，不产生任何用户可见文字。
- **测试**：
  - 单元测试（新增 6 个）：
    - `library/node-graph/src/viewport.rs`：
      - `zoom_range_with_max_zoom_clamps_to_bounds`：验证常规上限、`max_zoom > config.max_zoom`、`max_zoom < config.min_zoom` 以及 `NaN`、`0.0`、`-1.0`、`f32::INFINITY` 回退且不 panic。
      - `fit_viewport_respects_capped_max_zoom`：小包围盒在 `padding = 0.4` 与 `with_max_zoom(1.4)` 下缩放恰好为 `1.4` 且内容居中。
    - `library/node-graph/src/render.rs`：
      - `dash_segments_split_polyline_and_advance_with_phase`：验证实线与间隙屏幕长度、相位周期回绕以及跨拐点连续拼接。
      - `dash_segments_handle_degenerate_and_invalid_inputs`：验证空点列、单点、零长度线段、非正周期返回空且不 panic。
    - `library/node-graph/src/element.rs`：
      - `should_animate_edges_obeys_pause_and_idle_invariants`：穷举 `animated`、`reduced_motion`、`is_viewport_moving`、`has_visible_active_edges` 的布尔组合，验证仅 `animated && !reduced_motion && !is_viewport_moving && has_visible_active_edges` 为 `true`。
      - `edge_stroke_colors_apply_active_override_and_focus_dimming`：验证 `active_color` 为 `None` 与 `Some` 时的活动色选取，以及焦点激活时非活动连线透明度乘以 `DIMMED_EDGE_OPACITY`、无焦点时保持原色。
  - 集成测试（新增 10 个，均为 `#[gpui_kit::test]`）：
    - `library/node-graph/tests/integration/interaction.rs`：
      - `double_click_blank_emits_canvas_double_clicked_in_world_coords`：在非默认视口偏移与缩放下双击空白发出世界坐标 `CanvasDoubleClicked`，同时双击节点／连线仍发出 `NodeActivated`／`EdgeActivated`。
      - `node_hover_emits_only_on_change_and_clears_on_leave_or_drag`：同节点内多次移动只发 1 次 `NodeHovered(Some(a))`；移到另一节点发 `Some(b)`；移到空白或触发 `MouseExitEvent` 发 `None`；在悬停节点上开始拖动、滚轮平移、Ctrl + 滚轮缩放或捏合缩放时，各清空一次并发 `None`；连续移动视口时不重复发 `None`。
      - `hidden_inactive_edges_are_not_hit_while_highlighted_edges_remain_hittable`：`EdgePresentation::new().with_visible(false)` 下双击隐藏连线位置发出 `CanvasDoubleClicked` 而非 `EdgeActivated`；加入 `highlighted_edges` 后该连线可被单击选中与双击激活。
      - `removing_hovered_node_clears_hover_to_none`：悬停节点后通过 `GraphData::replace` 删除该节点，下一帧收到 `NodeHovered(None)`。
    - `library/node-graph/tests/integration/render.rs`：
      - `edge_presentation_controls_visibility_and_keeps_highlighted_edges`：通过 `capture` 核对 `node graph frame` 的 `visible_edges` 字段：`visible = true` 绘制全部可见连线，`visible = false` 且无焦点时为 `0`，设置 `highlighted_edges` 或选中端节点后仅保留活动连线且不触发 `edge path skipped`。
      - `edge_flow_animation_requests_frames_only_when_active_and_idle`：通过 `capture` 计数 `edge flow frame requested`：`animated = false` 为 `0`；`animated = true` 但无活动连线为 `0`；设置 `highlighted_edges` 后 `>= 1`；切换 `reduced_motion = true` 或清空 `highlighted_edges` 后下一帧立即归 `0`。视口静置期间切换任一条件后，推进计时并断言窗口没有被恢复定时器唤醒；没有可见活动连线时改变视口也不安排恢复帧。
      - `edge_flow_animation_pauses_during_pan_zoom_and_drag_and_resumes_after_settle`：开启动画并高亮连线后，触发视口平移／缩放与节点拖拽期间 `edge flow frame requested` 为 `0`；结束拖拽或经 `advance_clock(Duration::from_millis(120))` + `run_until_parked()` 后渲染恢复 `>= 1`。
    - `library/node-graph/tests/integration/virtualization.rs`：
      - `edge_presentation_updates_do_no_graph_work`：在 5000 节点图上多次切换 `visible`、`active_color`、`highlighted_edges`、`animated`、`reduced_motion`，断言 `graph projection built`、`graph projection updated`、`spatial index rebuilt`、`edge geometry computed` 计数均为 `0`。
    - `library/node-graph/tests/integration/controller.rs`：
      - `fit_with_max_zoom_clamps_small_selection_to_cap`：对单个小节点调用 `fit_with_max_zoom(Some(&[id]), 0.4, 1.4, window)` 断言 `zoom` 为 `1.4` 且节点居中；验证 `max_zoom > config.max_zoom` 夹取到 `config.max_zoom`、`max_zoom < config.min_zoom` 夹取到 `config.min_zoom`，原有 `fit` 行为不变。
      - `fit_with_max_zoom_ignores_invalid_max_zoom`：传入 `f32::NAN` 与 `-1.0` 时回退到 `config.max_zoom` 且不 panic。
- **完成条件**：
  - `cargo test -p node-graph --lib --locked` 报告 35 passed、1 ignored。
  - `cargo test -p node-graph --test integration --locked` 报告 52 passed。
  - `cargo clippy -p node-graph --all-targets --locked -- --deny warnings` 通过。
  - `cargo fmt --check` 无输出。
  - `git diff --check` 无输出。

## 7. 最终验收

### 7.1 命令

模块负责人在第 8 波、全部任务合入后运行：

| 命令 | 预期 |
|---|---|
| `cargo build -p node-graph --locked` | 成功，无警告 |
| `cargo test -p node-graph --locked` | 单元测试 35 passed、1 ignored；集成测试 52 passed；示例编译成功 |
| `cargo clippy -p node-graph --all-targets --locked -- --deny warnings` | 通过 |
| `cargo fmt --check` | 无输出 |
| `cargo metadata --locked --format-version 1 \| jq -r '.packages[] \| select(.name == "node-graph") \| .dependencies[] \| "\(.name) \(.kind // "normal") \(.path // "registry")"'` | 恰好四行：`gpui-kit normal registry`、`theme normal <仓库>/library/theme`、`tracing normal registry`、`gpui-kit dev registry`；没有任何路径含 `/crates/`，没有 `types`、`logging` |
| `cargo tree -p node-graph --locked -e normal,dev -i gpui-pre` | 只有一个根 `gpui-pre v0.3.15` |
| `cargo tree -p node-graph --locked -e normal,dev -d \| grep -E '^(gpui\|gpui-pre\|gpui-base\|gpui-component\|gpui-fast) '` | 无输出 |
| `cargo tree -p node-graph --locked -e normal,dev -i gpui-fast` | 无匹配输出（`cargo tree` 打印 `warning: nothing to print`，退出码 0）：依赖图中不存在 `gpui-fast` |
| `cargo tree -p node-graph --locked -e normal,dev -i gpui` | 报错：包规格没有匹配任何包（GPUI 只以 `gpui-pre` 的包名出现） |

数量是写作时的目标；实施者以实际实现为准确认，并在数量不同时更新本施工单。

### 7.2 规格验收项映射

| 规格验收项 | 证明 |
|---|---|
| 坐标：屏幕与世界往返 | `viewport::tests::screen_world_round_trip`；`controller::screen_world_conversion_uses_element_origin` |
| 坐标：以光标为锚点缩放不漂移 | `viewport::tests::zoom_at_keeps_anchor_world_point`；`interaction::wheel_pans_and_ctrl_wheel_zooms_at_cursor`；`interaction::pinch_zooms_at_cursor` |
| 坐标：范围夹取 | `viewport::tests::zoom_is_clamped_to_range`、`invalid_config_falls_back`、`center_viewport_clamps_zoom` |
| 命中：端口索引与暴力扫描一致（含同距稳定顺序） | `spatial::tests::port_grid_matches_brute_force`、`port_tie_prefers_lower_order`、`excluded_port_is_skipped`、`invalid_radius_returns_none` |
| 命中：连线命中 | `edge_path::tests::distance_to_path_respects_samples`；`interaction::click_edge_selects_it`；`interaction::double_click_activates_node_and_edge` |
| 命中：框选相交与包含规则 | `spatial::tests::marquee_partial_and_contain_rules`；`interaction::marquee_selects_partially_overlapping_nodes` |
| 交互：拖动只在松手发出一次 `NodesMoved` | `interaction::drag_emits_single_nodes_moved_on_release`、`lost_button_cancels_drag` |
| 交互：多选整体拖动 | `interaction::multi_selection_drag_moves_selected_draggable_nodes`、`drag_snaps_each_node_to_grid` |
| 交互：拖拽连线并通过与拒绝校验 | `interaction::connection_accepted_by_validator_emits_connected`、`connection_rejected_or_released_on_blank_emits_dropped` |
| 交互：点击空白取消选择 | `interaction::click_blank_clears_selection` |
| 交互：右键与双击事件 | `interaction::right_click_reports_context_target`、`double_click_activates_node_and_edge`、`double_click_blank_emits_canvas_double_clicked_in_world_coords` |
| 交互：节点悬停仅在变化时上报并在离开或拖拽时清空 | `interaction::node_hover_emits_only_on_change_and_clears_on_leave_or_drag`、`removing_hovered_node_clears_hover_to_none` |
| 连线表现：显隐、隐藏命中过滤、活动色覆写与焦点降权 | `element::tests::edge_stroke_colors_apply_active_override_and_focus_dimming`；`render::edge_presentation_controls_visibility_and_keeps_highlighted_edges`；`interaction::hidden_inactive_edges_are_not_hit_while_highlighted_edges_remain_hittable` |
| 连线表现：更新零图重算 | `virtualization::edge_presentation_updates_do_no_graph_work` |
| 连线表现：虚线流动动画、零空闲重绘与平移缩放拖拽暂停 | `render::tests::dash_segments_split_polyline_and_advance_with_phase`、`dash_segments_handle_degenerate_and_invalid_inputs`；`element::tests::should_animate_edges_obeys_pause_and_idle_invariants`；`render::edge_flow_animation_requests_frames_only_when_active_and_idle`、`edge_flow_animation_pauses_during_pan_zoom_and_drag_and_resumes_after_settle` |
| 受控：调用方不应用事件时回到原位 | `interaction::rejected_move_restores_position` |
| 受控：非法数据被忽略并有 `warn` | `data::tests::duplicate_ids_keep_first`、`dangling_edges_are_ignored`；集成 `data::invalid_input_warns_once_per_reason`；`viewport::tests::invalid_config_falls_back` |
| 虚拟化：5k 节点只创建视口或 overscan 内的元素 | `virtualization::five_thousand_nodes_render_only_visible_and_overscan` |
| 虚拟化：纯视口更新零投影、零索引重建、零未变化路径重算 | `virtualization::viewport_only_updates_do_no_graph_work`；`data::identical_replace_does_no_work` |
| 虚拟化：移动一个节点后索引正确更新 | `data::tests::moved_node_updates_node_port_and_edge_index`；`data::moving_one_node_recomputes_only_its_edges`；`virtualization::moved_node_is_hit_at_new_position` |
| 性能：2k、5k 平移、缩放与端口查询，与旧版基线对照 | T9 人工步骤 2–4，结果填 §7.3 |
| 性能与依赖：三平台真实窗口核查输入和渲染 | T9 人工步骤 1，结果填 §7.3 |
| 依赖：排除同时解析两份 GPUI | §7.1 的 `cargo metadata` 与三条 `cargo tree` 命令 |
| 旧版对照：吸附半径与选择规则 | `GraphConfig::default` 的 `connection_radius 20` 与 `viewport::tests::snap_matches_master_rounding`；`spatial::tests::port_grid_matches_brute_force`（旧补丁的候选与同距规则）；`spatial::tests::marquee_partial_and_contain_rules`（`SelectionMode.Partial`）；与阶段 0 记录的基准值逐项比较后填 §7.3 |
| 渲染：`LevelOfDetail` 回调与节点按变换定位 | `render::node_elements_follow_viewport_transform`、`node_content_scales_with_zoom`、`detail_level_resolver_receives_zoom` |
| 测量回传 | `render::unmeasured_node_reports_measured_size_once` |
| 小地图与控制器（含 `fit_with_max_zoom`） | `viewport::tests::zoom_range_with_max_zoom_clamps_to_bounds`、`fit_viewport_respects_capped_max_zoom`；`controller::*` 9 个测试 |

### 7.3 人工验收记录

| 平台 | 机器与显示器（型号、刷新率、缩放） | 构建 | 节点 / 连线 | 平移 p50 / p95 / 最大（ms） | 缩放 p50 / p95 / 最大（ms） | 端口查询平均 / p95（µs） | 旧版同场景（ms） | 输入与渲染核查 | 未验收原因 |
|---|---|---|---|---|---|---|---|---|---|
| macOS | | release | 2000 / 8000 | | | | | | |
| macOS | | release | 5000 / 20000 | | | | | | |
| Windows | | release | 2000 / 8000 | | | | | | |
| Windows | | release | 5000 / 20000 | | | | | | |
| Linux | | release | 2000 / 8000 | | | | | | |
| Linux | | release | 5000 / 20000 | | | | | | |

### 7.4 独立交付完成条件

| [迁移规则的完成条件](../AGENTS.md#完成条件独立交付) | 证明 |
|---|---|
| 1. 契约与代码一致 | T1、T10 的类型与规格逐项对照；`contracts.rs`、`controller.rs`、`element.rs`、`minimap.rs` 与规格一致 |
| 2. fmt、clippy、test 通过 | §7.1 前四条命令 |
| 3. 模块验收项通过（本包无用户数据读写，无旧数据往返） | §7.2 全部条目 |
| 4. 依赖边符合规则 | §7.1 的 `cargo metadata` 与 `cargo tree` 命令 |
| 5. 取消与失败路径 | `interaction::lost_button_cancels_drag`、`connection_rejected_or_released_on_blank_emits_dropped`、`data::invalid_input_warns_once_per_reason`、`render::missing_theme_warns_once_and_renders`、`viewport::tests::invalid_config_falls_back`；本包没有长任务与进度 |
| 6. 待定问题如实列出，跳过的测试有解释 | §8；唯一跳过的测试 `port_query_timing_report` 是人工计时用，见 T3 |
| 7. 范围检查 | 本包是桌面应用内的 GPUI 控件，不引入服务、租户或外部服务 |

## 8. 待定问题

- **Q7 节点内容随缩放**：GPUI 元素没有任意缩放变换，T5 以「缩放 rem」使 rem 单位的内容随缩放变化；像素单位的边框、图片与文字栅格化效果需在阶段 0 原型中验证，不满足时需要其他方案。
- **Q8 绘制成本与测量时机（规格已列）**：`paint_path` 的曲线精度与 20k 连线的性能、低缩放下点阵的四边形数量（T5 已用间距倍增限制），以及「首帧用提示尺寸，测量后下一帧更新」的测量时机，以 T9 的测量结果为依据定稿。
- **边缘自动平移**：旧版 Vue Flow 在拖动节点或连线接近边缘时自动平移视口，当前未实现，是否加入由性能测量结果决定。
