# `scene`

> 优先级：P3（轨道 C 的预览部分）　负责 agent：未分配　类型：业务 crate　位置：`crates/scene/`

## 职责

图片节点里的**三维辅助预览**：为"全景"、"打光"、"多角度"三个节点提供 wgpu 渲染与参数模型，输出预览帧和取景图片。不含 TrumanMap（独立模块 `trumanmap`）。

- **全景预览与取景**：球面与圆柱投影（`sphere`、`cylinder`）的全景图查看，按偏航与俯仰取 1、4 或 12 个视角截图。
- **打光预览**：主光与轮廓光（方位角、仰角、亮度、颜色），八个预设；在一个参考模型或平面上给出光照示意。
- **多角度预览**：相机方位角、仰角、距离、焦距（标准 50、广角 24），三个相机（总览、目标、视锥）的可视化。
- **提示词参数**：与渲染相关的设置规范化，以及由设置生成给图像模型的提示词描述。
- **输出**　离屏渲染后读回预览帧或编码后的取景图片，由 `app` 分别交给界面与生成流程。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。`master` 用 three.js（`WebGLRenderer`、`OrbitControls`、`PerspectiveCamera`）；`scene` 用 wgpu。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `packages/nodes/imageNode/src/imagePanorama.ts` | `PanoramaMode = "sphere" \| "cylinder"`；`getPanoramaViews(mode, count: 1\|4\|12, yaw, pitch)`：计算取景视角；`buildPanoramaPrompt(mode)` | 视角计算公式与提示词文本（提示词是给模型的，不是界面文案） | 无 |
| `.../usePanoramaCapture.ts` | 取景流程：生成的视图放到画布，预览高 240，预留 300 高含标题；最多 12 张，按整体矩形向下避让已有节点 | 避让布局规则（由 `app` 与 `canvas` 实现） | Vue 组合式函数 |
| `.../imageLighting.ts` | `lightingPresets`（8 个：柔曝胶片、冰蓝背光、经典肖像、霓虹夜色、暮色暖调、暗影悬疑、金色柔光、冷灰银幕，各含英文 `prompt` 与 `settings`）；`lightingSchema`（`azimuth` 归一到 -180..180、`elevation` 夹到 -90..90、`brightness` 0..100、颜色 `#rrggbb` 默认 `#ffffff`、`rimLight`、`rimAzimuth` 默认 -180、`rimElevation` 默认 20、`rimBrightness`、`rimColor`、`preset`、`smartMode`、`smartDesc`、`model`、`size`、`ratio`，非法值回落到默认）；`getLightingPosition`、`getLightingDirection`、`buildLightingPrompt` | **全部归一化与默认值**（节点数据 `data` 里保存的就是它）、预设数据、位置与方向计算、提示词生成 | `zod` |
| `.../imageMultiAngle.ts` | `multiAnglePresets`、`multiAngleFocalLengths`（标准 50、广角 24）、`multiAngleSchema`、`getMultiAngleShot(distance)`、`getMultiAngleCameraPosition`、`buildMultiAnglePrompt` | 同上 | 同上 |
| `.../components/imageLightingStage.vue`（442 行）、`imageMultiAngleStage.vue`（397）、`imagePanoramaPreview.vue`（599）、`imageLighting.vue`、`imageMultiAngle.vue`、`imagePanorama.vue` | three.js 舞台：灯光示意、三个相机与视锥、全景球与圆柱（含色彩校正的离屏目标，2 倍采样）、轨道控制（鼠标拖拽、缩放）；`devicePixelRatio` 上限 2；`unavailable` 状态（无 WebGL 时降级） | 交互手感（轨道控制的参数）、视觉元素清单、降级行为 | three.js 代码（用 WGSL 重写） |
| `.../materialNormals.ts` | 材质法线：`NormalOptions { convention: openGl \| directX, strength }`；`predictNormals`（灰度→模型）、`storeNormal`、`makeNormalPixels` | 约定与强度语义（推理在 `local-models`，像素计算在这里或 `local-models`，见待定问题） | 无 |
| `packages/nodeShared/src/components/` 中相关预览 | 共享预览组件 | 参考 | 属于 `ui` |

## 边界（不做什么）

- **不做 TrumanMap**（`trumanmap`，Bevy）。
- **不做 AI 推理与生成**：智能模式的生成、法线预测在 `providers` 与 `local-models`。
- `scene` 拥有离屏渲染设备与队列，`ui` 拥有窗口与合成。
- **不保存节点数据**：参数是值，保存由 `canvas`（节点 `data`）与 `app` 完成。
- **不处理输入事件**：轨道控制由 `ui` 把鼠标事件翻译成相机参数命令。
- 不依赖其他业务 crate。

## 允许的依赖

内部：`types`、`logging`。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| 渲染 | `wgpu` | 独立的离屏设备，WGSL 着色器。按平台验证合成路径 |
| 数学 | `glam` | 相机、方位角转换 |
| 图像 | `image` | 全景图解码、输出编码 |
| 序列化 | `serde` | 参数 |

## 设计

### 设备与预览读回

`scene` 在后台创建并持有 `wgpu::Device`、队列及离屏目标，多个预览共享有界的暂存缓冲池。首条路径异步映射 GPU 缓冲并交付紧密排列的 RGBA8 帧，经 `app` 到 `ui` 合成。限制请求尺寸、并发映射数和总字节数。队列满时返回 `preview_busy`，由调用方合并待显示的视口请求，取消或落后的帧不替换已显示的新帧。已提交 GPU 工作完成后归还资源，UI 无需等待。

分别原型验证 Metal、Windows 和 Linux 的纹理交接，记录设备兼容、同步与资源生命周期，以及与读回基线的成本差异。验证通过后再考虑按平台增加原生纹理通道。 [GPUI 纹理接口讨论](https://github.com/zed-industries/zed/discussions/54236)

### 渲染器

三个渲染器，各有一个 WGSL 着色器与参数结构：

- `PanoramaRenderer`：全景图作为球面或圆柱内表面的纹理，透视相机在中心，偏航、俯仰、视场可调；色彩校正走一个离屏目标；输出 1 张或多张取景图。
- `LightingRenderer`：一个参考形状（头像代理模型或球体与地面）加两盏灯，Lambert 与 Blinn-Phong 级别的示意，灯具位置显示手柄（由 `ui` 绘制命中区）。
- `MultiAngleRenderer`：中心主体与三个相机的几何示意（相机锥体、目标线），总览相机渲染。

### 设置规范化

每个设置类型是 `serde` 结构，反序列化使用"逐字段回落默认"（旧数据里缺字段或值非法时回落，不整体失败），范围夹取与角度归一化与旧版一致。设置就是节点 `data` 里保存的字段。

## 契约（Contracts）

### 对外提供

```rust
pub struct SceneContext { }
impl SceneContext {
    pub async fn new(config: SceneConfig) -> Result<Self, SceneError>;
}

pub struct PreviewFrame { }
impl PreviewFrame {
    pub fn size(&self) -> Size;
    pub fn rgba8(&self) -> &[u8];
}

pub struct PanoramaRenderer { }
impl PanoramaRenderer {
    pub fn new(context: &SceneContext) -> Result<Self, SceneError>;
    pub fn set_image(&mut self, image: &image::RgbaImage, mode: PanoramaMode) -> Result<(), SceneError>;
    pub async fn render(&mut self, view: PanoramaView, size: Size, cancel: CancellationToken) -> Result<PreviewFrame, SceneError>;
    pub async fn capture(&mut self, views: &[PanoramaView], size: Size, cancel: CancellationToken) -> Result<Vec<Vec<u8>>, SceneError>;
}

pub struct LightingRenderer { }
impl LightingRenderer {
    pub fn new(context: &SceneContext) -> Result<Self, SceneError>;
    pub async fn render(&mut self, settings: &LightingSettings, camera: OrbitCamera, size: Size, cancel: CancellationToken) -> Result<PreviewFrame, SceneError>;
}

pub struct MultiAngleRenderer { }
impl MultiAngleRenderer {
    pub fn new(context: &SceneContext) -> Result<Self, SceneError>;
    pub async fn render(&mut self, settings: &MultiAngleSettings, camera: OrbitCamera, size: Size, cancel: CancellationToken) -> Result<PreviewFrame, SceneError>;
}

pub fn panorama_views(mode: PanoramaMode, count: PanoramaCount, yaw: f32, pitch: f32) -> Vec<PanoramaView>;
pub fn build_panorama_prompt(mode: PanoramaMode) -> &'static str;

pub fn read_lighting_settings(value: &serde_json::Value) -> LightingSettings;
pub fn lighting_presets() -> &'static [LightingPreset];
pub fn lighting_position(azimuth: f32, elevation: f32) -> Vec3;
pub fn lighting_direction(azimuth: f32, elevation: f32, source: LightSource) -> Vec3;
pub fn build_lighting_prompt(settings: &LightingSettings) -> String;

pub fn read_multi_angle_settings(value: &serde_json::Value) -> MultiAngleSettings;
pub fn multi_angle_camera_position(settings: &MultiAngleSettings) -> Vec3;
pub fn build_multi_angle_prompt(settings: &MultiAngleSettings) -> String;
```

- `SceneContext::new` 初始化独立设备。预览返回从顶部开始、逐行紧密排列的 sRGB RGBA8 帧，导出返回编码后的 PNG。尺寸超限与队列饱和用不同错误。设置、预设为普通数据，使用 `#[non_exhaustive]`。
- 提示词函数返回的是给模型的文本，不是界面文案。

### 需要的端口

无。设备与队列由本模块拥有。

### 事件与错误

`SceneError`（稳定码）：`scene.gpu_unavailable`（对应旧版 `unavailable` 降级）、`scene.shader_failed`、`scene.invalid_image`、`scene.out_of_memory`、`scene.readback_failed`、`scene.invalid_size`、`scene.preview_busy`、`scene.cancelled`。端口返回一次预览或取景的结果。

### 数据格式

节点 `data` 里的设置字段名与旧版相同：`azimuth`、`elevation`、`brightness`、`lightColor`、`rimLight`、`rimAzimuth`、`rimElevation`、`rimBrightness`、`rimColor`、`preset`、`smartMode`、`smartDesc`、`model`、`size`、`ratio`（打光）；多角度与全景的字段按 `imageMultiAngle.ts`、`imagePanorama.ts` 补全。`#[serde(rename = "...")]` 保持旧名，未知字段由 `canvas` 保留。

### 并发与线程

渲染与设备轮询在持有设备的后台执行器上运行。读回使用 `map_async`，通过有界队列交接。取消结束调用方的等待，由后台回收仍在 GPU 中的缓冲。

### 稳定性

设置结构增加字段不破坏旧数据（逐字段回落默认）；渲染器接口稳定，新增预览类型是新增渲染器。

## 对其他模块的要求

- `ui` 经 `app` 提交尺寸和相机参数，在窗口中合成 `app` 交付的最新帧，无 GPU 时显示本地化降级提示。
- `app` 调用本模块的离屏渲染器并向 `ui` 交付 `PreviewFrame`。取景后把输出字节交给 `workspace` 落盘，并让 `canvas` 创建图片节点。
- 日志：渲染器创建（后端、适配器名称）、着色器编译失败、读回耗时；不记录图像内容。

## 验收与测试

验收项如下。运行 `cargo test -p scene`，GPU 测试使用 `wgpu` 的软件适配器（如 `llvmpipe`/WARP）或标记为需要 GPU 的忽略测试，并说明：

- **设置规范化**：旧版 `lightingSchema` 的全部用例（角度归一、范围夹取、非法颜色、缺字段、预设合法性）；多角度与全景同理；真实节点 `data` 样本（来自 master）读后回落正确。
- **计算函数**：`getLightingPosition`、`getLightingDirection`、`getMultiAngleCameraPosition`、`getPanoramaViews` 与 master 在一组输入上逐项一致（容差 1e-5）。
- **提示词**：`buildLightingPrompt`、`buildMultiAnglePrompt`、`buildPanoramaPrompt` 与 master 同输入的输出文本一致（快照）。
- **渲染**：固定参数的离屏渲染与参考图的像素差在阈值内（软件适配器，快照存放在 `tests/fixtures/`）；取景输出尺寸与数量；无 GPU 时返回 `gpu_unavailable` 而不是 panic。
- **读回**：暂存行的 256 字节对齐、输出紧密排列、并发上限、慢消费者和取消均有覆盖。超额请求即时返回可恢复的错误，取消后仍可继续预览。
- **性能**：记录 1080p 和多节点场景的渲染、映射、上传合成耗时与峰值内存，按迁移方案 §1.2 对照。逐平台复核纹理原型的同步、画面和成本，再决定是否采用。
- 各平台的 wgpu 后端（Metal、DX12、Vulkan）需要在对应平台验证。

## 待定问题

- **原生纹理通道**：单平台原型通过后再确定该平台的接口与回退条件。初始契约验收以异步读回为准。
- **法线计算的归属**：`materialNormals.ts` 的像素计算放这里还是 `local-models`；建议放 `local-models`（纯图像处理），本模块只留渲染。
- **智能模式**：旧版"智能打光"调用模型生成；该流程在 `app`，本模块只提供提示词。
- **参考模型资源**：头像代理模型与地面的几何由代码生成还是随包发布 glTF。
