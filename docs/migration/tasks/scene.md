# scene 施工单

## 1. 概览

`scene` 提供全景、打光和多角度预览，输出 CPU RGBA8 与全景取景 PNG。通过 [app U15](app.md#u15-离屏场景预览与取景) 接入 [UI-25a](ui.md#ui-25a-全景打光与多角度离屏预览)。完整行为见 [scene 规格](../modules/scene.md)。

## 2. 实施者规则

在独立 `rust` worktree 中按文件归属实施。代码无注释，生产代码无 `unwrap`、`panic!` 或 `unsafe`，每项完成时 crate 可构建。仅用 S1 清单中的依赖，GPU 真机测试的结果与自动化结果分别记录。按 `code-review-skill` 审阅差异。

## 3. 依赖与并行

S1 公共契约先合入。S2 实现设备与读回，S3 在 S2 合入后实现渲染器与取景。本 crate 的版本锁文件与其他 crate 的依赖变更串行合入。

## 4. 文件归属

| 文件 | 任务 |
|---|---|
| `crates/scene/Cargo.toml`、`Cargo.lock`、`crates/scene/src/{scene,contracts,parameters}.rs`、`crates/scene/tests/parameters.rs`、`crates/scene/tests/fixtures/parameters.json` | S1 |
| `crates/scene/src/device.rs` | S2；S1 只预置空模块与可编译入口 |
| `crates/scene/src/renderers.rs`、`crates/scene/assets/{panorama,lighting,multi_angle}.wgsl`、`crates/scene/tests/{render,capture}.rs`、`crates/scene/tests/fixtures/{asymmetric-panorama,lighting-reference,multi-angle-reference}.png` | S3；S1 只预置渲染器桩 |

## 5. 数据流

经过授权的源图字节和旧版参数 → 渲染器 → 有界离屏请求 → CPU RGBA8；取景把读回按旧序编码为 PNG 后一次返回。落盘和节点命令归 `app`。

## 6. 任务

### S1 参数与契约

- **目的**　固定跨模块类型和旧版参数，避免 `app` 与 `ui` 自行解释角度、尺寸或设置字段。
- **前置**　阅读 `master:packages/nodes/imageNode/src/{imagePanorama.ts,imageLighting.ts,imageMultiAngle.ts}` 的 `getPanoramaViews`、`readLightingSettings`、`readMultiAngleSettings`、各预设和提示词构建函数。
- **文件**　按 §4 修改清单、crate 根、契约；创建 `parameters.rs`、`device.rs` 和 `renderers.rs`。创建参数集成测试和参数夹具。
- **接口**　实现 [scene 契约](../modules/scene.md#对外提供) 的参数、构建与校验方法。设备与渲染的桩返回 `scene.gpu_unavailable`；渲染器公开类型及签名置于其拥有的文件并由 `contracts.rs` 重导出。
- **步骤**
  1. 声明锁文件中的 `wgpu = "=30.0.2"`、`image = "=0.25.10"` 和工作区 `serde`、`serde_json`；声明 `glam = "=0.34.3"`。仅启用解码需要的格式及 wgpu 原生后端和 WGSL。用定向解析更新锁文件。
  2. 将旧版几何、归一化、预设和提示词结果记录为脱敏夹具，测试默认值和非法单字段回落。
  3. 在 `contracts.rs` 实现 `PreviewSize::new` 与 `PreviewFrame::from_rgba8` 检查；零尺寸、乘积超限和字节长度不符返回 `scene.invalid_size`。
- **注意事项与陷阱**　禁止系数或角度单位脱离旧版。提示词是模型输入，不走界面翻译。
- **日志**　纯计算不写日志。
- **i18n**　公开错误使用 `scene.*`，由 UI 映射。
- **测试**　`parameters.rs` 验证夹具、预设、尺寸与错误分支。
- **完成条件**　`cargo build -p scene --locked` 和 `cargo test -p scene --test parameters --locked` 均退出 0。

### S2 独立设备与有界异步读回

- **目的**　建立不阻塞 UI 的 CPU 帧链路，让慢消费者、取消和设备问题不积累暂存资源。
- **前置**　S1 的 `PreviewSize`、`PreviewFrame` 与场景错误类型。
- **文件**　修改 `crates/scene/src/device.rs`，在同文件测试私有读回接口；公开渲染的集成测试由 S3 实现。
- **接口**　实现 `SceneContext::new`。`device.rs` 包内提供 `SceneContext::readback(&self, target: &wgpu::Texture, size: PreviewSize, cancel: CancellationToken) -> impl Future<Output = Result<PreviewFrame, SceneError>>`；目标由同设备创建且为单采样 RGBA8 目标。
- **步骤**
  1. 在后台创建适配器和设备。维护 [读回规格](../modules/scene.md#设备与预览读回)的两个租槽和 32 MiB 暂存总限额。
  2. 管理 GPU 轮询与 map 完成回调。行跨度按 256 字节对齐，复制到紧密帧。
  3. 取消先结束等待，再在回调完成后回收对应租槽。设备丢失和取消路径均关闭相应的待处理结果通道。
- **注意事项与陷阱**　BGRA 转换由 UI 完成，GPU 返回的是 RGBA。取消后不得复用 GPU 正在写的缓冲。
- **日志**　记录设备后端和读回耗时；失败只报稳定码，不记录像素。
- **i18n**　`scene.gpu_unavailable` 和 `scene.preview_busy` 分别映射不可用与合并重试。
- **测试**　验证 65 像素宽的填充剥离、槽饱和、取消后资源归还、颜色通道顺序和适配器不可用。无需 GPU 的池/行测试是常规测试；真实读回为名为 `gpu_readback` 的 ignored 用例。
- **完成条件**　`cargo test -p scene --lib --locked device::tests` 通过；具备软件适配器或 GPU 时运行 `cargo test -p scene --lib --locked gpu_readback -- --ignored` 并记录后端。

### S3 离屏渲染与取景

- **目的**　交付全景、打光、多角度的真实预览和可写入画布的全景取景结果。
- **前置**　S2；核对 `master:packages/nodes/imageNode/src/components/{imagePanoramaPreview.vue,imageLightingStage.vue,imageMultiAngleStage.vue}`，以及 `master:packages/nodes/imageNode/src/usePanoramaCapture.ts` 的 `usePanoramaCapture` 和旧版 `capture`。
- **文件**　修改 `crates/scene/src/renderers.rs`，创建 §4 的 WGSL、渲染和取景测试与图像夹具。
- **接口**　填充 `PanoramaRenderer`、`LightingRenderer`、`MultiAngleRenderer`，保留 S1 的签名与 `PanoramaLayout`。
- **步骤**
  1. 拒绝超限图像头，解码授权源；仅成功后替换全景纹理。
  2. 分别实现球面和圆柱采样、参考主体与双光、主体与三个相机几何。离屏颜色目标与读回共享设备。
  3. 按旧顺序逐幅渲染取景 PNG，测试单幅、分别及合成两种布局，取消和超限时丢弃全部尚未交付的内容。
- **注意事项与陷阱**　预览尺寸限制只施加于 GPU 输出。大宫格在 CPU 上拼接，不提交大纹理；分别导出不保留全部解码像素。
- **日志**　调试级记录渲染器、取景数量和耗时；错误只记录稳定码。
- **i18n**　着色器、图像和编码错误交 UI 本地化。
- **测试**　无需 GPU 的颜色通道、几何和宫格尺寸测试常规执行；固定视角的像素比对在名为 `gpu_render` 的 ignored 用例运行。
- **完成条件**　`cargo test -p scene --locked` 通过；具备软件适配器或 GPU 时运行 `cargo test -p scene --test render --locked gpu_render -- --ignored` 并记录后端。

## 7. 最终验收

运行 `cargo fmt --check`、`cargo build -p scene --locked`、`cargo clippy -p scene --all-targets --locked -- --deny warnings`、`cargo test -p scene --locked`、`cargo metadata --locked --no-deps --format-version 1` 和 `git diff --check`，均退出 0。检查内部直接依赖只有 `types`、`logging`。S1 证明旧设置兼容，S2 证明限制、取消和失败路径，S3 证明输出格式。用 S2/S3 的真实设备用例和 [UI 真实性能验收](../../../issues/ui-real-window-performance.md) 记录平台、后端与读回结果。
