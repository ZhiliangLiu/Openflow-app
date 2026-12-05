# 任务拆解

每个模块的施工单放在这里，文件名与 `../modules/<name>.md` 对应。施工单面向"照着做"的执行者：给出确切文件、接口、步骤和验收命令。设计理由在模块文档里，不在这里重复。

| 模块 | 施工单 |
|---|---|
| logging | [`logging.md`](logging.md) |
| types | [`types.md`](types.md) |
| workspace | [`workspace.md`](workspace.md) |
| canvas | [`canvas.md`](canvas.md) |
| app | [`app.md`](app.md) |

通用规则见根目录 `AGENTS.md`、[`../../AGENTS.md`](../../AGENTS.md) 与 [`../AGENTS.md`](../AGENTS.md)。写施工单的约定：

* 施工单写清文件、接口、步骤、测试和验收命令；完整代码和测试在实现阶段编写并运行，不要求提前放进施工单。
* 施工单里的代码同样不得含注释。
* 任务按依赖顺序排列，每个任务都有可执行的验收命令。

`workspace` 与 `canvas` 的设计和实现可并行。两个施工单中更新根 `Cargo.lock` 的步骤须串行，后提交的一方先同步前一方的锁文件，再解析本模块的依赖。
