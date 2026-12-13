# AGENTS.md — Rust code under `crates/` and `library/`

Rules for every crate under `crates/` and `library/`; `library/AGENTS.md` is a symlink to this file,
so edit only `crates/AGENTS.md`. The repository root `AGENTS.md` applies as well. A nested
`AGENTS.md` adds rules for its own directory; it must not contradict this file.

# Rust coding guidelines

* Prioritize code correctness and clarity. Speed and efficiency are secondary priorities unless otherwise specified.
* **Do not write comments in code, ever.** No line comments, block comments or doc comments (`//`, `/* */`, `///`, `//!`) in any source file: Rust, WGSL, WIT, SQL, shell or others. Express intent through names, types and small functions. Rationale and design notes belong in `docs/migration/`. Remove existing comments from a file you edit. Attributes such as `#[expect(lint, reason = "...")]` are not comments and are allowed.
* Prefer implementing functionality in existing files unless it is a new logical component. Avoid creating many small files.
* Avoid functions that panic like `unwrap()`; use mechanisms like `?` to propagate errors.
* Be careful with operations like indexing which may panic if the indexes are out of bounds.
* Never silently discard errors with `let _ =` on fallible operations. Always handle errors appropriately:
  - Propagate errors with `?` when the calling function should handle them.
  - Use `.log_err()` or similar when you need to ignore errors but want visibility.
  - Use explicit error handling with `match` or `if let Err(...)` when you need custom logic.
  - Example: avoid `let _ = client.request(...).await?;` - use `client.request(...).await?;` instead.
* When implementing async operations that may fail, ensure errors propagate to the UI layer so users get meaningful feedback.
* Never create files with `mod.rs` paths - prefer `src/some_module.rs` instead of `src/some_module/mod.rs`.
* When creating new crates, prefer specifying the library root path in `Cargo.toml` using `[lib] path = "...rs"` instead of the default `lib.rs`, to maintain consistent and descriptive naming (e.g., `gpui.rs` or `main.rs`).
* Avoid creative additions unless explicitly requested.
* Use full words for variable names (no abbreviations like "q" for "queue", "ver" for "version").
* Use variable shadowing to scope clones in async contexts for clarity, minimizing the lifetime of borrowed references.
  Example:
  ```rust
  executor.spawn({
      let task_ran = task_ran.clone();
      async move {
          *task_ran.borrow_mut() = true;
      }
  });
  ```
* Avoid `panic!`, `unreachable!`, `.unwrap()` and clippy rule ignores. Prefer `if let` and let chains to handle fallibility.
* Prefer exhaustive `match` expressions without wildcard (`_`) arms over `matches!`, so new enum variants require explicit handling.
* Avoid `unsafe` whenever a safe standard or third-party API can do the job; use it only when no safe API exists, for example a platform call that the bindings expose only as `unsafe`, such as setting the macOS application icon. When it is unavoidable, keep the `unsafe` block as small as possible, isolate it behind a safe function, and say in the commit message or PR description why no safe API exists. Copied upstream files keep the `unsafe` they came with (see [Copied upstream code](#copied-upstream-code)). Prefer `#[expect(...)]` over `#[allow(...)]` if clippy must be disabled.
* Prefer top-level imports over local imports or fully qualified names.
* Avoid `Kind` as a type-name suffix. Name the type after what its variants are.
* Spell `Context` out: name a context type `ComboboxTriggerContext`, never `...Ctx`. `cx` is reserved for GPUI's `App`, `Context<T>` and `AsyncApp`.
* Public data types: keep fields private and construct with a builder where the type crosses a crate boundary; mark public structs that expose `pub` fields `#[non_exhaustive]` and implement `Default`, so adding a field is not a breaking change.

## Copied upstream code

Files copied from an Apache-2.0 or MIT project stay diffable against upstream, so they are exempt from the rules above on comments, `unwrap`, `panic!`, `unreachable!`, `unsafe`, `mod.rs`, `let _ =`, wildcard `match` arms, naming and the ban on calling `tracing` directly.

* Keep the upstream comments, license headers and `unsafe` blocks. Put one line at the top of each file naming the upstream repository, path and revision, and whether the file is `verbatim` or `adapted`.
* Keep the upstream `LICENSE` and `NOTICE` in the crate directory. List every copied file, its upstream path and its status in the crate's `UPSTREAM.md`, together with the pinned upstream revision.
* Copied files live only under one subtree of the crate, declared from a single module file that carries the `#[allow(...)]` attributes for the lints that subtree trips. Openflow-written files never sit in that subtree and reach it only through that module's re-exports.
* `cargo fmt --check` and `cargo clippy --workspace --all-targets --all-features -- --deny warnings` still pass. Run `cargo fmt` over the copied subtree once after copying; formatting changes do not make a file `adapted`.
* Adapters between copied code and Openflow contracts are Openflow-written code and follow every rule above.
* Never copy GPL, AGPL or unlicensed code.

## Naming

Follow the Rust API Guidelines and the default `rustc`/`clippy` lints:

* Files, modules, functions, variables, methods: `snake_case`.
* Types, traits, enums and variants: `UpperCamelCase`.
* Constants and statics: `SCREAMING_SNAKE_CASE`.
* Cargo package names: `kebab-case`.
* Do not silence naming lints. Keep field names of existing data files with `#[serde(rename = "...")]`.

## Data compatibility

* Projects must use the semantic project format and canvases must use version 2. Refuse legacy projects and canvases in place before any write. Offer the built-in AI migration guide for a legacy project. The Agent may read the authorized legacy source and write only to a separate new semantic project. Legacy sessions and media task records are outside the migration scope. Preserve unknown fields in supported formats where their owning module requires round trips, including global settings.
* All disk writes go through the workspace module: atomic overwrite for full snapshots, exclusive create for new files, with workspace-root and symlink validation. Do not call `std::fs` write functions outside it.
* Never delete user data, online storage objects or database records without explicit, operation-specific confirmation from the user.

# Testing

* Read CONTRIBUTING.md (when present) for how to run tools.
* ALWAYS ensure new tests use the same style as existing tests, and check whether the behavior is already covered by an existing test.
* Unit tests live in `#[cfg(test)] mod tests` at the end of the file; integration tests live in the crate's `tests/` directory; public API examples are doc tests.
* PREFER integration tests over unit tests where practical, and put them in the relevant existing test module. Keep fixtures focused on the behavior under test and name the test after the regression scenario.
* PREFER `insta` snapshots following nearby tests over substring assertions. Never edit snapshot files manually; regenerate them by running the tests and review the diff.
* PREFER explicit fixture setup and arguments over helpers that hide the inputs just to reduce repetition.
* DO NOT repeat tests for every flag alias or unrelated option combination. Include a variant only when it exercises behavior specific to the change.
* PREFER running specific tests over the entire suite.
* Add tests when a change affects behavior, interaction, data flow or prevents a meaningful regression. Do not add tests only to assert presentation dimensions.
* Required coverage includes semantic project and version 2 canvas round trips, legacy project and canvas refusal with zero writes, recorded AI migration with zero source writes, supported global settings round trips, agent behavior against scripted model streams, workspace write safety, and project transactions and undo.
* Tests use temporary directories and fixtures under `tests/fixtures/`. They never touch real user data, online storage, databases or live provider APIs, and fixtures never contain secrets.
* In GPUI tests, prefer GPUI executor timers over `smol::Timer::after(...)`: use `cx.background_executor().timer(duration).await` so work is tracked by GPUI's scheduler and `run_until_parked()` works.
* NEVER assume clippy warnings or test failures are pre-existing.
* Report test results faithfully. A passing build is not a passing test; say what was skipped and why.

# Build and verification

```sh
./scripts/build.sh                             # required; debug builds only
```

* `./scripts/build.sh` runs `cargo build --workspace --locked` and is the only required local automated check; a successful build clears the automated merge gate. Run tests, `cargo fmt` or Clippy only when the user asks.
* NEVER run release builds unless asked or reproducing a performance issue.
* NEVER update all dependencies in the lockfile; use `cargo update --precise` for lockfile changes. Commit `Cargo.lock`.
* Pin git dependencies (GPUI and friends) to an exact `rev`.
* Before adding a dependency, check stars, recent activity, license and platform support, and prefer the standard library or an existing dependency.

# GPUI

GPUI is a UI framework which also provides primitives for state and concurrency management.

## Context

Context types allow interaction with global state, windows, entities, and system services. They are typically passed to functions as the argument named `cx`. When a function takes callbacks they come after the `cx` parameter.

* `App` is the root context type, providing access to global state and read and update of entities.
* `Context<T>` is provided when updating an `Entity<T>`. This context dereferences into `App`, so functions which take `&App` can also take `&Context<T>`.
* `AsyncApp` and `AsyncWindowContext` are provided by `cx.spawn` and `cx.spawn_in`. These can be held across await points.

## `Window`

`Window` provides access to the state of an application window. It is passed to functions as an argument named `window` and comes before `cx` when present. It is used for managing focus, dispatching actions, directly drawing, getting user input state, etc.

## Entities

An `Entity<T>` is a handle to state of type `T`. With `thing: Entity<T>`:

* `thing.entity_id()` returns `EntityId`
* `thing.downgrade()` returns `WeakEntity<T>`
* `thing.read(cx: &App)` returns `&T`.
* `thing.read_with(cx, |thing: &T, cx: &App| ...)` returns the closure's return value.
* `thing.update(cx, |thing: &mut T, cx: &mut Context<T>| ...)` allows the closure to mutate the state, and provides a `Context<T>` for interacting with the entity. It returns the closure's return value.
* `thing.update_in(cx, |thing: &mut T, window: &mut Window, cx: &mut Context<T>| ...)` takes a `AsyncWindowContext` or `VisualTestContext`. It's the same as `update` while also providing the `Window`.

Within the closures, the inner `cx` provided to the closure must be used instead of the outer `cx` to avoid issues with multiple borrows.

Trying to update an entity while it's already being updated must be avoided as this will cause a panic.

`WeakEntity<T>` is a weak handle. It has `read_with`, `update`, and `update_in` methods that work the same, but always return an `anyhow::Result` so that they can fail if the entity no longer exists. This can be useful to avoid memory leaks - if entities have mutually recursive handles to each other they will never be dropped.

## Concurrency

All use of entities and UI rendering occurs on a single foreground thread.

`cx.spawn(async move |cx| ...)` runs an async closure on the foreground thread. Within the closure, `cx` is `&mut AsyncApp`.

When the outer cx is a `Context<T>`, the use of `spawn` instead looks like `cx.spawn(async move |this, cx| ...)`, where `this: WeakEntity<T>` and `cx: &mut AsyncApp`.

To do work on other threads, `cx.background_spawn(async move { ... })` is used. Often this background task is awaited on by a foreground task which uses the results to update state.

Both `cx.spawn` and `cx.background_spawn` return a `Task<R>`, which is a future that can be awaited upon. If this task is dropped, then its work is cancelled. To prevent this one of the following must be done:

* Awaiting the task in some other async context.
* Detaching the task via `task.detach()` or `task.detach_and_log_err(cx)`, allowing it to run indefinitely.
* Storing the task in a field, if the work should be halted when the struct is dropped.

A task which doesn't do anything but provide a value can be created with `Task::ready(value)`.

## Elements

The `Render` trait is used to render some state into an element tree that is laid out using flexbox layout. An `Entity<T>` where `T` implements `Render` is sometimes called a "view".

Example:

```
struct TextWithBorder(SharedString);

impl Render for TextWithBorder {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().border_1().child(self.0.clone())
    }
}
```

Since `impl IntoElement for SharedString` exists, it can be used as an argument to `child`. `SharedString` is used to avoid copying strings, and is either an `&'static str` or `Arc<str>`.

UI components that are constructed just to be turned into elements can instead implement the `RenderOnce` trait, which is similar to `Render`, but its `render` method takes ownership of `self` and receives `&mut App` instead of `&mut Context<Self>`. Types that implement this trait can use `#[derive(IntoElement)]` to use them directly as children.

The style methods on elements are similar to those used by Tailwind CSS.

If some attributes or children of an element tree are conditional, `.when(condition, |this| ...)` can be used to run the closure only when `condition` is true. Similarly, `.when_some(option, |this, value| ...)` runs the closure when the `Option` has a value.

Keep element construction as one fluent builder chain. Express conditions with `when`, `when_some`, `when_none` and `map` instead of splitting a chain into a mutable temporary followed by imperative reassignment.

## Input events

Input event handlers can be registered on an element via methods like `.on_click(|event, window, cx: &mut App| ...)`.

Often event handlers will want to update the entity that's in the current `Context<T>`. The `cx.listener` method provides this - its use looks like `.on_click(cx.listener(|this: &mut T, event, window, cx: &mut Context<T>| ...)`.

## Actions

Actions are dispatched via user keyboard interaction or in code via `window.dispatch_action(SomeAction.boxed_clone(), cx)` or `focus_handle.dispatch_action(&SomeAction, window, cx)`.

Actions with no data are defined with the `actions!(some_namespace, [SomeAction, AnotherAction])` macro call. Otherwise the `Action` derive macro is used.

Action handlers can be registered on an element via the event handler `.on_action(|action, window, cx| ...)`. Like other event handlers, this is often used with `cx.listener`.

## Notify

When a view's state has changed in a way that may affect its rendering, it should call `cx.notify()`. This will cause the view to be rerendered. It will also cause any observe callbacks registered for the entity with `cx.observe` to be called.

## Entity events

While updating an entity (`cx: Context<T>`), it can emit an event using `cx.emit(event)`. Entities register which events they can emit by declaring `impl EventEmitter<EventType> for EntityType {}`.

Other entities can then register a callback to handle these events by doing `cx.subscribe(other_entity, |this, other_entity, event, cx| ...)`. This will return a `Subscription` which deregisters the callback when dropped. Typically `cx.subscribe` happens when creating a new entity and the subscriptions are stored in a `_subscriptions: Vec<Subscription>` field.

## Component design

1. **Stateless where possible**: use `RenderOnce`; keep state in entities only when needed.
2. **Size system**: support `xs`, `sm`, `md` (default) and `lg` through a shared sizing trait.
3. **Desktop conventions**: buttons use the `default` cursor, not `pointer`, unless they are link buttons. UI conventions beyond this list live in `crates/ui/AGENTS.md` and `docs/design/`.
4. **Semantic theme tokens** (colors, spacing, radius, typography, shadows, motion) instead of per-component styling fields. App code and shared components read them from `AppTheme`; `cx.theme()` is read only inside kit components ([decision #11](../docs/design/DESIGN_LANGUAGE.md#decided)).
5. **Internationalization**: use `rust-i18n`; visible UI copy must be localized, accessibility labels may stay in English.
