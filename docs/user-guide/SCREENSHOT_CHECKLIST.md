# Openflow 产品使用说明截图流程

`docs/user-guide/` 中英文手册的所有截图都由清单 [screenshots.toml](screenshots.toml) 统一管理，由 [scripts/user-guide-screenshots.py](../../scripts/user-guide-screenshots.py) 通过 `ui_snapshot` 无头生成。截图列表只在清单里维护，不要在本文件或其他地方再写一份。

## 清单字段

| 字段 | 含义 |
| :--- | :--- |
| `id` | 截图 ID，即输出文件名：`docs/user-guide/assets/screenshots/<locale>/<id>.png`，中英文相同 |
| `route` / `overlay` | 二选一，填 `ui_snapshot` 的路由或浮层 slug（`cargo run -p ui --example ui_snapshot -- --help`） |
| `chapter` | 引用这张截图的章节文件名，`en/` 与 `zh-CN/` 下必须同名 |
| `shows` | 画面应包含的内容，核对截图时以它为准 |

`[capture]` 段统一规定 locale（`en`、`zh-CN`）、浅色模式和 `1280x800`。`assistant-thinking-tools`、`settings-appearance-full`、`creative-studio-lightbox`、`pose-studio-inspector` 由路由自带的窗口高度覆盖（1150/1400/1600/1600），不需要额外配置。

## 命令

| 命令 | 作用 |
| :--- | :--- |
| `python3 scripts/user-guide-screenshots.py` | 重新生成全部截图（en + zh-CN），只覆盖内容有变化的 PNG，然后执行检查 |
| `python3 scripts/user-guide-screenshots.py --only <id>,<id>` | 只重新生成指定截图，然后执行检查 |
| `python3 scripts/user-guide-screenshots.py --bin <path>` | 直接调用已构建好的 `ui_snapshot` 二进制文件，跳过重复 `cargo run` 编译 |
| `python3 scripts/user-guide-screenshots.py --check` | 不构建、不渲染，只核对清单、章节和 PNG 文件是否一致 |

需要 Python 3.11+，只依赖标准库。中间产物写在 `target/user-guide-snapshots/`。

`--check` 会把以下情况报为错误（退出码 1）：

- 清单条目在它的 `chapter` 里既没有图片链接也没有占位块。
- 章节里引用了清单中没有的 ID。
- 图片链接指向不存在的 PNG。
- 磁盘上有清单里没有的 PNG（孤儿文件）。
- PNG 已经存在，但章节里还是占位块。
- 中文章节链接了英文图片，或者反过来。

## 修改 UI 之后

1. 最终 build/test 通过后运行 `python3 scripts/user-guide-screenshots.py`；只改了少数界面时可以用 `--only`。
2. 用 `git status docs/user-guide/assets/screenshots` 查看哪些图片变了，逐张对照清单里的 `shows` 核对。
3. 画面内容变了的话，同步更新章节正文和 `shows`。

## 新增一张截图

1. 确认 `ui_snapshot` 能截到目标画面；不能的话先在 `crates/ui/examples/ui_snapshot.rs` 里新增路由或浮层。
2. 在 `screenshots.toml` 里加一条 `[[screenshot]]`。
3. 在 `en/` 和 `zh-CN/` 对应章节里写上图片链接 `![<alt text>](../assets/screenshots/<locale>/<id>.png)`。
4. 运行 `python3 scripts/user-guide-screenshots.py --only <id>`。

删除截图时，同时删掉清单条目、两个语言的图片链接和两张 PNG；`--check` 会指出遗漏的部分。

## 核对要求

- 每张截图都是浅色模式、宽度 1280。
- 画面里不得出现真实 API Key、个人隐私路径或敏感凭据。
- 截图必须在所有 UI 改动合入、最终 build/test 通过之后生成，避免截到旧控件。
- 提交前 `--check` 必须通过。

## 占位块

在 `ui_snapshot` 还截不到目标画面时（比如需要先补路由），按 [AGENTS.md](AGENTS.md) 规定的标准占位块先占位；清单条目可以先加，`--check` 允许清单条目暂时只有占位块。PNG 生成后，把整个占位块替换成图片链接，不得留下指向不存在文件的图片链接。
