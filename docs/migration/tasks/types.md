# types 施工单

## 1. 概述

`types` 是工作区共享的极小契约：任务、会话、运行和错误的 ID，`ErrorCode` 与 `StageCode` 两种稳定码，长任务的进度与事件，取消令牌，以及跨模块的通用错误 `AppError`。它只放数据形状和保证形状合法的校验，没有内部依赖，也不打日志。接口语义、规整规则、线上形状与验收以 [types 模块规格](../modules/types.md) 为准，本文只说明怎么建。

## 2. 实施规则

1. 在独立 git worktree 实施，基于 `rust` 分支。只改本任务"文件"一栏列出的路径。
2. 代码中不写任何注释（`//`、`///`、`//!`、`/* */`），`#[expect(..., reason = "...")]` 等属性不算注释。解释写在提交说明里。
3. 生产源文件禁止 `unwrap()`、`expect()`、`panic!`、`unreachable!`、`todo!`、`unsafe`、索引越界风险（用 `get`、迭代器或 `split_once`）。测试代码可以用 `unwrap()` 与 `assert!`。
4. 使用 [T1](#t1-脚手架) 指定的依赖与特性。
5. `types` 不依赖 `logging`，**不打日志**，不使用 `println!`、`eprintln!`、`dbg!`。
6. `types` 不产生任何界面文案。`Display` 只输出内部字符串或固定英文短语，不得回显被拒绝的输入。
7. 不读写磁盘，不创建线程或异步运行时，测试也一样（`insta` 写快照除外）。
8. 匹配本 crate 自有枚举时列出各变体，使新增变体由编译器检出。
9. 公共结构体字段私有，经构造函数、构建器与访问器使用。名称用完整单词，不用 `Kind` 后缀。
10. 每项任务完成后运行 `cargo build -p types --locked` 和本任务列出的测试。T1 首次生成锁文件时运行一次不带 `--locked` 的构建。只用 debug 构建。
11. 写代码前用 `git show master:<路径>` 阅读 [模块规格 › master 参考](../modules/types.md#master-参考) 列出的文件，只读行为与 ID 形状，不复制 TypeScript。

## 3. 依赖图与并行批次

依赖关系为 T1 → {T2, T3} → T4 → T5 → T6。

| 批次 | 同批可并行 | 前置及交接 |
|---|---|---|
| 0 | T1 脚手架 | 无。提供清单、锁文件、crate 根、`contracts.rs` 与全部占位文件，使后续每批都能编译。 |
| 1 | T2 标识符、T3 稳定码 | T1。T2 只替换 `id.rs`，T3 只替换 `code.rs`。 |
| 2 | T4 通用错误 | T2 的 `ErrorId`、T3 的 `ErrorCode`。T4 只替换 `error.rs`。 |
| 3 | T5 任务协议 | T2 的 `TaskId`、T3 的 `StageCode`、T4 的 `AppError`。T5 只替换 `task.rs`。 |
| 4 | T6 集成测试与验收 | T1 到 T5。T6 独占 `tests/` 目录。 |

每项任务的执行者只提交自己的文件。模块负责人在每批结束时合并并运行本批构建与测试，T6 合并后执行 §7。`Cargo.toml`、`Cargo.lock`、`src/types.rs`、`src/contracts.rs` 只由 T1 修改；后续任务若发现需要改这些文件，停止并上报，不要自行修改。

## 4. 最终文件树

| 仓库根路径 | 职责 |
|---|---|
| `Cargo.lock` | 记录 T1 新增依赖的解析结果。 |
| `crates/types/Cargo.toml` | 声明依赖与 crate 根 `src/types.rs`。 |
| `crates/types/src/types.rs` | 声明私有模块，`pub use contracts::*`。 |
| `crates/types/src/contracts.rs` | 汇总再导出全部公共项和 `CancellationToken`，是评审公共接口的唯一入口。 |
| `crates/types/src/id.rs` | `IdentifierError`、`TaskId`、`SessionId`、`RunId`、`ErrorId` 与标识符校验。 |
| `crates/types/src/code.rs` | `CodeError`、`ErrorCode`、`StageCode` 与 `<crate>.<name>` 语法校验。 |
| `crates/types/src/error.rs` | `ParamValue`、`ExternalMessage`、`AppError`、`AppErrorBuilder`、规整规则与自定义序列化。 |
| `crates/types/src/task.rs` | `TaskProgress` 与 `TaskEvent`。 |
| `crates/types/tests/types.rs` | 公共接口的集成测试：线上形状往返、快照、线程约束、取消令牌。 |
| `crates/types/tests/snapshots/` | `insta` 生成的快照文件，只由测试生成，不手改。 |

## 5. 结构

```mermaid
flowchart LR
    id["id.rs"] --> error["error.rs"]
    code["code.rs"] --> error
    id --> task["task.rs"]
    code --> task
    error --> task
    id --> contracts["contracts.rs"]
    code --> contracts
    error --> contracts
    task --> contracts
    tokio["tokio_util::sync::CancellationToken"] --> contracts
    contracts --> root["types.rs: pub use contracts::*"]
```

`id.rs` 与 `code.rs` 互不依赖，只提供带校验的字符串新类型。`error.rs` 用 `ErrorId` 与 `ErrorCode` 组成 `AppError`。`task.rs` 用 `TaskId`、`StageCode` 与 `AppError` 组成事件。所有模块是私有的，外部只经 `contracts.rs` 看到公共项，因此内部文件可以重排而不影响消费方。

外部字符串经 `parse` 或 JSON 反序列化校验，二者共用校验函数。`AppError` 的构建器与反序列化共用参数和外部消息的规整逻辑。

## 6. 任务

### T1 脚手架

- **目的**　固定清单、锁文件、crate 根和公共再导出，使后续任务只改各自的实现文件。
- **前置**　无。从 `rust` 分支的 `crates/types` 占位 crate 开始（当前只有空的 `contracts.rs` 和一行 `pub mod contracts;`）。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/types/Cargo.toml` | 修改 | 在 `[dependencies]` 下加入依赖，新增 `[dev-dependencies]`。`[package]` 与 `[lib]` 保持不变。 |
| `Cargo.lock` | 修改 | 由 `cargo build -p types` 生成，不手改。 |
| `crates/types/src/types.rs` | 修改 | 整体替换。 |
| `crates/types/src/contracts.rs` | 修改 | 整体替换。 |
| `crates/types/src/id.rs` | 创建 | ID 与校验错误占位。 |
| `crates/types/src/code.rs` | 创建 | 稳定码与校验错误占位。 |
| `crates/types/src/error.rs` | 创建 | 通用错误与构建器占位。 |
| `crates/types/src/task.rs` | 创建 | 任务进度与事件占位。 |

- **接口**　依赖：

| 段 | 依赖 | 版本与特性 |
|---|---|---|
| `[dependencies]` | `serde` | `1`，特性 `derive` |
| `[dependencies]` | `thiserror` | `2` |
| `[dependencies]` | `tokio-util` | `0.7`，`default-features = false` |
| `[dependencies]` | `uuid` | `1`，特性 `v4` |
| `[dev-dependencies]` | `insta` | `1`，特性 `json`、`redactions` |
| `[dev-dependencies]` | `serde_json` | `1` |

  `src/types.rs` 的内容依次为：私有模块声明 `mod code;`、`mod error;`、`mod id;`、`mod task;`，公共模块声明 `pub mod contracts;`，以及 `pub use contracts::*;`。原有的 `pub mod contracts;` 保留为这一行，不重复。

  `src/contracts.rs` 的内容是以下再导出，不含其他代码：
  - 从 `crate::code` 导出 `CodeError`、`ErrorCode`、`StageCode`；
  - 从 `crate::error` 导出 `AppError`、`AppErrorBuilder`、`ExternalMessage`、`ParamValue`；
  - 从 `crate::id` 导出 `ErrorId`、`IdentifierError`、`RunId`、`SessionId`、`TaskId`；
  - 从 `crate::task` 导出 `TaskEvent`、`TaskProgress`；
  - 从 `tokio_util::sync` 导出 `CancellationToken`。

  占位文件为每个将被 `contracts.rs` 导出的名字提供最小声明，使 crate 能编译：`id.rs` 中五个名字都声明为无字段的公共结构体；`code.rs` 中三个名字同样；`error.rs` 中四个名字同样；`task.rs` 中 `TaskProgress` 为无字段公共结构体，`TaskEvent` 为带一个类型参数 `Output` 的公共枚举，只有一个变体 `Succeeded(Output)`。占位不实现任何方法与 trait。
- **步骤**
  1. 修改 `crates/types/Cargo.toml`，按上表加入依赖。
  2. 替换 `src/types.rs`、`src/contracts.rs`，创建四个占位文件。
  3. 运行 `cargo build -p types`，生成锁文件变更。检查 `git diff Cargo.lock` 只新增上表依赖及其传递依赖，没有升级已有包（`serde`、`thiserror`、`serde_json` 已在锁文件中，必须复用现有版本）。再运行 `cargo test -p types --no-run`，确认 `insta`、`serde_json` 等开发依赖也已进入锁文件。
  4. 运行 `cargo build -p types --locked` 确认锁文件稳定。
- **注意事项**
  - 不要在根 `Cargo.toml` 的 `[workspace.dependencies]` 中添加第三方依赖，其他 crate（如 `logging`）在自己的清单中直接写版本，保持同一做法。
  - 不要运行 `cargo update`。若 `cargo build` 试图升级已有包，用 `cargo update -p <包> --precise <锁文件中的版本>` 恢复。
  - `tokio-util` 必须关闭默认特性；`CancellationToken` 在 `tokio_util::sync` 中不需要额外特性。若编译提示找不到该类型，停止并上报，不要擅自加特性。
  - 日志：无，`types` 不依赖 `logging`。i18n：无，本任务不产生文案。
- **测试**　无新增测试。
- **完成条件**　`cargo build -p types --locked` 退出 0，审查本任务的提交只涉及上表列出的文件。

### T2 标识符

- **目的**　提供四种 ID 新类型和会话标识的安全校验。没有它，ID 的合法性会在各消费方各自判断，导致路径穿越或日志关联丢失。
- **前置**　T1 的 `id.rs` 占位与 `contracts.rs` 中的五个再导出名字。
- **文件**　整体替换 `crates/types/src/id.rs` 的占位。
- **接口**　与 [模块规格 › 契约](../modules/types.md#对外提供) 一致：

| 项 | 签名与行为 |
|---|---|
| `IdentifierError` | `#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]`、`#[non_exhaustive]`。变体与 `#[error]` 文本：`Empty` → `identifier is empty`；`InvalidCharacter` → `identifier contains a forbidden character`；`InvalidUuid` → `identifier is not a UUID`。 |
| 安全标识校验 | 模块私有函数，输入 `&str`，返回 `Result<(), IdentifierError>`。依次检查空串（`Empty`）、含字符集外字节（`InvalidCharacter`）。只由 `SessionId` 使用，不限制长度。 |
| UUID 校验 | 模块私有函数，输入 `&str`，返回 `Result<(), IdentifierError>`。空串返回 `Empty`；否则长度恰为 36、第 9、14、19、24 个字节（下标 8、13、18、23）为 `-`、其余字节为 ASCII 十六进制数字（大小写均可）时成功，否则返回 `InvalidUuid`。不使用 `uuid::Uuid::parse_str`，因为它还接受无连字符、带花括号和 `urn:uuid:` 形式，与 `logging` 的白名单不一致。由 `TaskId`、`RunId`、`ErrorId` 使用。 |
| `TaskId`、`SessionId`、`RunId` | 元组结构体包一个私有 `String`，`#[derive(Clone, Debug, PartialEq, Eq, Hash)]`。方法：`pub fn new() -> Self` 返回 `uuid::Uuid::new_v4()` 的带连字符小写字符串（`Uuid` 的 `to_string()` 即此形式）；`pub fn parse(text: &str) -> Result<Self, IdentifierError>` 经校验后保存 `text` 的副本；`pub fn as_str(&self) -> &str`。`TaskId`、`RunId` 使用 UUID 校验，`SessionId` 使用安全标识校验。trait：`Default`（调用 `new()`）、`Display`（写出内部字符串）、`AsRef<str>`、`FromStr`（`Err = IdentifierError`，调用 `parse`）、`Serialize`（`serialize_str` 内部字符串）、`Deserialize`（见注意事项）。 |
| `ErrorId` | 与上相同，`parse` 使用 UUID 校验。 |

- **步骤**
  1. 在 `id.rs` 写 `IdentifierError` 与两个校验函数。
  2. 写一个模块私有的声明宏，接收类型名和用于校验的函数或闭包，生成上表的结构体、方法与 trait 实现。四个类型共用该宏，避免四份手写代码漂移。宏不导出。
  3. 用宏生成 `TaskId`、`RunId`、`ErrorId`（UUID 校验）和 `SessionId`（安全标识校验）。
  4. 在文件末尾 `#[cfg(test)] mod tests` 写下列单元测试。
- **注意事项**
  - `Deserialize` 必须调用 `parse`，不能 `#[derive(Deserialize)]` 或 `#[serde(transparent)]`，否则反序列化会绕过校验。做法：先反序列化为 `String`（或用接受 `&str` 与 `String` 的 `Visitor`），再 `parse`，失败时用 `serde::de::Error::custom` 包装 `IdentifierError`（其 `Display` 不含输入，所以安全）。
  - `Deserialize` 用字符串 Visitor 直接调用 `parse`，不要先 `String::deserialize`；否则超长的外部 ID 会先整块分配。
  - 用 `git show master:apps/server/src/utils/media/tasks.ts` 核对 `recordSchema` 与 `taskPath`，用 `git show master:apps/server/src/agent/runtime/agentTeam.ts` 和 `git show master:apps/server/src/agent/runtime/schedule.ts` 核对 `fileSchema`、`sessionFile` 和运行记录 schema。测试用合成 ID；现存数据文件的往返由持久化格式所属模块验收。
  - 按字节检查安全标识字符集（`text.bytes()`），不要用 `char::is_alphanumeric`，它接受非 ASCII 字母。该字符集只用于 `SessionId`；`TaskId`、`RunId`、`ErrorId` 只走 UUID 校验。
  - 不对输入做大小写转换或修剪空白，保存的必须与输入逐字节相同。
  - `Default` 生成随机值，这是有意的：`clippy::new_without_default` 要求有 `new()` 就实现 `Default`。
  - 日志：无。i18n：无，`IdentifierError` 不到达 `ui`，消费方转为自己的错误码。
- **测试**（`id.rs` 单元测试）

| 测试名 | 断言 |
|---|---|
| `new_identifiers_are_lowercase_uuid_v4_and_parse_back` | 四种类型各调用 `new()`：长度 36、不含大写字母、第 15 个字符为 `4`，`parse(as_str())` 成功且相等。 |
| `identifiers_accept_uuid_and_session_shapes_verbatim` | `TaskId`、`RunId`、`ErrorId` 接受大小写混合的带连字符 UUID；`SessionId` 接受 `423A8E7C-fe86-4fa2-afe6-350d64aff801`、`chat_2025-01-01`、`a`、129 字节的 `a` 串；`as_str()` 与输入逐字节相同。 |
| `identifiers_reject_unsafe_input` | 四种 ID 的空串 → `Empty`；`TaskId`、`RunId` 对 `chat_2025-01-01`、`a`、129 字节标识 → `InvalidUuid`；`SessionId` 接受 129 字节的安全标识，但 `.`、`..`、`a/b`、`a\b`、`a b`、`chat.jsonl`、`会话`、`a\n` → `InvalidCharacter`。 |
| `error_id_accepts_only_hyphenated_uuid` | 接受大小写混合的带连字符 UUID；`chat_1`、32 位无连字符 UUID、带花括号 UUID、`urn:uuid:` 前缀各返回 `InvalidUuid`；空串返回 `Empty`。 |
| `identifier_errors_do_not_echo_input` | 对 `PRIVATE_MARKER/x` 解析失败后，错误的 `to_string()` 不含 `PRIVATE_MARKER`。 |

- **完成条件**　`cargo test -p types --locked --lib id::tests` 报告 5 passed、0 failed。

### T3 稳定码

- **目的**　提供 `ErrorCode` 与 `StageCode` 和共用的 `<crate>.<name>` 语法校验，保证与 `logging` 的码白名单结论一致，并成为 `ui` 本地化键的来源。
- **前置**　T1 的 `code.rs` 占位与三个再导出名字。
- **文件**　整体替换 `crates/types/src/code.rs` 的占位。
- **接口**

| 项 | 签名与行为 |
|---|---|
| `CodeError` | `#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]`、`#[non_exhaustive]`。变体与文本：`Empty` → `code is empty`；`TooLong` → `code is too long`；`SegmentCount` → `code must have exactly two segments`；`InvalidSegment` → `code segment is invalid`。 |
| 常量 | 模块私有 `const MAX_CODE_BYTES: usize = 96;` |
| 码校验 | 模块私有函数，输入 `&str`，返回 `Result<(), CodeError>`。依次：空串 → `Empty`；字节长度大于 96 → `TooLong`；按 `.` 分割后段数不等于 2 → `SegmentCount`；任一段为空、首字节不是 ASCII 小写字母、或含 ASCII 小写字母、数字、`_` 以外的字节 → `InvalidSegment`。 |
| `ErrorCode`、`StageCode` | 元组结构体包私有 `Cow<'static, str>`，`#[derive(Clone, Debug, PartialEq, Eq, Hash)]`。方法：`pub const fn from_static(value: &'static str) -> Self`（`Cow::Borrowed`，不校验）；`pub fn parse(text: &str) -> Result<Self, CodeError>`（校验后存 `Cow::Owned`）；`pub fn as_str(&self) -> &str`。trait：`Display`、`AsRef<str>`、`FromStr`（`Err = CodeError`）、`Serialize`（字符串）、`Deserialize`（经 `parse`）。不实现 `Default`、`Ord`、`PartialOrd`。 |

- **步骤**
  1. 写 `CodeError`、常量与校验函数。
  2. 用一个模块私有声明宏生成两个类型，与 T2 的做法一致。
  3. 写单元测试。
- **注意事项**
  - 段数判断用 `split('.')` 计数，`a.b.c` 是 3 段返回 `SegmentCount`；`agent.` 与 `.agent` 是 2 段但有空段，返回 `InvalidSegment`。
  - `from_static` 必须是 `const fn`，各 crate 用它写 `pub const X: ErrorCode = ErrorCode::from_static("...");`。`Cow::Borrowed` 在 `const` 上下文可用。
  - `Hash` 与 `PartialEq` 派生在 `Cow` 上按字符串内容比较，`Borrowed` 与 `Owned` 相同内容相等，测试要覆盖这一点，因为 `ui` 的映射表用常量查找反序列化得到的码。
  - `Deserialize` 同 T2 的要求，不得派生绕过校验。
  - 日志：无。i18n：无，`CodeError` 不到达 `ui`。
- **测试**（`code.rs` 单元测试）

| 测试名 | 断言 |
|---|---|
| `codes_accept_two_lowercase_segments` | 两种类型都接受 `workspace.path_outside_root`、`local_models.downloading`、`a.b`、`a1_.b2_`，以及恰好 96 字节的合法码。 |
| `codes_reject_invalid_shapes` | 空串 → `Empty`；97 字节 → `TooLong`；`agent`、`a.b.c` → `SegmentCount`；`agent.`、`.agent`、`Agent.x`、`agent.x y`、`agent-x.y`、`1agent.x`、`agent._x` → `InvalidSegment`。 |
| `static_and_parsed_codes_are_equal_and_hash_equal` | `ErrorCode::from_static("a.b")` 与 `ErrorCode::parse("a.b")` 相等，放入 `HashSet` 后只有一项。 |
| `code_errors_do_not_echo_input` | 解析 `PRIVATE_MARKER` 失败后，错误文本不含该标记。 |
| `logging_error_code_samples_match` | `crates/logging/src/redact.rs` 的 `text_and_identifier_allowlists_reject_sensitive_shapes` 中 `error.code` 的每个正反例，`ErrorCode` 与 `StageCode` 得到相同的接受或拒绝结论。 |
| `stage_code_deserialization_rejects_invalid` | `serde_json` 读取合法 `a.b` 得到与 `StageCode::parse` 相等的值；读取 `"Bad"` 失败。 |

  从 `crates/logging/src/redact.rs` 的 `text_and_identifier_allowlists_reject_sensitive_shapes` 取 `error.code` 的每个正反例，分别验证两种码均接受或拒绝。精确错误变体按上表检查。
- **完成条件**　`cargo test -p types --locked --lib code::tests` 报告 6 passed、0 failed。

### T4 通用错误

- **目的**　实现 `AppError` 及其构建器、规整规则和稳定 JSON 线上形状。它是所有跨模块失败的唯一形态，规整错误会导致泄密、日志关联丢失或旧检查点无法读取。
- **前置**　T2 的 `ErrorId`（`new`、`parse`）；T3 的 `ErrorCode`（`parse`、序列化）。
- **文件**　整体替换 `crates/types/src/error.rs` 的占位。
- **接口**

| 项 | 签名与行为 |
|---|---|
| 常量 | 模块私有：`MAX_PARAMS = 16`、`MAX_PARAM_KEY_BYTES = 48`、`MAX_PARAM_TEXT_CHARS = 256`、`MAX_EXTERNAL_MESSAGE_CHARS = 1024`、`MAX_CAUSES = 8`，类型均为 `usize`。 |
| `ParamValue` | `#[derive(Clone, Debug, PartialEq)]`、`#[non_exhaustive]`，变体 `Text(String)`、`Integer(i64)`、`Bool(bool)`。`From<String>`、`From<&str>`、`From<i64>`、`From<bool>`。`Serialize` 手写：三变体分别 `serialize_str`、`serialize_i64`、`serialize_bool`。不实现 `Deserialize`，参数的反序列化在 `AppError` 内处理（见下）。 |
| `ExternalMessage` | 元组结构体包私有 `String`，`#[derive(Clone, PartialEq, Eq)]`。`pub fn new(text: &str) -> Option<Self>`：删除 [模块规格 › 文本清洗](../modules/types.md#文本清洗) 列出的字符（`\n` 除外），再取前 1024 个 `char`，结果为空返回 `None`。`pub fn as_str(&self) -> &str`。手写 `Debug` 输出固定文本 `ExternalMessage([redacted])`。`Serialize` 为字符串。不实现 `Display`、`Deserialize`。 |
| 参数键校验 | 模块私有函数，输入 `&str` 返回 `bool`：非空、字节数不超过 48、首字节为 ASCII 小写字母、其余为小写字母、数字或 `_`。 |
| 文本清洗 | 模块私有函数 `fn removable(character: char) -> bool`：`character.is_control()`、U+2028、U+2029、U+061C、U+200E、U+200F、U+202A 至 U+202E、U+2066 至 U+2069、U+00AD、U+180E、U+200B 至 U+200D、U+2060 至 U+2064、U+206A 至 U+206F、U+FEFF、U+FFF9 至 U+FFFB、U+E0001、U+E0020 至 U+E007F 返回 `true`。用 `matches!` 区间模式写，不引入依赖。`ExternalMessage::new` 用它并保留 `'\n'`，参数文本用它且不保留 `'\n'`。 |
| 参数插入 | 模块私有函数，参数为 `&mut BTreeMap<String, ParamValue>`、`&str` 键、`ParamValue` 值：键不合法则返回；值为 `Text` 时先按文本清洗过滤，再截断到 256 个 `char`；键已存在则覆盖；否则仅当当前项数小于 16 时插入。构建器与反序列化都调用此函数。 |
| 内部结构 | 模块私有 `struct AppErrorInner { id: ErrorId, code: ErrorCode, retryable: bool, params: BTreeMap<String, ParamValue>, external_message: Option<ExternalMessage>, causes: Vec<ErrorCode>, source: Option<Box<dyn std::error::Error + Send + Sync + 'static>> }`。 |
| `AppError` | `#[derive(Clone)] pub struct AppError(Arc<AppErrorInner>)`。方法见模块规格。`new(code)` 调用 `builder(code).build()`；访问器借用内部字段，`params()` 返回 `&BTreeMap<String, ParamValue>`，`causes()` 返回切片。 |
| `AppErrorBuilder` | 私有字段与 `AppErrorInner` 除 `id` 外相同。`builder(code)` 生成全默认值的构建器。`retryable` 直接赋值；`param(key, value: impl Into<ParamValue>)` 调用参数插入；`external_message(text)` 赋 `ExternalMessage::new(text)`；`cause(code)` 在不足 8 项时追加；`source(error)` 存 `Box::new(error)`；`build()` 用 `ErrorId::new()` 生成 `id` 并装入 `Arc`。 |
| `Display` | 写出 `<code> (<id>)`。 |
| `Debug` | 用 `Formatter::debug_struct("AppError")`，字段顺序 `id`、`code`、`retryable`、`causes`，然后 `finish_non_exhaustive()`。 |
| `std::error::Error` | `source()` 返回内部 `source` 的 `&(dyn Error + 'static)` 引用。 |
| `Serialize` | 手写，用 `serialize_map`：依次写 `id`、`code`；`retryable` 为 `true` 才写；`params` 非空才写；`external_message` 为 `Some` 才写；`causes` 非空才写。字段名与模块规格的线上形状表一致。 |
| `Deserialize` | 定义私有派生反序列化结构，必填字段为 `id: ErrorId`、`code: ErrorCode`。为 `retryable: bool`、`params: BTreeMap<String, ParamValue>`、`external_message: Option<ExternalMessage>`、`causes: Vec<ErrorCode>` 启用字段默认值。后三项分别用下方指定的字段反序列化函数读取。派生结构忽略未知字段并拒绝重复的已知字段。用读出的 `id` 构造 `AppError`，`source` 为 `None`。 |

- **步骤**
  1. 写常量、`ParamValue` 与 `From` 实现、`ParamValue` 的 `Serialize`。
  2. 写 `ExternalMessage`。
  3. 写参数键校验与参数插入函数。
  4. 写 `AppErrorInner`、`AppError`、`AppErrorBuilder` 与访问器。
  5. 写 `Display`、`Debug`、`std::error::Error`。
  6. 在 `error.rs` 写 `Serialize`、私有反序列化结构与三个字段反序列化函数，再实现 `AppError` 的 `Deserialize`。
  7. 写单元测试。
- **注意事项**
  - `params` 用 `deserialize_map`。键用私有类型读取，长度或字符集不合法时丢弃；值用私有包装类型加 `deserialize_any` 读取。`visit_str`、`visit_string` 产生 `Text` 并按 256 个字符截断，`visit_bool` 产生 `Bool`，`visit_i64` 产生 `Integer`，`visit_u64` 用 `i64::try_from` 转换。超范围、浮点和 JSON `null` 视为无值。数组和对象用 `IgnoredAny` 消耗全部内容后视为无值。仅将保留的值交给参数插入函数。字段类型错误或解析器错误直接传播。
  - 顶层使用 `deserialize_map`。在 `visit_map` 内用 `serde::de::value::MapAccessDeserializer` 把字段交给私有结构的 `Deserialize`，拒绝顶层数组。
  - 针对参数顺序或重复键的测试直接用 `serde_json::from_str` 读取原始文本。`serde_json::Value` 会合并重复键，默认还会按键排序。 [对象存储](https://docs.rs/serde_json/latest/serde_json/map/index.html) · [对象反序列化](https://docs.rs/serde_json/latest/src/serde_json/value/de.rs.html#121-146)
  - 非负整数会调用 `visit_u64`，测试必须覆盖 `{"count": 3}`。
  - `visit_seq`、`visit_map` 不消耗内容就返回会让后续解析错位。
  - 截断用 `chars().take(n).collect::<String>()`，不要按字节切片，否则会切断多字节字符或 panic。先清洗再截断，使被删除的字符不占用上限。
  - 参数 `Text` 的清洗必须同时覆盖构建器与 `ParamValueVisitor` 的 `visit_str`、`visit_string`，两者都经参数插入函数，不要在两处各写一份。
  - `external_message` 的字段反序列化函数用字符串 Visitor 接收 `&str` 或 `String`，再调用 `ExternalMessage::new`；显式 `null` 在读取时失败。
  - `causes` 用逐项 Visitor 读取并校验每一项，只保留前 8 项。任一项读取或校验失败时传播错误。
  - `Debug`、`Display` 绝不能输出 `params`、`external_message`、`source`。不要 `#[derive(Debug)]` 在 `AppErrorInner` 或 `AppErrorBuilder` 上再委托，`AppErrorBuilder` 也手写 `Debug`，只输出 `code` 并 `finish_non_exhaustive()`。
  - 构建器把 `Box` 中的 `source` 移入内部结构；克隆时外层的 `Arc` 共享同一份源错误。
  - 日志：无。本文件不调用任何日志宏。i18n：`AppError` 的 `code` 由 `ui` 映射到 `error.<code>`，本 crate 不定义任何码。
- **测试**（`error.rs` 单元测试，JSON 用 `serde_json`）

| 测试名 | 断言 |
|---|---|
| `app_error_is_one_pointer_wide` | `size_of::<AppError>() == size_of::<usize>()`。 |
| `builder_drops_invalid_keys_and_caps_param_count` | 键 `Bad`、空键、49 字节键、`a-b` 被丢弃；插入 20 个合法键后只剩前 16 个；对已有键再设置会覆盖且不增加项数。 |
| `builder_truncates_text_without_splitting_characters` | 300 个 `中` 的参数文本截断为 256 个 `中`，`String` 有效。 |
| `param_text_strips_controls_and_format_characters` | 参数文本 `"a\nb\u{202E}c\u{200B}d\u{2028}e"` 变为 `"abcde"`；300 个 `中` 前加 10 个 `\u{200B}` 后仍保留 256 个 `中`。 |
| `external_message_strips_controls_then_truncates` | `"a\r\nb\t\u{0}c"` 变为 `"a\nbc"`；给 1100 个 `中` 加 1024 个前导 `\0`，结果保留前 1024 个 `中`；只有待删除的控制字符时 `new` 返回 `None`，构建器结果的 `external_message()` 为 `None`。 |
| `external_message_strips_format_and_separator_characters` | `"x\u{202E}y\u{200B}z\u{FEFF}\u{2028}w\u{E0041}"` 变为 `"xyzw"`；`"\u{202E}\u{200B}"` 使 `new` 返回 `None`；换行 `\n` 保留。 |
| `external_message_debug_is_redacted` | 含 `SECRET_MARKER` 的 `ExternalMessage` 的 `Debug` 输出固定为 `ExternalMessage([redacted])`。 |
| `builder_caps_causes_at_eight` | 追加 10 个码后 `causes()` 长度为 8 且为前 8 个。 |
| `display_and_debug_hide_private_fields` | 构造带 `PARAM_MARKER` 参数、`EXTERNAL_MARKER` 外部消息、`SOURCE_MARKER` 源错误的 `AppError`；构建器的 `Debug` 与 `AppError` 的 `Debug`、`Display` 都不含三个标记，`Display` 等于 `<code> (<id>)`。 |
| `clone_shares_source` | 用带一个文本字段的错误作为 `source`。克隆后确认两者的 `source()` 都存在且指向同一地址（比较 `std::ptr::addr_eq`）。 |
| `serialize_omits_defaults` | 只有 `code` 的错误序列化后只有 `id`、`code` 两个键。 |
| `deserialize_keeps_valid_params_and_drops_others` | 输入 `params` 含 `{"count": 3, "delta": -2, "ok": true, "name": "x", "ratio": 1.5, "none": null, "list": [1], "object": {"a": 1}, "huge": 18446744073709551615}`，结果只含 `count`、`delta`、`ok`、`name` 四项且值正确，反序列化成功。 |
| `deserialize_rejects_invalid_identity` | `id` 为 `chat_1`、`code` 为 `Bad`、`causes` 第 9 项为 `Bad`（前 8 项合法）、缺少 `id` 的四个输入都失败。 |
| `deserialize_ignores_unknown_fields_and_has_no_source` | 含 `future_field` 的输入成功，结果 `source()` 为 `None`。 |
| `deserialize_applies_limits_without_reordering_input` | 从 JSON 文本读取 17 个按逆字典序出现的合法参数和一个无效键。保留前 16 个合法键；已有键被后续合法值覆盖，再出现的无效值不覆盖；多字节参数及外部消息按构建器规则规整；9 个合法原因只留下前 8 个。 |
| `deserialize_rejects_invalid_top_level_fields` | 从原始 JSON 文本读取，拒绝顶层数组、缺少 `code`、重复 `id`、重复且第一个值被清洗为空的 `external_message`、`params` 为数组、四个可选字段各自为显式 `null` 的输入。 |

- **完成条件**　`cargo test -p types --locked --lib error::tests` 报告 16 passed、0 failed。

### T5 任务协议

- **目的**　实现所有模块长任务共用的 `TaskProgress` 与 `TaskEvent`，让 `ui` 用一套组件展示任意任务的进度、取消与结果。
- **前置**　T2 的 `TaskId`、T3 的 `StageCode`、T4 的 `AppError::new` 及其 `Clone`、`Debug` 实现。
- **文件**　整体替换 `crates/types/src/task.rs` 的占位。
- **接口**

| 项 | 签名与行为 |
|---|---|
| `TaskProgress` | `#[derive(Clone, Debug, PartialEq)]`，私有字段 `task_id: TaskId`、`stage: Option<StageCode>`、`completed: Option<u64>`、`total: Option<u64>`、`fraction: Option<f64>`。 |
| `new(task_id)` | 其余字段为 `None`。 |
| `with_stage(stage)` | 设置 `stage`。 |
| `with_completed(completed)` | 设置 `completed`。 |
| `with_total(total)` | `total == 0` 时设为 `None`，否则 `Some(total)`。 |
| `with_fraction(fraction)` | `fraction.is_finite()` 且 `0.0 <= fraction <= 1.0` 时设为 `Some(fraction + 0.0)`（把 `-0.0` 变为 `0.0`），否则设为 `None`。 |
| 访问器 | `task_id()`、`stage()`、`completed()`、`total()` 原样返回。`fraction()`：`fraction` 为 `Some` 时返回它；否则 `completed` 与 `total` 都为 `Some` 时返回 `(completed as f64 / total as f64).min(1.0)`；否则 `None`。 |
| `TaskEvent<Output>` | `#[derive(Clone, Debug)]`、`#[non_exhaustive]`，七个变体与模块规格一致。`Interrupted { task_id: TaskId, resumable: bool, error: Option<AppError> }`。 |
| `task_id(&self) -> &TaskId` | 穷尽匹配七个变体，`Progress(progress)` 返回 `progress.task_id()`。 |
| `is_terminal(&self) -> bool` | `Started`、`Progress` 为 `false`，其余五个为 `true`，穷尽匹配，不用通配。 |
| `map_output(self, map) -> TaskEvent<Mapped>` | `Succeeded { task_id, output }` 变为 `Succeeded { task_id, output: map(output) }`，其余变体按字段搬移到新类型，`Interrupted` 的 `resumable` 与 `error` 原样带走。 |

- **步骤**
  1. 写 `TaskProgress` 与构建器、访问器。
  2. 写 `TaskEvent` 与三个方法。
  3. 写单元测试。
- **注意事项**
  - `-0.0` 满足 `0.0 <= x`，所以区间判断通过后要加 `0.0` 规整，测试用 `is_sign_positive()` 检查。
  - `NaN` 与任何数比较都为假，但仍要先判断 `is_finite()`，让意图清楚并覆盖 `inf`。
  - `as f64` 转换在 `u64` 很大时损失精度但不会 panic，这里可以接受。`clippy::cast_precision_loss` 不在默认 lint 中，不需要处理。
  - `TaskEvent` 派生 `Clone`、`Debug` 时会要求 `Output: Clone`、`Output: Debug`，这是期望的条件实现，不要手写去掉约束。`Debug` 会输出 `Output`，只用于测试和进程内诊断，不得写入日志。
  - `map_output` 的匹配必须穷尽列出七个变体。由于 `#[non_exhaustive]` 只影响 crate 外，crate 内的穷尽匹配不需要通配分支。
  - 用 `git show master:apps/server/src/utils/localModel/video/processing.ts` 核对 `processVideo` 调用 `onProgress(completed + fraction, total)` 的路径。消费方在 `total > 0` 时将该分子除以 `total` 后传给 `with_fraction`，保留帧内变化。`total == 0` 时只报告已知的完整帧数，比例和总数保持未知。
  - 日志：无。i18n：`StageCode` 由 `ui` 映射到 `task.stage.<code>`，本 crate 不定义阶段码。
- **测试**（`task.rs` 单元测试）

| 测试名 | 断言 |
|---|---|
| `progress_starts_unknown` | `new` 后 `stage`、`completed`、`total`、`fraction` 全为 `None`。 |
| `progress_keeps_stage` | `with_stage` 后 `stage()` 返回原阶段码。 |
| `progress_accepts_bounds_and_normalizes_negative_zero` | `0.0` 与 `1.0` 被保留；`-0.0` 结果为 `Some(0.0)` 且 `is_sign_positive()`。 |
| `progress_drops_invalid_fractions` | `NaN`、`INFINITY`、`NEG_INFINITY`、`-0.1`、`1.1` 结果为 `None`；先设有效值再设无效值后为 `None`。 |
| `progress_derives_fraction_from_counts` | `completed = 25`、`total = 100` 时为 `0.25`；`total = 0` 时 `total()` 为 `None` 且 `fraction()` 为 `None`；`completed = 150`、`total = 100` 时 `fraction()` 为 `1.0`，`completed()` 仍为 `150`；显式 `0.9` 优先于计数派生值。 |
| `task_event_reports_identity_and_terminal_state` | 七个变体的 `task_id()` 都返回构造时的 ID；`is_terminal()` 只有 `Started`、`Progress` 为 `false`。`Failed` 与 `ResultUnknown` 用 `AppError::new(ErrorCode::from_static("types.test"))` 构造。 |
| `map_output_changes_only_success` | `Succeeded` 经过一次映射，输出由整数 `2` 变为字符串 `"20"`。逐一匹配其余六个变体，断言变体、ID、进度或错误编号原样保留，映射函数未被调用；`Interrupted` 的 `resumable` 与错误编号同样保留。 |
| `interrupted_carries_resumability_and_reason` | `Interrupted { resumable: true, error: None }` 与 `Interrupted { resumable: false, error: Some(..) }` 的 `task_id()`、`is_terminal()` 为真；`map_output` 后 `resumable` 和错误编号不变。 |

- **完成条件**　`cargo test -p types --locked --lib task::tests` 报告 8 passed、0 failed。

### T6 集成测试与验收

- **目的**　从 crate 外部验证公共路径、线程约束和取消传播。使用快照检出 `AppError` 的 JSON 字段变动。
- **前置**　T1 到 T5 全部合并。
- **文件**

| 路径 | 动作 | 说明 |
|---|---|---|
| `crates/types/tests/types.rs` | 创建 | 集成测试，只用 `types::` 下的公共路径。 |
| `crates/types/tests/snapshots/*.snap` | 由测试生成 | 首次运行 `INSTA_UPDATE=always cargo test -p types --locked --test types` 生成，检查内容后提交，不手改。 |

- **接口**　无新增公共接口。
- **步骤**
  1. 创建 `tests/types.rs`，写下表测试。
  2. 运行测试生成快照，逐个阅读快照内容，确认与模块规格的线上形状表一致后提交。
  3. 运行 §7 全部命令。
- **注意事项**
  - 用 `insta::assert_json_snapshot!` 生成 `app_error_wire_shape_full` 与 `app_error_wire_shape_minimal`，对 `.id` 使用屏蔽规则 `{ ".id" => "[id]" }`。往返断言读取屏蔽前的 JSON。
  - 线程约束用一个只在测试中定义的泛型函数 `fn assert_send_sync<T: Send + Sync + 'static>() {}` 对每个公共类型调用；`TaskEvent` 用 `TaskEvent<String>`。
  - 取消令牌测试只调用 `cancel()`、`is_cancelled()`、`child_token()`，不需要异步运行时，不要引入 `tokio` 依赖。
  - 测试中不要使用 `crate::` 或内部模块路径，那是单元测试的职责。
  - 日志：无。i18n：无。
- **测试**（`tests/types.rs`）

| 测试名 | 断言 |
|---|---|
| `app_error_wire_shape_full` | 构造 `retryable(true)`、参数 `limit = 3`、`status = "busy"`、`partial = false`、外部消息 `"quota exceeded"`、原因 `providers.rate_limited` 的错误；JSON 快照屏蔽 `id`；反序列化回来后 `code`、`retryable`、`params`、`external_message`、`causes`、`id` 与原值相等，`source()` 为 `None`。 |
| `app_error_wire_shape_minimal` | 只有 `code` 的错误，快照只有 `id` 与 `code`。 |
| `identifiers_and_codes_round_trip_as_strings` | 四种 ID 与两种码序列化为 JSON 字符串，内容与 `as_str()` 相同，反序列化相等。`SessionId` 覆盖 200 字节的旧会话名样本，`TaskId` 覆盖混合大小写 UUID；`"chat.jsonl"` 反序列化为 `SessionId` 失败，`"Bad"` 反序列化为 `ErrorCode` 和 `StageCode` 失败。 |
| `public_types_are_send_sync_static` | 对 `TaskId`、`SessionId`、`RunId`、`ErrorId`、`ErrorCode`、`StageCode`、`TaskProgress`、`TaskEvent<String>`、`ParamValue`、`ExternalMessage`、`AppError`、`AppErrorBuilder`、`CancellationToken`、`IdentifierError`、`CodeError` 调用 `assert_send_sync`。 |
| `deserialization_strips_format_characters` | 从 JSON 文本读取 `external_message` 为 `"a\u202eb"`、`params.name` 为 `"c\u200bd"` 的 `AppError`，结果的 `external_message().map(ExternalMessage::as_str)` 为 `Some("ab")`，`params["name"]` 为 `Text("cd")`。 |
| `child_token_follows_parent_only` | 父取消后子 `is_cancelled()` 为真；另一组中取消子令牌后父仍未取消。 |
| `error_codes_from_downstream_constants_parse` | 定义 `const SAMPLE: ErrorCode = ErrorCode::from_static("types.sample");` 及另一个 `const SAMPLE_STAGE: StageCode = StageCode::from_static("types.sample");`，分别用对应类型的 `parse` 解析并比较等值；作为各 crate 码测试的示范写法。 |

- **完成条件**　`cargo test -p types --locked --test types` 报告 7 passed、0 failed，快照文件已提交；§7 全部命令通过。

## 7. 最终验收

实现合并后，在仓库根执行以下验收命令。

```sh
cargo build -p types --locked
cargo fmt --check
cargo clippy -p types --locked --all-targets -- --deny warnings
cargo test -p types --locked
cargo metadata --locked --format-version 1 --no-deps
```

预期 `cargo test -p types --locked` 报告单元测试 35 项（T2 5、T3 6、T4 16、T5 8）、集成测试 7 项全部通过，0 failed。检查 `cargo metadata` 输出中 `packages` 的 `name` 为 `types` 的项，其 `dependencies` 的所有 `path` 均为 `null`（含开发依赖）。

以 `tests/types.rs` 从 crate 外验证根级公共导出。

定义完成清单（来自 [`../AGENTS.md`](../AGENTS.md#完成条件独立交付)）：

| 条件 | 证据 |
|---|---|
| 契约与代码一致 | 逐项对照 [模块规格 › 契约](../modules/types.md#对外提供) 与 `src/contracts.rs` 的再导出及各类型的公共方法，名字、参数与派生一致。 |
| fmt、Clippy、测试通过 | 上方命令。 |
| 模块验收项 | [模块规格 › 验收与测试](../modules/types.md#验收与测试) 的每一行对应：标识符 → T2；稳定码 → T3；进度、任务事件 → T5；取消令牌 → T6 `child_token_follows_parent_only`；`AppError` → T4 与 T6 快照；线程与依赖 → T6 `public_types_are_send_sync_static` 与 `cargo metadata`。 |
| 依赖边 | `cargo metadata` 检查无内部依赖，且 `types` 不依赖 `logging`。 |
| 失败、取消与进度路径 | 解析失败（T2、T3）、反序列化失败与规整（T4）、进度未知与无效值（T5）、取消传播（T6）。本 crate 没有 IO，没有其他失败路径。 |

### UI 本地化交接

`types` 不定义错误码或阶段码，没有需要登记到 `ui` 施工单的键。`ui` 施工单需要实现两条映射规则：`ErrorCode` → `error.<code>`，`StageCode` → `task.stage.<code>`，未映射的码显示通用文案并附码。见 [ui 模块规格 › 多语言](../modules/ui.md#多语言)。
