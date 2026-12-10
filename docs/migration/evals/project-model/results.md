# Entity and generation node file format evaluation

The evaluation measures whether a weak model can read and write project files accurately, using Vibe DeepSeek in a general OpenCode coding environment. Each format has 24 edit tasks and 4 read tasks, each tried 3 times, 252 trials planned. The configuration loads only the pinned Vibe provider plugin, and sampling uses the provider defaults. Each trial starts independently from the same semantic project, and the model receives only the matching cheat sheet and the same prompt. After an edit turn ends, the scorer compares the whole project's semantic tree and sends only the first diagnostic back to the same session for one repair.

Parse failures and semantic errors are mutually exclusive, over scored edit tasks as the denominator. The repair success rate includes edit tasks already correct in the first turn. A read task scores when the JSON answer matches and the project is unchanged, allowing a single Markdown code fence. Patch size is the mean number of lines the first edit adds and deletes; a binary addition or deletion counts as one line per file. Output tokens take OpenCode's `tokens.output` for every step, including one successfully delivered repair turn; retry cost is kept separately in the logs. First writes and repair records are saved under `runs/`. The run stops immediately on Vibe quota exhaustion or the plugin's equivalent notice. The isolated configuration forbids later trials from using pay-as-you-go credit; samples that still hit a runner or provider failure after retries are listed separately. When such a failure happens in a trial, that trial does not enter the accuracy denominator. Only rounds completed for all three formats count for sign-off. The task-count difference between XML and the top-ranked format is converted as 24 × the first-turn pass rate difference.

The `switch-default` task tests a switchable default variant. The current format fixes `id="default"` and removes that operation, so the task corresponds to no product operation and stays in the totals only to keep the frozen sample comparable. For the same reason, entities in the frozen fixtures use a `default-variant` attribute and markers use `label`, unlike the current format's fixed base variant and `name`; these differences are the same for all three formats and do not affect the comparison between formats.

The owner decided to adopt XML after the first complete round of 84 trials and stopped rounds two and three. Edits and reads scored full marks in all three formats, so XML was chosen by the rule that keeps the baseline on a tie. XML's first edits changed 3.1 lines on average, and its output tokens averaged 1,162.8 per task, the lowest on both measures.

**Limitations.** All three formats scored full marks in the first round, a ceiling effect in the task set: the results only show that all three formats clear the read and write bar for a weak model, not which format is more accurate; patch lines and output tokens are secondary evidence only. Only one round was signed off, so there is no between-round variance; the first turns had no failures, so the repair turn is untested in the signed-off sample. The task set also does not cover harder cross-file changes; recorded replay in implementation task 3D keeps testing those.

Before the stop, 39 more second-round samples were kept as supplementary evidence (not part of sign-off): 123 trials completed, 0 excluded and 129 unfinished. The only two first-turn failures in these samples are both multiline prompt tasks: XML kept the prefix of the old sentence and Markdown + YAML dropped the closing punctuation; both were repaired in the same session after receiving the diagnostic. Vibe's budget view, account identity and availability checks failed intermittently; samples that succeeded on retry were scored from their valid output, and attempts still unfinished at the stop keep their original logs.

<!-- format-eval:begin -->
Configuration: `vibe-agent/deepseek-v4-1-flash-1017`, OpenCode `opencode v2.5.1`, plugin `opencode-vibe-agent@0.4.2`, started 2026-12-10, 3 rounds, at most 3 retries per trial; task set SHA-256 `615b7b5f4be1986c5716dad9c0a4d483ce69ce3eda79c72855984a5137788890`.

### Complete rounds used for sign-off

| Format | Scored | Excluded | Quota aborted | Unfinished | First-turn parse failures | First-turn semantic errors | Succeeded after at most one repair | Reads correct | First-turn patch lines/edit task | Output tokens/scored task |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| xml | 28 | 0 | 0 | 0 | 0/24 (0.0%) | 0/24 (0.0%) | 24/24 (100.0%) | 4/4 (100.0%) | 3.1 | 1162.8 |
| md | 28 | 0 | 0 | 0 | 0/24 (0.0%) | 0/24 (0.0%) | 24/24 (100.0%) | 4/4 (100.0%) | 4.6 | 1405.8 |
| toml | 28 | 0 | 0 | 0 | 0/24 (0.0%) | 0/24 (0.0%) | 24/24 (100.0%) | 4/4 (100.0%) | 5.4 | 1531.5 |

Per-task anomaly records

No failures, exclusions or quota aborts are recorded.

### Rule calculation

All three formats tie on the ranking metrics; the recommendation keeps XML.

The owner chose `xml` after completing 1 of 3 rounds (84 trials) and stopped the remaining plan.

### Extra records kept before the stop

The incomplete rounds below do not take part in sign-off; their files, diagnostics and retry records are kept.

| Format | Scored | Excluded | Quota aborted | Unfinished | First-turn parse failures | First-turn semantic errors | Succeeded after at most one repair | Reads correct | First-turn patch lines/edit task | Output tokens/scored task |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| xml | 13 | 0 | 0 | 43 | 0/9 (0.0%) | 1/9 (11.1%) | 9/9 (100.0%) | 4/4 (100.0%) | 2.8 | 1385.3 |
| md | 13 | 0 | 0 | 43 | 0/9 (0.0%) | 1/9 (11.1%) | 9/9 (100.0%) | 4/4 (100.0%) | 4.6 | 1756.2 |
| toml | 13 | 0 | 0 | 43 | 0/9 (0.0%) | 0/9 (0.0%) | 9/9 (100.0%) | 4/4 (100.0%) | 5.1 | 1310.8 |

Per-task anomaly records

- `2-prompt-multiline-xml` · first turn: `nodes/poster.xml:6:3 [semantic.ast] /prompt expected "@{linxiao/elder} 回头。\n\n画面标注 \"5 < 8 & 9: #夜\"。", got "夜色里，@{lantern/lit} 照亮 @{linxiao/elder} 回头。\n\n画面标注 \"5 < 8 & 9: #夜\"。"`
- `2-prompt-multiline-md` · first turn: `nodes/poster.md:1:1 [semantic.ast] /prompt expected "@{linxiao/elder} 回头。\n\n画面标注 \"5 < 8 & 9: #夜\"。", got "@{linxiao/elder} 回头。\n\n画面标注 \"5 < 8 & 9: #夜\""`
<!-- format-eval:end -->
