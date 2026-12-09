# app 公开契约与连接器、任务与设置契约不一致

模块：app

## 来龙去脉

规格列出了连接器的五个 `AppHandle` 方法与 `ConnectorOperationResult`、统一返回的 `TaskHandle<T>`、带期望修订的 `update_settings`、`ApprovalRequest`、`PendingApproval`、`ConnectorGrant`，以及 `PlatformPorts` 的端口集合。当前 `crates/app/src/contracts.rs` 只有项目与画布类型，`PlatformPorts` 是空结构，共享文件由多个任务各自修改的方案会产生冲突。

## 当前缺口

- `contracts.rs` 没有上述类型和方法声明。
- 没有 `adapters.rs` 与端口适配器的桩文件；`app.rs` 同时含状态、启动和监听，无法按任务拆分。
- `Cargo.toml` 没有 `connectors` 依赖与测试所需的 `futures`。

## 影响

各装配任务会同时修改共享文件而冲突，公开契约与规格不一致，消费方无法依据契约编码。

## 建议下一步

1. 由 [remediation `APP-1`](../../docs/migration/tasks/remediation.md#app-1) 一次性完成脚手架：搬移状态与启动代码、声明全部公开类型与方法桩、创建适配器桩。
2. 收口条件：`cargo build -p app --locked` 与 `cargo test -p app --locked --test save_chain` 通过，`cargo metadata --locked --no-deps --format-version 1` 显示 `app` 不依赖 `gpui`、`ui`、`library/*`。

## 相关

- [app 模块规格](../../docs/migration/modules/app.md#contracts)
- [app 施工单](../../docs/migration/tasks/app.md)
- [connectors 模块规格](../../docs/migration/modules/connectors.md#host-assembly-contract)
- [remediation APP-1](../../docs/migration/tasks/remediation.md#app-1)
- `crates/app/src/contracts.rs`
