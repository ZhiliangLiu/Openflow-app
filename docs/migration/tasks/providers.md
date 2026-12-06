# providers 施工单

## 1. 概览

实现文本与媒体供应商的协议边界：三协议文本流供 `agent` 消费，媒体任务、检查点与适配端口供 `app` 装配。公开契约以 [providers 规格](../modules/providers.md) 和 `crates/providers/src/contracts.rs` 为准。

## 2. 实现约定

- 在独立 worktree 执行。只修改本施工单列出的文件。
- 实现与接口代码不写注释，测试以外避免 `unwrap`、`panic!` 和 `unsafe`。
- 只使用已登记在模块规格的依赖；由 T2 修改清单和根锁文件。
- 使用既有的 `types` 任务事件、`logging::Secret` 与结构化日志。媒体产物和检查点由 `app` 经 `workspace` 保存。
- 测试服务器只在回环地址监听；不发送真实供应商请求；夹具不含密钥。
- 使用 [Rust 约定](../../../crates/AGENTS.md)，最终按 code-review-skill 复核并执行第 7 节。

## 3. 依赖图与并行顺序

| 波次 | 任务 | 前置与所有权 |
|---|---|---|
| 1 | T1 协议样本与模型目录 | 可与 T2 并行；只创建目录数据和测试夹具。 |
| 2 | T2 契约与 crate 装配 | 依赖规格；单独负责 `contracts.rs`、模块声明、`Cargo.toml` 和根 `Cargo.lock`。 |
| 3 | T3 文本、T4 媒体流程、T5 适配来源 | T2 后按文件并行；T5 使用 T2 固定的 `MediaProviderPlugin` 端口。 |
| 4 | T6 独立验收 | T3–T5 完成；由 `providers` 所有者合并并执行发布检查。 |

`agent` 在文本契约稳定后可用脚本化模型流实现测试；真实接入由 `app` 集成验收。Colab Wasm 组件不在本批，留给 `plugins`/`app`，本 crate 只用 fake 端口验收。

## 4. 文件

| 路径 | 职责 |
|---|---|
| `crates/providers/Cargo.toml`、`Cargo.lock` | 依赖与锁文件 |
| `crates/providers/src/providers.rs` | crate 根与模块声明 |
| `crates/providers/src/contracts.rs` | 公共 API、错误、媒体端口与稳定码 |
| `crates/providers/src/text.rs` | 三协议请求、SSE 流、工具分片、模型列表 |
| `crates/providers/src/text_config.rs` | 旧配置规则、模型上限与推理档位 |
| `crates/providers/src/model_catalog.json` | 从 pi-ai 0.85.1 提取的文本模型能力 |
| `crates/providers/src/model_limits.json` | 旧版上下文与输出上限表 |
| `crates/providers/THIRD_PARTY_NOTICES.md` | 目录数据来源与许可证 |
| `crates/providers/src/media.rs` | 媒体流程、下载、取消、进度与终态 |
| `crates/providers/src/template.rs` | 声明式模板解析、映射、轮询与只读操作 |
| `crates/providers/src/builtin.rs` | `volcengine` Seedream/Seedance 适配器 |
| `crates/providers/tests/{text_protocols,text_config,media_recovery,media_adapters}.rs` | 协议、配置、恢复和适配器验收 |

表中 `src/` 缩写均指 `crates/providers/src/`。

## 5. 数据流

```text
TextRequest → TextClient → 三协议 → TextEvent → agent
MediaRequest → MediaClient → 适配器提交与查询 → TaskEvent → app
                       ↕
             TaskCheckpointSink ← app → workspace
```

## 6. 任务

### T1 协议样本与模型目录

- **目的**　把三协议事件映射和模型能力判断建立在可复现样本上。
- **前置**　读取 `master:apps/server/src/utils/ai/provider.ts`、`modelContextLimits.ts`、`models.ts`，以及 `master:apps/server/src/lib/modelReasoning.ts`。读取 `@earendil-works/pi-ai@0.85.1` 的 `dist/providers/data/*.json`。
- **文件**　创建 `src/model_catalog.json`、`src/model_limits.json`、`THIRD_PARTY_NOTICES.md`；测试夹具直接内联在 `tests/text_protocols.rs`。
- **接口**　以 `TextClient::stream`、`list_models`、`model_limits`、`model_reasoning` 为验证入口。
- **步骤**　按官方文档构造 OpenAI Chat、OpenAI Responses、Anthropic 的脱敏 SSE；覆盖文本、思考、交错工具分片、并行调用、用量、结束原因、错误与取消。从 pi-ai 0.85.1 提取 `id`、`provider`、`api`、`reasoning`、`contextWindow`、`maxTokens`、`thinkingLevelMap`、`thinkingFormat` 与 `compat` 中的推理字段。从旧版上限表提取完整 ID 与上限，保留规范化、后缀、日期别名和蒸馏名排除规则。
- **注意事项**　不把真实密钥、签名 URL、提示词或回复写入夹具。目录数据只保留本模块使用的字段；记录来源与 MIT 许可证。
- **日志与本地化**　无日志、无 i18n；本任务只产出静态数据和夹具。
- **测试与完成条件**　`cargo test -p providers --test text_protocols --test text_config` 通过；`jq empty src/model_catalog.json src/model_limits.json` 通过。

### T2 固定接口与 crate 装配

- **目的**　为并行实现和调用方提供同一份类型、错误与文件边界。
- **前置**　T1 的协议与目录结论；模块规格的公开契约。
- **文件**　修改 `src/contracts.rs`、`src/providers.rs`、`crates/providers/Cargo.toml`、根 `Cargo.lock`；建立 `src/{text,text_config,media,template,builtin}.rs` 可编译桩。
- **接口**　按模块规格定义 `TextClient`、`ProviderConfig`、`ModelConfig`、`TextRequest`、`TextEvent`、`MediaClient`、`MediaProviderPlugin`、`TaskCheckpointSink`、`MediaCheckpoint`、`ProviderError` 与 `AppError` 转换。`MediaProviderPlugin` 包含 `descriptor`、`adapter_identity`、`generate`、`resume`、`cancel`、`price`、`balance`。
- **步骤**　锁定 `reqwest`（rustls、stream）、`eventsource-stream`、`futures`、`tokio`、`async-stream`、`url`、`sha2`、`base64`、`regex`、`unicode-normalization`、`serde`、`serde_json`、`thiserror`；测试依赖 `wiremock`。实现稳定错误码、`ProviderError -> AppError` 的参数映射、阶段码 `providers.submitting/polling/downloading`。`ProviderRegistry` 按 ID 拒绝重复注册。
- **注意事项**　阶段码必须恰好两段；公开数据结构 `#[non_exhaustive]`；`MediaType` 不使用 `Kind` 后缀；`CancellationToken` 从 `types` 重导出。
- **日志与本地化**　无业务日志；错误码与阶段码供 `ui` 映射，键形如 `error.providers.*`。
- **测试与完成条件**　`cargo build -p providers` 生成锁文件后，`cargo build -p providers --locked` 与 `cargo metadata --locked --no-deps --format-version 1` 通过。

### T3 文本流与模型目录

- **目的**　保留旧供应商配置，向 Agent 提供跨协议一致的文本事件。
- **前置**　T2；T1 的三协议样本与目录数据。
- **文件**　修改 `src/text.rs`、`src/text_config.rs`；创建 `tests/text_protocols.rs`、`tests/text_config.rs`。
- **接口**　实现 `TextClient::{new,stream,list_models}`、`model_limits`、`model_reasoning`、`quote_total`、`video_ratios`。
- **步骤**　实现 `getProviderBaseUrl` 的地址规范化、认证头与自定义头覆盖、文本与图片预算、SSE 解析与取消。Chat 按工具索引拼装，Responses 保留输出项 ID 与调用 ID，Anthropic 按内容块与签名闭合。模型列表处理 Anthropic 游标分页和 30 秒超时。`model_limits` 按旧表、目录、用户配置和兜底的顺序；`model_reasoning` 保留中转站交集与 Anthropic adaptive 开关。
- **注意事项**　不把提示词、回复或请求正文写入日志；错误信息中的密钥与 URL 查询参数先清洗。预取消返回 `Cancelled`；断流缺少结束标记返回 `BadResponse`。
- **日志与本地化**　`debug` 记录协议、模型 ID、字节数和耗时；增量与分片最多 `trace`。错误码供 `ui` 本地化，不返回 UI 文案。
- **测试与完成条件**　`cargo test -p providers --test text_protocols --test text_config` 通过。覆盖三协议事件序列、交错工具、思考、用量、结束原因、取消、预算、分页和模型能力。

### T4 媒体流程与检查点

- **目的**　把提交边界、远端 ID、取消和最终结果纳入同一任务，避免未知状态造成重复付费。
- **前置**　T2 媒体契约。
- **文件**　修改 `src/media.rs`；创建 `tests/media_recovery.rs`。
- **接口**　实现 `MediaClient::{new,generate,resume,price,balance}`、`ProviderRegistry` 的注册与查找、`MediaCheckpoint::effective_stage`。
- **步骤**　`Started` 后先保存 `Prepared`；发送前失败返回 `NotSubmitted`。接单后保存 `Accepted`，保存失败时保留内存远端 ID、尝试 `cancel`，成功则 `Cancelled`，否则 `ResultUnknown`。按适配器声明的超时轮询，结果先保存数量与可持久化 URL，再把 URL 下载为字节。恢复优先使用已验证索引与已保存资源，不重放提交。校验重复/越界索引、适配器身份与连接修订。
- **注意事项**　签名 URL 可进本地检查点但不得进日志；`Verified` 集合只跳过下载，不删除检查点证据；单件媒体上限 100 MiB；取消本地等待时远端未确认用 `ResultUnknown`。
- **日志与本地化**　`task_id` 字段记录开始、提交、轮询、下载、终态；检查点失败与结果未知记 `warn`；不记录提示词或文件内容。
- **测试与完成条件**　`cargo test -p providers --test media_recovery` 通过。覆盖发送前失败、接单后保存失败取消、身份变更、超时、已验证索引、重复索引和旧资产字段往返。

### T5 适配来源

- **目的**　让内置 Rust 与声明式模板走同一提交、恢复和取消边界。
- **前置**　T2 端口、T4 流程。
- **文件**　修改 `src/template.rs`、`src/builtin.rs`；创建 `tests/media_adapters.rs`。
- **接口**　实现 `TemplateAdapter::parse`、`ProviderRegistry::register_template`、`volcengine` 的 `MediaProviderPlugin`。
- **步骤**　模板完整校验后才注册：版本、ID、label/icon/rules、基地址、认证冲突、模型唯一性、路径、请求方法、状态分类、JSON Pointer 和 `assetOrigins`。实现同步资源、异步远端 ID/轮询、报价和余额。`volcengine` 使用一个供应商暴露 Seedream 与 Seedance，支持 `baseUrl`、`videoModel`、`imageModel` 覆盖；图片同步、视频异步、DELETE 取消；不支持报价与余额。
- **注意事项**　模板 GET 不带 JSON 体；异步轮询只 GET；远端 ID 作为单段百分号编码；不把凭据或 URL 查询参数写入错误。Colab Wasm 不在本任务。
- **日志与本地化**　复用 T4 的 `task_id` 日志；模板未知字段记 `debug`。错误码沿用 `providers.*`。
- **测试与完成条件**　`cargo test -p providers --test media_adapters` 通过。覆盖模板同步、异步、报价、余额、重复模型、非法路径、认证冲突；火山图片、视频、取消和保存失败取消。

### T6 复核与交接

- **目的**　验证实现与契约一致，供 `agent` 与 `app` 使用。
- **前置**　T3–T5。
- **文件**　更新模块规格的验收点和有证据的未通过项。
- **接口**　比较 `src/contracts.rs` 与规格，核对调用方导入和稳定码。
- **步骤**　运行 code-review-skill，核对凭据清洗、SSE 完成边界、取消、检查点恢复与依赖图。记录文本首事件、下载峰值内存和取消收尾；真实供应商联调列入手动清单。
- **日志与本地化**　确认无提示词、回复、文件内容进入 `info` 及以上；交付错误码与阶段码表。
- **测试与完成条件**　执行第 7 节并记录平台与结果。

## 7. 最终验收

```sh
cargo fmt --check
cargo build -p providers --locked
cargo clippy -p providers --locked --all-targets -- --deny warnings
cargo test -p providers --locked
cargo metadata --locked --no-deps --format-version 1
git diff --check
```

命令均退出 0。验收以模块规格为准。真实供应商联调、Colab Wasm 组件、完整旧检查点文件和跨平台 TLS/代理验证不在本 crate 的自动验收内，分别列入手动清单或后续 `plugins`/`app` 批次。

## 8. 待定问题和已知缺口

完整缺口列表与来龙去脉见 [`issues/README.md`](../../../issues/README.md)。

- Colab Wasm 宿主需要 provider 世界的 HTTP 二进制句柄、动态 localhost 权限、配置注入和取消导出；`plugins` 设计与其施工单尚未补齐，因此本批只用 fake。
- 完整旧 `MediaGenerationCheckpoint` 与 `app` 任务记录的兼容恢复由 `app` 集成测试验收。
- 真实供应商联调与三平台 TLS/代理验证需要手动执行。
