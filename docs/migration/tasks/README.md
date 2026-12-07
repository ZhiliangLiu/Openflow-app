# 任务拆解

每个模块的施工单放在这里，文件名与 `../modules/<name>.md` 对应。施工单面向"照着做"的执行者：给出确切文件、接口、步骤和验收命令。设计理由在模块文档里，不在这里重复。各模块已知缺口统一记录在 [`issues/README.md`](../../../issues/README.md)，施工单不重复。

| 模块 | 施工单 |
|---|---|
| logging | [`logging.md`](logging.md) |
| types | [`types.md`](types.md) |
| workspace | [`workspace.md`](workspace.md) |
| canvas | [`canvas.md`](canvas.md) |
| app | [`app.md`](app.md) |
| providers | [`providers.md`](providers.md) |
| agent | [`agent.md`](agent.md) |
| connectors | [`connectors.md`](connectors.md) |
| theme | [`theme.md`](theme.md) |
| node-graph | [`node-graph.md`](node-graph.md) |
| rich-text | [`rich-text.md`](rich-text.md) |
| 设计修订（跨模块） | [`remediation.md`](remediation.md) |

`remediation.md` 在各模块首次交付的施工单之后执行，按波次落实模块规格的修订设计并关闭 `issues/` 中对应的缺口；与模块施工单冲突时以它为准。

通用规则见根目录 `AGENTS.md`、[`../../AGENTS.md`](../../AGENTS.md) 与 [`../AGENTS.md`](../AGENTS.md)。写施工单的约定：

* 施工单写清文件、接口、步骤、测试和验收命令；完整代码和测试在实现阶段编写并运行，不要求提前放进施工单。
* 施工单里的代码同样不得含注释。
* 任务按依赖顺序排列，每个任务都有可执行的验收命令。

`workspace` 与 `canvas` 的设计和实现可并行。两个施工单中更新根 `Cargo.lock` 的步骤须串行，后提交的一方先同步前一方的锁文件，再解析本模块的依赖。

## `library/` 通用包

`library/` 包不依赖业务模块，可以先于 `ui` 开工。[theme 施工单](theme.md)的脚手架任务唯一修改根 `Cargo.toml`，并锁定 GPUI Kit 版本。它合入后，`node-graph` 与 `rich-text` 并行实施；两者需要的令牌由 theme 施工单中对应的任务提供。

## 供应商与 Agent

1. 由 `providers` 所有者确定 `TextRequest`、`TextEvent`、错误和取消契约，`agent` 所有者核对消费语义。
2. `providers` 实现文本与媒体供应商，`agent` 按 [agent 施工单](agent.md)复制 Codex 的回合循环与工具并接入 Openflow 的会话和运行时，用脚本化模型流验收。各模块独立验收。根 `Cargo.lock` 仍由各模块按顺序更新，后合入的一方先同步已合入的锁文件。
3. `app` 所有者完成[供应商与 Agent 装配](app.md#8-供应商与-agent-装配)，在临时工作区及本地假供应商上完成无界面验收，再开工 UI。
