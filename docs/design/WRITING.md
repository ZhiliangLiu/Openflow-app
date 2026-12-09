# Openflow Copy and Formatting

This document specifies the tone of UI copy, terminology, how to write each kind of copy (buttons, errors, empty states, confirmations, hints, completion), and the formats for numbers, dates, relative time, durations, file sizes, dimensions, and cost, plus Chinese-English differences. All visible copy is provided through `t!("area.component.item")` with both `en` and `zh-CN` (`crates/ui/AGENTS.md` "Styling, theming, and copy"), stored per area in `crates/ui/locales/*.yml`. Scenario lookup is in [the design documentation index](README.md).

## Tone

Openflow's users are creators. Copy reads like a knowledgeable, respectful companion: clear, specific, free of bureaucratic phrasing, and never cutesy.

| Expressiveness tier | Tone | Example |
| --- | --- | --- |
| E0 Tools | Brief, neutral, accurate | "已保存" (Saved), "连接失败：密钥无效" (Connection failed: invalid key), "重新载入" (Reload) |
| E1 Content | Clear, with a little guidance | "还没有素材。把图片、视频、音频拖到这里，或从电脑导入。" (No assets yet. Drag images, videos, and audio here, or import from your computer.) |
| E2 Creation | Rhythmic, focused on the work | "视频已生成" (Video generated), "再来一版" (Another version) |
| E3 Showcase | Warm, may have personality but not exaggerated | "晚上好" (Good evening), "今天想创作什么？" (What do you want to create today?) (`locales/home.yml`) |

Rules:

- Address the user as "你" (informal you), not "您" (formal you); English uses "you". Existing copy already does this (`locales/home.yml:121`, `settings_general.yml:199`).
- The subject is the thing or the result, not the app: "无法连接到供应商" (Can't connect to the provider), not "我们无法连接…" (We can't connect…).
- Never blame the user: "名称不能为空" (Name can't be empty), not "你没有填写名称" (You didn't fill in a name).
- Do not exaggerate: no exclamation marks (at most one at celebration moments), no "恭喜您" (Congratulations) or "太棒了" (Awesome), no emoji.
- Say nothing pointless: delete explanations like "在这里你可以管理…" (Here you can manage…); do not repeat what the page title already says.
- Specific beats vague: "删除 3 个节点" (Delete 3 nodes) beats "删除所选内容" (Delete selection); "已导出到 下载/诊断包.zip" (Exported to Downloads/diagnostics.zip) beats "导出成功" (Export succeeded).

## Terminology

One concept uses only one term across the app. Add new terms to this table first.

| Concept | Chinese | English | Avoid |
| --- | --- | --- | --- |
| Project | 项目 | Project | 工程、作品集 |
| Canvas | 画布 | Canvas | 工作流图、流程图 |
| Document | 文档 | Document | 笔记、文件（指文档时） |
| Asset / asset library | 素材 / 素材库 | Asset / Assets | 资源、媒体库 |
| Node / connection / port | 节点 / 连线 / 端口 | Node / Connection / Port | 模块、边 |
| Generate | 生成 | Generate | 创建（指 AI 产出时）、渲染 |
| Run | 运行 | Run | 执行、启动 |
| AI assistant | AI 助手 | Assistant | 机器人、Agent（界面文案中） |
| Model / provider | 模型 / 供应商 | Model / Provider | 引擎、服务商、厂商 |
| Connector | 连接器 | Connector | MCP（只在技术细节中出现） |
| Plugin | 插件 | Plugin | 扩展、插件包 |
| Previs | 白模预演 | Previs | 预览、Truman |
| Workspace | 工作区 | Workspace | 空间 |
| Settings | 设置 | Settings | 偏好设置、选项 |

## Buttons and Actions

- Start with a verb and state the object: "新建项目" (New project), "导入素材" (Import assets), "删除 3 个节点" (Delete 3 nodes). A standalone "确定" (OK) is only for pure information confirmation.
- Length: Chinese 2–6 characters, English 1–3 words; Dialog primary buttons no more than 8 characters.
- Actions that need follow-up input (opening a dialog or system picker) end with an ellipsis: "导入素材…" (Import assets…), "另存为…" (Save as…), consistent with existing copy (`locales/assets.yml:9-10`).
- The cancel button is always "取消" (Cancel); the button that dismisses information is "关闭" (Close); never "算了" (Never mind) or "不用了" (No thanks).
- The primary button uses the same verb as the Dialog title: "删除节点？" (Delete node?) → "删除" (Delete).
- In-progress states use "正在…" (Currently…): "正在导出…" (Exporting…); completed states use "已…" (Done): "已导出" (Exported).

## Error Messages

Structure: **what happened + cause (when known) + what to do**.

| Scenario | Chinese | English |
| --- | --- | --- |
| Field validation | 名称不能为空 | Name can't be empty |
| Authentication | 无法连接到 OpenAI：密钥无效。请在供应商设置中更新密钥。 | Couldn't connect to OpenAI: the key is invalid. Update it in provider settings. |
| Rate limit | 请求过于频繁，32 秒后可以重试。 | Too many requests. You can retry in 32 s. |
| Offline | 你现在处于离线状态。AI 功能会在网络恢复后可用。 | You're offline. AI features will be available when you reconnect. |
| Missing file | 找不到文件夹"短片 A"。它可能已被移动或删除。 | Can't find the folder "Short film A". It may have been moved or deleted. |
| Disk | 无法保存：磁盘空间不足。你的修改仍保留在应用中。 | Couldn't save: the disk is full. Your changes are still in the app. |

- Technical details (error codes, `external_message` returned by the provider) are secondary text below, copyable, and never replace the localized explanation (`crates/ui/AGENTS.md` "Error and stage localization"; the error-code-to-copy mapping is `error.<code>`, `locales/errors.yml`).
- Do not write sentences with no information such as "操作失败" (Operation failed) or "出错了" (Something went wrong); `error.unknown` is the final fallback (`locales/errors.yml:2-4`).
- Do not describe user input as "非法" (illegal) or "错误的" (wrong); use "无效" (invalid) or "不支持" (unsupported).

## Empty States

Structure: **what will appear here + how to start**, one or two sentences, with one action.

| Scenario | Title | Description | Action |
| --- | --- | --- | --- |
| No projects | 还没有项目 (No projects yet) | 新建一个项目，或打开电脑上已有的文件夹。(Create a project, or open an existing folder on your computer.) | 新建项目 (New project) |
| Empty asset library | 还没有素材 (No assets yet) | 把图片、视频、音频拖到这里，或从电脑导入。(Drag images, videos, and audio here, or import from your computer.) | 导入素材… (Import assets…) |
| Search with no results | 没有找到"雨夜" (No results for "Rainy night") | 换个关键词，或清除筛选。(Try another keyword, or clear the filters.) | 清除筛选 (Clear filters) |
| Empty canvas | 从一句话开始 (Start with a sentence) | 描述你想做的画面，或选一个起始模板。(Describe the image you want, or pick a starter template.) | （输入框与模板）(Input and templates) |
| No connectors (E0) | 没有连接器 (No connectors) | 连接器让 AI 助手使用外部工具。(Connectors let the AI assistant use external tools.) | 添加连接器 (Add connector) |

Search-no-results states state the search term, distinguishing them from "there was no data to begin with".

## Confirmation

| Situation | Title | Body | Buttons |
| --- | --- | --- | --- |
| Non-undoable delete (AlertDialog) | 删除"角色设定.md"？(Delete "Character sheet.md"?) | 文件会从磁盘删除，此操作无法撤销。(The file will be deleted from disk. This can't be undone.) | 取消 / 删除 (Cancel / Delete) |
| Bulk non-undoable | 删除 12 个素材？(Delete 12 assets?) | 这些文件会从磁盘删除，此操作无法撤销。(These files will be deleted from disk. This can't be undone.) | 取消 / 删除 12 个素材 (Cancel / Delete 12 assets) |
| Hold to confirm (undoable) | — | — | Button label "按住删除 3 个节点" (Hold to delete 3 nodes), then Toast "已删除 3 个节点" (Deleted 3 nodes) + "撤销" (Undo) |
| Unsaved changes before leaving | 保存对"剧本.md"的修改？(Save changes to "Script.md"?) | 不保存的话，修改会丢失。(If you don't save, your changes will be lost.) | 不保存 / 取消 / 保存 (Don't save / Cancel / Save) |
| Closing a project with running tasks | 有 2 个任务正在运行 (2 tasks are running) | 可以让它们在后台继续，或现在取消。(You can let them continue in the background, or cancel them now.) | 取消任务 / 在后台继续 (Cancel tasks / Keep running) |

- The title is a question stating the object and scope; the body states the consequence without repeating the title.
- The dangerous button's text matches the title's verb; never "确定" (OK) or "是" (Yes).
- There is never a bulk-skip option such as "全部同意" (Agree to all) or "不再询问" (Don't ask again) (`crates/ui/AGENTS.md` "Explicit destructive confirmation").

## Hints, Tooltips, and Completion

- Tooltip: name + shortcut, "运行 ⌘↵" (Run ⌘↵); Tooltips on disabled controls state the reason: "先选择一个节点" (Select a node first). No more than one line.
- Field description: state constraints and examples, do not restate the label: "用于在列表中显示，最多 40 个字" (Shown in the list, up to 40 characters).
- Completion notice (Toast): past tense + object + optional action: "已添加到画布" (Added to canvas), "诊断包已导出" (Diagnostics bundle exported) + "打开所在文件夹" (Open containing folder).
- Celebration copy: only at milestones, one sentence, may be warm: "你的第一个项目已创建，开始创作吧。" (Your first project is created. Start creating.) ([Design Language · Celebration](DESIGN_LANGUAGE.md#celebration))

## Punctuation and Writing

| Item | Chinese | English |
| --- | --- | --- |
| Punctuation | 全角标点；句末用"。"，标签、按钮、标题不加句号 | Sentence case; labels and buttons without period |
| Quotes | 对象名用中文引号"角色设定"；文件名、路径可不加引号 | Straight double quotes "Character" |
| Ellipsis | "…"（单个字符） | "…" |
| Mixed Chinese and English | 中文与英文、数字之间空一格："导出 3 个文件""使用 GPT-4o 生成"；与全角标点相邻时不加空格 | — |
| Capitalization | 产品名、模型名保持官方写法：Openflow、OpenAI、GPT-4o | Title Case is not used for buttons |
| Separator | 元信息用" · "分隔："图片 · 2.4 MB" | " · " |
| Counters | "3 个节点""12 项" | Plurals use `localize_count` (`crates/ui/src/i18n.rs:76-86`, `_one` key) |

## Data Formats

| Type | Rule | Chinese | English |
| --- | --- | --- | --- |
| Integer | Thousands separators; Chinese may use "万" at ≥ 10 000 | 1,280 / 3.2 万 | 1,280 / 32K |
| Percentage | Integer, tight against % | 42% | 42% |
| File size | Base 1024, B / KB / MB / GB, one decimal place, under 1 KB show bytes (existing `format_size`, `home/assets.rs:182-197`) | 2.4 MB | 2.4 MB |
| Image dimensions | Width × height, spaces around the multiplication sign "×", unit px omitted | 1920 × 1080 | 1920 × 1080 |
| Aspect ratio | Colon, no spaces | 16:9 | 16:9 |
| Duration (media) | m:ss; h:mm:ss at ≥ 1 hour | 0:12 / 1:02:05 | 0:12 |
| Duration (task elapsed) | Seconds under 60 s, "minutes seconds" at ≥ 60 s | 12 秒 / 2 分 5 秒 | 12 s / 2 min 5 s |
| Relative time | Under 1 minute "刚刚" (just now); under 60 minutes "N 分钟前"; under 24 hours "N 小时前"; under 7 days "N 天前"; earlier shows the date (the existing implementation stops at "days ago", `home/projects.rs:939-950`; add the 7-day cap) | 刚刚 / 5 分钟前 | just now / 5 min ago |
| Date | Year omitted within the current year | 3月8日 / 2025年3月8日 | Mar 8 / Mar 8, 2025 |
| Date and time | 24-hour clock | 3月8日 14:05 | Mar 8, 14:05 |
| Exact timestamp (logs, metadata) | ISO style, `Metadata` font (existing `format_modified`, `home/assets.rs:199-207`) | 2026-03-08 14:05 | 2026-03-08 14:05 |
| Cost | Provider currency; estimates prefixed with "约" (about) | 约 ¥0.12 / $0.02 | ~$0.02 |
| Token count | Thousands separators; k at ≥ 1000 | 12.4k | 12.4k |
| Frame rate, sample rate | Number + unit | 24 fps / 48 kHz | 24 fps / 48 kHz |

- Changing numbers use the `Metadata` font (monospace, [Design Language · Typography](DESIGN_LANGUAGE.md#typography)).
- Formatting is centralized in the **NEW** `crate::format` module ([Component Interfaces](COMPONENTS.md#crateformat)), replacing the scattered `format_size`, `format_modified`, `relative_time`.
- Relative time refreshes once per minute, only while visible; hovering shows the full date and time.

## Chinese-English Differences and Text Expansion

- English is usually 1.5–2.5× longer than Chinese: validate buttons, Tabs, menu items, and table headers at English length; the Chinese UI must not leave large blank areas because of it (width follows content, not a fixed English width).
- Elements with fixed widths (segmented controls, tab strips, narrow columns) must allow truncation with a Tooltip, or allow wrapping; never shrink the font to fit.
- Do not concatenate sentence fragments: use one translation key per sentence and insert variables as parameters ("删除 %{count} 个节点" / "Delete %{count} nodes"), so each language can adjust word order.
- Plurals only matter in English: use the `_one` key of `localize_count`; Chinese writes the same sentence in both keys.
- Language follows the setting ("跟随系统 / 中文 / English" (Follow system / Chinese / English), `crates/ui/src/i18n.rs:26-39`); data formats follow the UI language, not the system locale separately.
- During screenshot acceptance, capture once per language (`ui_snapshot --locale en|zh-CN`, `crates/ui/README.md:23`).
