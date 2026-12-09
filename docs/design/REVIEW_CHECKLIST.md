# 界面评审清单

任何改动界面代码的 diff（`crates/ui/**`、`library/theme/**`、`library/node-graph` 的绘制部分）在评审时逐项过一遍。每条后面是它检查的规则；有争议时以链接处为准。根目录 `AGENTS.md` 要求的"每次代码改动后的评审"对界面改动必须使用本清单，评审结论中写明不适用的条目及原因。

标 **[机检]** 的条目由 `crates/ui/tests/style_hygiene.rs` 或 `crates/ui/clippy.toml` 检查（第三阶段落地）；机检通过不等于该条通过，评审仍需看例外清单里新增的条目是否合理。

## 令牌与主题

1. **[机检]** 没有硬编码的颜色、时长、圆角、阴影、字号；数值都来自主题令牌或 `crate::motion`。→ [组件接口 · 接口约定](COMPONENTS.md#接口约定)、[设计语言 · 动效令牌](DESIGN_LANGUAGE.md#动效令牌)
2. **[机检]** 应用代码与共享组件只读 `AppTheme`，不读 `cx.theme()`。→ [设计语言 · 已决定](DESIGN_LANGUAGE.md#已决定) #11
3. 切换风格（Precision / Tactile）、配色与明暗后不需要改代码；Light 与 Dark 截图都看过。→ [设计语言 · 颜色](DESIGN_LANGUAGE.md#颜色)
4. 强调色、渐变、分类色在各自预算内。→ [设计语言 · 角色与预算](DESIGN_LANGUAGE.md#角色与预算)、[渐变](DESIGN_LANGUAGE.md#渐变)

## 组件与浮层

5. 用了已有的共享组件；没有手写与共享组件功能重复的控件、行、卡片、空状态或弹窗。新增组件先进 `crates/ui/src/design/` 并补进组件文档。→ [组件接口 · 共享组件](COMPONENTS.md#共享组件)
6. **[机检]** `.hover(` / `.active(` 只出现在 `crates/ui/src/design/`。→ [组件接口 · Surface](COMPONENTS.md#surface)
7. 浮层类型选得对（Tooltip / Popover / Toast / InlineAlert / Dialog / Sheet），最多一层模态，`Esc` 关闭最上层并归还焦点。→ [交互规范 · 反馈与浮层](UX_GUIDELINES.md#反馈与浮层选最轻够用的表面)、[浮层层级与遮罩](UX_GUIDELINES.md#浮层层级与遮罩)
8. **[机检]** 按钮、菜单项、行、卡片用箭头光标；只有链接用手形。→ [设计语言 · 光标](DESIGN_LANGUAGE.md#光标)、[已决定](DESIGN_LANGUAGE.md#已决定) #1
9. 每屏至多一个 Primary 按钮；页头次要操作不超过 2 个。→ [页面布局 · 页头结构](LAYOUT.md#页头结构)

## 状态与操作

10. 每个视图都有加载、空、错误、禁用状态；禁用控件说明原因。→ [交互规范 · 空、加载、错误与成功](UX_GUIDELINES.md#空加载错误与成功)、[交互状态](UX_GUIDELINES.md#交互状态)
11. 可撤销的删除用按住确认 + 撤销 Toast；不可撤销的删除用 AlertDialog；标签写明对象与数量；取消路径不调用 `app`。→ [已决定](DESIGN_LANGUAGE.md#已决定) #8、[通用模式 · 撤销与重做](PATTERNS.md#撤销与重做)
12. 超过 2 s 的操作有进度或阶段名与取消；后台任务进入状态栏"任务"入口。→ [通用模式 · 长任务与队列](PATTERNS.md#长任务与队列)
13. 错误按类别走对应通道，文案有原因与下一步。→ [通用模式 · 错误类别](PATTERNS.md#错误类别)、[文案与格式 · 错误信息](WRITING.md#错误信息)

## 布局

14. 页面套用了对应原型，内容宽度与栅格正确。→ [页面布局 · 页面原型](LAYOUT.md#页面原型)、[内容宽度与栅格](LAYOUT.md#内容宽度与栅格)
15. 960 × 700 下不溢出、不截断主操作；Short 高度规则生效。→ [页面布局 · 最小尺寸](LAYOUT.md#最小尺寸)
16. 只有一个滚动所有者；吸顶与分栏符合规则。→ [页面布局 · 滚动与吸顶](LAYOUT.md#滚动与吸顶)、[分栏](LAYOUT.md#分栏)

## 表现力

17. 表现元素数量不超过该界面 E 级的上限；E0 界面（设置、Dialog、菜单、表格）没有渐变、生成图形、`Display` / `Hero`。→ [设计语言 · 表现力分级](DESIGN_LANGUAGE.md#表现力分级)
18. 页面没有变成"又一个标题 + 卡片网格"；需要独特页头的页面有独特页头。→ [设计语言 · 防止千篇一律](DESIGN_LANGUAGE.md#防止千篇一律)
19. 庆祝只用于列出的里程碑，经 `CelebrationGate`；粒子级只用于首个项目与首次生成。→ [设计语言 · 庆祝](DESIGN_LANGUAGE.md#庆祝)

## 动效

20. **[机检]** 时长与缓动来自 `crate::motion`；减弱动效时空间运动改为立即到位或淡入淡出。→ [设计语言 · 减弱动效](DESIGN_LANGUAGE.md#减弱动效)
21. 空闲、失焦、暂停播放时不请求动画帧；没有无条件计时器。→ [设计语言 · GPUI 可行性边界](DESIGN_LANGUAGE.md#gpui-可行性边界)、`crates/ui/AGENTS.md`
22. 没有用改宽高或内距冒充缩放，没有多色 SVG 插画。→ [设计语言 · GPUI 可行性边界](DESIGN_LANGUAGE.md#gpui-可行性边界)

## 图标、插画与媒体

23. **[机检]** 资产类型、节点类型、设置分区、状态的图标经 `design::icons` 取得，与概念表一致。→ [图标与插画 · 概念与图标](ICONOGRAPHY.md#概念与图标)
24. 插画只用 `GenerativeArt`，每屏至多一处，不出现在禁用位置。→ [图标与插画 · 插画](ICONOGRAPHY.md#插画)
25. 媒体：浏览用 Cover、判断用 Contain；按显示尺寸解码；选中框在图片外侧；视频与音频只经播放接口。→ [媒体呈现 · 缩略图与比例](MEDIA.md#缩略图与比例)、[尺寸](MEDIA.md#尺寸)、[选择与多选](MEDIA.md#选择与多选)、[播放后端](MEDIA.md#播放后端)

## 文案与无障碍

26. 可见文字都经 `t!()`，`en` 与 `zh-CN` 都有；术语符合术语表；数字、大小、时间经 `crate::format`。→ [文案与格式 · 术语](WRITING.md#术语)、[数据格式](WRITING.md#数据格式)
27. 可交互元素可用键盘到达，焦点环可见，图标按钮有可访问名称与 Tooltip。→ [交互规范 · 键盘与无障碍](UX_GUIDELINES.md#键盘与无障碍)

## 验证

28. 受影响的路由与浮层用 `ui_snapshot` 重新截图：Light / Dark、`zh-CN` / `en`、1280 宽与 960 × 700，逐行对照界面目标。→ [界面目标](SCREENS.md)
29. `cargo test -p ui --test style_hygiene --test i18n` 通过；新增的例外写在测试的例外清单里，并说明原因。
