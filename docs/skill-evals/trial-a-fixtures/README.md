# Trial A: seeded errors for the linters

Trial A checks whether deterministic linters for scripts, storyboards and prompts find what the manual self-check steps in the built-in skills look for today. Each file below holds known errors. Remove a self-check step from a skill only after its linter reports every seeded error of that kind here and nothing else.

| File | Holds |
| :--- | :--- |
| [`seeded-script-errors.md`](seeded-script-errors.md) | One episode, eight scenes, 9 errors |
| [`seeded-storyboard-errors.md`](seeded-storyboard-errors.md) | Two tables, ten rows, 8 errors |
| [`seeded-prompt-errors.xml`](seeded-prompt-errors.xml) | Seven `<video-gen>` nodes, 8 errors |

## How to use them

- Run the linters with [`../fixture`](../fixture) as the project. The storyboard and the prompts use its entities, and the storyboard breaks down its [`ep01-script`](../fixture/docs/ep01-script.md). The script stands alone; its characters have no entities.
- A project holds one node per file. `seeded-prompt-errors.xml` wraps its nodes in `<prompt-fixtures>`, so pass each `<video-gen>` to the linter on its own and add the line offset to its result.
- An error counts as found when the linter names the same file, the same line and the same defect. The diagnostic column gives the content of the message, not its wording. The two codes in it exist in `crates/project-model`; the other checks have no code yet.
- A diagnostic on any line that is not in the catalog is a false positive. The controls listed under each table are the likeliest ones.
- Line numbers count from 1 and include the front matter. When a file changes, update its table in the same change.

## Script

Rules: [`formatRules/script.md`](../../../resources/skills/workflow/references/methods/formatRules/script.md). Lengths count Chinese characters without punctuation, the `△` marker and the speaker name.

| ID | Line | Scene | Defect | Expected diagnostic |
| :--- | :--- | :--- | :--- | :--- |
| SC-01 | 26 | 1-2 | Malformed scene header: `1-2 旧仓库 夜内` | The header is not `scene number, time · interior/exterior, location`: the location comes before the time and `·` is missing. The scene number 1-2 is still readable |
| SC-02 | 44 | 1-3 | `人物：` and `出场人物：` differ | `出场人物：` lists 老吴, who is not in `人物：` on line 38 |
| SC-03 | 46 | 1-5 | Skipped scene number | 1-5 follows 1-3; 1-4 is missing |
| SC-04 | 62 | 1-6 | Dialogue line over 38 characters | The line of 老吴 has 51 characters; the limit is 38 |
| SC-05 | 64 | 1-6 | `△` line over 80 characters | The action line has 101 characters; the limit is 80 |
| SC-06 | 72 | 1-7 | Forbidden tag `[BGM]` | A post-production tag in the script body |
| SC-07 | 74 | 1-7 | Forbidden tag `[特写]` | A camera tag in the script body |
| SC-08 | 80 | 1-8 | Location spelled two ways | 旧仓房 differs by one character from 旧仓库 in scenes 1-3, 1-5 and 1-6 |
| SC-09 | 82 | 1-8 | Character spelled two ways | 小洲 differs by one character from 小周 in scenes 1-1, 1-2, 1-3 and 1-7. The name returns on lines 86 and 88; one diagnostic for the scene is enough |

Controls: scene 1-1 is correct. Line 16 is an action line of 70 characters and line 18 a dialogue line of 35, both just under the limit with or without punctuation. In scene 1-8 `人物：` and `出场人物：` agree, so SC-09 is not a second SC-02. Scene 1-6 follows 1-5 correctly.

## Storyboard

Rules: [`storyboard-shot`](../../../resources/skills/storyboard-shot/SKILL.md) and [`segmentationAndAssembly`](../../../resources/skills/workflow/references/methods/segmentationAndAssembly.md) section 2. The target length is on line 10 of the file. The clip limit is 15 seconds, the maximum of the project's default video model, MiniMax H3; pass both to the linter if it does not read them itself.

| ID | Line | Row | Defect | Expected diagnostic |
| :--- | :--- | :--- | :--- | :--- |
| SB-01 | 10 | Whole document | Total duration off target by more than 10% | The rows add up to 60 s; the target is 50 s, so the total is 20% over |
| SB-02 | 14 | Table of scene 1 | Scripted dialogue omitted | `林月：好。` (`ep01-script`, line 26) is in no row |
| SB-03 | 18 | S03 | Scripted dialogue duplicated | `陈浩：别走了。` (`ep01-script`, line 20) is already in S02, line 17 |
| SB-04 | 19 | S04 | `接着演` row with a mismatched opening | `开始状态` has the two face to face one step apart; S03 ends with 陈浩 behind 林月, his arms around her waist |
| SB-05 | 20 | S05 | `接着演` row with an empty opening | `开始状态` is empty; S04 has an ending state to continue from |
| SB-06 | 21–22 | S06, S07 | Clip over the model limit | `shot06` is 9 s + 8 s = 17 s; the limit is 15 s. Neither row is over it alone |
| SB-07 | 23 | S08 | Unresolvable reference `@{station-clock}` | `project_model.ref.root_missing`: no entity or document has this ID |
| SB-08 | 27 | Table of scene 2 | Missing column | The table has 10 columns; `画面任务` is missing between `接上一镜` and `镜头` |

Controls: S03 continues S02 with the same words in `开始状态` as in the `结束状态` above it, so its join is correct. S02, S06, S07, S08 and S10 are cuts and S09 is a skip; their openings are not compared word for word with the row above. S09 and S10 have ten cells like their header, so SB-08 is one diagnostic for the table and not one per row. The total stays more than 10% over the target after `shot06` is cut to 15 s.

## Prompts

Rules: [`image-prompting`](../../../resources/skills/image-prompting/SKILL.md) for names, [`protocol/mentions`](../../../resources/skills/protocol/mentions/SKILL.md) for `#name`, [`promptWriting`](../../../resources/skills/workflow/references/methods/promptWriting.md) sections 3 and 6 for cross-clip phrasing and trigger words, and [`formatRules/minimaxH3.md`](../../../resources/skills/workflow/references/methods/formatRules/minimaxH3.md) section 2 for cut times.

| ID | Line | Node | Defect | Expected diagnostic |
| :--- | :--- | :--- | :--- | :--- |
| PR-01 | 37 | `p02-character-names` | Character name outside dialogue | 林月 is the name of entity `linyue` |
| PR-02 | 38 | `p02-character-names` | Nickname outside dialogue | 老陈 is an alias of entity `chenhao` |
| PR-03 | 49 | `p03-name-selector` | `@{chenhao#name}` outside dialogue | `project_model.prompt.character_name` |
| PR-04 | 59 | `p04-cross-clip-zh` | Forbidden cross-clip phrasing | `承接上一镜` points to another clip, which the model does not see |
| PR-05 | 72 | `p05-cross-clip-en` | Forbidden cross-clip phrasing | `same as above` points to text the model does not see |
| PR-06 | 94 | `p06-cut-times` | Cut times not increasing | `[Shot 3]` is at 00:03.000, before `[Shot 2]` at 00:06.000 on line 93 |
| PR-07 | 110 | `p07-trigger-words` | Trigger word `softly` | The word brings soft light and soft focus; write `lightly` or another concrete word |
| PR-08 | 112 | `p07-trigger-words` | Trigger phrase `God rays` | The phrase brings volumetric shafts; write `hard side light through floating dust`. The match ignores case |

Controls: `p01-control` has no errors. Its line 22 holds `@{linyue#name}` inside `<d>` and cut times that increase, and its line 21 says `Hard side light`, the wording that replaces `god rays`. Line 39 has the name 林月 inside “ ” as a spoken line, which is allowed.
