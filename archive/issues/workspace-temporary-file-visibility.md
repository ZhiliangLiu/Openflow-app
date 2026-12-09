# 暂存文件和目录对枚举与监听可见，遗留暂存物无清理

模块：workspace

## 来龙去脉

[workspace 模块规格](../../docs/migration/modules/workspace.md#workspaces-and-paths)规定 `.openflow-<UUID>.tmp`、`.openflow-<UUID>.stage` 与旧版崩溃遗留的 `.write-<UUID>.tmp` 对 `list`、`list_page`、`watch`、导出和项目复制不可见，遗留物由 `remove_stale_temporaries`（须持有编辑租约、超过保留时长）清理。当前 `crates/workspace/src/files.rs` 的枚举与监听会返回这些名称，也没有清理接口。

## 当前缺口

- `list`、监听和复制不过滤暂存名（现有代码只在测试里按 `.openflow-` 前缀查遗留）；用户可能在素材列表看到临时文件，监听会为每次写入发出多余事件。
- 无 `remove_stale_temporaries`；崩溃遗留物永久存在。
- 项目复制可能把遗留暂存物带入新项目。

## 影响

用户界面出现不属于用户数据的文件；崩溃后目录逐渐积累垃圾；复制与导出可能包含半写文件。

## 建议下一步

1. [WS-2](../../docs/migration/tasks/remediation.md#ws-2) 增加统一的名称判断并应用到各处，实现清理方法。
2. 覆盖验收行“暂存名与权限”。
3. 收口条件：`cargo test -p workspace --locked --test files --test operations` 通过。

## 相关

- [workspace 模块规格](../../docs/migration/modules/workspace.md#workspaces-and-paths)
- [workspace 施工单](../../docs/migration/tasks/workspace.md)
- [修复施工单 WS-2](../../docs/migration/tasks/remediation.md#ws-2)
- [files.rs](../../crates/workspace/src/files.rs)
