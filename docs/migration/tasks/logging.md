# logging 任务拆解

> 状态：待验证的施工路线，尚不能执行。接口以 [logging 契约草案](../modules/logging.md) 为准，待项目所有者冻结后补齐逐任务的已验证代码、准确签名和实际命令输出。

## 1. 概述

`logging` 在 P0 交付脱敏采集、SQLite 写入、查询、回退和诊断支持。仓库目前仅有 crate 和契约占位，旧参考样稿的代码、测试计数和性能保证不适用于本契约。施工路线保留任务编号与依赖顺序，下面列出的验证均待执行。

## 2. 实现与验证顺序

1. 读 [模块规格](../modules/logging.md) 和 [施工单规范](AGENTS.md)。用 `git show master:apps/desktop/src/bootstrap.ts` 检查先初始化日志再加载桌面入口的顺序。用 `git show master:apps/server/src/utils/media/debug.ts` 检查 `runProviderSource` 对诊断内容的限制与脱敏。旧 `app.log` 保留原文件，测试使用合成数据。
2. 在临时工程或独立 worktree 验证冻结前提，记录最终签名、SQLite 实际版本、失败处理与实测结果。项目所有者冻结契约后，再整理完整可执行施工单。
3. 各任务只改所列文件。代码无注释，沿用仓库的错误处理、依赖和测试规则。只用 debug 构建，测试数据放临时目录，真实全局订阅器与 panic hook 在独立子进程验证。

## 3. 文件归属与并行批次

| 批次 | 任务 | 前置 |
|---|---|---|
| 0 | T1 契约与脚手架 | 契约冻结，施工单验证完成 |
| 1 | T2 脱敏、T3 实时环、T4 SQLite、T5 回退 | T1 |
| 2 | T6 写线程、T7 诊断导出 | T6 等 T4、T5；T7 等 T2、T4 |
| 3 | T8 采集层、T9 panic | T8 等 T2、T3、T6；T9 使用 T1 的观测标志和报告格式 |
| 4 | T10 装配验收 | T1 到 T9 |

以下路径均相对于 `crates/logging/`。T1 一次性声明模块、预置能编译的占位和内部接口。各任务只替换自己的占位。负责人在每批结束时检查接口、运行 `cargo build -p logging` 和该批新增测试。端口测试先用注入的时钟、写入失败和暂停场景，装配测试再连接真实 SQLite 与文件。

## 4. 任务与验证映射

| 任务 | 文件与实施范围 | 验证证据 |
|---|---|---|
| T1 契约与脚手架 | 更新 `Cargo.toml`、`src/logging.rs` 和 `src/contracts.rs`。固定再导出、私有数据结构、维护报告、`FlushOutcome` 和 `RunExit`。预置 T2–T10 的模块文件。核对 bundled SQLite 版本和桌面平台。 | 下游临时 crate 能通过 `logging` 使用宏与 span。 `cargo metadata --locked --format-version 1 --no-deps` 显示没有内部依赖。 `SELECT sqlite_version()` 确认使用含 WAL-reset 修复的 SQLite。 |
| T2 脱敏 | `src/redact.rs` 产出有界的脱敏表示，提供 `Secret` 的安全格式化。先筛选字段与日志来源再格式化，限制字符串和容器规模。 | 合成标记覆盖字段名、值、span、结构化嵌套值、URL 和第三方原始消息，且可查询的安全字段仍保留。 |
| T3 实时环 | `src/live.rs` 存储有界脱敏记录，为每个订阅者保留独立游标与落后计数。 | 慢、快两个订阅者同时读取，各自计数准确；超时退出，未落库的实时记录没有数据库行 ID。 |
| T4 SQLite | `src/database.rs` 负责 WAL、建库、查询与分页、运行记录、过期清理和按实际 DB / WAL 字节触发的容量维护。清理采用有界批次，测量前后字节，保存报告；分类 SQLite 错误，隔离仅在明确损坏且取得排他权限后执行。 | 注入时钟查过期边界，验证 WAL 单独越线、长读事务下部分回收、释放后再回收、同机双进程、未知版本保留和损坏库带伴随文件被完整隔离。 |
| T5 回退文件 | `src/fallback.rs` 实现有界文本写入。仅接受脱敏记录，单独限制回退文件，报告回退失败。 | 临时目录下验证大小限制、写权限变化和设备写失败，确保失败时计数并报告，无明文标记。 |
| T6 写线程 | `src/writer.rs` 维护两路有界队列、丢弃汇总、批量提交、维护定时、心跳和 flush 确认。用单独的控制路径建立跨队列的 flush 屏障，状态可从内存读取。 | 分别灌满两路、延迟批次提交、从失败恢复、模拟 fallback 与控制超时。核对 `Written`、`Degraded`、`TimedOut` 与重复 flush 的精确定义，不用固定睡眠替代故障同步。 |
| T7 诊断导出 | `src/diagnostics.rs` 只使用已清洗的日志与固定结构的运行、系统、panic 信息，独占新建目录。 | 按范围导出，预建同名项和符号链接验证不覆盖或跟随；模拟写入中途失败，只清理本次创建的未完成文件。逐项检查合成隐私标记。 |
| T8 日志采集层 | `src/layer.rs` 接入过滤与字段提取，将同一安全记录交给实时环和队列。开发 stderr 仅由后台写入。 | 事件、span 与第三方 `log` 采集，运行中调整过滤；并发和慢盘下测量生产调用时延及内存，无队列容量等待或前台文件 IO。 |
| T9 panic | `src/crash.rs` 安装只置无锁标志的 hook。提供后台生成白名单报告的函数，不接触原始 payload、回溯、近期日志或默认打印路径。 | 在独立子进程持有队列、实时环或输出锁时触发 panic，由父进程期限检查无死锁。检查可观测 panic 的报告字段，并验证写线程停止时允许没有报告。 |
| T10 装配与验收 | `src/handle.rs` 装配公共 `init`、`LogHandle` 和 `LogGuard`，将维护、计数、降级和恢复证据同步给调用方。集成场景放 `tests/logging.rs`，合成夹具按需放 `tests/fixtures/`。 | 测试全局订阅器与桥接冲突、干净退出、心跳超时后续期、写线程终止、强杀、正常关闭期间 flush 期限和数据落点。对照模块验收表完成三平台检查。 |

## 5. 自诊断与本地化

内部错误通过安全状态与维护报告公开。写线程直接生成丢弃汇总与固定降级提示，panic hook 不发日志。用户界面文案由 `ui` 根据稳定状态生成。

| 来源 | 键 | en | zh-CN |
|---|---|---|---|
| `LogError::Directory` | `log.error.directory` | Cannot access the log folder. | 无法访问日志目录。 |
| `LogError::Database` | `log.error.database` | The log database is unavailable. | 日志数据库不可用。 |
| `LogError::Corrupt` | `log.error.corrupt` | The log database is damaged. | 日志数据库已损坏。 |
| `LogError::InvalidFilter` | `log.error.invalid_filter` | The log filter is not valid. | 日志过滤规则无效。 |
| `LogError::InvalidRetention` | `log.error.invalid_retention` | Retention must be between 1 and 90 days. | 保留天数必须在 1 到 90 之间。 |
| `LogError::InvalidSizeThreshold` | `log.error.invalid_size_threshold` | The log size threshold is not valid. | 日志容量阈值无效。 |
| `LogError::Export` | `log.error.export` | Exporting diagnostics failed. | 导出诊断信息失败。 |
| `LogError::Worker` | `log.error.worker` | The logging worker is unavailable. | 日志写入线程不可用。 |
| `LogError::AlreadyInitialized` | `log.error.already_initialized` | Logging was already initialized. | 日志已初始化。 |
| 存储降级或 `FlushOutcome::Degraded` | `log.status.degraded` | Some logs could not be saved to the database. | 部分日志未能写入数据库。 |
| `FlushOutcome::TimedOut` | `log.status.flush_timed_out` | The log writer did not respond in time. | 日志写入线程未及时响应。 |
| `RunExit::PanicObserved` | `log.previous_run.panic_observed` | An application error was recorded during the previous run. | 上次运行期间记录到应用异常。 |
| `RunExit::SuspectedAbnormal` | `log.previous_run.suspected_abnormal` | The previous run may have ended unexpectedly. | 上次运行可能异常退出。 |
| 导出成功 | `log.export.done` | Diagnostics exported. | 诊断信息已导出。 |

## 6. 最终验收与已知缺口

将契约与 `contracts.rs` 逐项比对，将模块验收项映射到 T1–T10 的实际命令与用例。通过门槛包括以下命令以及 [模块规格](../modules/logging.md#验收与测试) 中的平台、性能、异常与隐私场景。

```sh
cargo build -p logging
cargo fmt --check
cargo clippy -p logging --all-targets -- --deny warnings
cargo test -p logging
cargo metadata --locked --format-version 1 --no-deps
```

冻结前需验证短读事务与维护回收、多进程恢复权限、队列饱和的延迟、丢失计数、持锁 panic 与三平台日志目录权限。诊断导出采用有界批次，需要按实测明确是否提供取消和进度。表中的命令通过后填写实际测试结果，测试数以运行结果为准。
