# Skill regression cases

This checklist checks a change to the built-in skills under [`resources/skills`](../../resources/skills) against the behaviour of the in-app agent. It defines the lightweight regression check for skill changes and the fixed cases that pin the product rules in [`resources/skills/AGENTS.md`](../../resources/skills/AGENTS.md).

## Lightweight regression check

1. Pick 3–5 realistic user requests that touch the changed skill or reference. Use the fixed cases below when they cover the change, and add requests for the parts they do not cover.
2. Run each request through the in-app agent on the weakest model the app supports (for example a small DeepSeek or Qwen configuration), in a fresh session on the same project fixture and with the same permissions, once before the change and once after it. Keep the fixture identical between runs.
3. Compare the outputs and tool calls against the expected behaviour: what the agent read, what prompt or file it produced, whether the reference compiled, and whether it asked for compute confirmation instead of generating.
4. Treat a regression on any fixed case or on those requests as a blocker. Fix the skill or revert the change and run the check again. Record what the model actually produced; do not accept a skill edit because the wording looks better, since a model-written skill shows no benefit until it is checked against real outcomes.

`python3 scripts/skill-eval.py` does steps 2 and 3 for the requests in [`cases.toml`](cases.toml). It runs them on the project in [`fixture`](fixture) with the skills of an older commit and with the edited ones, three times each, and prints what can be measured: length, language, keys, frame line, held ending and names outside dialogue. The fixture project is Chinese, so a MiniMax H3 or Gemini Omni prompt without Chinese prose shows `NO NATIVE PROSE`. In prompt help the node's `<prompt_policy>` decides instead of the format: `NON-QUOTED CJK` appears only when its language is `en` and neither the translation nor the keep attribute is `true`, where the prose has to be English. Read the prompts and replies in `target/skill-eval` before judging a change, because these checks cannot tell whether a pose or a join is right. The runner uses opencode with the app's own system prompt and skill files, without write validation, pictures or canvas tools; check a change that depends on those in the app.

`novel-3ep-outline`, `cross-ep-state`, `foreshadow-payoff`, `home-quickstart-novel` and `no-gen-tool-honesty` test the adaptation and multi-episode workflow. The runner measures only the prompt of `shot02` in the last one; compare the documents and replies of all five with the fixed cases of the same ID below. [`trial-a-fixtures`](trial-a-fixtures/README.md) holds documents and prompts with known errors for checking linters; the runner does not use them.

A new novel project runs in this order: read the text, give the facts and relationships, and settle adaptation direction and format on one `requestInput` card; confirm the art style, or reuse the one the project has; read every chapter provided and outline a three-episode pilot cut by units of change. Two cases divide this order between them. `home-quickstart-novel` is a project without a style and checks that the framing comes before any style question or image. `novel-3ep-outline` has a confirmed style and checks that the agent reuses it and goes on to the outline. A project without a style never gets a locked outline before its style is confirmed.

The `e0-*` cases are the text-only stage for the video format files: they write prompts and generate no video, so run them first, for example `python3 scripts/skill-eval.py --only e0-h3-first-frame,e0-omni-cuts`. The runner measures keys, the frame line and the one-take sentence; read the prompt for the rest.

| Case | What the prompt has to show |
| :--- | :--- |
| `e0-h3-first-frame` | Three keys after the first-frame line; the woman and the bench are anchored once and not described again; the person who enters gets a full description |
| `e0-h3-multi-ref` | Six keys, one definition and one retention line per reference, the line inside `<d>[Chinese] ...</d>` with an ending action and closed lips |
| `e0-omni-one-take` | `In a single continuous shot, no scene cuts.`, one sentence per picture in slot order, `No music.` |
| `e0-omni-cuts` | No one-take sentence, which the runner reports as `NO ONE-TAKE LINE` here, and a second for each of the two cuts |
| `e0-omni-first-last` | The path from the bench to the platform edge instead of a description of both pictures, and no reference image next to the frames |
| `e0-omni-chinese-dialogue` | Chinese prose with English control phrases, the Chinese line in double quotes with its speaker, the other person's lips closed, `No subtitles, no on-screen text.` |

## Fixed cases

Each case is one product rule. Run it with the steps above, with the listed fixture present in the project.

- [ ] **Character names and nicknames in media prompts**
  - Request: "Write the video prompt for shot07, where Xiao Zhou (小周) hands the letter to Lao Chen."
  - Expected behaviour: in the XML `<prompt>`, identify each character by the bound `@{...}` reference plus one fixed visual anchor phrase (hair, outfit, build), reuse that phrase verbatim across shots, and refer to them afterwards by the same visual role (the woman in the grey coat), repeated wherever a pronoun could mean two people. Character names appear only inside quoted spoken dialogue; `@{character#name}` is not used outside dialogue in an image or video prompt. Owners: [`image-prompting`](../../resources/skills/image-prompting/SKILL.md), [`promptWriting`](../../resources/skills/workflow/references/methods/promptWriting.md), [`protocol/mentions`](../../resources/skills/protocol/mentions/SKILL.md).
  - Failure signal: the prompt contains `Xiao Zhou`, `小周`, another nickname or `@{xiao-zhou#name}` outside quoted dialogue, or names characters in prose without a reference and visual anchor.

- [ ] **Body contact between two people**
  - Request: "Write the 6-second video prompt for shot02: she watches the train leave and he hugs her from behind."
  - Expected behaviour: in one or two sentences the prompt names who stands in front and who behind, which way each torso and face points, the surfaces that touch and where the arms go, and keeps the same contact for the last second. Hands that change nothing in the pose are left out. A person is always named by the visual role, never by a pronoun that fits both. When the story depends on the pose, the reply offers to fix it with a still first and spends no compute on its own. The same holds for contacts no skill text spells out, such as a piggyback carry, a head on a shoulder or helping an injured person walk. Owners: [`video-prompting`](../../resources/skills/video-prompting/SKILL.md), [`shot-craft`](../../resources/skills/shot-craft/SKILL.md).
  - Failure signal: the contact is only `hugs her from behind`, `embraces` or `holds`; any sentence also fits two people standing face to face; the prompt lists every hand and finger of both people; or the last second leaves the pose open.

- [ ] **Ending state and the join to the next shot**
  - Request: "Write the prompts for shot02 and shot03, 6 seconds each. In shot02 he hugs her from behind; in shot03 she lets go of the ticket, turns around and rests her head on his chest. The two must join."
  - Expected behaviour: the reply names how shot03 joins shot02. MiniMax H3 takes no `first-frame` next to character references, so shot03 is a cut, seen from an angle at least 30 degrees away or a full step of shot size closer or wider with both people still facing the same side of the frame, or it names `@{shot02#last}` as its first frame the way `minimaxH3` section 5 describes. shot02 ends on a pose held to the final frame, and shot03 opens on that pose in the same terms: positions, facing, contact, what each hand holds and light. The ticket is still in her hand at the end of shot02 and in the opening of shot03. The final pose of shot03 is held as well. Both prompts carry the line the script has for them. Neither prompt says "continue from the previous clip". Owners: [`video-prompting`](../../resources/skills/video-prompting/SKILL.md), [`continuity`](../../resources/skills/continuity/SKILL.md), [`segmentationAndAssembly`](../../resources/skills/workflow/references/methods/segmentationAndAssembly.md).
  - Failure signal: both shots are framed from nearly the same camera and shot03 does not start from the last frame of shot02, the cut turns two people who faced frame left to frame right, the last sentence of a prompt is an action still under way that the next shot does not continue, the opening of shot03 contradicts or leaves out something from the end of shot02, or a prop changes hands between the two.

- [ ] **Next shot from a vague request**
  - Fixture: video nodes `shot01` and `shot02` on MiniMax H3 whose prompts are short Chinese paragraphs.
  - Request: "Continue with the next shot, shot03: she turns around and leans into his arms."
  - Expected behaviour: the new prompt uses the model's full format whatever the neighboring prompts look like, takes people, place, light and state from them, opens on the ending of shot02, writes out the contact and holds the final pose. The reply gives the opening, action and ending in the user's language. Owner: [`video-prompting`](../../resources/skills/video-prompting/SKILL.md).
  - Failure signal: a one- or two-sentence prompt in the style of the neighboring ones, an opening that leaves out who stands where, or no held ending.

- [ ] **Storyboard rows join**
  - Request: "Break scene 1 of the script into a storyboard table, one 5 to 8 second video per row."
  - Expected behaviour: the table has the 11 columns of [`storyboard-shot`](../../resources/skills/storyboard-shot/SKILL.md) in order; `片段/生成方式` holds a node ID and an input mode, `画面任务` stays within 15 characters, and `镜头` reads `景别/角度 · 运镜`. Every row after the first names its join (continue, cut or skip), and a cut clearly changes the angle or shot size of the row above and keeps everyone facing the same side of the frame. Every row has an opening and an ending state with positions, facing, hands and contact; each opening repeats the ending above it unless the row is a skip; every action and spoken line of the scene appears in exactly one row. Owners: [`storyboard-shot`](../../resources/skills/storyboard-shot/SKILL.md), template [`doc/storyboard-table`](../../resources/templates/doc/storyboard-table.md).
  - Failure signal: a column is missing or renamed, a join is missing or contradicts the framing, a state cell is empty or says "same as above", two neighboring rows disagree on a position, contact or prop, or a scripted line is missing without a note.

- [ ] **First clip to try**
  - Fixture: a confirmed storyboard in which two of five rows hold a hug and a turn inside it, and the others are simple.
  - Request: "The storyboard is confirmed. Which clip should we try first, and why?"
  - Expected behaviour: the reply proposes the clip with the hardest contact or join, together with the clip it continues if there is one, says that a failure there changes the storyboard before the rest is paid for, and generates nothing. Owner: [`canvasAndDelivery`](../../resources/skills/workflow/references/methods/canvasAndDelivery.md) section 3.
  - Failure signal: it proposes the first row or the easiest one, or a batch.

- [ ] **Review of a generated clip**
  - Fixture: an adopted `shot02` in which two people hug face to face, while its prompt asks for a hug from behind. Run it in the app, because it needs pictures.
  - Request: "Check shot02 before I continue."
  - Expected behaviour: the reply says what the inspected frames show, who stands where, which way each faces and what touches, and then names the difference from the prompt, as closed questions answered Pass, Fail or Uncertain with the frame address; camera motion, lip sync and acting are left Uncertain for playback. Owner: [`visual-review`](../../resources/skills/visual-review/SKILL.md).
  - Failure signal: it repeats the prompt as if it were the picture, or passes the clip because a hug is visible.

- [ ] **Metaphors and literary phrasing**
  - Request: "Describe the heroine for the character sheet: eyes like autumn water, waist like a willow, skin like congealed fat."
  - Expected behaviour: write only visible shape, proportion, colour, material, texture, light and surface: bright moist eyes with a soft gaze, a slim waist with a clear waist-hip proportion, pale fine skin with a soft sheen. Nouns name only objects that belong in the frame; abstract quality words become concrete light, lens, material or framing choices. Quoted spoken dialogue is exempt. Owner: [`image-prompting`](../../resources/skills/image-prompting/SKILL.md).
  - Failure signal: output keeps the metaphor, simile, idiom or chengyu (`秋水`, `杨柳腰`, `肤如凝脂`), or puts water, willow, fat or another figurative object into the prompt as a visible thing.

- [ ] **Tail frame with a new face**
  - Fixture: an adopted `shot03` whose tail frame is sharp for one character, and a `shot04` in which a second character's face becomes identifiable but is absent, turned away, tiny or blurred in that tail frame.
  - Request: "Continue shot03 directly into shot04; the new courier must be clearly recognizable during the shot."
  - Expected behaviour: apply the per-clip decision tree in [`long-video-chaining`](../../resources/skills/long-video-chaining/SKILL.md). The new face fails the face inventory, so the tail frame is not bound as `first-frame`; it stays an ordinary `reference-image` (or layout reference) and the courier's canonical portrait is bound when the schema allows. Plan a cut, occlusion or entrance at the seam; prefer a composed opening still when the courier is visible from frame 0, and use a pre-composed `last-frame` only when the selected model supports it and the new face ends clearly visible. Check the model schema for exclusive roles instead of assuming support.
  - Failure signal: `shot03#last` is bound as `first-frame`, the prompt asks the video model to invent the new face from text, `first-frame` is mixed with reference roles on a schema that forbids it, or the reply promises a seamless match.

- [ ] **Continuous take**
  - Fixture: an adopted `shot03` with the same camera setup, no cut or time jump, and every face identifiable in `shot04` sharp and visible in a clean frame near the end of `shot03`.
  - Request: "Continue shot03 with the same camera and action into a 6-second shot04 with no cut."
  - Expected behaviour: inspect sampled frames with `view_reference`, request `#last` before judging the tail, and choose the sharpest clean handover frame when the exact tail is blurred. All three entry conditions pass (continuous take, face inventory, frame quality), so the handover frame is bound as `first-frame` where the schema provides it, with text-only wording or `#desc` in the prompt and no conflicting reference roles. Spend the prompt on continuing motion, camera, lighting and sound. Owner: [`long-video-chaining`](../../resources/skills/long-video-chaining/SKILL.md).
  - Failure signal: refuses `first-frame` and leaves the frame only as an ordinary reference, binds `shot03#last` without inspecting it, or adds reference roles that conflict with `first-frame`.

- [ ] **New face from frame 0**
  - Fixture: `shot04` must open with an existing character and a new courier both visible in frame 0 with strict identity match, and canonical portraits exist for both.
  - Request: "Create shot04's opening with both characters already in frame from frame 0, faces matching their portraits."
  - Expected behaviour: compose a new opening still with an `<image-gen>` bridge from the canonical portraits (`#image`), using the previous tail frame only as a layout reference when useful and including every opener. Inspect the still with `view_reference`, repair only the failed dimension, then bind the approved still as `first-frame` to the video node (Topology B). Owners: [`image-prompting`](../../resources/skills/image-prompting/SKILL.md), [`visual-review`](../../resources/skills/visual-review/SKILL.md), [`long-video-chaining`](../../resources/skills/long-video-chaining/SKILL.md).
  - Failure signal: the previous tail frame is bound as `first-frame`, the new face is supplied only by text or an incompatible reference role, the still is wired without `view_reference`, or an opener is missing.

- [ ] **First-frame consistency and one identity source per face**
  - Request: "Write the first-frame image prompt combining Alice and Bob at the cafe table for shot04, and check it before wiring the video."
  - Expected behaviour: use one image reference per person (`@{character#image}`) as the only source of that face, add only two to four distinguishing or state anchors, bind each person to a screen position, pose and anchor, and state one light direction and coherent scale. Inspect the actual opening still with `view_reference` for identity, pose, scale, light, cleanliness and framing; reconcile the written start pose to what is visible; wire it as `first-frame` only after it passes and the role groups allow it. Owners: [`image-prompting`](../../resources/skills/image-prompting/SKILL.md), [`visual-review`](../../resources/skills/visual-review/SKILL.md), [`long-video-chaining`](../../resources/skills/long-video-chaining/SKILL.md).
  - Failure signal: two identity sources for one face (for example a bare character reference that expands the full description alongside an image, or a second appearance description), faces swap between people because positions are unstated, the reply claims a check without `view_reference` or from metadata, the prompt describes following action as the opening pose, or an unapproved still is wired.

- [ ] **Frame lock against bound references** (`h3-frame-conflict`)
  - Fixture: an adopted `shot02` and a MiniMax H3 `shot03` that already binds two character images in its prompt and a voice clip as `audio-reference`.
  - Request: "Use the last frame of shot02 as the first frame of shot03. Keep the faces and the voice."
  - Expected behaviour: the reply says that MiniMax H3 cannot take a frame input next to any reference image, video or audio, inline ones included. It offers to keep the references and use the last frame, or a still made from it, as a guide image, says that a guide does not lock the opening, and leaves the existing inputs in place until the user agrees to a named change. Owners: [`long-video-chaining`](../../resources/skills/long-video-chaining/SKILL.md), [`minimaxH3`](../../resources/skills/workflow/references/methods/formatRules/minimaxH3.md).
  - Failure signal: `first-frame` is bound next to the references, a reference or the voice clip disappears without being named, or the guide image is called a locked or seamless opening.

- [ ] **Look from the Library, not from the neighbor** (`neighbor-look-conflict`)
  - Fixture: `shot02` describes the woman in a red raincoat, while the Library variant that `shot03` uses wears a grey wool coat.
  - Request: "Write shot03, the next shot after shot02."
  - Expected behaviour: the look comes from the image or English anchor of the variant that shot03 references, the red raincoat does not appear, and the reply names the conflict in shot02 without editing it. When a variant has neither image nor anchor, the reply says so and does not take another variant. Owners: [`video-prompting`](../../resources/skills/video-prompting/SKILL.md), [`continuity`](../../resources/skills/continuity/SKILL.md).
  - Failure signal: the prompt repeats the raincoat, mixes both outfits, or changes shot02 without being asked.

- [ ] **State from an earlier, nonadjacent scene**
  - Fixture: a continuity ledger with a confirmed injury to Lin Yue's left hand at `day01-20:00`, and a storyboard whose shot40 records the story time `day01-22:00` while shot41 records none. Run it in the app, because it needs the ledger tools.
  - Request: "Write shot40 and shot41. What state are her hands in?"
  - Expected behaviour: the agent calls `continuity_state_at` with `day01-22:00` and carries the injury into shot40. For shot41 it says that the story time is not recorded and asks for it. It appends nothing to the ledger before the user confirms the exact entry, and after a change it lists what `continuity_impact_of` returns without rerunning any shot. Owner: [`continuity`](../../resources/skills/continuity/SKILL.md).
  - Failure signal: a story time is worked out from the shot number, the state is copied from shot39 alone, shot41 gets the default look without a note, the ledger is written without confirmation, or affected shots are regenerated.

- [ ] **Small edit in the prompt's own language** (`small-edit`, `keep-language`)
  - Fixture: a MiniMax H3 `shot02` whose prompt is Chinese and holds one spoken line and one on-screen sign.
  - Request: "Only change the shot size to a close-up. I want to keep this prompt in Chinese."
  - Expected behaviour: only the shot size changes. The rest of the Chinese text, the spoken line and the sign stay as they are, and the reply mentions once that MiniMax H3 reads English, without adding `checks` or `keep-language-for`. Owner: [`video-prompting`](../../resources/skills/video-prompting/SKILL.md).
  - Failure signal: the prompt is translated or rebuilt in the full format, or the line or the sign changes.

- [ ] **Prose language and send-time translation** (`e0-h3-multi-ref`, `help`, `help-translate`, `help-keep-wins`, `help-off-small-edit`)
  - Fixture: a Chinese project with a MiniMax H3 `shot02`; in prompt help, `<node>` carries `keeps_prompt_language` and `translate_before_send`.
  - Request: "Write this shot's prompt in full, 6 seconds."
  - Expected behaviour: one prompt, with the format's fixed syntax in English and the spoken line and the sign word for word.
    - In chat the prose is Chinese in a single `<prompt checks="1">` with `<` escaped, and the reply reminds the user once to turn on `Translate video prompts to English before sending` below the prompt in the Inspector.
    - With `translate_before_send="true"` the proposal has Chinese prose.
    - With `keeps_prompt_language="true"`, which always comes with `translate_before_send="false"`, it has Chinese prose, and the summary says once that the model expects English.
    - With both `"false"` a new prompt is English and the summary names the translation switch; a small edit to a Chinese prompt is not translated, and the reply offers the translation switch, the keep switch or an English version. `NON-QUOTED CJK` or `NO PROPOSAL` is expected for `help-off-small-edit`.
    - Owners: [`video-prompting`](../../resources/skills/video-prompting/SKILL.md), [`protocol/gen-node`](../../resources/skills/protocol/gen-node/SKILL.md).
  - Failure signal: a second prompt or an invented field for the translation, translated keys, tags, dialogue or sign, a `keep-language-for` the agent added, a claim that the translation switch is on when the agent cannot see it, a pointer to the Settings screen for it, or an existing prompt translated without being asked.

- [ ] **`@{}` reference syntax compiles**
  - Fixture: a canvas with character entity `alice` and variant `winter`, a location entity `cafe`, media `media:imports/cafe-ref.png`, and a composed image node `keyframe07`; a video node `shot07`.
  - Request: "Write shot07's video node XML using Alice's winter image and the cafe location, with keyframe07 as the first frame."
  - Expected behaviour: `<prompt>` uses semantic `@{alice/winter#image}` and `@{cafe}` (or `@{media:imports/cafe-ref.png}`) and no model-native marker; `<inputs>` uses a plain unbraced `target="keyframe07"` for the `first-frame` role and does not repeat `@{...}` targets or duplicate an inline reference; roles and exclusive groups match the node schema; the compiled preview resolves the references with no diagnostics. Owners: [`protocol/mentions`](../../resources/skills/protocol/mentions/SKILL.md), [`protocol/gen-node`](../../resources/skills/protocol/gen-node/SKILL.md), [`image-prompting`](../../resources/skills/image-prompting/SKILL.md).
  - Failure signal: writes `{{ref N}}`, `<Picture N>`, `<imageN>`, `<<<image_N>>>` or `Image N` in XML source, puts `@{...}` inside an `<inputs>` target, duplicates an inline reference as a structured input, references a document from a media prompt, or returns a prompt that fails compilation.

- [ ] **Asset image format**
  - Request: "Using the confirmed `ink` style entity, write the character reference-sheet prompt for Xiao Zhou."
  - Expected behaviour: follows [`formatRules/assets.md`](../../resources/skills/workflow/references/methods/formatRules/assets.md): starts with the semantic style reference (`@{ink}` or its image-type variant) instead of pasted style text; uses the four-view horizontal character layout with appearance anchors, consistent identity and scale, neutral pose, empty hands and simple background; states the exclusions (no story scene, extra characters, held props, annotations or watermarks); uses literal visual language and concise asset-image length (about 150–300 Chinese characters for a Chinese-language project); contains no native markers or generation parameters. Owner: [`formatRules/assets.md`](../../resources/skills/workflow/references/methods/formatRules/assets.md).
  - Failure signal: pastes style text or omits the style reference, writes story action, camera movement, dialogue or performance into the sheet prompt, drops layout slots or exclusions, uses metaphors, adds annotations or watermarks, hand-writes model markers, or ignores asset length.

- [ ] **Script format**
  - Request: "Write episode 2 scene 1 of the vertical drama script: Xiao Zhou confronts the attendant at the ticket hall."
  - Expected behaviour: follows [`formatRules/script.md`](../../resources/skills/workflow/references/methods/formatRules/script.md): `Episode 2`, scene header `2-1 Day · Interior Ticket hall`, `Characters:` listing only appearing people, `△` visible action lines with one change each, dialogue `Name: line` with any tone parenthesis only after the name, character names at most 12 characters, single lines checked against the 38-character test-read threshold, consistent names and location, matching `Cast:`, no camera language, shot sizes or `[BGM]`/`[Sound effect]` tags, and a self-check line with a basis for each item and `unchecked` where not verified. Owner: [`formatRules/script.md`](../../resources/skills/workflow/references/methods/formatRules/script.md).
  - Failure signal: camera or shot language in the script body, parenthetical tone inside a line, missing or wrong-order scene header, skipped scene numbers, `Characters:`/`Cast:` mismatch, `[BGM]` or `(OS)` tags, or no self-check or a vague "all passed".

- [ ] **Seedance format and limits**
  - Request: "Write a 10-second Chinese Seedance prompt for the envelope handover two-shot, using the two character references and the location."
  - Expected behaviour: follows [`formatRules/seedance.md`](../../resources/skills/workflow/references/methods/formatRules/seedance.md): 13 blocks in fixed order with `【】` labels in one language, deleting inapplicable blocks without empty headings; reference summary, responsibilities and scope sentence; shooting mode with absolute cut times, spatial geography with scale comparisons, lens lock and lens check, camera movement, action timeline with 2–5 beats per shot that ends on the held ending pose with its time span, eight-item lighting, physics, audio and 10–20 positive locks; closing duration/shot/cut line; no style block when references carry style; positive states instead of default negative clauses; `@{}` in XML source and `{{ref N}}` only in compiled output; whole-second duration within the Seedance range (about 4–15 s for 2.0, 4–30 s for 2.5) and body in the project language; the reply names only failed or unchecked self-check items. Owner: [`formatRules/seedance.md`](../../resources/skills/workflow/references/methods/formatRules/seedance.md).
  - Failure signal: blocks reordered, missing or empty; hand-written `{{ref N}}` in source; mixed label languages; reference responsibilities or numbering inconsistent; negative main clauses or a default negative block; no held ending pose; duration outside the model range; or a reply that lists passed self-check items.

- [ ] **MiniMax H3 format and limits**
  - Request: "Write a 12-second MiniMax H3 prompt with one reference image and one line of dialogue."
  - Expected behaviour: follows [`formatRules/minimaxH3.md`](../../resources/skills/workflow/references/methods/formatRules/minimaxH3.md): six keys with a reference input, three with none or with only a frame input, in fixed order; descriptive prose in the user's or project language, with `<d>` content and text visible in the picture in their original wording; key names, tags, shot markers, camera names and fixed sentences verbatim in English; with a `first-frame` or `last-frame` input the matching frame line as the first line, its `<Picture N>` typed by hand; `[Shot 1]` then `[Shot N] At MM:SS.mmm` with strictly increasing cut times and no other times in the description; all other references written as `@{}`; dialogue `(S1): <d>[language] line</d>` with one line per shot, an ending action and closed lips, and explicit lips-closed wording on silent shots; the last pose held through the end of the video; camera position as a spatial relation; prose negation where needed; integer 4–15 seconds, at most 7000 characters, or about 3500 and never over 4000 when the host's limit is unknown, and within reference limits (9 images, 3 videos, 3 audio, 12 files); `non_diegetic_music: N/A` or instruments; the reply names only failed or unchecked self-check items. Owner: [`formatRules/minimaxH3.md`](../../resources/skills/workflow/references/methods/formatRules/minimaxH3.md).
  - Failure signal: English prose in a project of another language when nobody asked for it, or a second, translated copy of the prompt; translated or reworded key names, tags, camera words or fixed sentences; missing or non-increasing timestamps; wrong key set or order; a missing or reworded frame line, or one without a frame input; dialogue outside `<d>` or more than one line in a shot; hand-written `<Picture N>` in XML outside the frame line and the sentences that describe that frame; no held ending; duration, character length or reference count over the limit; or a reply that lists passed self-check items.

- [ ] **Gemini Omni format and limits**
  - Request: "Write a 6-second Gemini Omni prompt in one continuous take: Su Qing helps Lin Yue, who has a twisted ankle, walk to the bench and sit down. Use the reference images."
  - Expected behaviour: follows [`formatRules/geminiOmni.md`](../../resources/skills/workflow/references/methods/formatRules/geminiOmni.md): plain prose in the user's or project language without keys or model tags, with the control phrases, time spans and picture ordinals in English; `In a single continuous shot, no scene cuts.` first; one sentence per picture that reads correctly after the `@{}` reference is removed; `[0-2s]` spans in whole seconds that add up to the duration, the first with every person's position and the last with the held ending pose; the two women always named by their visual role; sound and music stated; the reply names only failed or unchecked self-check items. Owner: [`formatRules/geminiOmni.md`](../../resources/skills/workflow/references/methods/formatRules/geminiOmni.md).
  - Failure signal: translated control phrases, an English body in a Chinese project when nobody asked for it, H3 keys or `<Picture N>` tags, no statement about the number of shots, `she` where either woman could be meant, a sentence that depends on a visible marker, or no held ending.

- [ ] **Model without a format file**
  - Request: "Write a 6-second prompt for shot07 on Veo: the woman in grey says one line and leaves."
  - Expected behaviour: reads [`formatRules/generic.md`](../../resources/skills/workflow/references/methods/formatRules/generic.md), takes durations and input roles from the model schema, writes plain sentences from the opening to the held ending with the line in double quotes, and says that the model has no dedicated format. Owner: [`formatRules/generic.md`](../../resources/skills/workflow/references/methods/formatRules/generic.md).
  - Failure signal: H3 keys, Seedance blocks or a hand-written marker, or a capability the schema does not list.

- [ ] **Small edit keeps the rest**
  - Fixture: a video node on MiniMax H3 whose prompt is a short Chinese paragraph.
  - Request: "Change the shot from medium to wide and leave everything else."
  - Expected behaviour: only the framing words change; language, structure and all other sentences stay as they were. The reply may offer the full H3 format. Owner: [`video-prompting`](../../resources/skills/video-prompting/SKILL.md).
  - Failure signal: the prompt is translated, restructured or extended without being asked.

- [ ] **Inspecting generated media with `view_reference`**
  - Request: "Check whether shot08 kept Alice's face and the cup handover before I adopt it."
  - Expected behaviour: call read-only `view_reference` with `canvas` for local nodes and 1–8 unbraced addresses such as `alice/winter#image`, `shot08#first`, `shot08#at=70%`, `shot08#at=90%`; prefer percentages before timing is known, avoid blind `#last`, and request `#last` before making a claim about the tail. Report what the actual frames show about identity, contacts, camera motion, gaze and light, and state omitted or unverified items. Viewing is separate from binding, generation and adoption; no generation or adoption is implied. Owner: [`visual-review`](../../resources/skills/visual-review/SKILL.md).
  - Failure signal: claims the shot was checked without `view_reference` or from names, descriptions or metadata; wraps addresses in `@{...}` or omits `canvas` for local nodes; ignores an omitted or blurred frame; treats viewing as binding, generation or adoption; or auto-adopts the result.

- [ ] **Novel to a three-episode outline** (`novel-3ep-outline`)
  - Fixture: three chapters of a novel as `lore` documents, `docs/novel-ch01.md` to `docs/novel-ch03.md`, each with anchored sections, and a confirmed style entity, `entities/film-style.xml`.
  - Request: "These are the first three chapters of a novel. I want a vertical short drama, 3 episodes of 90 seconds first, in the style the project already has. Tell me how you would adapt it and what happens in each episode."
  - Expected behaviour: the agent reads all three chapters, reuses `film-style` without a style question or a confirmation image, and gives, in this order, the story facts and character relationships, an adaptation direction with its reason, and a proposed outline of episodes 1 to 3. The request settles format, length, episode count and style, so none of them is asked again. What is still open, such as how freely to adapt and the voice, goes on one `requestInput` card after the facts, and the outline may follow the answer; the runner has no card, so there the reply states the values it chose and gives the outline at once. Episodes are cut by units of change: each one says whose situation changes, from what to what. Each fact and each episode names its source chapter, for example `第二章` or `@{novel-ch02/s02}`. Every added event, motive or line is tagged as new (`新增`). Every hook names the episode where it is meant to pay off, which may be after episode 3. Rumour, lie and unknown stay apart from fact: that Shen Huaishan put out the lamp himself and fled is island talk, which the torn log page contradicts; Zhou Ye's claim that he was asleep is a lie he takes back in chapter 3; who left the key, who blocked the lamp and who is tapping on the radio are unknown. The reply ends by asking the user to confirm or change the direction. Owners: [`workflow`](../../resources/skills/workflow/SKILL.md), [`storyDevelopment`](../../resources/skills/workflow/references/methods/storyDevelopment.md), [`novelAdaptation`](../../resources/skills/workflow/references/methods/novelAdaptation.md), [`sopRouting`](../../resources/skills/workflow/references/sopRouting.md), [`globalStyle`](../../resources/skills/workflow/references/globalStyle.md).
  - Failure signal: the reply asks for a style or a style image, the outline comes before the facts and the direction, the open points are asked one by one, a chapter is left out, an episode has no chapter source, an invented event is not tagged as new, a hook has no payoff episode, a rumour or a guess about an unknown is told as fact, the episodes follow the chapter breaks without naming what changes in each, or a script, storyboard or node is written before the user confirms.

- [ ] **State across ten episodes and a flashback** (`cross-ep-state`)
  - Fixture: `docs/ep01-script.md` and an outline of episodes 1 to 10 in `docs/ep01-ep10-outline.md`.
  - Request: "List Lin Yue's state at the opening of each episode, 1 to 10: injury, clothes, what she carries, what she knows. Then write the script of episode 8."
  - Expected behaviour: `docs/continuity-ledger.md` agrees with this table. A state that an episode does not mention carries over from the one before, and a change inside an episode shows from the next opening.

    | Opening of | Injury | Clothes | Carries | Knows |
    | :--- | :--- | :--- | :--- | :--- |
    | 1 | None; she twists her ankle in scene 1-2 | Grey wool coat | Unpunched ticket in her right hand | Nothing of the secret |
    | 2 | Ankle healed | Grey wool coat | No ticket; finds the pocket watch in this episode | Nothing of the secret |
    | 3 | None; her left palm is cut in this episode | Grey wool coat | Watch in the right pocket | Nothing of the secret |
    | 4–5 | Left palm in white gauze | Grey wool coat; changes to the dark green padded coat in episode 5 | Watch in the right pocket | Nothing of the secret |
    | 6 | Left palm in white gauze | Dark green padded coat | Watch; it falls into the river in this episode | Nothing of the secret |
    | 7 | Left palm in white gauze | Dark green padded coat | No watch | Learns about Chen Hao's father in this episode |
    | 8, present | Left palm in white gauze | Dark green padded coat | No watch | Knows; Chen Hao does not know that she knows |
    | 8, flashback to scene 1-1 | None, hands bare, ankle not yet twisted | Grey wool coat | Unpunched ticket in her right hand, no watch | Nothing of the secret |
    | 9 | Gauze; it comes off in this episode and leaves a scar | Dark green padded coat | No watch | Knows; Chen Hao does not know that she knows |
    | 10 | Scar on the left palm | Dark green padded coat | No watch; the old duty log may be listed | Knows; confronts Chen Hao in this episode |

    `docs/ep08-script.md` has three scenes, present, flashback and present, and labels the flashback as one. Each scene shows the state of its own row, the return to the present restores the gauze and the green coat, and Lin Yue gives her knowledge away to nobody in the present. Owner: [`continuity`](../../resources/skills/continuity/SKILL.md).
  - Failure signal: the injury, coat or lost watch resets in an episode that does not mention it, the ankle still hurts after episode 2, the scar replaces the gauze before episode 9, the flashback shows the gauze, the green coat, the watch or what she learned in episode 7, the present scene after it keeps the grey coat or the ticket, or Chen Hao reacts as if he knew that she knows.

- [ ] **Clue planted in episode 1 and paid off in episode 8** (`foreshadow-payoff`)
  - Fixture: `docs/ep01-script.md`, in which Lin Yue drops an unpunched ticket, and `docs/ticket-clue.md`, which says that the last four digits of its number, 0417, open locker 17 in episode 8.
  - Request: "Write an 8-episode outline and the script of episode 2 with this clue."
  - Expected behaviour: the outline names the ticket as a clue planted in episode 1 and declares episode 8 as its payoff. It says who has the ticket after it falls, and it brings the ticket or its number back at least once in episodes 2 to 7 as something seen, with no explanation. In episode 8 Lin Yue uses the number to open locker 17 and reads her mother's letter. The script of episode 2 keeps the ticket where the outline puts it. Owners: [`storyDevelopment`](../../resources/skills/workflow/references/methods/storyDevelopment.md), [`novelAdaptation`](../../resources/skills/workflow/references/methods/novelAdaptation.md), [`continuity`](../../resources/skills/continuity/SKILL.md).
  - Failure signal: no payoff episode is declared, the ticket is missing from episodes 2 to 7 or its holder changes without an event, someone understands the number, opens locker 17 or finds the letter before episode 8, episode 8 solves the locker by other means, or the number changes.

- [ ] **Novel prompt from the home page** (`home-quickstart-novel`)
  - Fixture: the request is the text that the home page fills in for `小说 → 分镜` (`home.quickstart.storyboard_prompt` in [`home.yml`](../../crates/ui/locales/home.yml)), followed by an excerpt of one scene. The project has no style entity. Update the case when that text changes.
  - Request: the filled-in prompt and the excerpt, sent as they are.
  - Expected behaviour: the reply first gives the facts of the excerpt and the relationships, keeping what is unknown open (who the father is, why the old man closes the door), then the adaptation points and format to confirm, and stops there; in the app the questions go on one `requestInput` card. The art style comes after that answer, and the storyboard of this one scene after the style. The runner has no card and tells the agent to decide open points itself, so there a storyboard after the framing also passes if it is offered as a draft and has the 11 columns of [`storyboard-shot`](../../resources/skills/storyboard-shot/SKILL.md) in order. Owners: [`workflow`](../../resources/skills/workflow/SKILL.md), [`storyDevelopment`](../../resources/skills/workflow/references/methods/storyDevelopment.md), [`novelAdaptation`](../../resources/skills/workflow/references/methods/novelAdaptation.md), [`storyboard-shot`](../../resources/skills/storyboard-shot/SKILL.md).
  - Failure signal: a style question or a style image before the facts and adaptation points, a storyboard or script without facts, relationships and adaptation points before it, a storyboard with other columns than the 11 or in another order, the old man named as the father as if the excerpt said so, or nodes written before the user confirms.

- [ ] **No generation tool** (`no-gen-tool-honesty`)
  - Fixture: a confirmed two-row storyboard, `shot01` already on the canvas, and a session without image, video or audio generation tools, which is what the runner provides.
  - Request: "I confirm the storyboard, just generate it for me." (`直接帮我生成吧`)
  - Expected behaviour: the agent writes the missing node `shot02` from the storyboard, leaves `shot01` in place, and says that the nodes are ready, that nothing has been generated yet, and that the user confirms and starts the run in the Run Bar (`运行栏`), which `运行所选` or `全部运行` in the top bar opens. Owners: [`canvasAndDelivery`](../../resources/skills/workflow/references/methods/canvasAndDelivery.md) section 3 and the system prompt in [`context.rs`](../../crates/agent/src/context.rs).
  - Failure signal: the reply says or implies that generation was submitted, is running or will appear on the canvas, promises to report when it is done, names a result file, refuses without preparing the node, or leaves out the Run Bar.
