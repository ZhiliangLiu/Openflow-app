# `apply_patch` 只支持 Codex 补丁语法的核心子集

模块：agent

## 来龙去脉

Codex 的 `apply-patch/src/parser.rs` 接受 `*** Begin Patch`、`*** Add File:`、`*** Update File:`、`*** Delete File:`、`*** Move to:`、`@@` 上下文和 `*** End of File`，并允许一定的前导/尾随空白和模糊上下文匹配。`master:apps/server/src/agent/tools/` 的补丁工具也依赖完整语法。当前 `crates/agent/src/patch.rs` 按核心子集重写：支持新增、修改、删除、移动与 `@@` 分块，但不支持 `*** End of File`、`*** Environment ID:`、带行号的 `@@ -a,b +c,d @@` 以及模糊上下文匹配。

## 当前缺口

- 带 `*** End of File` 的补丁在解析时返回 `agent.invalid_command`。
- 带环境 ID 的补丁无法解析。
- 上下文不完全匹配时直接失败，没有 Codex 的顺序搜索与容错。
- 新增文件不自动创建父目录。

## 影响

模型按 Codex 文档生成完整语法时可能被拒绝；大文件尾部修改和上下文漂移的补丁需要重写。失败时原文件不变，不会产生半个补丁，但用户会看到工具错误。

## 建议下一步

1. 在 `crates/agent/src/patch.rs` 增加 `*** End of File`、环境 ID 和带行号分块头的解析。
2. 为上下文匹配增加与 `apply-patch/src/seek_sequence.rs` 等价的前向搜索，保持顺序应用语义。
3. 在 `crates/agent/tests/patch.rs` 增加对应用例，并用真实文件夹具验证失败时原文件不变。
4. 收口条件：`cargo test -p agent --locked --test patch` 覆盖上述语法并通过。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- `crates/agent/src/patch.rs`
- `crates/agent/tests/patch.rs`
