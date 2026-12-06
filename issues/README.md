# 迁移缺口

本目录每个文件记录一个尚未实现、尚未验证或有意推迟的迁移缺口，文件内说明来龙去脉、影响和建议的收口方式。编写与修复规则见 [`AGENTS.md`](AGENTS.md)。新增缺口时复制现有文件的写法，并在下方索引登记；不要在一个文件里混放多个缺口。

| 文件 | 模块 | 缺口 |
|---|---|---|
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

模块文档和施工单只保留与验收直接相关的摘要；完整说明放在本目录，并在两处互相链接。
