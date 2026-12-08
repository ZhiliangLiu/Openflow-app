# resources/logos

Openflow 标识（logo）的全部导出文件。本文说明每个场景该用哪个文件、各平台如何接入，以及修改标识时如何重新导出。

标识由三部分组成：拱（舞台）、从拱底升起的一条连线、连线终点的光点。导出文件固定使用 Graphite 调色板的颜色：

| 变体 | 拱与文字 | 光点 | 用于 |
|---|---|---|---|
| 浅色（无后缀） | `#1A1A1A` | `#2563EB` | 浅色背景 |
| 深色（`-dark`） | `#EDEDED` | `#5B9BFF` | 深色背景 |
| 通用（`-universal`） | `#2F6FEB` | 同拱色 | 背景未知：favicon、README、社交、第三方页面 |
| 通用石墨（`-universal-graphite`） | `#757575` | 同拱色 | 所有主题的中性场景；需要弱化色彩时与蓝色通用版并列 |
| 单色黑（`-mono-black`） | `#000000` | 同拱色 | 单色印刷、浅色背景上的单色场景 |
| 单色白（`-mono-white`） | `#FFFFFF` | 同拱色 | 深色或彩色背景上的单色场景 |

`universal` 是单色品牌蓝版：拱与光点同为 `#2F6FEB`，光点靠环隙透出底色分离。白底 4.57:1、黑底 4.60:1；在应用深色面板 `#1E1E1E` 上约 3.65:1。品牌色固定，不随 `Paper`、`Tide` 调色板或用户强调色变化。

`universal-graphite` 是中性灰通用版：所有形状为 `#757575`，白底 4.61:1、黑底 4.56:1；在 `#1E1E1E` 上约 3.62:1。它的亮度与品牌蓝 `#2F6FEB` 接近，可与蓝色版互换而不改变 mark 的视觉重量；中性灰不与 `Graphite`、`Paper`、`Tide` 的强调色竞争。品牌识别优先用蓝色版，需要弱化色彩或与任意主题共存时用石墨版。

除 App 图标和 Web PNG 图标外，所有文件都是透明底。

## 规则

* **不要缩放 PNG。** 每个尺寸按[尺寸规则](#尺寸规则)单独绘制，不是同一张图等比缩放。需要某个像素尺寸时，选同名尺寸的文件；没有这个尺寸，就按尺寸规则在 Figma 绘制并导出，不要用相邻尺寸缩放。
* **SVG 只用于 64 px 以上。** SVG 是大尺寸的几何，缩到 64 px 以下时连线和环隙会过细；小尺寸用 `mark/` 里对应尺寸的 PNG。
* **按背景明暗选变体。** 界面里按 `ResolvedMode` 在浅色和 `-dark` 之间切换，不要给浅色版加反色滤镜。背景未知时用 `-universal`；需要中性、不抢主题强调色时用 `-universal-graphite`。
* **GPUI 里用 `img()` 显示 SVG，不要用 `svg()`。** `svg()` 只取图形的透明度，再用 `text_color` 着成单色，光点会变成和拱同一个颜色（见 `gpui-pre` 的 `src/elements/svg.rs`）。确实需要跟随 `text_color` 着色的场景，用 `-mono` 变体；`-universal` 与 `-universal-graphite` 固定使用品牌色，仍用 `img()`。
* **不要手改这里的文件。** 修改标识时改 Figma 源稿，再重新导出，见[重新导出](#重新导出)。

## 文件

| 路径 | 内容 |
|---|---|
| `logo.svg`、`logo-dark.svg`、`logo-universal.svg`、`logo-universal-graphite.svg` | 标识矢量主稿，256 × 256 画布 |
| `logo-mono-black.svg`、`logo-mono-white.svg` | 单色标识矢量 |
| `logo-wordmark.svg`、`logo-wordmark-dark.svg`、`logo-wordmark-universal.svg`、`logo-wordmark-universal-graphite.svg` | 标识加 “Openflow” 文字（Inter SemiBold，字距 −2%），文字已转为路径 |
| `mark/logo-<N>.png` | 浅色标识，透明底；`N` 为 16、24、32、48、64、128、256、512、1024 |
| `mark/logo-dark-<N>.png` | 深色标识，尺寸同上 |
| `mark/logo-universal-<N>.png`、`mark/logo-universal-graphite-<N>.png` | 通用单色标识，透明底，尺寸同上 |
| `mark/logo-mono-black-<N>.png`、`mark/logo-mono-white-<N>.png` | 单色标识，尺寸同上 |
| `wordmark/logo-wordmark[-dark][@2x].png`、`wordmark/logo-wordmark-universal[@2x].png`、`wordmark/logo-wordmark-universal-graphite[@2x].png` | 文字标 PNG，1x 为 586 × 153 |
| `macos/logo.iconset/` | macOS 图标源 PNG，`iconutil` 规定的 10 个文件名 |
| `macos/logo.icns` | 由 `macos/logo.iconset` 生成的 macOS 应用图标 |
| `macos/AppIcon-dark-1024.png` | 深色 App 图标，供 macOS 26 Icon Composer 使用；macOS 15 及更早版本不使用 |
| `windows/logo.ico` | Windows 应用图标，内含 16、20、24、32、40、48、64、256 八个 PNG 条目 |
| `windows/logo-<N>.png` | `windows/logo.ico` 的各尺寸来源 |
| `linux/hicolor/` | freedesktop 图标主题目录结构：`<N>x<N>/apps/openflow.png` 与 `scalable/apps/openflow.svg` |
| `web/` | `favicon.ico`（16、32、48）、`favicon.svg`（通用版）、`favicon-<N>.png`、`apple-touch-icon.png`（180）、`icon-192.png`、`icon-512.png`、`icon-512-maskable.png` |

`docs/images/logo.png` 是 `mark/logo-universal-1024.png` 的副本，供 README 使用；更新标识时两处一起更新。

## 尺寸规则

标识的几何由拱高 `H`（像素）决定，`u = H / 76`。拱顶是半径为拱宽一半的半圆；光点圆心距拱左边 65.4% 拱宽，高度与半圆圆心相同；连线从拱底距左边 36.5% 拱宽处垂直升起，以三次贝塞尔曲线弯到光点正下方。

| 拱高 `H` | 连线宽 | 环隙 | 光点直径 | 拱宽 ÷ 拱高 | 对齐像素网格 |
|---|---|---|---|---|---|
| ≤ 14 | 1 | 1 | 3 | 0.80 | 是 |
| 15–20 | 1 | 1 | 4 | 0.76 | 是 |
| 21–28 | 1.5 | 1.5 | 5 | 0.74 | 是 |
| 29–48 | 2 | 2 | 7 | 0.72 | 是 |
| 49–96 | max(3.2u, 2.5) | 同连线宽 | 12.5u | 0.70 | 否 |
| > 96 | 3.2u | 3.2u | 11.2u | 0.684 | 否 |

对齐像素网格时，拱宽取整数，并与画布宽度同奇偶，使拱能整像素居中；奇数宽的连线和奇数直径的光点，中心落在半像素上。

拱高占容器的比例随画布尺寸变化，表中“≤ N”表示画布不大于 N px：

| 容器 | ≤ 16 | ≤ 24 | ≤ 32 | ≤ 48 | ≤ 64 | ≤ 128 | ≤ 256 | 更大 |
|---|---|---|---|---|---|---|---|---|
| 透明底标识（占画布） | 0.875 | 0.84 | 0.82 | 0.80 | 0.79 | 0.77 | 0.76 | 0.76 |
| macOS 图标（占 824 主体） | 0.70 | 0.65 | 0.65 | 0.61 | 0.61 | 0.58 | 0.565 | 0.553 |
| Windows、Linux、Web 底板（占底板） | 0.78 | 0.74 | 0.70 | 0.67 | 0.65 | 0.63 | 0.61 | 0.61 |

Windows、Linux 和 Web 的底板是圆角方形，圆角为底板边长的 22%；四周留白在画布 ≤ 24 px 时为 1 px，否则为画布的 1/16。`apple-touch-icon.png` 与 `icon-512-maskable.png` 是满底无留白，拱高分别为 112 px 与 256 px。

## 各平台接入

### macOS

App 图标按 Apple 图标栅格绘制：1024 画布，居中 824 × 824 的主体，四边各留 100，圆角半径 185.4（连续曲率圆角），投影已经画在图里。

* **打包时**：把 `macos/logo.icns` 复制到 `.app` 的 `Contents/Resources/`，并在 `Contents/Info.plist` 中设置 `CFBundleIconFile` 为 `logo`。Dock、Finder 和应用切换器都从这里读取图标。
* **不打包时**：直接运行可执行文件（例如 `cargo run`），Dock 会显示系统的通用程序图标。
* **重新生成 icns**：在本目录运行 `iconutil -c icns macos/logo.iconset -o macos/logo.icns`。
* macOS 15 不支持给 Mac 应用单独设置深色图标，Dock 始终显示 `logo.icns`。

### Windows

可执行文件的图标资源使用 `windows/logo.ico`。替换某个尺寸时，先更新 `windows/` 里对应的 PNG，再重新打包 `windows/logo.ico`：八个条目都以 PNG 格式存储，按尺寸从小到大排列。

### Linux

把 `linux/hicolor/` 整个复制到 `/usr/share/icons/hicolor/`（单用户安装时复制到 `~/.local/share/icons/hicolor/`），在 `.desktop` 文件里写 `Icon=openflow`。

### Web

| 文件 | 用法 |
|---|---|
| `favicon.ico`、`favicon.svg` | `<link rel="icon">`，SVG 版给支持的浏览器；`favicon.svg` 使用通用版，浅色和深色标签栏都可见 |
| `apple-touch-icon.png` | `<link rel="apple-touch-icon">`，满底无圆角，由 iOS 自行裁圆角 |
| `icon-192.png`、`icon-512.png` | Web App Manifest 的 `icons` |
| `icon-512-maskable.png` | Web App Manifest 中 `"purpose": "maskable"` 的图标，标识位于中心安全区内 |

## 重新导出

源稿在 Figma 文件 `Openflow`（file key `DoruiFxLIlXrBfCn0tEFkG`）的 Logo 页，「04 · 导出」画板。

* **节点名就是导出路径**，相对于本目录。`svg/` 前缀的节点导出为本目录根下的 SVG。
* **文件名需要手工修正**：Figma 导出会把 `/` 换成 `-`，并去掉 `@`。所以节点名里的 `__2x` 要改回 `@2x`；文字标的 `@2x` 版本用 2 倍缩放导出。
* **深色和白色单色节点的底色**：画板上它们后面的深色底是单独的预览矩形，不属于导出节点，导出结果是透明底。如果导出的 SVG 里出现 `<rect>` 底色，删除它。
* **通用版节点**：蓝色 `svg/logo-universal`、`mark/logo-universal-<N>`、`svg/logo-wordmark-universal`、`wordmark/logo-wordmark-universal`；石墨 `svg/logo-universal-graphite`、`mark/logo-universal-graphite-<N>`、`svg/logo-wordmark-universal-graphite`、`wordmark/logo-wordmark-universal-graphite`。蓝色所有形状填 `#2F6FEB`，石墨所有形状填 `#757575`；两者都没有底色，导出的 SVG 只应出现对应的这一种填充色。文字标用 1x 与 2x 各导出一次，2x 文件名带 `@2x`。
* **新增尺寸**：按[尺寸规则](#尺寸规则)重新绘制。不要复制已有节点后缩放图层，那样就成了等比缩放。通用蓝/石墨版可以从同尺寸的浅色节点复制后只改颜色，几何保持不变。
