# logging 任务拆解

> 状态：契约验证路线。T1–T10 暂不派工。项目所有者确认并冻结 [logging 契约](../modules/logging.md) 后，按 [施工单规范](AGENTS.md) 编写可执行任务。

## 1. 概述

`logging` 在 P0 交付脱敏采集、SQLite 写入、查询、回退和诊断支持。当前 crate 只有占位，接口、平台行为和性能均待验证。T1–T10 用于规划交付范围和验证覆盖。

## 2. 实现与验证顺序

1. 读 [模块规格](../modules/logging.md) 和 [施工单规范](AGENTS.md)。用 `git show master:apps/desktop/src/bootstrap.ts` 核对日志先于桌面入口加载，保留此顺序和原位的旧 `app.log`。用 `git show master:apps/server/src/utils/media/debug.ts` 阅读 `runProviderSource`，延续有界采集与脱敏原则。新版日志的采集字段和格式由模块契约定义。
2. 在临时工程或独立 worktree 验证契约草案。记录准确签名、落盘格式、实际 SQLite 版本、失败行为，以及各平台的原型测试和性能结果。项目所有者据此冻结契约后，将已验证的代码、完整接口、步骤和实际命令输出写入施工单。应用接入后的行为和 GPUI 性能在 §6 单独验收。
3. 实现时各任务只改所列文件，T1 统一引入模块规格已批准的依赖并更新 `Cargo.lock`。代码无注释，禁止 `unwrap`、`panic!` 和 `unsafe`，测试中的显式 panic 按仓库测试规则处理。只用 debug 构建，测试使用合成数据和临时目录。真实全局订阅器、`log` 桥接和 panic hook 在独立子进程验证。

## 3. 文件归属与并行批次

| 批次 | 任务 | 前置 |
|---|---|---|
| 0 | T1 契约与脚手架 | 契约冻结，施工单验证完成 |
| 1 | T2 脱敏、T3 实时环、T4 SQLite、T5 回退、T9 panic | T1 提供脱敏记录接口、运行证据和报告格式 |
| 2 | T6 写线程、T7 诊断导出 | T6 等 T4、T5、T9，负责轮询 panic 标志并持久化证据。T7 等 T4、T9，读取安全记录和匹配的 panic 报告 |
| 3 | T8 采集层 | T2、T3、T6 |
| 4 | T10 装配验收 | T1 到 T9 |

下表路径相对于 `crates/logging/`，标明「仓库根」的路径除外。T1 一次性声明模块并预置能编译的占位，固定任务之间使用的内部接口。各任务只改自己负责的文件。T2–T9 在对应源码中添加可独立运行的测试，通过注入的时钟、暂停点和故障源验证模块行为。T10 独占跨组件测试文件，连接真实组件并执行最终验收。模块负责人合并每批结果，检查接口并运行 `cargo build -p logging` 和该批新增测试。编写施工单时按仓库根列出每项任务的完整路径和具体测试名。

事件和 span 经 T8 过滤，再由 T2 生成有界脱敏记录。T8 将同一安全记录交给 T3 实时环和 T6 分级队列。T6 经 T4 提交 SQLite，失败时由 T5 写回退文件，并在后台处理 T9 的 panic 证据。T7 通过短读事务和白名单报告导出诊断包。`logging` 无外部业务端口，T10 向 `app` 提供装配接口。

## 4. 任务与验证映射

| 任务 | 文件与实施范围 | 验证证据 |
|---|---|---|
| T1 契约与脚手架 | 更新 `Cargo.toml`、`src/logging.rs`、`src/contracts.rs` 及仓库根 `Cargo.lock`。固定公共 API 和任务间共享的内部接口，预置下表 `src/` 文件。 | 下游临时 crate 只依赖 `logging` 即可使用再导出的宏、span 和 `Instrument`。用 §6 的命令核对依赖，在实际链接的连接上执行 `SELECT sqlite_version()`，按模块规格核对三平台的 WAL-reset 修复。 |
| T2 脱敏 | `src/redact.rs` 产出有界的脱敏表示，提供 `Secret` 的安全格式化。先筛选来源及允许的字段，再格式化；第三方消息使用固定文案和安全元数据。 | 合成标记覆盖字段名、值、span、结构化嵌套值、URL 和第三方原始消息。另验证超长或深层输入受限，安全状态和 ID 得以保留。 |
| T3 实时环 | `src/live.rs` 存储有界脱敏记录，为每个订阅者保留独立游标与落后计数。 | 慢、快两个订阅者同时读取，各自计数准确；超时退出，未落库的实时记录没有数据库行 ID。 |
| T4 SQLite | `src/database.rs` 负责 WAL、建库、参数绑定查询与分页、运行记录、过期清理和按 DB / WAL 实测容量触发的维护。清理采用有界批次并记录前后字节。仅在 SQLite 确认损坏、停止访问原库且取得跨进程排他恢复权限后隔离。隔离未完整成功时停止重建。 | 验证筛选和游标翻页、7 天过期边界、仅 WAL 使总量越线、长读事务阻碍回收时停止盲目删行、释放读事务后再回收。两进程覆盖查询、写入和维护。分别验证锁争用、权限、写失败及未来版本保留原库，明确损坏时整组隔离主库及伴随文件。隔离中途注入失败，确认保留恢复材料、报告类型化原因且未建新库。 |
| T5 回退文件 | `src/fallback.rs` 实现有界文本写入。仅接受脱敏记录，单独限制回退文件，报告回退失败。 | 临时目录下验证大小限制、写权限变化和设备写失败，确保失败时计数并报告，无明文标记。 |
| T6 写线程 | `src/writer.rs` 维护两路有界队列、公平批量提交、丢弃汇总、维护调度、心跳和 panic 证据持久化。独立控制路径为两路队列及在途事务建立 flush 屏障。由内存提供状态快照。仅在后台写开发 stderr 和回退失败时的固定提示。 | 用可控暂停灌满队列，验证高优先级的独立容量、按级别计数、恢复汇总和屏障范围。覆盖启动与小时维护。屏障成功确认时，全部提交且无已知损失应返回 `Written`，范围含回退、写入失败或丢弃应返回 `Degraded`。另验证 worker 不可用时返回 `Degraded`。持续提交屏障之后的记录时，屏障仍应在期限内确认。分别阻塞屏障建立和确认以验证同一总期限下的 `TimedOut`，随后检查在途写入可继续。重复 flush 保留本次运行累计丢弃。 |
| T7 诊断导出 | `src/diagnostics.rs` 通过有界批次读取已脱敏日志与白名单运行、系统信息，只读取本模块生成且非符号链接的匹配 panic 报告。独占新建诊断目录。 | 分别按起始时间和运行 ID 导出，核对包 v1 的文件清单与记录范围。预建同名目标目录或符号链接，验证返回 `LogError::Export` 且目标保持原样。将匹配的源报告替换为符号链接，验证未读入链接目标。注入写入中途失败，验证返回 `LogError::Export` 且只清理本次创建的未完成文件。逐项查找合成隐私标记。 |
| T8 日志采集层 | `src/layer.rs` 接入过滤与字段提取，将同一安全记录交给实时环和队列。 | 使用局部订阅器验证事件、span 与动态过滤。并发和慢盘下测量生产调用时延与内存，检查生产端不等待队列容量、不做文件 IO。 |
| T9 panic | `src/crash.rs` 实现只置无锁标志且不转发默认输出的 hook。提供供 T6 在后台生成白名单报告的函数。 | 独立验证观测标志和报告字段。真实 hook 的进程级验证归 T10。 |
| T10 装配与验收 | `src/handle.rs` 装配 `init`、`LogHandle` 和 `LogGuard`，注册全局订阅器、`log` 桥接与 panic hook。集成场景放 `tests/logging.rs`，合成夹具按需放 `tests/fixtures/`。 | 在独立子进程验证第三方 `log` 采集、重复初始化及全局订阅器冲突。桥接冲突时返回可见的部分降级，`tracing` 仍可写库。验证非法设置保留旧值。分别持有真实队列、实时环或输出锁触发 panic，由父进程检查退出期限与 payload 未输出。覆盖四种 `RunExit`、心跳续期、正常关闭优先于 panic 证据，以及强杀或写线程终止时可能缺失证据。验证 flush 总期限和 guard 至多等待 3 秒。按 §6 执行端到端验收。 |

## 5. 自诊断与本地化

模块自身的故障通过类型化错误、状态和维护报告提供给 `app`。T6 在恢复写入后直接生成 `WARN` 丢弃汇总，字段使用 `run_id` 和各级别丢弃数。回退写入也失败时由 T6 尽力输出固定的 stderr 提示。旧版的对应提示键为 `桌面日志写入失败：`，见 `resources/i18n/`。新版提示省略底层错误文本。

下表是待冻结的 UI 文案映射。`logging` 经 `app` 提供类型化错误和状态，由 `ui` 负责文案。编写 `ui` 施工单时登记这些键与文案，按冻结后的降级原因呈现存储与桥接故障。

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
| 存储降级 | `log.status.storage_degraded` | The log database is unavailable. New logs use a fallback file when possible. | 日志数据库不可用，新日志会尝试写入回退文件。 |
| `log` 桥接注册冲突 | `log.status.bridge_degraded` | Some third-party logs cannot be captured. | 部分第三方日志无法采集。 |
| `FlushOutcome::Degraded` | `log.status.flush_degraded` | The log writer could not confirm that all logs reached the database. | 日志写入线程无法确认所有日志均已写入数据库。 |
| `FlushOutcome::TimedOut` | `log.status.flush_timed_out` | The log writer did not respond in time. | 日志写入线程未及时响应。 |
| `RunExit::PanicObserved` | `log.previous_run.panic_observed` | An application error was recorded during the previous run. | 上次运行期间记录到应用异常。 |
| `RunExit::SuspectedAbnormal` | `log.previous_run.suspected_abnormal` | The previous run may have ended unexpectedly. | 上次运行可能异常退出。 |
| 导出成功 | `log.export.done` | Diagnostics exported. | 诊断信息已导出。 |

## 6. 最终验收

执行下列命令，全部须退出成功，Clippy 须无警告。用元数据定位 `logging` 的包，逐项检查其 `dependencies`，包括重命名、目标平台限定、构建和测试依赖，确认没有指向工作区成员的路径。测试数与平台结果按实际执行记录。

```sh
cargo build -p logging
cargo fmt --check
cargo clippy -p logging --all-targets -- --deny warnings
cargo test -p logging
cargo metadata --locked --format-version 1 --no-deps
```

| 验收 | 负责范围与通过条件 |
|---|---|
| 契约与兼容 | T1、T10 核对 `contracts.rs`、公共再导出、错误与数据格式。使用合成旧 `app.log` 验证日志初始化和维护均保留原文件。 |
| 隐私 | T10 把合成密钥、路径、正文和 panic payload 注入对应入口，逐一检查 SQLite、WAL、实时环、stderr、回退和导出均无原始标记，同时确认安全字段仍可查询。 |
| 存储与恢复 | T3–T7、T9、T10 对照 §4 记录测试、输入和结果。T10 用公共 API 验证启动、周期和手动维护更新最近完成的报告，部分回收仍返回报告，无法向 worker 提交时返回 `LogError::Worker`。分别记录进程崩溃与设备断电的验证条件和结果，按 `synchronous=NORMAL` 的语义判断持久性。 |
| 平台 | T10 在 macOS、Windows、Linux 上分别验证日志目录与文件权限、文件被占用、WAL 并发、回退失效时的 stderr 提示及关闭期限。 |
| 性能 | T8、T10 测量关闭采集、正常高频、队列饱和和慢盘四种场景的生产调用延迟与队列峰值，记录测试环境和输入规模。`app`/`ui` 装配后在同机按迁移计划补测 GPUI 输入延迟。 |
| 应用装配 | `app`/`ui` 接入后验证日志初始化先于 GPUI，初始化失败时应用仍可启动。查询、导出、读取上次运行、等待订阅、维护、flush 和 guard 清理均在后台，正常关闭时日志最后停止。验证 UI 区分存储降级、桥接降级、超时、已观察的 panic 与疑似异常。 |

最终施工单将以上项目与 [模块验收表](../modules/logging.md#验收与测试) 逐项映射到实际命令、用例和结果。应用装配与 GPUI 指标由对应模块记录。

## 7. 待定问题与已知缺口

冻结前验证短读事务与维护回收、跨进程排他恢复、队列饱和时延和丢失计数、持锁 panic，以及三平台目录权限。用接近容量阈值的数据测量诊断导出的耗时和峰值内存，由项目所有者确认是否需要取消和进度。日志目录、项目标识与关键词查询的待定决策见 [模块规格](../modules/logging.md#待定问题)。
