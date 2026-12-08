# trumanmap 施工单

## 1. 概览

`trumanmap` 提供白模场景数据、编辑器和导出，桌面应用监督独立的 Bevy 窗口。宿主通过 [app U16](app.md#u16-白模预演会话与画布装配) 接入 [UI-25b](ui.md#ui-25b-trumanmap-白模预演入口)。产品行为、私有协议与边界以 [TrumanMap 规格](../modules/trumanmap.md) 为准。

## 2. 实施者规则

基于 `rust` 使用独立 worktree，逐任务只改文件清单。代码无注释，生产代码无 `unwrap`、`panic!` 或 `unsafe`。仅使用 T1 锁定和 T3 明列的选型，不更新无关依赖。三平台验证使用可公开或自行生成的固定场景，不读取真实用户目录，不访问模型服务；按 `code-review-skill` 审阅差异。

## 3. 依赖与并行

T1 先验证并锁定窗口、进程与依赖。T2 和 T3 的生产装配需 T1 通过，T3 依赖 T2 场景契约。T4 依赖 T3 的快照渲染与端口实现。可在 T1 硬件验证期间按假传输开发纯场景数据测试；在三平台记录合格前不宣称 UI-25b 平台通过。最终 U16 连接真实端口，`UI-25a` 无此依赖。

## 4. 文件归属

| 文件 | 所有者 |
|---|---|
| `crates/trumanmap/Cargo.toml`、`Cargo.lock`、`crates/trumanmap/src/{trumanmap,contracts,studio,protocol,main}.rs`、`crates/trumanmap/tests/{studio_protocol,studio_process}.rs` | T1，预声明其他模块与公共签名 |
| `crates/trumanmap/src/document.rs`、`crates/trumanmap/tests/document.rs`、`crates/trumanmap/tests/fixtures/scene-v1.json` | T2 |
| `crates/trumanmap/src/editor.rs`、`crates/trumanmap/tests/editor.rs`、`crates/trumanmap/assets/THIRD_PARTY_LICENSES.txt` | T3；T1 在依赖验证时将选定的 Bevy 与导航、避让版本写入清单 |
| `crates/trumanmap/src/export.rs`、`crates/trumanmap/tests/export.rs` | T4 |

安装清单中加入 `trumanmap-studio` 的署名、安装路径和回收验收由 [app U16](app.md#u16-白模预演会话与画布装配) 与发行集成所有者处理。

## 5. 数据流

`app` 捕获场景身份及租约 → `Studio::run` 监督 Bevy 编辑器 → 私有管道收发命令和前台操作 → `SceneStorage`、`AssistantPort`、`VideoExporter` 在宿主执行 → `workspace` 发布并由 `app` 更新画布和登记。

## 6. 任务

### T1 Bevy 伴随程序与双向管道

- **目的**　验证两套事件循环的窗口生命周期和故障边界，避免将 Bevy 当成 GPUI 背景线程调用。
- **前置**　按 [进程与窗口](../modules/trumanmap.md#进程与窗口) 搭建伴随程序原型，准备 macOS、Windows、Linux 的桌面环境。原型验证可先行，生产装配以所有者确认和三平台证据为准。阅读 `master:packages/nodes/trumanMap/src/index.vue` 的 `openEditor`、`closeEditor`，核对独立原型仍由主应用拥有会话。
- **文件**　更新 §4 的 Cargo 清单、crate 根和契约；创建 `studio.rs`、`protocol.rs`、`main.rs` 和 T1 的两个测试文件。为 T2–T4 预置空模块和编译所需的入口桩。
- **接口**　实现 [规格](../modules/trumanmap.md#对外提供)的 `StudioConfig`、`Studio::run`、`StudioHandle::{take_events,focus,request_save,close}`、`StudioEvent` 及 [私有协议](../modules/trumanmap.md#私有管道协议)。T2 前使用固定的最小场景作为样例。
- **步骤**
  1. 验证并锁定 Bevy/winit、glTF、导航与避让组合，`Cargo.toml` 将 Bevy 和渲染插件放入 `studio` 特性，`[[bin]] name = "trumanmap-studio"` 设置 `required-features = ["studio"]`。纯模型和宿主库在默认构建中无需 Bevy。
  2. 在 `main.rs` 以 Bevy 主线程创建窗口；把管道后台接收结果投入有界队列，唤醒窗口后在主线程处理。父端在 `studio.rs` 启动固定二进制、监督应答与重收子进程。
  3. 在 `protocol.rs` 统一校验长度、版本、会话、操作、消息号与终态；超限、提前退出、伪造会话 ID 与断管均返回一次失败。
  4. 在三个系统用父端打开样例窗口、关闭和前置窗口，再通过异常退出、父端消失和未保存取消验证收尾。记录安装路径、GPU 后端、窗口响应与各失败模式结果。
- **注意事项与陷阱**　协议只使用继承管道，无监听地址。子进程 stdout 专用；日志和子进程错误走 stderr，父端不得原样输出。任何未经允许的工作区路径或凭据都不进入子进程。
- **日志**　按会话号记录启动、关闭、超时和稳定错误码。
- **i18n**　伴随程序显示的操作走对应场景编辑器词条；宿主错误使用 `trumanmap.studio_unavailable`、`trumanmap.invalid_protocol`。
- **测试**　覆盖读写分片、超限在分配前拒绝、错误序号、兼容版本、父端 EOF、终态唯一。用带 `studio` 特性的 `companion_window_lifecycle` ignored 测试启动真实子进程。
- **完成条件**　`cargo test -p trumanmap --test studio_protocol --locked` 通过，并在三平台执行 `cargo test -p trumanmap --features studio --test studio_process --locked companion_window_lifecycle -- --ignored` 记录通过结果。

### T2 旧场景模型与存储端口

- **目的**　安全读取旧场景并保留未识别数据，保存顺序与画布引用一致。
- **前置**　T1 固定场景消息，阅读 `master:packages/nodes/trumanMap/src/{sceneDocument.ts,sceneValidation.ts,index.vue}` 的 `createSceneDocument`、`parseSceneDocument`、`loadScene`、`writeSceneText`。
- **文件**　修改 T1 预置的 `crates/trumanmap/src/document.rs`；创建 `crates/trumanmap/tests/document.rs` 和 `crates/trumanmap/tests/fixtures/scene-v1.json`。
- **接口**　实现规格的 `SceneDocument::{parse,to_bytes,empty}`、`SceneStorage` 相关的 `StudioAssetId` 与 `SceneSaveBatch`。
- **步骤**
  1. 按旧格式构造固定样本，包含场景、素材、缺失引用与未知字段。保留无编辑原始字节，编辑保存保留未识别字段。
  2. 从旧快照、场景路径、空场景依优先序加载，拒绝非法引用和超限正文。当前会话保留已加载修订直到宿主正式确认保存。
  3. 500 ms 合并编辑，再串行提交素材与场景；用假存储端口观察素材、场景、画布引用的顺序和失败重试。覆盖封面缺失与损坏时保留旧封面。
- **注意事项与陷阱**　画布引用必须由宿主在场景写入成功后更新。目录切换不改变已有会话身份。
- **日志**　记录字节数、对象数、修订结果与失败环节，不记录文件内容和路径。
- **i18n**　使用 `trumanmap.invalid_scene`、`trumanmap.asset_missing`、`trumanmap.save_failed` 等稳定码。
- **测试**　覆盖旧场景往返、未知字段、越界、保存失败保留未提交状态、放弃取消与重试。
- **完成条件**　`cargo test -p trumanmap --test document --locked` 退出 0。

### T3 场景编辑操作与 AI 布景

- **目的**　在 Bevy 编辑器落地旧版场景布局、人物、拍摄与 AI 布景功能。
- **前置**　T1 和 T2。用 `git show master:<路径>` 阅读规格「master 参考」中的视口、场景、世界与导演入口，重点核对 `sceneStudio.vue`、`sceneViewport.ts`、`worldLife.ts`、`stageDirector.ts`、`holodeckAgent.ts`。
- **文件**　修改 `crates/trumanmap/src/editor.rs`；创建 `crates/trumanmap/tests/editor.rs` 与资产归属清单。
- **接口**　实现规格中的 `AssistantPort` 请求和事件。编辑操作仅在 Bevy 主线程应用，场景快照从 T2 的数据类型取得。
- **步骤**
  1. 按原行为实现选取、编辑、轨道、物体和人物浏览、走位对白、确定性世界模拟、镜头与独立撤销；用固定场景验证。
  2. 从 T2 的虚拟素材资源加载 glTF 及已授权依赖，核对素材的归属声明。未知外部 URI 不加载。
  3. 把首页或编辑器的布景描述、画幅、时长与参考图交给宿主 `AssistantPort`。编辑器端仅应用已验证的工具结果，停止或故障后不重放请求。
- **注意事项与陷阱**　AI 布景建模引擎由规格的所有者决策锁定，Bevy 编辑器不启动 Node.js，也不直接调用模型服务。
- **日志**　仅记录操作类型、对象数、模拟步数与时长。
- **i18n**　使用本地化键；提示词、脚本测试输入不作为 UI 文案。
- **测试**　固定场景验证模拟确定性、镜头结果、撤销重做和假助手的完成、失败及取消。
- **完成条件**　`cargo test -p trumanmap --features studio --test editor --locked` 通过。

### T4 分镜、预演与导出

- **目的**　让导出帧、镜头表和分镜稳定有序地交回宿主，覆盖取消和部分结果。
- **前置**　T3；阅读 `master:packages/nodes/trumanMap/src/{exportBundle.ts,exportRender.ts,cameraDocument.ts}` 的 `exportItemKeys`、`captureOverview`、`renderProgramVideos`、`previsFps` 与 `getFilmSize`。
- **文件**　修改 `crates/trumanmap/src/export.rs`；创建 `crates/trumanmap/tests/export.rs`。
- **接口**　实现规格的 `ExportRequest`、`ExportOutput` 与 `VideoExporter`。T1 的 `StudioHandle::export` 转交此模块生产有界进度与一次终态。
- **步骤**
  1. 固定场景快照与镜头顺序，按需输出分镜、镜头表、预演和所选包内容。
  2. 逐帧请求，通过有界传输送交宿主编码服务；完成后交付全量结果，失配、取消或编码失败时关闭流，并清理本次暂存。
  3. 使用假编码端记录帧号、24 fps、长边与偶数画幅尺寸、顺序、取消和终止。用小型场景快照核对静态导出。
- **注意事项与陷阱**　子进程不决定文件路径。不能在发布完成前报告成功，也不能用取消覆盖已确定的提交结果。
- **日志**　只记录任务号、制品类型、帧数和时长。
- **i18n**　仅稳定码和任务阶段，不生成可见说明。
- **测试**　测试 720p/1080p 协议参数（含 1920 × 1440）、取消、失败、背压、PNG 与镜头顺序。
- **完成条件**　`cargo test -p trumanmap --tests --locked` 和 `cargo test -p trumanmap --features studio --test export --locked` 均通过。

## 7. 最终验收

运行 `cargo fmt --check`、`cargo build -p trumanmap --locked`、`cargo build -p trumanmap --features studio --bin trumanmap-studio --locked`、`cargo clippy -p trumanmap --all-targets --all-features --locked -- --deny warnings`、`cargo test -p trumanmap --all-features --locked`、`cargo metadata --locked --no-deps --format-version 1` 和 `git diff --check`，均退出 0。验证内部直接依赖只有 `types`、`logging`，默认依赖图无 Bevy。T1 核对三平台进程、窗口和取消；T2 核对旧场景与原子保存；T3 核对交互、归属及确定性；T4 核对导出和失败。打包后的入口、保存和异常回收见 [UI 平台和发行验收](../../../issues/ui-platform-verification.md)。
