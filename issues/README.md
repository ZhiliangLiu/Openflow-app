# 迁移缺口

本目录每个文件记录一个尚未实现、尚未验证或有意推迟的迁移缺口，文件内说明来龙去脉、影响和建议的收口方式。编写与修复规则见 [`AGENTS.md`](AGENTS.md)。新增缺口时复制现有文件的写法，并在下方索引登记；不要在一个文件里混放多个缺口。

| 文件 | 模块 | 缺口 |
|---|---|---|
| [`app-canvas-lock-latency.md`](app-canvas-lock-latency.md) | app | 画布命令和视图克隆在应用状态锁内同步执行，大画布可能阻塞 GPUI 线程。 |
| [`app-lock-directory-platforms.md`](app-lock-directory-platforms.md) | app | 项目锁目录硬编码 macOS 路径，Windows/Linux 未实现。 |
| [`canvas-app-ui-integration.md`](canvas-app-ui-integration.md) | canvas | GPUI 操作、真实剪贴板令牌、素材授权和冲突/取消联调未验收。 |
| [`canvas-group-order.md`](canvas-group-order.md) | canvas | `FinishGroupDrag` 不重排扁平节点列表，旧版顺序语义未验证。 |
| [`canvas-legacy-fixtures.md`](canvas-legacy-fixtures.md) | canvas | 旧画布和旧 Dagre 布局只有合成夹具，真实文件未验证。 |
| [`canvas-legacy-number-precision.md`](canvas-legacy-number-precision.md) | canvas | 编辑旧画布后异常大数或特殊数字字面量会被归一化。 |
| [`canvas-layout-verification.md`](canvas-layout-verification.md) | canvas | 排版只验证单行小图，多行/高组件和三平台 `rust-sugiyama` 几何未覆盖。 |
| [`canvas-performance.md`](canvas-performance.md) | canvas | 2k/5k 节点的解析、编辑、撤销和保存耗时与内存未测。 |
| [`logging-diagnostics-export.md`](logging-diagnostics-export.md) | logging | 接近容量阈值时诊断导出的耗时、峰值内存、压缩和取消未验证。 |
| [`logging-performance.md`](logging-performance.md) | logging | GPUI 生产负载、队列饱和、慢盘延迟和关键词 `LIKE` 查询未测。 |
| [`logging-platform-coverage.md`](logging-platform-coverage.md) | logging | Windows/Linux 权限、WAL、文件占用、退出期限和断电未实测。 |
| [`providers-colab-wasm-host.md`](providers-colab-wasm-host.md) | providers | Colab 供应商尚未做成 Rust WIT 组件；`plugins` 的 provider 世界和宿主二进制 HTTP、本地端口权限、配置注入与取消能力未定义。 |
| [`providers-signed-url-refresh.md`](providers-signed-url-refresh.md) | providers | 签名产物 URL 过期后不会用检查点里的远端任务 ID 重新查询刷新，Seedance 恢复可能因此失败。 |
| [`providers-read-only-retries.md`](providers-read-only-retries.md) | providers | 报价、余额等只读请求没有按规格对瞬时错误、429 和 5xx 做两次重试。 |
| [`providers-legacy-checkpoint.md`](providers-legacy-checkpoint.md) | providers | 完整旧检查点与 `app` 任务记录的恢复链路未验证，旧 Colab 的 `jobId + kind` 恢复数据也未接入。 |
| [`providers-real-protocol-fixtures.md`](providers-real-protocol-fixtures.md) | providers | 三协议使用按文档构造的合成 SSE，尚无真实供应商脱敏录像和手动联调证据。 |
| [`providers-performance-metrics.md`](providers-performance-metrics.md) | providers | 首事件延迟、100 MiB 下载峰值内存和取消收尾耗时没有测量记录。 |
| [`providers-template-v1-limits.md`](providers-template-v1-limits.md) | providers | 模板 v1 不支持 POST 轮询、动态认证/签名、模型列表、取消和幂等重放，复杂供应商必须走内置或 Wasm。 |
| [`providers-builtin-model-scope.md`](providers-builtin-model-scope.md) | providers | 首批内置只覆盖 Seedance 2.5 和 Seedream 5.5，其他模型依赖用户覆盖模型 ID，且没有报价、余额和更新检查。 |
| [`providers-legacy-typescript-migration.md`](providers-legacy-typescript-migration.md) | providers | 旧 `.ts` 供应商文件保留但不可执行，缺少按 ID 选择内置/模板/Wasm 的迁移入口和替代更新流程。 |
| [`providers-builtin-ui-localization.md`](providers-builtin-ui-localization.md) | providers | 内置火山供应商的规则标题、校验消息和说明是 crate 内的中文文案，没有走 `ui` 的本地化键。 |
| [`providers-cross-platform-network.md`](providers-cross-platform-network.md) | providers | TLS、代理和取消只在 macOS 本地验证，Windows 和 Linux 没有相同回放结果。 |
| [`workspace-hard-link-alias.md`](workspace-hard-link-alias.md) | workspace | 同一 inode 多硬链接的别名拼写被拒绝，用户路径和替代方案未定义。 |
| [`workspace-legacy-fixtures.md`](workspace-legacy-fixtures.md) | workspace | 旧设置和旧项目包只有合成夹具，真实旧版数据未验证。 |
| [`workspace-performance.md`](workspace-performance.md) | workspace | 10 万条枚举、1 GB 读取和别名线性扫描成本未测。 |
| [`workspace-platform-coverage.md`](workspace-platform-coverage.md) | workspace | Windows/Linux、大小写敏感 APFS、ACL、断电和外部修改竞态未验证。 |
| [`workspace-structural-alias-intersection.md`](workspace-structural-alias-intersection.md) | workspace | 尚不存在叶子的别名拼写不共享结构许可，可能并发执行相交操作。 |

模块文档和施工单不再重复缺口记录；本目录是唯一入口。
