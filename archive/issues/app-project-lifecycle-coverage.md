# 缺少新建项目、重定位、移出最近列表和离开项目时的在途操作协调

模块：app

## 来龙去脉

master 的首页支持选择空文件夹新建项目（独占写入 `画布1.json`，提示词入口带待发送消息）、项目文件夹丢失时重选并替换最近列表项、从最近列表移除；工作区页离开时在画布操作未完成则拒绝，保存失败时由用户选择丢弃。`workspace` 的 `ProjectRegistry::register` 支持 `previous_directory`，并有 `forget`。当前 `crates/app/src/project.rs` 的 `register_project` 总是传 `None`，没有 `forget` 的调用，`close_inner` 只刷新保存队列。

## 当前缺口

- 没有 `create_project`、`relocate_project`、`forget_project`、`take_pending_agent_message`。
- 没有在途画布操作的登记，离开项目不等待也不取消排版、复制画布、素材挂接。
- 没有 `close_project_discarding_unsaved`，保存失败时用户无法放弃修改离开。

## 影响

用户无法在应用内新建项目、修复丢失的项目或清理最近列表；离开项目时在途操作可能写入已关闭的项目。

## 建议下一步

1. 按[项目库操作](../../docs/migration/modules/app.md#project-library-operations)由 [remediation `APP-5`](../../docs/migration/tasks/remediation.md#app-5) 施工。
2. 收口条件：`cargo test -p app --locked --test project_lifecycle` 覆盖新建（空/非空/带消息）、重定位、移除不删文件、离开等待与取消、丢弃后关闭。

## 相关

- [app 模块规格](../../docs/migration/modules/app.md#project-library-operations)
- [app 施工单](../../docs/migration/tasks/app.md)
- [remediation APP-5](../../docs/migration/tasks/remediation.md#app-5)
- `crates/app/src/project.rs`
