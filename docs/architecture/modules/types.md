# `types`

> Priority: P0 (validated together with `logging`) · Responsible agent: unassigned · Type: business crate · Location: `crates/types/`

## Responsibilities

The minimal shared contract for the whole workspace, so that modules that do not depend on each other can exchange data with the same set of "words". **It holds only data shapes and the validation that guarantees those shapes are valid, never business behavior.**

- **Identifiers**: newtypes for task, session, run and error IDs. The character set is guaranteed safe as a file name fragment and a log field, and values are encoded as strings when written to an exchange or persistence format.
- **Stable codes**: `ErrorCode` and `StageCode` share one `<crate>.<name>` syntax, which is the only basis on which `ui` looks up localized text.
- **Task protocol**: uniform progress and events for long tasks (started, progress, succeeded, failed, cancelled, interrupted, result unknown). Long tasks in every module return this shape, so `ui` can use one set of progress and cancellation components.
- **Cancellation token**: the uniform handle for cooperative cancellation, passed across crates.
- **Generic error**: `AppError` is the only error shape that reaches `ui`, task events, persistent checkpoints or plugins after crossing a module boundary. It carries a stable error code, a retryable flag, localization parameters, a serializable chain of cause codes and an error number for correlating logs. Each crate still uses its own typed error enum internally and converts to `AppError` at the boundary.

## master reference

There is no direct counterpart; in the legacy version tasks and events were scattered and each used its own shape. They are read to learn which states and ID shapes the new protocol must cover:

| Path | Content | Keep | Discard |
|---|---|---|---|
| `apps/server/src/utils/media/tasks.ts` | `recordSchema`'s `taskId: z.uuid()`, `state: running \| interrupted \| succeeded \| failed \| cancelled`; `taskPath` validates the UUID first, then removes hyphens and lowercases it; cancellation goes through `AbortController`; `snapshot` and `status` return both `resumable` and a `result` with a cause for `interrupted` (when the task record does not exist: `resumable: false`, 404; when resume credentials are missing: 409) | `interrupted` ends the current execution and the task record can be resumed separately, carrying "can it resume" and a cause; cancellation is idempotent; `TaskId::parse` accepts legacy UUIDs as-is. Owning modules follow the full `taskPath` validation and conversion when looking up existing records. | Billing state (`chargeId`, `chargeStatus`), multi-tenant identity (`AuthIdentity`, `ownerUserId`), the Chinese sentences in `result.message` |
| `apps/server/src/utils/localModel/events.ts`, `packages/pluginServer/src/localModels.ts` | Model change pushes carry `id` plus an optional `progress: { phase: downloading \| importing \| verifying; received; total }`, and end the subscription with `AbortSignal` | The progress shape of a phase plus completed and total, corresponding to `StageCode` and `completed`/`total` | The `EventEmitter` subscription mechanism |
| `apps/server/src/utils/localModel/video/processing.ts` (`upscaleFrame`), `apps/server/src/utils/localModel/image/parts.ts` | Two kinds of progress reporting only: a 0 to 1 fraction, or `(completed, total)` | Both progress forms must be expressible | None |
| `apps/server/src/lib/responseFormat.ts` | `ApiResponse { code, data, message }`: `code` is an HTTP-style number (200 for success, 400 for a default failure); `errorFromCause` maps zod validation failures to 400, `ENOENT` and `ENOTDIR` to 404, `EEXIST` and `ENOTEMPTY` to 409, `EACCES` and `EPERM` to 403, and everything else to 500, and supplies Chinese sentences | None. The HTTP status classification is deliberately discarded: failure categories are expressed by `<crate>.<name>` stable codes, retryability by `retryable`, and interface actions are decided by `ui` per code; there is no second numeric classification and no server-written Chinese sentences. The `errno` to stable code mapping belongs to the crate that owns that IO, such as `workspace`. | Status codes, `data` payloads, localized sentences |
| `apps/server/src/agent/runtime/types.ts`, `apps/server/src/agent/runtime/delegation.ts` | `AgentAutomationRun.status` includes `interrupted` and `cancelled`; a delegation failure may send `error` first and then the stream-ending `done` | The publisher determines exactly one terminal state from the execution result | `accepted` is a message acknowledgement, `error` and `done` are agent events and stay in `agent` |
| `apps/server/src/agent/runtime/sessions.ts`, `apps/server/src/agent/runtime/agentTeam.ts`, `apps/server/src/agent/runtime/schedule.ts` | Session file names match `^[\w-]+\.jsonl$`; the `taskId` and `runId` of automation sources are validated with `z.uuid()` | The session identifier is the file name without `.jsonl`, with the ASCII character set `[A-Za-z0-9_-]`; the legacy rule had no length limit; the run ID is a UUID | The `.jsonl` suffix and directory joining (belong to `agent` and `workspace`) |

## Boundaries (what this module does not do)

- Does not hold business types or business IDs: canvas nodes, messages, provider configuration, `CanvasId`, `ModelId` and `WorkspacePath` each stay in their owning crate and go through a port when they need to be shared, converted by `app`. `TaskSnapshot` and `TaskState` belong to `app`.
- Does not hold behavior: there is no task scheduling, retry, timeout, event channel or stream type; how a task runs and how it delivers events is decided by each module.
- Does not hold interface text or GPUI types. `AppError` carries no localized sentences; the only raw text that does not take part in a localization template is the `ExternalMessage` that comes from outside and cannot be localized.
- Does not centrally register error codes and stage codes: each business crate defines them with `pub const` in its own crate, and this crate only provides the types and syntax validation.
- `ExternalMessage` text values and `params` text values are stripped of control characters, format characters and line separators, then truncated. The crate that constructs them must first sanitize secrets, request headers, URL query parameters and paths.
- No internal dependencies and no logging.
- Does not read or write disk, and creates no threads or async runtime.

## Allowed dependencies

Internal: none. Third-party (versions are the 2026-12-05 crates.io major versions; when added, the version `cargo build` resolves is authoritative):

| Purpose | Choice | Notes |
|---|---|---|
| Serialization | `serde` 1 (`derive`) | The stable wire shape of identifiers, stable codes and `AppError`. Deserialization normalization is written with `serde`'s `Visitor` and does not depend on `serde_json` |
| ID generation | `uuid` 1 (`v4`) | Random IDs for new tasks, sessions, runs and errors, with the same shape as legacy media task and run IDs |
| Error derivation | `thiserror` 2 | The `std::error::Error` implementations for `IdentifierError` and `CodeError`, in the same major version as `logging` |
| Cancellation token | `tokio-util` 0.7 (`default-features = false`) | Only `tokio_util::sync::CancellationToken` is used; no optional features are needed and no runtime is created |
| Testing | `serde_json` 1, `insta` 1 (`json`, `redactions`), `dev-dependencies` only | Wire shape round trips and snapshots; `redactions` masks the random `id` |

Dependency rules are in [`../../migration/AGENTS.md`](../../migration/AGENTS.md).

## Design

### Why validation lives in the types

IDs and codes pass through multiple crates and are used for file names, log fields or localization keys. `parse` and deserialization share the validation, guaranteeing that external input reaches the same conclusion at every entry point. Business crates' code constants follow the validation rules of [Stable codes](#stable-codes).

### Identifiers

| Type | `new()` | Accepted by `parse` and deserialization | Purpose |
|---|---|---|---|
| `TaskId` | Lowercase hyphenated UUID v4 | Only 36-byte hyphenated UUIDs | One long task, unchanged across resumption |
| `SessionId` | Lowercase hyphenated UUID v4 | A non-empty safe identifier, following the legacy session file name character rule | One agent session; a legacy session is the file name without `.jsonl` |
| `RunId` | Lowercase hyphenated UUID v4 | Only 36-byte hyphenated UUIDs | One run within a session |
| `ErrorId` | Lowercase hyphenated UUID v4 | Only 36-byte hyphenated UUIDs | One error instance, correlated with logs |

A **safe identifier** contains only ASCII `A-Z a-z 0-9 _ -`, and the character set excludes path separators and dot components. `SessionId` follows the legacy session file name character rule and adds no length limit. Task, run and error IDs accept only hyphenated UUIDs, consistent with the shape of legacy task, run and log IDs; the UUID's fixed 36-byte length satisfies file name and checkpoint requirements.

All four ID types preserve the original case and compare by bytes. Device names, lengths, case aliases and path authorization for file names are handled by the module that actually accesses the files, see [Requirements for other modules](#requirements-for-other-modules).

`ErrorId` accepts only UUIDs because `logging`'s `error.id` field whitelist only admits 36-byte hyphenated hexadecimal UUIDs (`uuid` in `crates/logging/src/redact.rs`). Accepting other shapes would cause the error number to be silently lost from logs, and the number a user reports could not be located. Either case of hexadecimal letters is accepted and preserved as-is.

Identifiers of external systems (A2A remote task IDs, provider task IDs) are not IDs of this crate and are stored by the owning module in its own fields.

### Stable codes

`ErrorCode` and `StageCode` share one syntax: exactly two segments `<crate>.<name>`, both matching `[a-z][a-z0-9_]*`, with a total length of at most 96 bytes; the crate segment writes `-` in the package name as `_` (codes of `local-models` start with `local_models.`). This is exactly consistent with `logging`'s validation of `error.code` and `error.causes` (`error_code` in `crates/logging/src/redact.rs`). The two-segment form guarantees that codes are partitioned by crate and cannot collide between modules.

| Type | `ui` localization key | Example |
|---|---|---|
| `ErrorCode` | `error.<code>` | `workspace.path_outside_root` |
| `StageCode` | `task.stage.<code>` | `local_models.downloading` |

The two types are separate so the compiler prevents passing a stage code where an error code is expected. Once published, a code must not be renamed or change meaning; deprecated codes stay in the `ui` mapping so old checkpoints still display.

`from_static` is the unchecked constructor used by business crates to declare code constants. Dynamic or external input must go through `parse` or deserialization. Every crate that defines codes must have a test that calls `parse` on all of its own `pub const` codes and asserts success.

### Task protocol

```mermaid
stateDiagram-v2
    [*] --> Started
    [*] --> Cancelled: cancellation confirmed while queued
    Started --> Progress
    Progress --> Progress
    Started --> Succeeded
    Started --> Failed
    Started --> Cancelled
    Started --> Interrupted
    Started --> ResultUnknown
    Progress --> Succeeded
    Progress --> Failed
    Progress --> Cancelled
    Progress --> Interrupted
    Progress --> ResultUnknown
```

- The producer publishes exactly one terminal state per execution. Once execution has started, send one `Started`, then zero or more `Progress`, and finally the terminal state. When cancellation is confirmed while the task is queued, send only `Cancelled`. No events are sent after the terminal state.
- `Succeeded` and `Failed` are definite results; if a cancellation request arrives when a definite result already exists, keep that result. `Cancelled` means the operation has confirmed cancellation. `Interrupted` means the execution was disrupted. `resumable` true means the owning module can now continue this task through its own resume entry point (resume credentials are complete); false means only the user can handle it after confirming the external state; the optional `error` explains the disruption or the reason it cannot resume, and the producer should provide it when `resumable` is false. `ResultUnknown` means an external side effect may have occurred but the result cannot be confirmed, and `AppError` describes the cause. When only the local wait is stopped, still choose the terminal state according to the result that can actually be confirmed.
- Resuming is a new execution that reuses the same `TaskId` and sends a new `Started`. Whether to resume after `Interrupted` is decided by `app` according to `resumable`; this crate does not schedule resumption.
- This crate does not define a stream type for events. Modules return `impl Stream<Item = TaskEvent<Output>>` or their own channel, so this crate does not bind an async runtime.

`TaskProgress` is produced by the producer with a builder that cannot fail. Producers often report on the hot path with floats or counts, and a failing builder would force every call site to handle an error that means nothing to users, so invalid values are stored as `None` (clearing any previously set valid fraction) instead of reporting an error:

| Field | Setter | Normalization |
|---|---|---|
| `stage` | `with_stage(StageCode)` | The type already guarantees validity |
| `completed` | `with_completed(u64)` | Stored as-is |
| `total` | `with_total(u64)` | `0` is treated as an unknown total and stored as `None` |
| `fraction` | `with_fraction(f64)` | Non-finite values and values outside `[0, 1]` are stored as `None`; `-0.0` is stored as `0.0` |

The reader calls `fraction()`: it returns the explicitly set valid fraction when there is one; otherwise it returns `min(completed / total, 1.0)` when both `completed` and `total` are known; otherwise it returns `None` and `ui` shows indeterminate progress. When `completed` is greater than `total`, `completed()` and `total()` still return the original values and only the derived fraction is clamped to `1.0`, because in cases such as downloads the total comes from an untrusted remote claim and discarding the original value would hide the problem. A task that genuinely has zero work sets `total` to `0` and then only shows indeterminate progress, so the producer should set `fraction(1.0)` explicitly instead.

### Generic errors

`AppError` is internally a private structure behind an `Arc`, so it is a single pointer: `Result<_, AppError>` does not trip clippy's `result_large_err`, and cloning does not copy fields and shares `source`. Field meanings:

| Field | Meaning and constraints |
|---|---|
| `id` | The `ErrorId` generated at construction; `app` writes it when logging, `ui` shows it as the error number, and user reports use it to locate the error in logs and diagnostic bundles. |
| `code` | The stable error code; `ui` uses it to choose localized text and an action the user can take. |
| `retryable` | The retry hint from the module that owns the operation; defaults to `false`. Idempotency and resumption conditions must still be checked before executing. `ResultUnknown` must be handled according to the owning module's recovery protocol. |
| `params` | Parameters for the localization template; keys match `[a-z][a-z0-9_]*` and are at most 48 bytes, at most 16 entries, and `Text` values at most 256 Unicode scalar values. Holds only scalars such as states, counts, limits and durations, never paths, secrets or user content. |
| `external_message` | Raw text returned by an external system (provider API, user script) that cannot be localized, see `ExternalMessage`. It is shown in `ui` only as a quotation below the localized sentence and never enters logs, diagnostic bundles or `Debug` output. Business crates must not use it for their own prompt sentences. |
| `causes` | The chain of error codes from the immediate cause to the root cause, at most 8 entries. It holds only error codes, so it is safe to serialize and log. |
| `source` | The original error, for in-process inspection of the cause chain; shared when cloning. Serialization and application logs use only their own allowed fields. An error obtained from deserialization has no `source`. |

`AppError` does not carry the task or session ID or the time of occurrence: the task and session are given by the `TaskEvent`, `AgentEvent`, checkpoint or log span that carries it, the time is obtained by correlating logs by `id`, and formats that need to persist a time record it themselves (see the data formats in [app](app.md)).

**Normalization rules** are shared by the builder and deserialization, and constructing an error never fails because of invalid input:

1. When a parameter key is invalid, drop that entry. When the same key is set repeatedly, the later value overrides the earlier one and does not use a new slot. When 16 keys already exist, drop new keys.
2. A `Text` value first removes all characters listed in [Text sanitization](#text-sanitization) (including `\n`), then truncates to 256 Unicode scalar values without splitting a UTF-8 character.
3. `ExternalMessage` first removes the [Text sanitization](#text-sanitization) characters other than `\n`, then truncates to 1024 Unicode scalar values. An empty result is treated as no external message.
4. When `causes` exceeds 8 entries, keep the first 8. Deserialization must validate every entry in the array.
5. During deserialization, `params` keeps strings, booleans and numbers that the JSON parser decodes as integers within the `i64` range. Other successfully parsed values are dropped. For valid duplicate parameter keys, keep the last valid value. An invalid `id`, `code` or any `causes` entry fails the whole deserialization, so an error number is not lost and the wrong text is not matched.

`Display` outputs only `<code> (<id>)`, and `Debug` outputs only `id`, `code`, `retryable` and `causes`. `source()` returns the original error.

#### Text sanitization

`ExternalMessage` and `params` `Text` values are displayed inside localized sentences and may come from untrusted external systems. Control characters, bidirectional control characters and invisible format characters can reorder text in the interface, hide it, or make it masquerade as another piece of text, so the following characters are removed:

| Category | Characters |
|---|---|
| Unicode `Cc` | All characters for which `char::is_control` is true, including `\r`, `\t`, `\0`, U+0085. `ExternalMessage` keeps `\n`; `params` does not |
| Line and paragraph separators | U+2028, U+2029 |
| Bidirectional controls | U+061C, U+200E, U+200F, U+202A to U+202E, U+2066 to U+2069 |
| Zero-width and invisible formatting | U+00AD, U+180E, U+200B to U+200D, U+2060 to U+2064, U+206A to U+206F, U+FEFF, U+FFF9 to U+FFFB |
| Tag characters | U+E0001, U+E0020 to U+E007F |

Sanitization happens both at construction and during deserialization, and also applies when reading old checkpoints. U+200C and U+200D are also removed; the cost is that ligature control in writing systems such as Persian and emoji ZWJ sequences are split.

Conversion from a typed error to `AppError` is implemented by the crate that owns the error with `impl From<XError> for AppError`, so callers can use `?` directly; the conversion puts the original error into `source`. `logging` has no internal dependencies, and both `LogError` and `AppError` are external types to `app`, which the orphan rule prevents from implementing `From`; `app` converts with a plain function. The conversion must not copy the external error's `to_string()`, because it often contains paths; express it with a fixed error code and `params`.

### Cross-cutting requirements

| Item | Handling |
|---|---|
| Logging | Not applicable. This crate does not depend on `logging` and does not log. How `AppError` is recorded is described in "Requirements for other modules". |
| i18n | This crate produces no text and defines no error code or stage code. `IdentifierError` and `CodeError` appear only when a consumer parses input, and the consumer converts them to its own error codes before they reach `ui`. The `ui` key rules are in "Stable codes" above. |
| Data safety | The `SessionId` character set excludes path separators and dot components; task, run and error IDs accept only UUIDs. Actual access must still validate paths and permissions through `workspace`. |
| Cancellation and progress | This crate defines the shapes, see "Task protocol". |
| Failure and degradation | The builder and `TaskProgress` cannot fail; invalid input is stored as `None` or dropped. Only parsing and deserialization return errors. |
| Performance | Cloning `AppError` shares the same data; ID and code validation are linear scans that allocate nothing beyond the string holding the result. `TaskProgress` moves in the ID at construction; throttling is the producer's responsibility. |
| Platform | All three platforms share the validation rules; file system restrictions are handled by the module that accesses files. |
| Security and privacy | Formatting IDs and codes outputs the original string; only IDs that pass the log whitelist can be stored. The text of `IdentifierError` and `CodeError` does not echo the string being validated. Formatting of `AppError` and `ExternalMessage` follows their respective field rules. |

## Contracts

### What this module provides

```rust
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TaskId(String);
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SessionId(String);
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RunId(String);
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ErrorId(String);

impl TaskId {
    pub fn new() -> Self;
    pub fn parse(text: &str) -> Result<Self, IdentifierError>;
    pub fn as_str(&self) -> &str;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum IdentifierError {
    Empty,
    InvalidCharacter,
    InvalidUuid,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ErrorCode(Cow<'static, str>);
impl ErrorCode {
    pub const fn from_static(value: &'static str) -> Self;
    pub fn parse(text: &str) -> Result<Self, CodeError>;
    pub fn as_str(&self) -> &str;
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StageCode(Cow<'static, str>);
impl StageCode {
    pub const fn from_static(value: &'static str) -> Self;
    pub fn parse(text: &str) -> Result<Self, CodeError>;
    pub fn as_str(&self) -> &str;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CodeError {
    Empty,
    TooLong,
    SegmentCount,
    InvalidSegment,
}

pub use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, PartialEq)]
pub struct TaskProgress { }
impl TaskProgress {
    pub fn new(task_id: TaskId) -> Self;
    pub fn with_stage(self, stage: StageCode) -> Self;
    pub fn with_completed(self, completed: u64) -> Self;
    pub fn with_total(self, total: u64) -> Self;
    pub fn with_fraction(self, fraction: f64) -> Self;
    pub fn task_id(&self) -> &TaskId;
    pub fn stage(&self) -> Option<&StageCode>;
    pub fn completed(&self) -> Option<u64>;
    pub fn total(&self) -> Option<u64>;
    pub fn fraction(&self) -> Option<f64>;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum TaskEvent<Output> {
    Started { task_id: TaskId },
    Progress(TaskProgress),
    Succeeded { task_id: TaskId, output: Output },
    Failed { task_id: TaskId, error: AppError },
    ResultUnknown { task_id: TaskId, error: AppError },
    Cancelled { task_id: TaskId },
    Interrupted {
        task_id: TaskId,
        resumable: bool,
        error: Option<AppError>,
    },
}
impl<Output> TaskEvent<Output> {
    pub fn task_id(&self) -> &TaskId;
    pub fn is_terminal(&self) -> bool;
    pub fn map_output<Mapped>(self, map: impl FnOnce(Output) -> Mapped) -> TaskEvent<Mapped>;
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ParamValue {
    Text(String),
    Integer(i64),
    Bool(bool),
}
impl From<String> for ParamValue;
impl From<&str> for ParamValue;
impl From<i64> for ParamValue;
impl From<bool> for ParamValue;

#[derive(Clone, PartialEq, Eq)]
pub struct ExternalMessage(String);
impl ExternalMessage {
    pub fn new(text: &str) -> Option<Self>;
    pub fn as_str(&self) -> &str;
}

#[derive(Clone)]
pub struct AppError { }
impl AppError {
    pub fn new(code: ErrorCode) -> Self;
    pub fn builder(code: ErrorCode) -> AppErrorBuilder;
    pub fn id(&self) -> &ErrorId;
    pub fn code(&self) -> &ErrorCode;
    pub fn retryable(&self) -> bool;
    pub fn params(&self) -> &BTreeMap<String, ParamValue>;
    pub fn external_message(&self) -> Option<&ExternalMessage>;
    pub fn causes(&self) -> &[ErrorCode];
}
impl std::error::Error for AppError {}

pub struct AppErrorBuilder { }
impl AppErrorBuilder {
    pub fn retryable(self, retryable: bool) -> Self;
    pub fn param(self, key: &str, value: impl Into<ParamValue>) -> Self;
    pub fn external_message(self, text: &str) -> Self;
    pub fn cause(self, code: ErrorCode) -> Self;
    pub fn source(self, source: impl std::error::Error + Send + Sync + 'static) -> Self;
    pub fn build(self) -> AppError;
}
```

| Item | Notes and failure behavior |
|---|---|
| `TaskId`, `SessionId`, `RunId`, `ErrorId` | All four have the same methods (only `TaskId` is shown above). They also implement `Default` (same as `new()`), `Display` (outputs the inner string), `AsRef<str>`, `FromStr` (same as `parse`), `Serialize` (string) and `Deserialize` (through `parse`, returning a custom `serde` error on failure). Rules are in "Design › Identifiers". |
| `IdentifierError` | `Empty` for an empty string; `InvalidCharacter` for bytes outside the safe character set, returned only by `SessionId`; `InvalidUuid` means a non-empty value does not match the 36-byte hyphenated UUID shape, returned by `TaskId`, `RunId` and `ErrorId`. `Display` is a fixed English description that does not include the input. |
| `ErrorCode`, `StageCode` | They also implement `Display`, `AsRef<str>`, `FromStr`, `Serialize` and `Deserialize`. `from_static` does not validate; an invalid value passed to it is dropped from logs and shows generic text in `ui`, and each crate's code test catches it. They do not implement `Ord`, to prevent consumers from depending on lexicographic order. |
| `CodeError` | `Empty` for an empty string; `TooLong` when over 96 bytes; `SegmentCount` when it is not exactly two segments; `InvalidSegment` when a segment is empty or does not match `[a-z][a-z0-9_]*`. |
| `CancellationToken` | Re-exported as-is from `tokio-util` so consumers need not depend on `tokio-util` directly. |
| `TaskProgress` | Rules are in "Design › Task protocol". Does not implement `Serialize`. |
| `TaskEvent` | The meaning of `Interrupted`'s `resumable` and `error` is in [Task protocol](#task-protocol). `task_id()` returns the task ID carried by any variant (`Progress` takes it from its `TaskProgress`). `is_terminal()` returns `false` for `Started` and `Progress` and `true` for the rest. `map_output` transforms only the `output` of `Succeeded` and moves other variants as-is, so `app` can wrap module output in its own output type. Does not implement `Serialize`. |
| `ParamValue` | Serializes to an untagged JSON string, integer or boolean. Does not implement `Eq`, so a floating-point variant can be added later. |
| `ExternalMessage` | `new` sanitizes according to rule 3 of "Normalization rules" and [Text sanitization](#text-sanitization); an empty result after sanitization returns `None`. `Debug` outputs `ExternalMessage([redacted])`, and it implements string serialization. |
| `AppError` | Also implements `Display`, `Debug`, `Serialize` and `Deserialize`; rules are in "Design › Generic errors". `new(code)` is the same as `builder(code).build()`. |
| `AppErrorBuilder` | Every method cannot fail and handles invalid values per the normalization rules. `cause` appends in call order. Repeated `source` calls let the later one override the earlier. `Debug` outputs only `code`. |

### Required ports

None.

### Events and errors

- `IdentifierError` and `CodeError` are the only error types in this crate and are returned only by `parse`, `FromStr` and deserialization.
- Every long task uses the same `TaskId`, one execution event stream and one cancellation token. Module contracts specify who provides the ID and the token. When a module allocates the ID, it first returns the ID and an event stream on which no work has started, and polling begins after `app` registers it. If the process exits abnormally or the stream disconnects early, `app` archives the state according to checkpoints. After the terminal state is published, `app` keeps it retrievable. The event sequence is in [Task protocol](#task-protocol).

### Data formats

- IDs and codes serialize as JSON strings whose content is the inner string. Reading uses the same validation, and round trips are byte-for-byte identical.
- `TaskEvent<Output>`, `TaskProgress` and `CancellationToken` are in-process interfaces and are not serialized. When `app` needs to recover across restarts, it records the required state in its own persistence structure.
- The JSON wire shape of `AppError` is used for checkpoints written by the application and for exchange protocols that explicitly adopt it. Diagnostic bundles follow [logging's field whitelist](logging.md#requirements-for-other-modules).

| Field | JSON type | When absent |
|---|---|---|
| `id` | String, UUID | Required |
| `code` | String, `<crate>.<name>` | Required |
| `retryable` | Boolean | Not output when `false`; reading a missing field yields `false` |
| `params` | Object whose values are strings, integers or booleans | Not output when empty; reading a missing field yields empty |
| `external_message` | String | Not output when absent; reading a missing field yields `None` |
| `causes` | Array of strings | Not output when empty; reading a missing field yields empty |

  `params` is output in key byte order (`BTreeMap`). The top level must be a JSON object. Reading ignores unknown fields and rejects missing required fields, duplicate known top-level fields, known top-level fields of the wrong type (including an explicit `null`) and invalid JSON. Deserialize directly from the raw JSON to preserve field order and detect duplicate fields. Normalization inside the parameter object follows [Generic errors](#generic-errors). New fields can only be optional fields; renaming or changing the meaning requires a new type. Legacy fields such as `error?: string` in module-owned formats remain strings and are converted to `AppError` by the owning module when read.

### Concurrency and threading

All types are `Send + Sync + 'static` (`TaskEvent<Output>` when `Output` satisfies the same bounds). This crate does no file or network IO. `CancellationToken` is cloneable and crosses threads, with internal synchronization provided by `tokio-util`. `cancel()` sends a request, and the receiver stops cooperatively at checkpoints. [CancellationToken interface](https://docs.rs/tokio-util/0.7.18/tokio_util/sync/struct.CancellationToken.html)

### Stability

- Enums and `AppError` fields only grow. `IdentifierError`, `CodeError`, `TaskEvent` and `ParamValue` are `#[non_exhaustive]`.
- After `Interrupted` gained `resumable` and `error`, code that constructs `Interrupted { task_id }` or destructures it exhaustively must add the fields or `..`. The affected producers and consumers are the task streams of [providers](providers.md) (media recovery), [local-models](local-models.md), [media](media.md) and [previz](previz.md), and the task center projection of [app](app.md).
- Adding a variant to `ParamValue` changes deserialization results (previously dropped values start being kept), which is a wire shape change and requires updating the normalization rules in this document and the parameter formatting in `ui` at the same time.
- The safe identifier character set of `SessionId` and the stable code syntax must not be widened or narrowed: widening makes new data unreadable by released versions, and narrowing makes old data impossible to open.

## Requirements for other modules

- Long task streams report progress with `TaskEvent::Progress`, and stages are expressed with the owning crate's `pub const` `StageCode`. Long-lived queryable business snapshots, such as the model catalog, are defined by the owning module. `Debug` on `TaskEvent` outputs the successful `Output`, so it is only for tests and in-process diagnostics and must not be written to logs; when logging a task, use the `TaskId` and the state.
- A failure that crosses a module boundary and reaches `ui`, a task event or persistence must be an `AppError` with a stable `ErrorCode`, so `ui` can localize it. Business crates must not put their own sentences into `external_message`.
- Every crate that defines `ErrorCode` or `StageCode` constants must, in tests, call `parse` on all constants and assert success, and the module document's "Events and errors" must list all codes.
- Errors returned by external responses or plugins are converted to the host `AppError` by the owning adapter. Use the host-generated `ErrorId`, the adapter-defined code and retry policy, and bring in only the parameters the protocol allows and the sanitized external message. `Deserialize` only validates shape and limits. When input parsing fails, record the host error code and number; the original Serde error text is only inspected in-process.
- Errors are logged once where they are handled, using `"error.code" = %error.code()`, `"error.id" = %error.id()` and `"error.causes"` (with `causes()` joined by commas). Logs record only allowed fields; the original error is inspected in-process through `source()`.
- IDs are logged with `task_id = %id` and `session_id = %id`. `logging` only admits values that are 1 to 20 decimal digits, those digits with the corresponding prefix, and UUID shapes. Other legacy session names are filtered out. When a related task exists, records can be correlated with the whitelisted `task_id`. `logging`'s own `run_id` identifies the application process run; `RunId` is logged as `agent_run_id = %id`, see the [logging event vocabulary](logging.md#event-vocabulary).
- Existing files must be accessed according to the owning module's persistence rules and file names preserved. When composing new file names with `SessionId`, add a fixed prefix; task, run and error IDs are UUIDs and satisfy naming requirements themselves. Windows reserved device names remain subject to the reserved rule after adding an extension. [Windows file naming rules](https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file)
- When a task is interrupted, publish `Interrupted`: `resumable` is true when it can continue through its own resume entry point, otherwise false with `error` attached (missing resume credentials, task record missing, etc.).
- Cancellation must propagate to child tasks (using `child_token()`) and release held resources (files, child processes, network requests).
- Identifiers of external systems are stored in the owning module's own fields and are not forced into `TaskId`.

## Acceptance and tests

Run `cargo test -p types`; no other module is needed. Unit tests are at the end of each source file; wire shape round trips and snapshots are in `crates/types/tests/types.rs`, with snapshots using `insta` JSON snapshots and masking `id`. The task sheet is [`../tasks/types.md`](../../migration/tasks/types.md).

| Coverage | Pass condition |
|---|---|
| Identifiers | `new()` for all four ID types generates a lowercase UUID v4 that `parse` accepts. Mixed-case UUIDs round trip as-is; legacy session name samples and valid session names longer than 128 bytes round trip through `SessionId` as-is. `TaskId`, `RunId` and `ErrorId` reject non-UUID strings, and `SessionId` rejects empty values and input outside the character set. `Display` of an error does not contain the input. |
| Stable codes | Legal samples such as `workspace.path_outside_root` and `local_models.downloading` are accepted; `a.b.c`, `Agent.x`, `agent.`, `.agent`, `agent.x y`, `agent-x.y` and a 97-byte sample each return the corresponding `CodeError`; conclusions match `logging`'s code validation samples. |
| Progress | `fraction()` is `None` when unset; `0.0` and `1.0` are accepted and `-0.0` normalizes to `0.0`; `NaN`, `±inf`, `-0.1` and `1.1` are stored as `None`, and setting an invalid value clears the previous fraction; `total == 0` is stored as `None`; when `completed > total` the derived fraction is `1.0` and the original values are preserved; an explicit fraction takes precedence over the derived one; `with_stage` stores the stage code. |
| Task events | `task_id()` and `is_terminal()` for all seven variants; `map_output` transforms only `Succeeded`, and `Interrupted`'s `resumable` and `error` are preserved as-is. |
| Cancellation token | A child token is cancelled with the parent token, and cancelling a child token does not affect the parent. |
| `AppError` | JSON round trips and snapshots; `size_of::<AppError>()` equals one pointer; absent fields are not output; an invalid `id`, `code` or any `causes` entry makes deserialization fail; floating-point, `null` and out-of-`i64`-range integer parameters are dropped while the whole still succeeds; values over the limits on parameter count, parameter text, cause chain and external message are truncated without failing construction, and multi-byte characters are not split; control characters in `ExternalMessage` are removed and line feeds kept, while `params` text drops line feeds too; the bidirectional controls, zero-width and invisible formats, line and paragraph separators and tag characters in the text sanitization table are removed in both construction and deserialization; `Debug` on `ExternalMessage` always outputs `ExternalMessage([redacted])`; `Display` and `Debug` contain no parameter, external message or `source` text; clones share `source`; a deserialization result has no `source`. |
| Threads and dependencies | All public types satisfy `Send + Sync + 'static`; `cargo metadata` shows `types` has no workspace-internal dependencies. |

All tests are platform-independent and any CI platform can cover them. `app`'s integration tests cover publishing `Cancelled` only once for a queued cancellation, early stream disconnection, a cancellation racing with completion, result unknown, and re-fetching the terminal state.

## Open questions

- **Complete `Cf` detection (owner question)**: [Text sanitization](#text-sanitization) lists only the characters usable for masquerading displays and does not cover every member of the Unicode `Cf` class (such as the Arabic number signs U+0600 to U+0605). Options: keep the current list, which adds no dependencies; or switch to `unicode-general-category` to detect the whole `Cf` class; that crate is already in `Cargo.lock`, brought in by `rmcp`, with an Apache-2.0 license, and must be reviewed per [migration plan §3](../../migration/MIGRATION_PLAN.md#3-module-migration-and-dependency-selection) before being added. The recommendation is to keep the list.
- **Keep U+200C and U+200D (owner question)**: keeping them avoids corrupting text in writing systems such as Persian, at the cost that ZWJ can be used to join invisible sequences. The recommendation is to remove them, consistent with the current rules.
- **Large `Output` objects**: when a successful result is a large block of bytes, whether to return a handle instead of a value is left to the `media` and `providers` documents. This crate imposes no constraint on `Output`, and neither approach requires changes here.
