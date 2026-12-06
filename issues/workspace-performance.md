# workspace 的 10 万条枚举、1 GB 读取和别名查找未测

模块：workspace

## 来龙去脉

模块规格要求测量 10 万条目录枚举和 1 GB 文件少量区间读取的耗时与峰值内存。目录项真实名称通过父目录枚举和句柄身份匹配取得，大小写或 Unicode 别名需要多次枚举，成本随目录规模线性增长。新增的分页检索（`list_page`）和遗留暂存物清扫（`remove_stale_temporaries`）同样会遍历大目录。

## 当前缺口

macOS 上已有 10 万条枚举、精确与别名读取、区间读取、分页检索和遗留暂存物清扫的耗时记录，旧实现基线仍未测。`list_page` 每页重新枚举整个目录并从游标位置之前重扫，翻完 10 万条是 O(n²)：20 页采样中位约 3.4 秒，外推单次全量翻页约 5.6 分钟。是否按父目录身份缓存真实名称或目录索引尚未决定。

## 影响

超大素材目录或项目可能让打开、保存、枚举和文件监听明显变慢；若超过迁移计划门槛，需要缓存真实名称或引入平台原语，目前没有证据决定。

## 建议下一步

1. 按 [WS-11](../docs/migration/tasks/remediation.md#ws-11) 添加被 `#[ignore]` 标记的基准测试 `crates/workspace/tests/performance.rs`，在 macOS 同一设备生成 10 万条目录和 1 GB 稀疏文件，测枚举、精确名称读取、别名读取、区间读取、`list_page` 翻页和 `remove_stale_temporaries` 的耗时与峰值内存。
2. 与旧版基线对照（见[迁移计划](../docs/migration/MIGRATION_PLAN.md#12-指标先测基线再定目标)）；超过门槛时评估按父目录身份缓存真实名称，并补缓存失效测试。
3. 收口条件：`cargo test -p workspace --release --test performance -- --ignored --nocapture` 在 macOS 通过并输出各项指标，数字记入 PR 说明。

## 相关

- [workspace 模块规格](../docs/migration/modules/workspace.md#验收与测试)
- [workspace 施工单](../docs/migration/tasks/workspace.md)
- [修复施工单 WS-11](../docs/migration/tasks/remediation.md#ws-11)
- [名称解析实现](../crates/workspace/src/platform.rs)
- [目录枚举测试](../crates/workspace/tests/operations.rs)
