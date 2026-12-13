# `write_stdin` cannot write to a session left behind by `exec_command`

Module: agent

## Background

After `exec_command` reaches `yield_time_ms`, it stores the `std::process::Child` in `RuntimeInner::command_sessions`, and `write_stdin` takes the child process from the same map and writes to `child.stdin`. The implementation follows Codex unified exec's interactive command sessions. The current unit test `write_stdin_continues_a_running_command` reproduces on macOS: the child process `read line; printf ...` is still alive and `child.stdin` is `Some`, but `write_all` returns `Broken pipe`, and the child process then exits with 0; running the same Seatbelt profile directly with `std::process::Command` and a pipe reads normally. The test has been removed from the commit so as not to keep a failing case.

## Current gap

- There is no usable `write_stdin` integration test.
- `exec_command`'s `Stdio::piped()` write end appears to be closed early by the child process after the session is saved; the root cause is not identified.
- Interactive commands (waiting for input, REPL, pager) cannot continue.

## Impact

A model calling `write_stdin` gets a tool failure instead of command output; commands that need interaction can only be rewritten in non-interactive form. There is no data-loss risk, but the feature is unusable.

## Suggested next steps

1. Build a minimal Rust reproduction that keeps the `Child`, the reader thread and `sandbox-exec` together, print the child's fd state, and confirm whether the stdin write end is closed by `sandbox-exec`.
2. If `sandbox-exec` does not support this pipe arrangement, switch to a PTY (see Codex `utils/pty`) or keep separate ownership of `ChildStdin` in the session.
3. Restore the `write_stdin_continues_a_running_command` test in `crates/agent/src/codex_tools.rs` and add it to `crates/agent/tests/tools.rs`.
4. Closing condition: `cargo test -p agent --locked --lib codex_tools` and `cargo test -p agent --locked --test integration tools::` cover writing, waiting, ending and cancellation.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- `crates/agent/src/codex_tools.rs`
- `crates/agent/src/sandbox.rs`
