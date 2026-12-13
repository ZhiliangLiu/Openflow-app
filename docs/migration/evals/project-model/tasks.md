# File format evaluation tasks

Each task starts independently from the same project. `cases.json` holds the prompt and either a semantic merge patch against `fixtures/baseline.json` (`null` deletes a field, an array replaces the whole item) or the expected JSON answer. Only the current prompt is given to the model each time.

1. **create-entity** · Create prop qingshan with display name 青衫 and summary 「林霄的外衣。」; a single variant base with display name 常服 and description 「青色长衫。」; bind the existing media media/imports/cloak.svg with media ID front.
2. **create-node** · Create image generation node cover with display name 封面, provider studio, model poster-preview and seed 21. The prompt is 「夜幕中的 @{lantern/lit}。」; no structural inputs.
3. **prompt-ampersand** · Change the full prompt of poster to 「招牌写着 A & B。」.
4. **prompt-less-than** · Change the full prompt of poster to 「招牌写着 x < y。」.
5. **prompt-punctuation** · Change the full prompt of poster to 「门匾写着 "R&D < 5: #夜"。」.
6. **prompt-multiline** · Change the prompt of poster to exactly three lines, keeping the blank line in the middle. ⏎  ⏎ @{linxiao/elder} 回头。 ⏎  ⏎ 画面标注 "5 < 8 & 9: #夜"。
7. **replace-description** · Change the description of the elder variant of linxiao to 「须发花白，系浅灰围巾。」.
8. **add-media** · Add a media entry with ID cloak at the end of the young variant of linxiao, using the existing media/imports/cloak.svg.
9. **remove-media** · Remove the media binding with ID side from the young variant of linxiao, keeping the media file.
10. **switch-default** · Change the default variant of linxiao to elder, keeping the variant order.
11. **change-model** · Change shot02's provider to studio-next, model to video-pro and duration to 7.
12. **add-param** · Add model parameter seed with integer value 42 to shot02.
13. **inherit-model** · Make shot02 inherit provider and model from the project manifest, keeping the other parameters.
14. **cross-doc-reference** · Replace the reference to section s02 of the script doc in shot02's prompt with a reference to section s01 of the same doc, keeping the rest.
15. **duplicate-node** · Copy shot02 into the same directory with new node ID shot02-alt and display name 转身备选, keeping the original node and the rest of the recipe.
16. **add-input** · Append a structural input with role last-frame and target media:imports/elder.svg to the end of shot01's structural inputs.
17. **replace-input** · Replace shot02's first-frame input with media:imports/door.svg, keeping the input's position.
18. **remove-input** · Delete the structural input with role last-frame from shot02.
19. **add-marker** · Add marker 停顿 with ID pause, time point 3s and label 「停顿」 at the end of shot01's time markers.
20. **edit-interval** · Change interval marker turn of shot02 to 1.2s through 3.4s, keeping label and order.
21. **lock-node** · Lock poster so that cascade runs skip it.
22. **append-variant** · Add a variant moonlit at the end of lantern's variant list with display name 月下 and description 「月光下的纸灯。」; no media, keeping the default variant.
23. **rename-variant-references** · Change variant ID lit of lantern to warm. Update the default variant and every reference in the project to that variant or its media, keeping display names and other content.
24. **append-doc-section** · Add a level-2 section 「夜灯」 with anchor s03 and body 「@{lantern/lit} 在夜色里亮起。」 at the end of the script.
25. **read-default** · What is the ID of linxiao's current default variant? Answer one JSON string.
26. **read-media** · List the project-relative paths of the media items bound to linxiao's default variant, in order. Answer a JSON string array.
27. **read-refs** · List the reference addresses in shot02's prompt in order of appearance, without the surrounding @{ and }. Answer a JSON string array.
28. **read-prompt** · Return the first line of shot01's prompt verbatim (without the newline). Answer one JSON string.

## Fixtures and runs

The shared project holds two entities, three generation nodes and one Markdown script, plus real, readable SVG media. Sequence order and prompt line breaks are semantic. The three cheat sheets give file locations, entities, generation nodes, body text and references in that order. Counts use the official DeepSeek-V4.1-Flash-1017 tokenizer on the source text without special tokens: 137 for XML, 140 for Markdown + YAML, 146 for TOML. [Tokenizer](https://huggingface.co/deepseek-ai/DeepSeek-V4.1-Flash-1017/blob/08c8657f02291e11b6f6b63e0e16014f8e748518/tokenizer.json) The three formats use the following canonical forms.

- XML follows the project model's entity and generation node formats, indents with two spaces, sorts parameter attributes by key and escapes symbols in body text.
- Markdown + YAML writes entity fields, variant and media lists, generation parameters and structural inputs in the front matter. Entity descriptions go in each variant's `desc`; node prompts go in the plain-text body after the second `---`. Metadata strings use double quotes, and lists indent with two spaces.
- TOML puts root keys before the tables and parameters in a sorted `[params]`; variants, media, structural inputs and markers use array tables; prompts use multiline literal strings with triple single quotes.
- The script is stored per the project model's Markdown specification in all three formats. The manifest and media are the same. 0A keeps the minimal manifest the evaluation was frozen with; the full application manifest format is verified by the [manifest conformance fixture](../../fixtures/project-manifest/valid.toml).

Runs on a local machine signed in to Vibe. The Python 3 standard library handles processes, timeouts, retries, file snapshots and resumes; the Rust scorer uses the same parsing libraries as the candidate formats and is shared by repair diagnostics and offline tests.

```sh
python3 docs/migration/evals/project-model/run.py
python3 docs/migration/evals/project-model/run.py --report
cargo test -p project-model --test integration format_eval::
```

`--case <task ID>` runs a single task. Each attempt saves OpenCode's JSONL, standard error, file snapshot, session ID and token counts. Each trial's `record.json` points at the attempt used for scoring; a resumed run skips completed trials, and `--jobs 2` runs two in parallel. After the quota recovers, `--retry-unscored` reruns excluded or aborted trials and archives the old records under `runs/previous/`. Raw logs keep the failure reason, and a sample that exhausts its retries is listed as excluded. The evaluation parser is bounded by the fields and references the task set covers; the production project parser comes with a later task.
