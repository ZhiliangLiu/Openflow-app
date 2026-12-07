---
name: design-handoff
description: 'Bridge a module design session and a separate implementation session: the design session turns the approved module design and task breakdown into a self-contained handoff prompt; the implementation session reads it, reviews the design, asks every question and suggestion in one batch, waits for answers, then implements all tasks in one pass. Use whenever work is split across sessions — preparing or receiving a handoff prompt, handing a task list to another agent, or starting implementation from someone else’s design — including when the user says "写一段 prompt 给下一个 session", "把这个设计交给实现 session", or "按这份施工单实现".'
---

# Design Handoff

Two sessions, one protocol. The design session owns the documents; the implementation session owns the code. The handoff prompt is the only thing that crosses between them, so it must carry the goal, the background, the exact documents to read, and the two-phase protocol. It must not depend on the design session's memory.

The prompt is pasted text, not a repository document. Keep it to roughly one page and point at the documents that hold the detail. Duplicating the design into the prompt creates a copy that drifts.

## Mode A: Write the handoff (design session)

### 1. Make the design handoff-ready

The implementation session must be able to finish without making design decisions. Check the module's documents before writing the prompt:

- The module spec `docs/migration/modules/<name>.md` follows `docs/migration/modules/AGENTS.md`: responsibilities, boundaries, contracts, errors, data formats, concurrency, acceptance, and open questions.
- The task breakdown `docs/migration/tasks/<name>.md` exists and follows `docs/migration/tasks/AGENTS.md`: every task has purpose, prerequisites, files, interfaces, steps, pitfalls, tests, and a runnable completion condition.
- No two tasks edit the same file at the same time; a scaffolding task may create stubs that later tasks replace, and the breakdown says which task owns each file after the stub.
- The stated baseline is true now: which crates and files exist, which are created by T1, which dependencies have landed, and the branch or commit the work starts from.
- Every public type and function the tasks need already appears in the spec's contract section. The implementer must not invent interfaces.
- Remaining questions are decided, or marked owner-only under 待定问题 with options and a recommendation.
- The spec and task breakdown agree on interfaces, commands, counts, and cross-references; duplicated contract text has not drifted apart.
- Acceptance items that cannot be verified in this environment are recorded in `issues/` with an index entry, not silently skipped.
- Cross-cutting requirements are covered or explicitly marked not applicable: logging, i18n, data safety, cancellation, failure, performance, platform, security.
- Ported behavior names the `master` paths and symbols to read, and the fixtures that prove compatibility.
- Acceptance commands are exact, runnable in this workspace, and consistent between the spec's completion conditions and the task breakdown.

If the task breakdown is missing, write it first; a prompt that asks the implementer to plan is not a handoff. If a check fails because of a design decision, resolve it now or record it as an owner question. Do not push it into the prompt as "figure it out" — every decision left open becomes a question batch later. Do not compensate for a document defect inside the prompt either: a decision that lives only in the prompt is not resolved, because the next reader of the documents will not see it. Fix the spec and the task breakdown first, then write the prompt.

### 2. Write the prompt

Fill this template in the language of the design documents (Chinese in this repository). Replace every placeholder; delete nothing.

````markdown
你是 `<module>` 模块的实施 session。本 prompt 是唯一跨 session 的交接材料；完整背景与规格在下面列出的文档里。先审阅，再一次性实现。开始前先读 `.agents/skills/design-handoff/SKILL.md` 的 Mode B（若该文件存在）。

## 协议（按顺序执行）

1. 先读文档和代码，不改任何文件。
2. 一次性输出全部问题和建议：每条给出文档位置、为什么重要、选项及各自利弊（是治本还是只缓解症状）、建议、是否阻塞。阻塞问题排在前面。最后一行写“若全部按建议回答，我将……”。
3. 停止并等待回答。不要写代码，不要改文档，不要先做“不受影响”的任务。
4. 收到回答后，一次性完成全部任务：先读设计 session 更新后的文档，补齐仍未落进文档的回答，再按依赖顺序实现全部任务，逐任务运行完成条件，最后跑最终验收。
5. 实现中不再提设计问题。确实被阻塞时停止并一次性汇报，不要猜测，也不要逐条提问。

## 目标

<模块做什么，这次交付什么，一句话。>

## 背景

<为什么做、当前代码状态、已交付的依赖、这次明确不做什么。五到十行，不写对话历史。>

## 必读（按顺序）

1. `docs/migration/modules/<name>.md` — 模块规格与契约，全文。
2. `docs/migration/tasks/<name>.md` — 施工单，全文。
3. `docs/migration/MIGRATION_PLAN.md` §<n> — <为什么读>。
4. `docs/migration/AGENTS.md`、`docs/migration/modules/AGENTS.md`、`docs/migration/tasks/AGENTS.md` — 规则。
5. `master` 参考，用 `git show master:<path>` 阅读：<path> 中的 <symbol>，保留 <行为/字段/边界>，丢弃 <外壳/平台代码>。
6. 相关契约：`docs/migration/modules/<other>.md` §契约、`crates/<other>/src/contracts.rs` — <消费或提供什么>。

## 范围

- 只修改：<crate、文件清单>。
- 不修改：<其他模块、其他文档、锁文件规则等>。
- 在独立 git worktree 中实施，基于 `<branch>` 分支。

## 已定决策与约束

- 契约以 `<name>.md` §契约为准，不得自行增删接口。
- 只使用 T1 锁定的依赖，不新增依赖。
- 代码规则：<无注释、生产代码禁止 unwrap/panic!/unsafe、测试夹具与临时目录等>。
- 日志与 i18n：<本模块的具体要求，或“无日志 / 无 i18n”及原因>。

## 交付与验收

- 完成 `tasks/<name>.md` 的全部任务。
- 每项任务的完成条件见该任务；最终验收：<精确命令与预期结果>。
- 文档与代码保持一致；实现中发现的偏差在同一变更中修正文档。
- 结束时给出实施报告：完成的任务、运行的命令与结果、对文档的改动、偏差、未完成项、后续建议。
````

Prompt rules:

- A fresh session with only this prompt and the repository can act on it. No "as discussed", no references to the design session's reasoning.
- Every document reference is an exact path, with a section anchor when only part is needed. Every `master` reference names the symbols to inspect, not just the directory.
- State what is out of scope as clearly as what is in scope; the implementer will otherwise fill the gap.
- Every constraint must be satisfiable by every task. If a prompt rule conflicts with a task step, fix the rule or the task before handing off; the implementer cannot satisfy both.
- Do not paste the design or code into the prompt. Link the documents. If the prompt grows past about one page, the excess is usually a decision that belongs in the documents or a detail that belongs behind a link.
- Keep the protocol section verbatim. It is the gate, not a suggestion.

### 3. Hand it over

Tell the user to paste the prompt into a fresh implementation session. Keep the design session available until the question batch is answered, because answers may change the module documents.

### 4. Answer the question batch

When the batch comes back, answer every item in one reply. If an answer changes the design, update the module spec and task breakdown first, plus every consumer document the change affects; do not leave the documents contradicting the answer. If an answer is owner-only, say who decides and what is blocked until then. End with a short "已更新 <paths>，按回答继续" so the implementation session can start its single pass without re-reading the whole design.

If the batch reveals that the design was not handoff-ready, fix the documents before replying. The round trip is the cost of discovering the gap; the next handoff should not repeat it.

## Mode B: Consume the handoff (implementation session)

### Phase 1: Read before judging

Read the prompt, then the listed documents in order, then the current state of the code: crate tree, `Cargo.toml`, `src/contracts.rs`, existing tests. Do not edit anything yet. Reading first is what separates a review from a reaction to the first paragraph.

### Phase 2: Review, ask once, stop

Review the design against the repository as it is:

- The prompt is complete: no placeholders left, and every path and section anchor it names exists (or is explicitly marked as created by the work).
- The stated baseline is true: files said to be missing are missing, files said to exist exist, and the branch or commit still holds.
- Every prompt constraint is satisfiable by every task.
- Contract completeness and consistency with existing consumers and ports.
- Task interfaces match the spec's contract section; no task invents an interface.
- Task ordering: can every task build on the previous one, and is each crate buildable at the end of its task?
- File ownership: no two tasks edit the same file concurrently; a scaffolding stub has one owner and the breakdown names the later owner.
- Acceptance commands: do they exist and can they run here? Are items that cannot run recorded in `issues/` instead of skipped?
- Cross-cutting requirements: logging, i18n, data safety, cancellation, failure, performance, platform, security.
- `master` references for ported behavior: present, specific, and consistent with the spec.
- Risks the design should have covered: data loss, concurrency, platform differences, security, logging, i18n.
- Anything the implementer would have to decide that the design should have decided.

Then output one batch, in the handoff's language. If the harness has a structured question tool, submit the batch with it; otherwise use this format:

````markdown
## 交接审阅

读了：<文档与代码路径>
结论：<可以开工 / N 个阻塞问题>

### 阻塞问题

1. **<标题>** — `docs/migration/...` §<章节> / T<n>
   - 现状与影响：……
   - 选项：A（利/弊）；B（利/弊）
   - 建议：A，因为……
   - 是否阻塞：是（阻碍哪些任务）/ 否

### 非阻塞建议

1. **<标题>** — `docs/migration/...` §<章节>
   - 建议：……
   - 理由：……

### 若全部按建议回答

我将按 T1 → T<n> 实现，逐任务运行 <命令>，最后运行 <最终验收>；设计 session 更新文档后，我只补齐未落地的回答。
````

Then stop. Do not write code, do not edit documents, do not start with the safest task while waiting. A wrong decision repeated across ten tasks costs more than one round trip.

### Phase 3: After the answers, implement in one pass

- Re-read the sections the design session updated. Do not re-apply answers already encoded there; fill only what an answer left out, and update documents where implementation reality diverges.
- Implement every task in dependency order. Follow the task breakdown exactly; do not skip steps or invent interfaces.
- Run each task's completion command before moving on, and the final acceptance at the end. Keep the crate buildable after every task.
- Progress updates are fine; new design questions are not. If something truly blocks you, stop and send one batched blocker report instead of guessing or asking one item at a time.
- Where reality diverges from the documents, update the documents in the same change and list the deviation in the report.
- If the task list itself is wrong (wrong order, missing file, impossible acceptance), that is a design defect: stop and report it rather than silently patching the plan.

### Final report

Report in the conversation, not as a new repository document. The user of this session needs the outcome; the documents need only the corrected facts.

````markdown
## 实施报告

- 完成：<T1–T10，或逐项列出>
- 基线：<worktree、分支与起始提交>
- 验证：`<命令>` → <结果>；`<测试命令>` → <N passed>；`<clippy/fmt>` → <结果>
- 代码审阅：<code-review-skill 的发现及处理>
- 文档变更：<改了哪些、为什么>
- 偏差：<与施工单不同之处，文档已如何修正>
- 未完成 / 阻塞：<无，或具体项>
- 后续建议：<可执行的事项>
````

## Checks

Before handing over: the prompt names every document the implementer needs, the acceptance commands are real, and no open design decision is left for the implementer.

Before starting implementation: the implementer read the documents, the question batch covers all blocking issues, and no file was changed before the answers arrived.

After implementation: every task's completion condition ran, the final acceptance passed, the documents match the code, and the report lists deviations instead of hiding them.

## Repository specifics

- Module specs live in `docs/migration/modules/<name>.md`; task breakdowns in `docs/migration/tasks/<name>.md`. Their `AGENTS.md` files are normative.
- Do all code changes in a git worktree, never in the primary checkout.
- Code has no comments; production code avoids `unwrap`, `panic!`, `unsafe`, and `println!`; business crates log through `logging` and never produce UI strings.
- After every code change, run the `code-review-skill` skill on the diff and address its findings before reporting back.
