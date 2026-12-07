# AGENTS.md — 原生迁移（`rust` 分支）

适用于 Openflow 的 Rust + GPUI 重写工作。本文件适用于 `docs/migration/` 下的一切，以及 `rust` 分支上的全部迁移代码。仓库根目录的 `AGENTS.md`（Rust 风格、测试、构建命令）和 [`../AGENTS.md`](../AGENTS.md) 的文档规则同样适用；本文件只追加迁移专用规则。

文档，按阅读顺序：

1. [`MIGRATION_PLAN.md`](MIGRATION_PLAN.md)：目标、范围、依赖选择、验收、阶段。开始前读一遍。
2. [`modules/<name>.md`](modules/)：单个模块的规格：职责、契约、master 参考、验收。这是你的任务简报。
3. 本文件：模块如何构建、验证和交付。

## 范围

迁移目标是一个桌面应用。其进程拥有 UI、业务逻辑和权威状态；它启动的子进程（媒体工具、浏览器、隔离执行器）是工具，不是单独部署的组件。不要为任何其他部署形态设计、构建或编写迁移文档或任务，也不要为它留下接口：没有服务器层、后台守护进程、本地 API 服务器、Web 或移动客户端、单独发布的无界面或 CLI 产品，或托管产品后端。

* **单一本地用户。** 没有 Openflow 账号、租户、组织、角色、配额、计费、托管存储或管理控制台。新代码和格式不定义租户身份或 Openflow 账号字段。
* **除模型供应商外，不要求外部服务。** 启动、打开项目、编辑和保存在没有网络访问时也能工作。模型功能使用用户选择的模型供应商或本地模型。用户配置的出站功能（MCP、A2A、外部浏览器、网页搜索）、模型下载和更新检查可以调用外部服务；其中任何一项失败都限于该功能，绝不阻塞核心路径。
* **不做隐藏扩展。** 需求未规定时，选择满足模块契约和这些边界的最小设计。不要为不存在的第二种生产后端、传输或部署形态做抽象。若某个设计看起来需要服务器、另一种部署形态、租户，或除模型供应商外的必需外部服务，它就超出范围：删掉它，或记为待定问题，不要为它添加钩子。

变更同时满足以下各条时通过范围检查：

1. 代码位于桌面应用内，或由应用监督的子进程内。
2. 服务单一本地用户，不引入租户身份。
3. 启动、打开项目、编辑或保存不要求外部服务。

## 参照分支

* `master` 是之前的 TypeScript/Vue 版本。它是**旧行为与数据格式**的事实来源，并且**只读**：绝不从本分支修改它，也绝不把 TS 代码复制进 Rust crate。
* 用 `git show master:<path>` 或独立工作树阅读它。每个模块文档在“master 参考”下列出相关路径。设计模块前完整阅读这些文件；该清单建立时只依据目录名，并未逐文件阅读。
* 当迁移文档对旧行为的描述与 `master` 不一致时，以 `master` 为准并修正文档；有意改变旧行为的，写明改变点和理由。
* 模块设计的兼容范围与功能覆盖规则见 [`modules/AGENTS.md`](modules/AGENTS.md#兼容性与覆盖)。

## 硬性约束

* 交付的应用中没有 JavaScript 运行时（Bun、Node、WebView）。没有本地 HTTP 监听。没有 Express 风格路由：原来的每个 HTTP 路由都变成进程内 Rust 调用。
* 入站 MCP / A2A 服务器不迁移。出站客户端迁移。
* 插件 UI 是**声明式描述**，由宿主用 GPUI 渲染。插件自己不绘制 UI。
* 现有用户数据必须在新版中原地打开并往返：保留未知字段、节点 ID、端口、分组坐标、素材相对路径和设置。`master` 写入的会话文件不迁移，见 [agent 规格](modules/agent.md#会话文件)。细节与验收见 `MIGRATION_PLAN.md` §4。
* 旧数据中属于范围外功能的字段是不透明的：只在所属模块的往返规则要求时保留，绝不据此行动、扩展或作为产品功能呈现。
* 用户数据的每次磁盘写入都经过 `workspace` 模块（原子覆盖、独占创建、根目录与符号链接检查）。其他 crate 只接收和返回字节或值。例外有两个：`logging` 在给定的日志目录中写入自己的追加式日志文件和诊断包；`agent` 启动的沙箱子进程按 [agent 规格](modules/agent.md#命令执行与沙箱) 写项目目录，`agent` 自身仍不写磁盘，补丁类写入经 `app` 实现的文件端口。
* 未经针对具体操作的明确确认，不得删除用户数据、线上存储对象或数据库记录。
* 依赖选择遵循 `MIGRATION_PLAN.md` §3。要使用不同的 crate，先检查 Star 数、近期活动、许可证和平台支持，然后在同一变更中更新 §3。

## 工作区布局与依赖规则

```
crates/<name>/     业务模块（一个模块一个 crate）
library/<name>/    自研通用包
```

工作区成员是 `crates/*` 与 `library/*`。crate 名称不带 `openflow-` 前缀。

1. **业务 crate 之间绝不互相依赖。** 除 `types` 与 `library/` 包外，每个 crate 都依赖 `logging` 并通过它输出日志。其他允许的内部依赖是 `types`、`library/` 下的包，以及唯一的边 `agent → providers`。
2. **只有 `app` 与 `ui` 依赖业务 crate。** `app` 是无界面组合根（状态、装配、端口适配器）；`ui` 持有 GPUI 视图和可执行文件。
3. **业务 crate 不依赖 GPUI**，也不持有窗口或视图状态。`library/` 的控件包可以依赖 `gpui`；纯算法包不得依赖。
4. **协作通过端口进行，而不是直接调用。** 消费方在自己的 crate 中定义 trait 或命令数据；`app` 实现并在启动时注入。示例：
   * Agent 编辑画布：agent 发出工具调用，`app` 注册的画布工具把参数转换为 `CanvasCommand`，画布应用并记录撤销，`ui` 刷新。`agent` 不知道画布存在。
   * 保存：`ui` 触发保存，`app` 取得 `canvas` 序列化的字节并交给 `workspace` 原子写入；失败时 `app` 保留未保存内容并告知 `ui`。
   * 生成媒体：`app` 调用 `providers`，把结果字节交给 `workspace`，然后告诉 `canvas` 更新节点。
5. **业务 crate 不产生 UI 字符串。** 它们返回类型化错误和事件；所有文本与本地化都在 `ui`。
6. **`library/` 包**在去掉全部 Openflow 名称、数据格式和产品概念后仍须成立。它们不得依赖 `crates/` 下的任何 crate 或 `types`；自行定义需要的类型，由 `app` 转换。旧数据格式留在业务 crate。新增 library 包需要在 `MIGRATION_PLAN.md` §2 写明理由（缺少哪个主流实现）。
7. 增加工作区 crate 之间的依赖边，先修改受影响的模块文档和 `MIGRATION_PLAN.md` §2。CI 用 `cargo metadata` 检查依赖图。

## 日志

`logging` 是 P0，最先交付。日志保存在本地 SQLite 数据库中，默认保留 7 天（见 [`modules/logging.md`](modules/logging.md)）。除 `types` 与 `library/` 包外，每个 crate 都依赖 `logging` 并使用它再导出的宏（`logging::info!`、`logging::warn!` 等）；提交的代码中绝不使用 `println!`、`eprintln!` 或 `dbg!`，也不要直接依赖 `tracing`。`library/` 包不得依赖 `logging`；它们直接使用 `tracing`，事件同样会被采集。从上游复制的文件（见 [crates/AGENTS.md](../../crates/AGENTS.md#copied-upstream-code)）同样直接使用 `tracing`，其事件不在词表内登记，按词表规则只保留放行的字段。

* 使用结构化字段，不要格式化字符串：`tracing::info!(task_id = %id, duration_ms, "export finished")`。默认 target 是 crate 名；不要覆盖它。
* 级别：`error` = 用户可见的失败或数据面临风险；`warn` = 已恢复或降级；`info` = 生命周期（项目打开/保存、任务开始/结束/取消、应用启动/退出）；`debug` = 面向开发者的诊断；`trace` = 高频事件。逐帧、逐拖动、逐 token 和逐块事件最多为 `trace`。
* 为每个任务、会话或运行打开 span，携带其 ID，以便区分并发工作。
* 在 `info` 及以上级别绝不记录密钥（API key、token、授权头、cookie）或用户内容（提示词、回复、文档文本、文件内容、工作区根目录之外的完整路径）。改为记录 ID、大小、计数和耗时。用 `logging::Secret` 包装密钥；`logging` 还会按已知字段名和类似密钥的值脱敏，作为第二道防线。
* 跨模块边界的错误保留因果链；错误只记录一次，在处理它的地方记录，而不是经过的每一层都记录。记录 `AppError` 时使用字段 `error.code`、`error.id` 和 `error.causes`；绝不记录其 `external_message`，其 `source` 只在 `debug` 级别记录。
* 日志绝不阻塞 UI 线程，也绝不使其描述的操作失败。

## 一个模块，一个 agent

* 一个 agent 负责一个模块。只修改你的 crate、你的 `modules/<name>.md`，以及 crate 的 `tests/` 下的夹具。不要修改其他模块的代码或文档；改为提出契约变更（见下文）。
* 未通过范围检查的模块文档或施工单，在实施前修正。
* 每个模块必须能独立构建、测试、lint 和审阅：`cargo build -p <name>`、`cargo test -p <name>`、`cargo clippy -p <name> --all-targets -- --deny warnings`。
* 保持模块文档最新；它和代码一起变更。

## 契约先行

模块的**契约**是其他模块看到的公共 API：公共类型、trait、命令、事件、错误、数据格式。其他模块和 `app` 代码依据契约编写，而不是依据实现。

* 先写模块文档中的契约（“契约”），再写实现。它是每个消费方编写代码的依据。
* 代码存在后，crate 的公共项必须与文档一致；把它们放在 `src/contracts.rs`，从库根再导出，使公共接口面易于审阅。
* 契约使用普通数据（`serde` 类型、枚举、trait）。边界上不出现 GPUI 类型，也不出现 `anyhow::Error`：使用带稳定变体的类型化错误。到达 `ui`、任务事件、持久检查点或插件的失败是 `types::AppError`；每个 crate 把自己的类型化错误转换为该类型，`app` 转换没有 `types` 依赖的 crate（如 `logging`）的错误。长时间运行的工作返回带进度事件、取消和结果的任务（形状通过 `types` 共享）。
* **修改契约**是独立的变更，更新模块文档和每个受影响的消费方，并说明什么会破坏。优先使用增量变更（`#[non_exhaustive]` 枚举和结构体、带默认值的新方法）。
* 消费方需要契约中没有的东西时，在自己的 crate 中编写想要的端口，并请 `app` 适配；不要直接访问另一个 crate。
* 用假实现针对契约开发：消费方的测试使用其端口的 crate 内假实现，而不是真实提供方 crate。

## 完成条件（独立交付）

模块在满足以下全部条件时交付，且不需要任何其他模块的代码：

1. 模块文档中的契约与代码一致。
2. `cargo fmt --check`、`cargo clippy -p <name> --all-targets -- --deny warnings`、`cargo test -p <name>` 通过。
3. 模块文档列出的验收项通过，包括模块读写用户数据时的旧数据往返（夹具是 `tests/fixtures/` 下真实项目的副本，不含密钥和个人数据）以及与 `master` 的行为对比。
4. 依赖边符合上述规则。
5. 覆盖取消、失败和进度路径，而不只是成功路径。
6. 模块文档如实列出剩余待定问题；已知缺口只在 `issues/` 记录，模块文档和施工单不重复；跳过的测试有解释。
7. 通过本文件的范围检查。

`app` 与 `ui` 以同样方式交付；它们的集成测试先用假实现，后用真实模块。

## 不迁移

不要移植或设计：服务器、Web 和移动部署形态，或作为产品界面的旧 Web UI；云社区功能；在线插件市场；多租户功能（管理、网关、计费）及其代码（`apps/server/src/utils/multiTenant/`、`routes/multiTenant/`、`packages/multiTenant/`、`apps/web/src/pages/multiTenant/`、`apps/web/src/stores/multiTenant.ts`）；或 Express HTTP 外壳（`apps/server/src/app.ts`、`core.ts`、`router.ts`，以及 `routes/` 中的路由包装）。服务器路由和 Web 视图背后的行为与业务逻辑只作为桌面行为迁移，路径以模块文档所写的为准。

## 已知缺口

设计和实现中发现的能力缺陷、未实现路径或未验证行为，记录到 `../../issues/<module>-<slug>.md`，遵守 [`../../issues/AGENTS.md`](../../issues/AGENTS.md)，并更新 `../../issues/README.md` 索引。`issues/` 是已知缺口的唯一入口：模块文档和施工单不记录缺陷，也不保留缺口摘要或章节；每个 issue 的“相关”必须链接对应的模块文档和施工单。不要用代码注释、TODO、`shortcut:` 或会话记录代替缺口文件；修复时按 `issues/AGENTS.md` 的规则一次修完，并把文件移入 `archive/issues/`。

## 文档规范

* `MIGRATION_PLAN.md` 保存决策与理由。模块文档保存各模块规格。本文件保存规则。不要在它们之间重复内容；用链接代替。
* 为没有见过你这次会话的读者写作：文档或注释中不出现对话或迭代历史。
* 文档中的数字（Star 数、下载量、版本）标注日期；依赖前复核。
