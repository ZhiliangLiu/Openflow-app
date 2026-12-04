# 开发与扩展指南

[返回 Openflow 首页](../README.md) · [文档目录](./readme.md) · [贡献指南](../CONTRIBUTING.md) · [开发规范](../AGENTS.md)

本文收录插件开发、源码运行和桌面打包的详细说明。首次参与开发，可先阅读贡献指南。

## 🧩 插件与模型扩展

通过“设置 → 插件”管理已安装的节点、工具、技能和文件扩展，也可以从本地文件安装插件。

| 扩展类型 | 用途 | 开发入口 |
| --- | --- | --- |
| 节点 | 为画布增加交互组件、输入输出端口与节点操作。 | [节点脚手架](../packages/nodeScaffold/readme.md) · [内置节点](../packages/nodes/) |
| 工具 | 为 Agent 增加工作区操作、搜索、媒体生成等能力，可附带交互 UI。 | [工具脚手架](../packages/toolScaffold/readme.md) · [内置工具](../packages/tools/) |
| 技能 | 用 `SKILL.md` 和附属资料描述创作流程、方法与操作约定。 | [内置技能](../packages/skills/) |
| 提供方 | 子包保留模型、请求参数和媒体返回结果的类型契约，具体供应商由用户在本地配置或导入。 | [提供方类型](../packages/providers/types.d.ts) |

节点与工具的配置表单统一使用 `@form-create/element-ui` 的规则；有必填项未填写时，配置按钮会显示红点。工具只接收自身配置，宿主不向工具直接传递完整应用设置。

媒体接口包含图片、视频和音频的扩展类型，实际能力由各提供方实现。技能既可以全局安装，也可以放在当前工作区的 `skill/` 目录，同名时优先使用工作区版本。

需要从外部 Coding 工具操作 Openflow 时，在“设置 → MCP”开启服务并复制客户端配置，支持 HTTP 与 stdio 连接。画布和节点等界面操作需要保持 Openflow 窗口或网页打开，详见 [MCP 接入说明](../packages/mcp/README.md)。

<details>
<summary><strong>通过网页唤起桌面安装插件</strong></summary>

安装桌面客户端后，网页可通过 `openflow://install` 请求安装插件。应用会先展示类型、文件名和下载地址，用户确认后再下载与安装。

```ts
const link = new URL("openflow://install");
link.searchParams.set("type", "node");
link.searchParams.set("url", "https://example.com/plugins/exampleNode.umd.js");
window.location.href = link.href;
```

| `type` | 文件格式 | 安装位置 |
| --- | --- | --- |
| `node` | `.umd.js` | `data/nodes/` |
| `tool` | `.tool.js` | `data/tools/` |
| `skill` | `SKILL.md`、`.zip`、`.tar`、`.tar.gz`、`.tgz` | `data/skills/<name>/` |
| `provider` | 媒体提供方 `.ts` | `data/providers/` |

下载地址须为 HTTP/HTTPS，文件名来自 URL 路径。同名节点、工具和技能在版本更高时允许更新；覆盖同版本或降级需在开发者选项中使用强制安装，提供方不覆盖同名项。

普通插件与技能包最多 20 MB，技能解压后也受此限制；提供方最多 2 MB。技能包支持 ZIP 和 TAR，须包含带有 `name`、`description` frontmatter 的 `SKILL.md`，附属资源放在其所在目录内。TAR 包使用普通 USTAR 格式，不包含链接及 PAX/GNU 扩展条目。

Windows 安装器负责注册协议；macOS 需要将应用放入 `/Applications` 或 `~/Applications`。普通浏览器开发模式不注册桌面协议。

</details>

---

## 🛠️ 开发与构建

前端、业务服务和桌面端在同一个 Bun Workspaces 仓库中维护。

| 层级 | 技术 |
| --- | --- |
| 运行时与包管理 | Bun 1.4.5、Bun Workspaces |
| 前端 | Vue 3、Vite、TypeScript、Pinia、Element Plus、Vue Flow |
| 服务端 | Bun、Express 5、Zod |
| Agent | Pi Agent SDK、工具插件、Markdown 技能与记忆 |
| 桌面 | Electrobun；Windows 使用 WebView2 和 NSIS 安装器 |
| 3D 与媒体 | Three.js、FFmpeg、可扩展的媒体提供方 |

### 本地开发

先安装 Git 和项目指定版本的 [Bun](https://bun.sh/)，然后执行：

```sh
git clone https://github.com/ZhiliangLiu/Openflow-app.git
cd Openflow-app
bun install

# 首次开发或修改插件后，构建节点和工具并同步到 data/
bun run dev:plugins

# 构建 Web、MCP 与插件，并启动桌面应用
bun run dev
```

项目只保留桌面客户端，根目录 `dev` 等同于 `dev:desktop`。桌面开发脚本使用构建后的 Web 页面，不是 Vite 热更新页面；修改 Web 后需要重新构建再验证。`dev` 不会自动构建或同步插件，因此首次启动需要上面的 `dev:plugins` 步骤。

### 常用命令

以下命令在仓库根目录执行：

| 命令 | 用途 |
| --- | --- |
| `bun run dev:plugins` | 构建节点和工具，并同步到开发数据目录。 |
| `bun run dev:desktop` | 同步开发插件、构建 Web，并启动桌面应用。 |
| `bun run build` | 构建桌面客户端及其界面、内置插件和资源。 |
| `bun run build:nodes` | 构建节点到 `build/nodes/`，不写入 `data/nodes/`。 |
| `bun run build:tools` | 构建默认工具到 `build/tools/`，不写入 `data/tools/`；不包含可选的插件开发套件。 |
| `bun run build:desktop` | 构建当前平台的桌面应用及随包资源。 |
| `bun run package:desktop` | 生成当前平台的 Windows NSIS、macOS PKG 或 Linux DEB 安装包。 |
| `bun run typecheck` | 单独执行各工作区的类型检查。 |
| `bun run --cwd packages/i18n extract` | 手动抽取中文源文案和来源索引，不生成其他语言的译文。 |

构建与类型检查分别执行。新增、移动或删除业务接口后，在 `apps/server` 执行 `bun run routes` 生成路由。

Windows 桌面日志位于安装目录的 `app/bin/app.log`。桌面 JavaScript 日志、初始化与依赖加载异常追加到同一文件，保留错误堆栈；启动助手也记录异常退出码。日志采用追加写入，日志不可写时仍保留控制台输出和启动失败提示。

插件开发工具位于 `packages/tools/pluginDeveloper`，作为工作区子包随默认工具构建和内置，产物为 `build/tools/pluginDeveloper.tool.js`，开发构建同步到 `data/tools/`。SDK 下载、缓存和插件构建由工具负责，主程序只提供本机权限校验及安装、刷新、上传桥接。工具私有资源在卸载时一并清理。

### 部署时选择插件模型的执行方式

节点、工具和扩展都通过 `model.run({ id, inputs, outputs?, device? }, signal?)` 调用模型。后端核对当前已登记的模型 ID，校验输入和输出张量，并将取消信号传给执行器。桌面宿主默认使用本机 ONNX Runtime。

复用 `createApp` 时可在入口传入 `resolveModelRunner`，按模型 ID 和版本选择自己的后端函数。例如，以下部署把深度估计交给自己的 API 适配器，其他模型沿用本机运行库。

```ts
import { createApp } from "@openflow/server/app";
import type { ResolveModelRunner } from "@openflow/server/localModels";
import { runDepthApi } from "./depthApi";

const resolveModelRunner: ResolveModelRunner = model =>
  model.id === "depthAnything" && model.version === "V2 Small" ? runDepthApi : undefined;

const app = await createApp({ webRoot: "build/web", resolveModelRunner });
```

解析函数只负责选取执行器，查询模型列表时也会调用它。执行器接收同一份请求和 `AbortSignal`，负责把张量转换为上游格式并返回 `{ provider, outputs }`。服务地址、凭据和超时由服务端适配器管理。已选执行器的错误会直接返回给调用者。模型列表的 `canRun` 表示当前部署具备执行方式，`installed` 仅表示本机有已校验的文件。自定义适配器可以在未安装本机权重时提供服务。多租户创作仍按平台模型网关的发布与授权规则执行。

### 多语言维护

语言字典与翻译运行时集中在 [`packages/i18n`](../packages/i18n/readme.md)。Web 的明确展示位置由 Vite 插件在编译时转换，业务源码可继续使用中文；动态文案使用 `t` / `msg` 标签模板。服务端使用请求语言上下文，避免并发请求之间串语言。

修改中文文案后，手动执行上面的 `extract` 命令，再补齐 `packages/i18n/src/locales/` 中各语言的同名键，保留占位符。开发启动和构建不会自动抽取，也不会自动生成译文。翻译仅用于显示，不改变用户数据、模型正文或业务判断值；供应商和安装器不在翻译范围内；nodes、tools 插件可在自身 `i18n/` 目录维护字典，构建时并入产物。具体用法、语言回退规则和验证记录见[多语言维护说明](../packages/i18n/readme.md)。

桌面端复用同一个 `createApp`，在主进程监听系统分配的本机端口。目录选择、原生保存等接口仅由桌面宿主提供；本项目只发布桌面客户端，不提供独立 Web 或 Server 入口。

<details>
<summary><strong>桌面构建准备：Windows、macOS 与 Linux</strong></summary>

六种桌面目标统一使用 Electrobun 2.0.7：Windows、macOS、Linux，各支持 x64 / ARM64。需要在对应系统与架构上构建，不提供跨系统交叉打包。安装工作区依赖后，首次构建或单独类型检查前显式准备当前平台 SDK：

```sh
bun apps/desktop/node_modules/electrobun/bin/electrobun.cjs prepare
```

**Windows**

运行应用需要 WebView2。启动器、更新助手等辅助程序由 Windows 自带的 .NET Framework 编译器 `%WINDIR%/Microsoft.NET/Framework64/v4.0.30319/csc.exe` 编译，用户无需另装 .NET。打包需要 Visual Studio C++ 生成工具（含 Windows SDK，ARM64 打包需安装 ARM64 组件，用于编译原生的 WebView2 检测程序）和 NSIS，默认查找 `C:/Program Files (x86)/NSIS/makensis.exe`，可通过 `NSIS_PATH` 指定路径。首次打包会下载并验证微软 WebView2 引导程序和 WebView2 SDK 包。

```sh
bun run build:desktop
bun run package:desktop
```

Windows x64 安装包为 `openflow-<版本>-Setup.exe`，ARM64 为 `openflow-<版本>-win-arm64-Setup.exe`，分别位于 `build/desktop/artifacts/`、`build/desktop/artifacts/windowsArm64/`。

NSIS 安装包不内置 Bun。安装器会自动打开“必要运行时下载”，提供 npmmirror、CNPM 备用线路、GitHub 官方源、SourceForge 镜像四个预设入口，并在系统代理和直连之间自动回退；所有组合失败后才提示重试。npmmirror 与 CNPM 属于同一维护体系，使用不同下载入口，不视为两个独立镜像运营方。高级设置默认折叠，下载中可以暂停、切换来源或取消，缓存位于 `%LOCALAPPDATA%/local.openflow.desktop/runtime/bun/<版本>/<架构>`。下载的 ZIP 与可执行文件均校验固定大小和 SHA-256，不接受任意版本替换。`/S` 安装使用相同下载流程，不显示交互窗口。首次下载成功后，重新安装可以复用已校验缓存。

线路探测最多 4 路并发，每次仅请求实际 ZIP 的前 32 KiB；单次目标上限 2 秒、整个阶段预算 6 秒，每条线路首次成功后才做第二次确认。出现连续两次成功的候选后，再留 500 毫秒比较其他已启动的线路，然后中断剩余探测、等待工作任务结束并开始单路下载；未测或探测失败的线路继续保留为后备。暂停、取消或更改设置会同时停止全部探测。短时结果只代表当前连接表现；操作系统的 DNS、代理和取消收尾仍可能增加实际等待时间，不承诺所有网络下恰好 6 秒结束。

桌面应用的 Bun 版本及六个平台的下载摘要由 `apps/desktop/runtimeInfo.json` 锁定。`build.bun.version` 读取该清单，安装器按平台和版本匹配 Hutch 的托管运行时。Hutch 0.30.0 另外使用 Bun 1.4.4 执行自身的构建钩子，因此依赖锁中也会出现这个版本。

**macOS**

最低支持 macOS 14。先安装 Xcode Command Line Tools，Intel 与 Apple Silicon 使用同一 SDK 和构建入口。

在对应架构的 Mac 上生成原生启动库，然后构建：

```sh
bun packages/startup/scripts/buildMac.ts
bun run build:desktop
OPENFLOW_EXTERNAL_RUNTIME=1 bun run package:desktop
```

启动库脚本会下载固定版本的 ThorVG 源码并校验摘要。安装包为 `openflow-<版本>-macos-<架构>.pkg`，产物分别位于 `build/desktop/artifacts/macArm64/` 和 `build/desktop/artifacts/macX64/`。双击 PKG 按提示继续安装，完成后从“应用程序”打开 Openflow。

打包入口使用 `apps/desktop/scripts/packageMacPkg.ts`。签名需要 Developer ID Application 和 Developer ID Installer 两种证书及各自匹配的私钥，分别用于应用和 PKG。

GitHub Debug 与 Release 构建均启用 `OPENFLOW_EXTERNAL_RUNTIME=1`；本机精简打包也需按上面的命令显式设置，未设置时仍内置 Bun。精简 PKG 只包含原生运行时启动器，在安装阶段以当前桌面用户身份下载、解压并校验 Bun，完成后才继续安装；缓存有效时直接复用，启动应用时静默校验，不再弹出准备窗口。必要时仍显示下载、暂停、切换来源和重试界面。完整热更新归档仍保留 Bun。外置 Bun 改变了可执行文件路径，麦克风权限、协议链接及应用身份仍需在 Intel、Apple Silicon Mac 上分别回归验证。

PKG 内的 `Resources/updateIdentity.json` 随安装包一起签名，记录应用标识、渠道、版本、构建 hash、平台和架构，供本地包校验使用。客户端不再检查或下载更新；升级时手动下载并安装新包。

本机默认生成未做 Developer ID 签名与公证的开发包。签名配置失败会中止打包，不回退为未签名产物。对于自己构建且确认来源的开发应用，若被隔离属性拦截，可仅移除该应用的隔离属性，路径按实际位置调整：

```sh
xattr -dr com.apple.quarantine "/Applications/openflow.app"
```

**Linux**

使用系统 GTKWebKit，不捆绑 CEF。以下以 Ubuntu 24.04 为例，显式安装桌面运行库与打包工具后构建：

```sh
sudo apt-get update
sudo apt-get install -y --no-install-recommends \
  libgtk-3-0t64 libwebkit2gtk-4.1-0 gstreamer1.0-plugins-good gstreamer1.0-libav \
  libayatana-appindicator3-1 librsvg2-2 zenity ffmpeg dpkg
bun run build:desktop
bun run package:desktop
```

安装包为 `openflow-<版本>-linux-<架构>.deb`，产物分别位于 `build/desktop/artifacts/linuxX64/`、`build/desktop/artifacts/linuxArm64/`。使用 `sudo apt install ./安装包文件名.deb` 安装时会准备所需系统依赖与 FFmpeg，并先安装 `Pre-Depends` 声明的 `ca-certificates`、`curl`、`unzip`。安装需要可访问下载源的网络。

DEB 不内置 Bun 二进制。`preinst` 在首次安装、重装或升级的解包前阶段，准备 `apps/desktop/runtimeInfo.json` 锁定版本与架构的 ZIP，校验固定大小和 SHA-256，再流式解压指定成员到缓存临时文件并校验二进制大小和 SHA-256；下载或校验失败会在解包前中止安装。`postinst` 在配置阶段复核缓存与解压出的二进制，最后原子替换 `/opt/openflow/bin/bun`；该阶段已有有效运行时可直接复用，不重新下载。

匹配版本与架构的 ZIP 缓存位于 `/var/cache/openflow/bun-<版本>-linux-<架构>.zip`，由 root 持有且仅 root 可访问，复用前重新校验；重装与升级也先确保缓存有效。卸载由包管理器删除安装目录中的 Bun，下载缓存保留，不触碰用户项目与配置。

完成 SDK 准备后，可显式运行 `bun run typecheck`。类型检查不会隐式安装依赖或编译原生库。

</details>

<details>
<summary><strong>本地打包与签名</strong></summary>

安装包由对应平台的本机打包脚本生成，不包含自动更新或独立发布服务。

Windows 可在证书库安装代码签名证书，并通过 `windowsSigningThumbprint` 指定指纹；未配置时生成未签名开发包。macOS 需提供 Developer ID Application 与 Developer ID Installer 身份，并可选择提交 Apple 公证；未配置时生成未签名开发包。具体环境变量与校验流程以 `apps/desktop/scripts/packageWindows.ts`、`packageMacPkg.ts` 为准。

签名配置、时间戳或公证失败都会中止打包，不回退为未签名产物。安装包生成不等于已在目标机器完成安装、启动和权限验证。

</details>
