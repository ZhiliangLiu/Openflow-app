# providers 施工单

## 1. 概览

实现文本与媒体供应商的协议边界。以三协议文本流供 `agent` 消费，以检查点和媒体适配端口供 `app` 装配。请求、错误和数据格式以 [providers 规格](../modules/providers.md) 为准。

## 2. 实现约定

- 在独立 worktree 执行。只修改各任务列出的文件。实现与接口代码均不写注释，测试以外避免 `unwrap`、`panic!` 和 `unsafe`。
- 只使用通过 T1 验证并已登记在模块规格的依赖。由 T2 唯一修改清单和根锁文件。使用既有的 `types` 任务事件、`logging::Secret` 与结构化日志。媒体文件和检查点通过 `app` 经 `workspace` 保存。
- 固定 master 提交和样本来源。测试服务器只在测试进程回环地址监听。真实供应商响应先脱敏，测试不发送真实请求。
- 使用 [Rust 约定](../../../crates/AGENTS.md)，最终按 code-review-skill 复核并执行第 7 节。

## 3. 依赖图与并行顺序

| 波次 | 任务 | 前置及所有权 |
|---|---|---|
| 1 | T1 协议验证与供应商盘点 | 文本和媒体盘点可并行，由 `providers` 所有者统一记录结果。 |
| 2 | T2 契约与 crate 装配 | T1 文本候选验证完成。T2 单独负责共享接口、清单和锁文件。 |
| 3 | T3 文本、T4 媒体、T5 模板与内置适配器 | T2 完成后按各自文件并行；T5 的内置适配器以 T1 盘点为输入，模板按规格推进。 |
| 4 | T6 独立验收 | T3–T5 完成。由 `providers` 所有者合并并完成发布检查。 |

`agent` 在文本契约稳定后可用脚本化模型流实现测试，真实接入由 [app 集成验收](app.md#9-供应商与-agent-装配) 执行。`providers` 使用内存检查点和假插件端口独立验收。

## 4. 文件

| 路径 | 职责 |
|---|---|
| `crates/providers/Cargo.toml`、`Cargo.lock` | 声明并锁定验证后的依赖 |
| `crates/providers/src/providers.rs`、`src/contracts.rs` | crate 根、模块声明和规格的公共 API |
| `crates/providers/src/text.rs`、`src/text_config.rs` | 文本请求流、模型列表和旧配置兼容 |
| `crates/providers/src/model_catalog.json` | 随版本发布的文本模型能力数据 |
| `crates/providers/src/media.rs`、`src/checkpoint.rs` | 媒体流程、注册表、检查点与恢复决策 |
| `crates/providers/src/template.rs`、`src/builtin.rs` | 声明式模板解析与媒体适配、盘点后的内置适配 |
| `crates/providers/tests/{text_protocols,text_config,media_recovery,media_adapters}.rs` | HTTP 回放、旧配置兼容、故障注入与适配器一致性 |
| `crates/providers/tests/fixtures/` | 脱敏回放、配置与模板输入 |

表中 `src/` 缩写均指 `crates/providers/src/`。

## 5. 数据流

```text
TextRequest → TextClient → 三协议 → TextEvent → agent
MediaRequest → MediaClient → 适配器提交与查询 → TaskEvent → app
                       ↕
             TaskCheckpointSink ← app → workspace
```

## 6. 任务

### T1 验证协议候选并盘点媒体供应商

- **目的**　把协议适配和首批供货范围建立在旧行为及可复现样本上。
- **前置**　读取 `master:apps/server/src/utils/ai/provider.ts` 的 `providerSchema`、`getProviderBaseUrl`、`getModelReasoning` 和 `getModelLimits`，以及 `models.ts` 的 `fetchProviderModels`，保留地址规范化、分页、推理档位与能力优先级。读取 `master:apps/server/src/utils/media/provider.ts` 的 `listMediaProviders`、`getMediaProvider` 和 `loadMediaProviderSource`，保留媒体配置与模型清单行为。
- **文件**　更新 `docs/migration/modules/providers.md` 的依赖与验收记录。创建 `crates/providers/tests/fixtures/openai-completions.sse`、`openai-responses.sse`、`anthropic-messages.sse`、`legacy-providers.json` 和同目录 `README.md`，说明来源、脱敏规则及捕获命令。
- **接口**　以 `TextClient::stream` 与 `list_models` 的公开契约为验证入口。
- **步骤**　用隔离原型按模块规格的候选顺序验证三协议。提交脱敏夹具与逐协议验证结果。由项目所有者提供实际使用的媒体供应商 ID 与所需能力。逐项记录同步还是异步、是否能查旧任务、支持的三类生成和只读能力，以及对应的模板、Rust 或 Wasm 方案。
- **注意事项**　仓库的旧版运行目录读取行为仅能证明媒体脚本的安装方式。供应商清单由盘点结果决定。移除样本中的实际凭据、授权头、签名 URL、用户正文与本地路径。
- **测试与完成条件**　记录候选用于请求形状与完整流回放的实际命令和结果，覆盖取消与交错工具分片。内置适配器列表经项目所有者确认后进入 T5。验收输出只记录能力与结果。

### T2 固定接口与日志、错误约定

- **目的**　为并行实现和调用方提供同一份类型与文件边界。
- **前置**　T1 的候选结果和模块规格的公开契约。同步 `agent` 所需的 `TextEvent` 与 `app` 所需的 `TaskCheckpointSink`。
- **文件**　修改 `crates/providers/src/contracts.rs`、`src/providers.rs`、`crates/providers/Cargo.toml` 与根 `Cargo.lock`。登记 T3–T5 的私有模块并建立可编译的模块文件。
- **接口**　按[公开契约](../modules/providers.md#对外提供)定义请求、事件、媒体结果、错误与端口。客户端行为由对应任务补齐。
- **步骤**　完成公共数据重导出、稳定错误和 `AppError` 转换，再锁定通过 T1 的实现依赖。应用事件保持共享任务终态，`providers` 的错误作为 `AppError` 原因保留。
- **注意事项**　`dyn` 端口使用 `BoxFuture`。错误和阶段的本地化交付见[事件与错误](../modules/providers.md#事件与错误)。该任务仅定义类型，不发业务日志。
- **测试与完成条件**　`cargo build -p providers --locked`、`cargo metadata --locked --no-deps --format-version 1` 通过。依赖图保留 `agent → providers`。

### T3 实现文本流与模型目录

- **目的**　保留旧供应商设置，并向 Agent 提供能跨协议重放的模型事件。
- **前置**　T2 契约和 T1 的回放夹具。核对 `master:apps/server/src/utils/ai/modelContextLimits.ts` 的 `findModelContextLimits`、`requestFiles.ts` 的请求预算逻辑，以及 T1 的旧配置相关符号。
- **文件**　修改 `crates/providers/src/text.rs`、`src/text_config.rs`，创建 `crates/providers/src/model_catalog.json`、`crates/providers/tests/text_protocols.rs`、`tests/text_config.rs`，使用 T1 的夹具。
- **接口**　实现 `TextClient::{new,stream,list_models}`、`model_limits`、`model_reasoning`。文本流逐项使用 `Result<TextEvent, ProviderError>`。
- **步骤**　解析旧配置和静态模型目录。规范化请求和媒体大小预算。按三协议关联分片与调用 ID，只有合法完整的工具参数对象产生完成事件。输出回传所需的协议签名或加密推理数据，按原供应商和协议限定回传。完成模型发现、游标和全程取消。
- **注意事项**　模型列表请求遵循旧认证与分页规则。落地请求跨度和安全的错误码，增量日志最多 `trace`。UI 键直接使用 `error.providers.<code>`。
- **测试与完成条件**　`cargo test -p providers --locked --test text_protocols --test text_config` 通过。以快照比较完整事件、用量、结束原因和下一轮所需的推理回传信息。断言交错、多字节分片、非法或截断流、图片预算和取消，覆盖未知设置字段往返。

### T4 实现媒体生成与检查点

- **目的**　将提交边界、远端 ID 与最终结果纳入同一任务，避免未知状态造成重复付费。
- **前置**　T2 媒体契约。读取 `master:apps/server/src/utils/media/generation.ts` 的 `generateMedia`、`isMediaNotSubmitted`、`MediaGenerationCheckpoint`，以及 `master:packages/providers/index.ts` 的 `getQuoteTotal`、`getVideoRatios`。
- **文件**　修改 `crates/providers/src/media.rs`、`src/checkpoint.rs`，创建 `crates/providers/tests/media_recovery.rs` 与 `tests/fixtures/legacy-media-checkpoint.json`。
- **接口**　实现 `MediaClient::{new,generate,resume,price,balance,check_for_updates}` 与 `ProviderRegistry` 的共用注册。使用 `TaskCheckpointSink::save`、`MediaSubmission`、`MediaPoll`、`MediaCheckpoint`。
- **步骤**　绑定每次运行的 `TaskId` 和适配来源，由宿主在读取检查点前确认持有工作区的独占编辑租约，并取得该任务的进程内执行权。先持久保存提交意图，取得远端 ID 后等待检查点保存再查任务。恢复只提交尚缺的产物，并保留原始索引。使用宿主传入的已验证索引，依次处理检查点资源下载、远端查询及受约束的同键重放。绝不在适配器中生成本地文件引用。对旧字段及结果未知启用规格约定。校验适配器结果、下载限额和报价总额语义。
- **注意事项**　发送后超时、本地取消等待、5xx 和收到接单后写入失败都可能仍有远端操作。流的唯一终态与应用最终发布状态分离。使用 `task_id` span 记录提交和恢复；为提交、轮询和下载发稳定阶段码。
- **测试与完成条件**　`cargo test -p providers --locked --test media_recovery` 通过。统计假适配器提交、查询次数。测试发送前和接单后写失败、5xx、远端接单后超时、取消竞争、重启、连接变更、有无有效幂等资格、旧检查点及部分产物顺序。向恢复传入未验证产物时，不跳过下载，也不对本地路径进行读写。用旧报价样本验证总额与单价、区间的差异。

### T5 实现媒体适配来源

- **目的**　让内置 Rust、声明式模板和 Wasm 走同一个恢复边界。
- **前置**　T2 适配契约及 T1 供应商清单。T2 在三个模块文件间固定注册与分派所需的内部接口。读取 `master:packages/providers/types.d.ts` 的 `ProviderDefinition`、`ProviderTaskData` 与 `ProviderPriceRequest`，保留模型能力、恢复数据和报价输入语义。
- **文件**　修改 `crates/providers/src/template.rs`、`src/builtin.rs`，创建 `crates/providers/tests/media_adapters.rs`、`tests/fixtures/media-template-sync.json`、`tests/fixtures/media-template-poll.json`。
- **接口**　实现内置 Rust 与模板的来源解析及验证。共用注册方法由 T4 根据其返回的适配器注册，插件由 `MediaProviderPlugin` 提供。Wasm 使用 `MediaProviderPlugin` fake。
- **步骤**　完整校验模板后注册。实现 JSON 字段映射、同步结果、异步远端 ID 与状态映射。由各入选内置适配器确认恢复兼容及幂等资格。用假插件适配器验证真实装配所需的契约。
- **注意事项**　模板没有脚本和动态目的地。未知状态保留可查询证据，模板摘要变化阻止按新定义查询旧任务。映射错误使用 `invalid_config` 或 `bad_response`，适配器日志复用 T4 的 span。
- **测试与完成条件**　`cargo test -p providers --locked --test media_adapters` 通过。同步和轮询夹具断言请求、结果序号和提交次数。测试矩阵按内置 Rust、Wasm fake、同步模板及轮询模板分别断言列出的能力确实可用，并验证未声明能力的调用结果。覆盖错误类型、重复 ID、认证经宿主注入、查询重定向拒绝以及旧记录无匹配适配器。

### T6 复核与交接

- **目的**　验证实现与契约一致，供 `agent` 与 `app` 使用。
- **前置**　T3–T5 通过独立测试。
- **文件**　更新 `docs/migration/modules/providers.md` 的验收点和有证据的未通过项。
- **接口**　比较 `src/contracts.rs` 与规格，并核对调用方导入和动态端口。
- **步骤**　运行 code-review-skill，核对凭据清洗、SSE 完成边界、取消、检查点恢复和依赖。以同一套夹具记录文本首事件延迟、下载峰值内存和取消收尾。无界面应用验证按 `app` 施工单执行。
- **测试与完成条件**　运行第 7 节，记录测试平台和需要专项验证的供应商。交付稳定错误码和阶段码供 UI 批次本地化。

## 7. 最终验收

```sh
cargo fmt --check
cargo build -p providers --locked
cargo clippy -p providers --locked --all-targets -- --deny warnings
cargo test -p providers --locked
cargo metadata --locked --no-deps --format-version 1
git diff --check
```

命令均退出 0。验收以模块规格和已确认供应商清单为准。协议回放及配置测试证明旧版规则，恢复及模板测试证明取消、失败、进度和唯一终态。元数据证明 crate 只依赖已登记的内部模块，真实业务装配留给 `app`。

## 8. 待定问题和已知缺口

- 首批内置适配器以实际盘点结果为准。原型、脱敏供应商回放、真实供应商手动联调及三平台验证均须在实现验收阶段执行并记录。
