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
| `packages/nodes/imageNode/src/usePanoramaCapture.ts`、`packages/nodes/imageNode/src/components/imagePanoramaPreview.vue` | `usePanoramaCapture`、`capture`：单幅、分别导出、合成宫格与画布落点 | 每幅 1280 × 720 PNG、2 × 2 或 4 × 3 宫格；画布以 240 高预览、预留 300 高、整组向下避让（由 `app` 与 `canvas` 实现） | Vue、WebGL |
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
| 数学 | [`glam 0.34.3`](https://docs.rs/crate/glam/0.34.3) | 场景相机、向量与方位角转换，跨模块传递普通数组或场景参数 |
| 图像 | `image` | 全景图解码、输出编码 |
| 序列化 | `serde` | 参数 |

## 设计

### 设备与预览读回

`scene` 在后台创建并持有 `wgpu::Device`、队列及离屏目标，多个预览共享暂存缓冲池。预览宽高均为 1–1920，乘积至多 2,073,600 像素。GPU 拷贝按 256 字节对齐行，读回时剥离行填充，交付原点在左上的 sRGB RGBA8，行紧密、每像素四字节。`shared_rgba8` 返回同一只读分配的共享句柄，供 UI 的有界待消费槽保留帧。使用检查过的乘法计算字节数与行跨度。`PreviewFrame::from_rgba8` 拒绝长度与像素数不匹配的帧。

每个设备最多允许两个在途读回，暂存缓冲合计不超过 32 MiB（含行填充）。租槽必须先于提交 GPU 工作，额度不足立即返回 `scene.preview_busy`。取消立刻结束调用方等待，后台等 GPU 工作完成后归还租槽；设备丢失停止调度并报告 `scene.gpu_unavailable`，重新打开可初始化设备。每个调用只交付一帧。`app` 按节点和源文件修订复用渲染器，`ui` 每个可见目标只保留一个在途和一个最新意图；只有归属和请求序号仍匹配的帧可以更新画面。先替换后回收旧帧，GPUI 图集生命周期见 [UI 规格验收与测试](ui.md#验收与测试)。

分别原型验证 Metal、Windows 和 Linux 的纹理交接，记录设备兼容、同步与资源生命周期，以及与读回基线的成本差异。验证通过后再考虑按平台增加原生纹理通道。 [GPUI 纹理接口讨论](https://github.com/zed-industries/zed/discussions/54236)

### 渲染器

三个渲染器，各有一个 WGSL 着色器与参数结构：

- `PanoramaRenderer`：全景图作为球面或圆柱内表面的纹理，透视相机在中心，偏航、俯仰、视场可调；色彩校正走一个离屏目标；输出 1 张或多张取景图。
- `LightingRenderer`：程序化球体与地面加两盏灯，Lambert 与 Blinn-Phong 级别的示意，灯具位置显示手柄（由 `ui` 绘制命中区）。
- `MultiAngleRenderer`：中心主体与三个相机的几何示意（相机锥体、目标线），总览相机渲染。

### 全景取景

按 `panorama_views` 的旧版顺序串行渲染 1、4 或 12 个视角。每幅固定 1280 × 720。分别导出时返回同序 PNG；合成导出时按行优先拼成一张 PNG，4 幅用 2 × 2、12 幅用 4 × 3，1 幅与分别导出相同。组合缓冲只分配目标尺寸，逐幅写入后释放读回帧。单次取景输出编码字节合计上限为 64 MiB；超限返回 `scene.out_of_memory`，且不交付部分结果。取消时丢弃尚未交付内容。`app` 在所有 PNG 可用后核对源文件及节点修订，再按同批画布命令发布；源图换掉时不得误写到新节点会话。[app 的取景装配](../tasks/app.md#u15-离屏场景预览与取景)

### 设置规范化

每个设置类型是 `serde` 结构，反序列化使用"逐字段回落默认"（旧数据里缺字段或值非法时回落，不整体失败），范围夹取与角度归一化与旧版一致。设置就是节点 `data` 里保存的字段。

## 契约（Contracts）

### 对外提供

```rust
#[derive(Default)]
pub struct SceneConfig { }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewSize { }
impl PreviewSize {
    pub fn new(width: u32, height: u32) -> Result<Self, SceneError>;
    pub fn width(&self) -> u32;
    pub fn height(&self) -> u32;
}

pub struct SceneContext { }
impl SceneContext {
    pub async fn new(config: SceneConfig) -> Result<Self, SceneError>;
}

pub struct PreviewFrame { }
impl PreviewFrame {
    pub fn from_rgba8(size: PreviewSize, rgba8: Vec<u8>) -> Result<Self, SceneError>;
    pub fn size(&self) -> PreviewSize;
    pub fn rgba8(&self) -> &[u8];
    pub fn shared_rgba8(&self) -> std::sync::Arc<[u8]>;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum PanoramaMode { #[default] Sphere, Cylinder }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum PanoramaCount { #[default] One, Four, Twelve }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum PanoramaLayout { #[default] Separate, Combined }

#[derive(Clone, Copy, Debug)]
pub struct PanoramaView { }
impl PanoramaView {
    pub fn new(yaw: f32, pitch: f32, fov_degrees: f32) -> Self;
    pub fn with_fov(self, fov_degrees: f32) -> Self;
    pub fn yaw(&self) -> f32;
    pub fn pitch(&self) -> f32;
    pub fn fov_degrees(&self) -> f32;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct OrbitCamera { }
impl OrbitCamera {
    pub fn new(azimuth: f32, elevation: f32, distance: f32) -> Self;
}

#[derive(Clone, Debug, Default)]
pub struct LightingSettings { }
#[derive(Clone, Debug, Default)]
pub struct LightingPreset { }
#[derive(Clone, Debug, Default)]
pub struct MultiAngleSettings { }
#[non_exhaustive]
pub enum LightSource { Key, Rim }

pub struct PanoramaRenderer { }
impl PanoramaRenderer {
    pub fn new(context: &SceneContext) -> Result<Self, SceneError>;
    pub fn set_image(&mut self, image_bytes: &[u8], mode: PanoramaMode) -> Result<(), SceneError>;
    pub async fn render(&mut self, view: PanoramaView, size: PreviewSize, cancel: CancellationToken) -> Result<PreviewFrame, SceneError>;
    pub async fn capture(&mut self, views: &[PanoramaView], layout: PanoramaLayout, cancel: CancellationToken) -> Result<Vec<Vec<u8>>, SceneError>;
}

pub struct LightingRenderer { }
impl LightingRenderer {
    pub fn new(context: &SceneContext) -> Result<Self, SceneError>;
    pub async fn render(&mut self, settings: &LightingSettings, camera: OrbitCamera, size: PreviewSize, cancel: CancellationToken) -> Result<PreviewFrame, SceneError>;
}

pub struct MultiAngleRenderer { }
impl MultiAngleRenderer {
    pub fn new(context: &SceneContext) -> Result<Self, SceneError>;
    pub async fn render(&mut self, settings: &MultiAngleSettings, camera: OrbitCamera, size: PreviewSize, cancel: CancellationToken) -> Result<PreviewFrame, SceneError>;
}

pub fn panorama_views(mode: PanoramaMode, count: PanoramaCount, yaw: f32, pitch: f32) -> Vec<PanoramaView>;
pub fn build_panorama_prompt(mode: PanoramaMode) -> &'static str;

pub fn read_lighting_settings(value: &serde_json::Value) -> LightingSettings;
pub fn lighting_presets() -> &'static [LightingPreset];
pub fn lighting_position(azimuth: f32, elevation: f32) -> [f32; 3];
pub fn lighting_direction(azimuth: f32, elevation: f32, source: LightSource) -> [f32; 3];
pub fn build_lighting_prompt(settings: &LightingSettings) -> String;

pub fn read_multi_angle_settings(value: &serde_json::Value) -> MultiAngleSettings;
pub fn multi_angle_camera_position(settings: &MultiAngleSettings) -> [f32; 3];
pub fn build_multi_angle_prompt(settings: &MultiAngleSettings) -> String;
```

- `SceneContext::new` 初始化共享离屏设备。预览尺寸超限返回 `scene.invalid_size`，队列饱和返回 `scene.preview_busy`。全景源由 `app` 验证后提供图像字节；解码前检查图像头和资源上限（单边 8192、合计 16,777,216 像素、编码 100 MiB），解码失败不替换旧纹理。设置、预设为普通数据，使用 `#[non_exhaustive]`。
- `PanoramaView` 与 `OrbitCamera` 的角度单位为度。全景视角按旧版 `setView`、`minFov`、`maxFov` 归一化，缺省 FOV 60°，圆柱俯仰取 0。取景各视角保留当前 FOV。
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
- `app` 调用本模块的离屏渲染器并向 `ui` 交付 `PreviewFrame`。取景后把输出字节交给 `workspace` 落盘，并让 `canvas` 创建图片节点。装配见 [U15](../tasks/app.md#u15-离屏场景预览与取景)。
- 日志：渲染器创建（后端、适配器名称）、着色器编译失败、读回耗时；不记录图像内容。

## 验收与测试

验收项如下。运行 `cargo test -p scene`，GPU 测试使用 `wgpu` 的软件适配器（如 `llvmpipe`/WARP）或标记为需要 GPU 的忽略测试，并说明：

- **设置规范化**：旧版 `lightingSchema` 的全部用例（角度归一、范围夹取、非法颜色、缺字段、预设合法性）；多角度与全景同理；真实节点 `data` 样本（来自 master）读后回落正确。
- **计算函数**：`getLightingPosition`、`getLightingDirection`、`getMultiAngleCameraPosition`、`getPanoramaViews` 与 master 在一组输入上逐项一致（容差 1e-5）。
- **提示词**：`buildLightingPrompt`、`buildMultiAnglePrompt`、`buildPanoramaPrompt` 与 master 同输入的输出文本一致（快照）。
- **渲染**：固定参数的离屏渲染与参考图的像素差在阈值内（软件适配器，快照存放在 `tests/fixtures/`）；取景输出尺寸与数量；无 GPU 时返回 `gpu_unavailable` 而不是 panic。
- **读回**：覆盖 65 像素宽造成的 256 字节行对齐填充、非对称红蓝测试图、两槽上限、慢消费者与取消。超额请求即时返回可恢复的错误，取消后仍可继续预览。
- **取景**：按旧版 1/4/12 个视角逐项核对角度和 PNG 数量；验证 1280 × 720 独立输出、2560 × 1440 与 5120 × 2160 宫格尺寸和顺序，失败或取消无部分结果。实施见 [scene 施工单](../tasks/scene.md)。
- **性能**：记录 1080p 和多节点场景的渲染、映射、上传合成耗时与峰值内存，按迁移方案 §1.2 对照。逐平台复核纹理原型的同步、画面和成本，再决定是否采用。
- 各平台的 wgpu 后端（Metal、DX12、Vulkan）需要在对应平台验证。

## 待定问题

- **原生纹理通道**：单平台原型通过后再确定该平台的接口与回退条件。初始契约验收以异步读回为准。
- **法线计算的归属**：`materialNormals.ts` 的像素计算放这里还是 `local-models`；建议放 `local-models`（纯图像处理），本模块只留渲染。
- **智能模式**：旧版"智能打光"调用模型生成；该流程在 `app`，本模块只提供提示词。
