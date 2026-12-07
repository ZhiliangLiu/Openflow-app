# `ui`

> 优先级：P1　负责 agent：未分配　类型：二进制 crate（可执行入口）　位置：`crates/ui/`

## 职责

负责 Openflow 主应用的 GPUI 界面与可执行入口，包括窗口、产品视图、菜单、快捷键、输入法、主题、本地化、插件界面绘制、3D 预览合成与平台打包。所有业务调用经 `AppHandle`。

- **应用外壳**：窗口与标题栏、主菜单与上下文菜单、托盘（如需要）、对话框与通知（实现 `PlatformPorts`）、协议链接注册、单实例、窗口状态记忆。
- **首页**：项目列表与选择、素材库、最近项目。
- **工作区**：多标签与分栏的面板、画布面板、文档面板、悬浮 Agent、工具按钮、工作区菜单。
- **画布视图**：通过 [node-graph](node-graph.md) 的受控接口承载节点、工具条、搜索、菜单和素材浏览器。
- **文档视图**：用 GPUI Kit 的 `TextView` 预览、`Editor` 编辑原文。富文本编辑使用自研的 [rich-text](rich-text.md)。
- **Agent 界面**：会话列表、消息流（Markdown 渲染、思考、工具调用卡片、提问卡片、命令输出与命令、补丁审批卡片、待办清单卡片、模型选择、上下文用量）、团队与自动化界面。
- **设置**：供应商、模型、Agent、插件、语言、主题、日志面板与诊断包导出。
- **插件 UI**由 `ui` 绘制。界面树、增量更新和用户事件使用 `app` 重导出的业务数据，通过 `AppHandle` 交接。
- **多语言**：`rust-i18n`，全部可见文案的唯一来源；所有业务错误码到文案的映射。
- **主题**：语义化令牌（颜色、间距、圆角、字体、阴影），亮暗两套。
- **打包**：按平台生成安装包与独立的更新产物，交给对应安装器或包管理器。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。旧版是 Vue 3 + Element Plus（`apps/web`）。视图不逐文件翻译，而是以**行为清单**驱动：每个页面与组件列出"用户能做什么、能看到什么、边界与空状态"，在 `tasks/ui.md` 中拆成任务。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/web/src/pages/home/index.vue` 的 `openProject`、`createProject`；`apps/web/src/pages/home/workspacePicker.vue` 的 `chooseDirectory` | 项目选择、迁移定位和文件夹选择 | 项目操作与空状态 | Vue 路由 |
| `apps/web/src/pages/workspace/index.vue` 的 `switchPanel`、`flushSave`；`apps/web/src/pages/workspace/panels/document/documentSession.ts` 的 `createDocumentSession`、`TabAction`；`apps/web/src/pages/workspace/panels/document/extensions.ts` 的 `extensionCandidates`、`resolveExtension` | 工作区外壳、文档宿主与后缀关联 | 标签与分栏行为、保存绑定已打开文件、扩展候选选择 | Vue 组件与旧扩展执行 |
| `apps/web/src/pages/workspace/panels/canvas/index.vue` 的 `persistentNodes`、`panOnDrag`；`apps/web/src/pages/workspace/panels/canvas/canvasHost.vue` | 画布面板和后台节点运行时 | 选择、拖放、命令和剪贴板规则见 [node-graph](node-graph.md) 与 [canvas](canvas.md) | Vue Flow |
| `packages/nodes/textNode/src/index.vue`、`packages/nodeShared/src/components/mediaHistory.vue`、`packages/nodeShared/src/useNodeGeneration.ts` | 节点骨架、生成历史与错误反馈 | 每个内置节点记录端口、参数、状态、空状态和错误 | Vue 节点、原脚手架 |
| `apps/web/src/components/agent/index.vue` 的 `receiveAgentEvent`、`applyAutomationList`；`packages/nodes/trumanMap/src/agentConversation/agentQuestionCard.vue`、`packages/nodes/trumanMap/src/agentConversation/useAgentFollow.ts`；`apps/web/src/components/messageMarkdown.vue` 的 `renderLink` | 对话卡片、流式消息、自动化和跟随滚动 | 内容分段、工具或提问卡片、跟随滚动、链接处理 | Vue 消息与渲染器 |
| `packages/i18n/src/locales/en.json`、`packages/i18n/src/locales/zhCn.json`、`packages/nodeShared/i18n/en.json`、`packages/nodeShared/i18n/zhCn.json` | 宿主和节点字典 | 复用键与文案、占位符规则 | Vue 转换与抽取机制 |
| `apps/desktop/src/index.ts` 的 `start`、`openUrl`、`restoreInstallRegistration`；`apps/desktop/src/protocol.ts` 的 `parseInstallUrl`；`apps/desktop/scripts/packageMacPkg.ts`、`apps/desktop/scripts/packageLinux.ts`、`apps/desktop/installer/installer.nsi` | 菜单、安装、旧数据目录与协议注册 | 本地菜单快捷键、冷启动链接队列、保留已有 `openflow://` 注册、签名与公证 | Electrobun、WebView、运行时启动器 |

## 边界（不做什么）

- **不含业务逻辑**：画布规则、保存、生成、Agent 循环都在 `app` 及各业务 crate；`ui` 只把用户操作翻译为 `AppHandle` 调用，把 `AppEvent` 翻译为视图状态。
- **不直接依赖业务 crate 的内部**：通过 `app` 重导出的数据类型。
- **不写磁盘**（用户数据）：窗口状态等界面偏好也走 `AppHandle::update_settings`；`ui` 自己不用 `std::fs` 写。
- 通用控件使用 GPUI Kit；画布与富文本控件使用自研的 [node-graph](node-graph.md) 与 [rich-text](rich-text.md)。
- 不处理多租户页面与账号。

## 允许的依赖

内部：`app`、`logging` 和自研控件包 `library/node-graph`、`library/theme`、`library/rich-text`。业务数据经 `app` 的接口与重导出传入。TrumanMap 的 Bevy 编辑器与后续装配方式见 [trumanmap](trumanmap.md#进程与窗口)。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| UI | GPUI Kit 与匹配的 GPUI 发布版本 | 2026-12-05 核查：`gpui-kit 0.12.0` 配 `gpui-pre 0.3.15`。优先从 Kit 重导出取得 GPUI 类型，统一整个依赖图的版本和来源。需要 Git 时锁定精确 `rev`。见 [安装文档](https://gpui-kit.com/docs/installation/) |
| 多语言 | `rust-i18n` | 复用旧键值字典；复数与性别需要时评估 `fluent` |
| 系统对话框 | `rfd` | 选文件与文件夹 |
| 菜单与托盘 | GPUI 自带优先；`muda`、`tray-icon` 备选 | macOS 主菜单走 GPUI |
| 密钥 | `keyring`（可选） | 存放 API Key，需所有者确认 |
| 语法高亮 | `tree-sitter` 及各语言语法 | 代码块、Markdown |
| 打包 | `cargo-packager` 及其 updater | 安装、更新与旧数据根见 [迁移计划 §3.2](../MIGRATION_PLAN.md#32-发行与旧数据目录) |

验证同时覆盖 GPUI Kit、画布与富文本编辑器原型。用 `cargo tree -d` 与 `cargo metadata --locked` 检查原型，确保交换 `Entity`、`App`、`Window` 或 `AnyElement` 的包解析到同一个 GPUI 来源与版本。不引入 `gpui-shell` 或其他 JS 运行时。

## 设计

### 视图层次

```
Window
 └ Root（主题、语言、全局快捷键）
    ├ Home（项目列表、素材库）
    └ Workspace
       ├ Dock（标签与分栏，GPUI Kit Dock）
       │   ├ CanvasPanel（NodeGraph + 节点视图 + 工具条）
       │   └ DocumentPanel（Editor / TextView / 富文本）
       ├ FloatingAgent / AgentPanel
       └ Overlays（搜索、菜单、对话框、提示）
```

### 状态与数据流

- 每个视图持有 `Entity` 状态，并以 `app` 的快照和事件更新投影。任务视图启动、重开或事件订阅落后时按 [app 的任务契约](app.md) 重取快照，恢复待处理审批与终态。
- 用户操作 → `AppHandle` 异步调用（`cx.spawn`）→ 结果与事件回到前台线程更新实体；错误统一进入全局"提示中心"。
- 拖动中只更新瞬态预览。指针释放时提交一次 `MoveNodes`，涉及入组或出组时提交一次 `FinishGroupDrag`，取消时丢弃预览。提交后的投影以 `app` 返回的 `CanvasChange` 为准。
- 画布面板保留图投影，平移和缩放只更新视口。Agent 消息、文档和文本节点的 Markdown 预览使用 `TextView`，原文用 `Editor`。分片合并、链接打开、素材授权与保存由宿主管理。与富文本互切时沿用同一个会话和磁盘修订号。见 [TextView](https://gpui-kit.com/component/text-view/) 与 [Editor](https://gpui-kit.com/component/editor/)。
- `TextView` 接入宿主的链接回调和素材加载策略。渲染副本仅引用已授权资源或占位符，避免被拒绝的 URI 落入默认网络加载器。原文继续保留原始引用。

### 多语言

- 所有可见文案走 `t!("key")`；键命名 `area.component.item`，与旧键并列记录于 `tasks/ui.md`；默认语言 `en`，另有 `zh-CN`，其余语言按旧版已有的补齐。
- **错误码映射**：每个稳定错误码（如 `workspace.path_outside_root`、`providers.rate_limited`）对应一个键 `error.<code>`；未映射的码显示通用错误并附码，且在测试中被检出。键对应的文案以 `AppError` 的 `params` 填充占位符，并显示 `id` 作为错误编号。`external_message` 作为引文显示在本地化句子下方，不替代它。每个业务模块文档的"事件与错误"列出需要本地化的码，`tasks/ui.md` 汇总为表。
- **任务阶段映射**：`TaskProgress` 的阶段码 `StageCode`（如 `local_models.downloading`）对应键 `task.stage.<code>`，规则与错误码相同；无阶段码时只显示进度。`fraction()` 为 `None` 时显示不确定进度。码的语法见 [types](types.md#稳定码)。
- 插件提供的文案来自插件包 `i18n/*.json`，与宿主语言联动；缺失时回落英文。
- 无障碍标签可保持英文。

[workspace](workspace.md) 和 [canvas](canvas.md) 的交接词条如下。旧版词典见 `master:packages/i18n/src/locales/{en,zhCn}.json`。

| 键 | en | zh-CN |
|---|---|---|
| `canvas.group.default_name` | Group | 分组 |
| `workspace.file.external_modified` | This file changed on disk. | 磁盘上的文件已修改。 |
| `workspace.file.external_removed` | This file is no longer at its original location. | 文件已不在原位置。 |
| `workspace.file.reload` | Reload from disk | 从磁盘重新载入 |
| `error.app.workspace_watcher_unavailable` | File change notifications are unavailable. You can still reload from disk. | 文件变更通知暂不可用。仍可从磁盘重新载入。 |
| `workspace.delete.permanent_confirmation` | Permanently delete {path}? | 永久删除 {path}？ |
| `workspace.delete.permanent_recursive_confirmation` | Permanently delete {path} and everything in it? | 永久删除 {path} 及其中的全部内容？ |
| `error.workspace.invalid_path` | This path uses an unsupported name or format. | 路径中含有不支持的名称或格式。 |
| `error.workspace.outside_root` | This path is outside the workspace. | 路径超出了工作区。 |
| `error.workspace.symlink_rejected` | This operation cannot use a symbolic link or junction. | 此操作不能通过符号链接或目录联接点执行。 |
| `error.workspace.unsupported_filesystem` | The file system cannot safely perform this operation. | 当前文件系统无法安全执行此操作。 |
| `error.workspace.unsupported_entry` | This file or directory type is unsupported. | 不支持这种文件或目录类型。 |
| `error.workspace.not_found` | The file or directory no longer exists. | 文件或目录已不存在。 |
| `error.workspace.already_exists` | A file or directory already exists at the destination. | 目标位置已存在文件或目录。 |
| `error.workspace.busy` | Another operation is using this file or directory. Try again when it finishes. | 另一项操作正在使用该文件或目录，请稍后重试。 |
| `error.workspace.revision_conflict` | The file changed or was moved. Reload it or save a copy. | 文件已修改或移走。请重新载入或另存副本。 |
| `error.workspace.copy_incomplete` | The copy stopped before it finished. Files already copied are still present. | 复制未完成，已复制的文件仍保留。 |
| `error.workspace.protected` | This operation is blocked. Check the target and confirm again if needed. | 此操作已阻止。请核对目标，必要时重新确认。 |
| `error.workspace.settings_corrupt` | Settings could not be read. The original file was kept. | 无法读取设置内容，原始文件已保留。 |
| `error.workspace.invalid_settings_value` | The saved setting has an unsupported format. | 已保存的设置格式不受支持。 |
| `error.workspace.archive_limit` | The archive exceeds the size or entry limit. | 压缩包超过大小或条目数量限制。 |
| `error.workspace.permission_denied` | Openflow does not have permission to perform this operation. | Openflow 没有执行此操作的权限。 |
| `error.workspace.io` | The file operation failed. | 文件操作失败。 |
| `error.workspace.cancelled` | The operation was cancelled. | 操作已取消。 |
| `error.workspace.file_too_large` | This file exceeds the import size limit. | 文件超过导入大小限制。 |
| `error.workspace.invalid_range` | The file read range is invalid. | 文件读取范围无效。 |
| `error.workspace.invalid_archive` | The archive is damaged or contains unsupported entries. | 压缩包已损坏或包含不支持的条目。 |
| `error.workspace.project_in_use` | Another Openflow process is editing this project. | 另一个 Openflow 进程正在编辑此项目。 |
| `error.app.invalid_project_archive` | This project archive has no canvas that can be opened. | 项目包没有可打开的画布。 |
| `error.canvas.not_canvas` | This file is not an Openflow canvas. | 此文件不是 Openflow 画布。 |
| `error.canvas.invalid_document` | The canvas file has an invalid structure. | 画布文件结构无效。 |
| `error.canvas.invalid_node_id` | A node has an invalid or duplicate ID. | 画布包含无效或重复的节点标识。 |
| `error.canvas.dangling_edge` | A connection points to a missing node. | 有连线指向不存在的节点。 |
| `error.canvas.node_not_found` | This node no longer exists. | 该节点已不存在。 |
| `error.canvas.not_movable` | One or more selected nodes cannot be moved. | 所选节点中有节点无法移动。 |
| `error.canvas.missing_dimensions` | Wait for the nodes to finish rendering, then try again. | 请等待节点显示完成后重试。 |
| `error.canvas.json` | The canvas JSON could not be read or written. | 无法读取或写入画布 JSON。 |
| `error.canvas.clipboard_invalid` | This node selection cannot be pasted. Copy it again and retry. | 无法粘贴这组节点，请重新复制后重试。 |
| `error.canvas.stale_arrangement` | The canvas changed during layout. Run layout again. | 排版期间画布已变化，请重新排版。 |
| `error.canvas.edge_not_found` | This connection no longer exists. | 该连线已不存在。 |
| `error.canvas.ambiguous_edge_id` | Multiple connections use the same ID. | 多条连线使用了同一个标识。 |
| `error.canvas.invalid_command` | This canvas edit cannot be applied. | 无法应用这次画布编辑。 |
| `error.canvas.invalid_query` | The canvas query is invalid. | 画布查询无效。 |
| `error.canvas.invalid_query_cursor` | The canvas query cursor is invalid. | 画布查询的分页游标无效。 |
| `error.canvas.stale_query_cursor` | The canvas changed. Start the query again. | 画布已变化，请重新开始查询。 |
| `error.canvas.query_budget` | The query result is too large. Narrow the query and retry. | 查询结果过大，请缩小查询范围后重试。 |

- `canvas.group.default_name` 复用旧键 `分组`。创建分组时，调用方把本地化名称随 `CanvasCommand::Group` 提交。
- `workspace.delete.permanent_confirmation` 沿用旧键 `确定删除文件“{0}”？此操作无法撤销。` 的确认语义，原位置参数对应 `path`。
- `workspace.delete.permanent_recursive_confirmation` 对应旧键 `确定删除文件夹“{0}”及其全部内容？此操作无法撤销。`，原位置参数对应 `path`。
- 已发生保存冲突时继续使用冲突文案和操作。上述两个外部变更状态词条只用于监听已核实的提示。

### 主题

语义令牌集（背景层级、前景、强调、边框、状态色、间距尺度、圆角、字号、阴影），亮暗两套；组件按令牌取值，不写死颜色。令牌、风格与调色板由 [theme](theme.md) 提供，`ui` 负责偏好读写与挂载，见 [theme 对其他模块的要求](theme.md#对其他模块的要求)。尺寸体系 `xs/sm/md/lg`。桌面习惯：按钮用默认光标，仅链接用手形。

### 组件映射

下表把 `master` 中用到的 Element Plus 组件与自研界面组件映射到 GPUI Kit 0.12（`gpui-component` 0.12.0）。规则：

- **直接用**：使用 GPUI Kit 组件，不在 `ui` 中复制或改写其实现。
- **组合**：由多个 Kit 组件拼成，只在 `ui` 中编写组合逻辑。
- **自绘**：Kit 没有对应组件，在 `ui` 或 `library/` 控件包中自绘，颜色、尺寸与阴影取 [theme](theme.md) 的 `AppTheme`。

尺寸统一用 Kit 的 `Size` 档，默认档由视觉风格决定，见 [theme 尺寸档](theme.md#尺寸档)。旧版 301 处 `size="small"` 不逐处映射，统一跟随默认档。用量按标签计数，复查命令：`git grep -h -o -E "<el-[a-z-]+" master -- '*.vue' | sort | uniq -c | sort -rn`；`ElMessage` 等函数调用用 `git grep -h -o -E "ElMessage(Box)?|ElNotification|ElLoading" master -- apps/web/src packages | sort | uniq -c`。

| Element Plus（master） | 用量 | GPUI Kit | 处理 |
|---|---|---|---|
| `el-button` / `el-button-group` | 598 / 5 | `Button`、`ButtonGroup` | 直接用；变体 primary、默认、secondary、ghost、danger、link，另有纯图标按钮。Kit 中 Large 与 Medium 同高 |
| `ElMessage` / `ElNotification` | 336 / 8 | `Notification` | 直接用；成功、警告、错误、信息，经 `Root` 的通知层显示 |
| `el-input`（含 `type="textarea"`） | 112 | `Input`、`Textarea`、`InputGroup` | 直接用；前后缀用 `InputGroupAddon` |
| `el-form` / `el-form-item` | 27 / 104 | `Form`、`Field` | 直接用；标签左置或上置，错误文本在控件下方 |
| `el-dropdown` / `el-dropdown-item` | 20 / 89 | `DropdownButton`、`PopupMenu`、`ContextMenu` | 直接用；画布与文件树右键菜单使用同一套菜单 |
| `el-select` / `el-option` / `el-option-group` | 50 / 85 / 10 | `Select`、`Combobox` | 直接用；需要筛选的用 `Combobox` |
| `el-alert` | 72 | `Alert` | 直接用；Info、Success、Warning、Error |
| `ElMessageBox` | 70 | `AlertDialog` | 直接用；删除确认逐项写明目标与范围 |
| `el-dialog` | 57 | `Dialog`（`DialogHeader`、`DialogContent`、`DialogFooter`） | 直接用 |
| `el-text` | 52 | `Label` | 直接用；文字层级取 `text/*` 令牌 |
| `el-slider` | 51 | `Slider` | 直接用 |
| `el-switch` | 35 | `Switch` | 直接用 |
| `el-popover` | 35 | `Popover`、`HoverCard` | 直接用 |
| `el-input-number` | 35 | `NumberInput` | 直接用 |
| `el-table` / `el-table-column` / `el-table-v2` | 9 / 35 / 1 | `DataTable`、`Table` | 直接用；行数不定或可能很大的列表用 `DataTable`（虚拟化） |
| `el-card` | 34 | `GroupBox` | 直接用 |
| `el-tag` | 28 | `Tag` | 直接用 |
| `el-radio-group` / `el-radio-button` / `el-radio` | 23 / 25 / 11 | `RadioGroup`、`Radio`、`ToggleGroup` | 直接用；`el-radio-button` 对应 `ToggleGroup` |
| `el-tooltip` | 20 | `Tooltip` | 直接用 |
| `el-checkbox` / `el-checkbox-group` | 18 / 5 | `Checkbox` | 直接用 |
| `el-scrollbar` | 17 | `Scrollable` | 直接用 |
| `el-tabs` / `el-tab-pane` | 4 / 10 | `TabBar`、`Tab` | 直接用；Underline 与 Segmented 变体 |
| `el-progress` | 10 | `Progress`、`ProgressCircle` | 直接用 |
| `el-segmented` | 7 | `TabBar`（Segmented）、`ToggleGroup` | 直接用 |
| `el-image` / `el-image-viewer` | 6 / 5 | 无 | 自绘：图片元素加基于 `Dialog` 的查看器，支持缩放、平移、切换与 Escape 关闭 |
| `el-divider` | 6 | `Separator` | 直接用 |
| `el-tree` | 5 | `Tree` | 直接用 |
| `el-popconfirm` | 5 | `Popover` + `Button` | 组合 |
| `el-color-picker` | 4 | `ColorPicker` | 直接用 |
| `el-collapse` | 4 | `Accordion`、`Collapsible` | 直接用 |
| `el-input-tag` | 4 | `Input` + `Tag` | 组合 |
| `el-skeleton` / `ElLoading` | 3 / 5 | `Skeleton`、`Spinner` | 直接用 |
| `el-pagination` / `el-empty` / `el-badge` / `el-link` | 2 / 2 / 2 / 1 | `Pagination`、`Empty`、`Badge`、`Link` | 直接用 |

| 自研组件（master） | GPUI Kit | 处理 |
|---|---|---|
| `components/agent/conversation/messageList.vue`、`attachmentList.vue` | `MessageScroller`、`Message`、`Bubble`、`Attachment` | 直接用；思考流卡片与工具调用卡片自绘 |
| `components/agent/mentionMenu.vue`、`skillMenu.vue`，命令面板 | `Command`、`List` | 直接用 |
| 无（新增：命令输出卡片，命令与补丁审批卡片） | `Button`、`Tag` | 自绘：命令文本与输出等宽显示，补丁按文件列出改动，操作与状态用 `Button`、`Tag` |
| `components/settings/panels/general/keyInput.vue` | `Kbd` | 显示用 `Kbd`；按键录制自绘 |
| `components/settings/**` | `Settings`、`SettingPage`、`SettingGroup`、`SettingField` | 直接用 |
| 侧栏、窗口标题栏、状态栏、停靠面板 | `Sidebar`、`TitleBar`、`StatusBar`、Dock | 直接用 |
| `components/videoPlayer.vue` | 无 | 自绘：画面由 [media](media.md) 提供帧，控件用 `Button`、`Slider`、`Tag` |
| 画布节点与连线 | 无 | 由 [node-graph](node-graph.md) 与 `ui` 自绘 |

各组件在两套风格、明暗模式和四个尺寸档下的视觉稿见 Openflow Figma 文件的 `Components` 页。

### 3D 与插件视图

- [scene](scene.md) 自持设备并提供有界异步读回的 CPU RGBA `PreviewFrame`，`ui` 合成。帧未就绪可继续显示上一张有效帧，GPU 不可用时显示降级提示。TrumanMap 的主应用入口和画布节点视图由 `ui` 实现，Bevy 编辑器及装配验证见 [TrumanMap 规格](trumanmap.md#进程与窗口)。
- 插件 `UiTree`：映射到固定的组件集合与主题令牌，不允许插件指定任意样式或脚本；树节点与深度有上限；事件回传 `UiEvent`。

### 输入与快捷键

快捷键表按平台（macOS 用 Cmd，其余用 Ctrl）；编辑类快捷键由对应控件处理；输入法由 GPUI 输入处理器接入（阶段 0 在三个平台验证中文输入法与高 DPI）。

### 安装、更新与旧数据目录

界面按 [迁移计划 §3.2](../MIGRATION_PLAN.md#32-发行与旧数据目录) 的安装渠道呈现更新，`.deb` 显示系统包管理器提示。启动交给 `app` 和 [workspace](workspace.md) 发现旧目录并选择可写数据根。新旧目录都存在时保留两份，界面显示当前使用的根并允许显式选择。

### 性能预算

窗口交互 60 fps；5k 节点画布平移缩放达标（见 `node-graph`）；长流式输出（思考与回复）期间输入框延迟不劣化（基线与目标见 `MIGRATION_PLAN.md` §1.2）；冷启动到首页可交互的耗时；节点视图在视口外不构建。

## 契约（Contracts）

`ui` 是叶子（可执行文件），对外没有 Rust 公共 API；它的"契约"是对 `app` 的**使用约定**与自身的**可测试面**。

### 对外提供

- 可执行文件 `openflow`（入口 `crates/ui/src/main.rs`）。
- 命令行：`openflow [--data-dir <路径>] [--workspace <路径>] [--log-level <级别>] [<openflow://...>]`（开发模式默认使用仓库根 `data/`，延续旧版规则）。
- 协议：`openflow://` 链接（安装插件、技能等），冷启动与已运行实例均能接收。
- 实现 `PlatformPorts`：`Dialogs`、`Notifications`、`ClipboardAccess`。

### 需要的端口

业务调用使用 `app::AppHandle` 与事件订阅接口。测试时用 `app` 提供的假实现装配（`App` 以假模块启动）。

### 事件与错误

`ui` 消费 `AppEvent` 与 `AppError`，把它们翻译成视图状态与提示；规则：

- 每个稳定错误码有文案键；用户可恢复的错误提供对应动作（重试、重新读取、另存）。
- 外部变更提示以 `AppEvent::ExternalChange` 和重订阅取得的画布状态为准。提供重新载入操作，当前画布有未保存编辑时先请求明确确认。监听降级时仍提供手动重新载入。
- 保存冲突提供重新读取、另存和经确认的覆盖。尝试删除最后一个画布时显示 [app](app.md) 的保护错误。设置损坏与 I/O 错误分别提示，保留可恢复的原件或编辑缓冲。
- 同一项目已在另一个进程打开时显示 `workspace.project_in_use`，允许用户关闭对方项目后重试。文件删除确认要指明目标与递归范围，并明确说明将永久删除。
- 任务等待审批、终态及付费请求结果未知分别显示。结果未知时呈现恢复或核对状态，避免重新提交未经确认的请求。
- 删除类操作（节点、画布文件、素材、会话）在 `app` 要求"明确确认"时由 `ui` 弹出针对该操作的确认，不提供"全部同意"。
- 待办清单卡片按 `Checklist` 事件显示每一步的 `pending`、`in_progress`、`completed`，重订阅后从会话快照恢复最新清单。
- Agent 命令与补丁审批：卡片显示完整命令、工作目录与是否不带沙箱（不带沙箱时有醒目提示），补丁按文件显示改动。操作只有批准、拒绝、中止，不提供"本会话同意"或"全部同意"。请求失效后卡片变为已失效，迟到答复返回 `agent.approval_invalid`。命令输出随 `CommandOutput` 按帧追加，完整结果以工具结果卡片为准。`agent.sandbox_unavailable`、`agent.approval_invalid` 按稳定码取 `error.<code>` 键。`master` 写入的会话在列表中以只读呈现，打开时显示 `agent.session_invalid` 的文案。
- 日志记录用户操作的**类别**与耗时（`debug`），不记录内容。

### 数据格式

`ui` 不拥有持久化格式；界面偏好（语言、主题、窗口状态、面板布局）作为设置项经 `app` 保存，键名沿用旧 `settings.json` 中已有项，新增项加前缀并保留未知键。

### 并发与线程

所有视图与状态在前台线程。异步工作通过 `cx.spawn` 调用 `AppHandle`，独立前台任务消费事件并调用 `cx.notify()`。进度和流式 token 可按帧合并，审批与终态按快照和事件的恢复约定保留。

### 稳定性

对 `app` 的依赖限于 `AppHandle`；视图内部随时可改。

## 对其他模块的要求

- `app` 提供足够的投影数据，避免 `ui` 反向拼装业务规则。
- 业务模块的"事件与错误"必须列全稳定码，`ui` 据此生成键表；新增码需同步 `ui`。
- 日志：`ui` 通过 `logging` 记录启动、窗口、渲染降级、未映射错误码（`warn`）；帧级事件 `trace`。

## 验收与测试

验收项如下。集成测试运行 `cargo test -p ui`，使用 GPUI 测试上下文与假 `app`：

- **依赖边界**用 `cargo metadata --locked --no-deps --format-version 1` 核对 `ui` 的工作区直接依赖，仅允许 `app`、`logging` 和已确认的通用 UI 包。
- **多语言完整性**：所有 `t!` 键在 `en` 与 `zh-CN` 中存在；所有稳定错误码有 `error.<code>` 键（脚本从各模块契约收集）；占位符一致；与旧键对应表中的旧键文案在复用处一致。
- **视图行为**（集成测试，按行为清单）：首页项目操作、工作区标签与分栏（`TabAction` 全部）、画布交互（选择、拖放、连接、右键菜单）、文档编辑与保存冲突对话框、Agent 对话（流式、取消、提问、命令输出、命令与补丁审批的三种答复、不带沙箱重试的提示、只读旧会话）、设置修改与持久化、日志面板查询与诊断导出。
- **预览引用**：用假资源加载器验证工作区图片正常显示、拒绝路径与远程图片只显示占位符，并确认链接进入宿主处理流程。分片输入和整段输入的 Markdown 最终表现一致。
- **外部变更**：覆盖文件修改与移走、未保存缓冲的重载确认、重订阅恢复提示及监听降级。
- **删除确认**：每个删除入口都需要针对该操作的确认；取消时不调用 `app`（用假 `app` 断言）。
- **订阅恢复**：模拟事件落后、面板重开及项目切换，验证待处理审批、终态和结果未知在重新取快照后准确呈现。
- **插件 UI**：`UiTree` 渲染的组件覆盖、非法树被拒、事件回传。
- **主题**：亮暗令牌覆盖所有组件，无硬编码颜色（脚本检查）。
- **性能**：5k 节点画布帧耗时、长流式输出时的输入延迟、冷启动耗时（基准，需要真实窗口与 GPU，CI 标记为需要环境）。
- **平台**：分别在 macOS、Windows、Linux 构建并启动原型，真人输入法验证原文与富文本的拼音组合、候选窗、提交与取消；验证高 DPI、菜单、快捷键和协议链接。
- **发行**：在临时目录或干净机器逐个平台安装、升级与卸载，检查签名验证、损坏更新拒绝、`.deb` 的包管理器渠道、旧根发现、新旧根并存时两份数据均保留。
- **视觉**：关键视图的 `insta` 截图或布局快照，仅在稳定后加入。

## 待定问题

- **应用商店**（仅所有者可决定）：如增加 Mac App Store 发行再验证沙盒要求，当前用 DMG。
- **密钥存放**：API Key 继续放设置文件，还是用 `keyring`；涉及迁移与旧数据兼容，需所有者决定。
- **节点视图清单**：逐个内置节点（文本、图片、视频、音频、各生成节点、分组、画布引用等）整理行为清单，写入 `tasks/ui.md`；工作量最大，按轨道拆分。
- **托盘与后台常驻**：旧版是否有，读 `apps/desktop/src/index.ts` 后确认。
- **更新产物生成**：按工具实际输出验证 NSIS 与 AppImage 归档、更新清单和失败恢复后确定发布脚本。
- **3D 纹理共享**：有界读回是基线。三个平台分别验证满足何种条件才启用零拷贝，见 [scene](scene.md)。
