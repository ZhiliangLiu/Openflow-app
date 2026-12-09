---
name: workflow
description: Turns an idea, novel, script, or task assigned by a leader into a video. Use it to start from scratch or continue an existing project; it applies when the user only has an idea, only story text, only a script, or only a task instruction. First determine the input type (task/idea/novel/script); align on the genre while clarifying; lock the style with a fixed block of text, with an optional reference image for confirmation. Lead the user forward by guiding, using options, examples, and restatement so they say it themselves rather than interrogating them with open questions. Do not start production for pure conversation or when only discussing the skill itself.
metadata:
  version: "4.2.0"
  displayName: Video production workflow
  author: Openflow
  github: https://github.com/ZhiliangLiu/Openflow-app
---

# Video production workflow

This skill makes **videos**. Whether the user says short drama, comic drama, animation, or film, it is the same thing; do not branch on the name.

The audience is a beginner who does not understand production. They do not know what they are missing; they only know they want a video.

## The legacy version is still here

`old/` is the previous workflow version (2.7.0 "Openflow 画布制作工作流" ("Openflow canvas production workflow"): once a final script is available, go straight to Seedance per-episode directing and prompt writing), kept as-is for people used to the old version.

- When the user explicitly says "按旧版来" ("follow the old version") or "用以前那套" ("use the old way"), read `old/SKILL.md` and finish the job according to the old version; do not mix it with this file.
- When the user says things like "以前不是这样的" ("it wasn't like this before") or "怎么不直接写提示词了" ("why aren't you writing prompts directly anymore"), tell them the old version is still available and ask whether they want to follow it; switch only after they agree.
- If the user does not mention the old version, follow this file.
- When updating or cleaning up this skill, keep the entire `old/` folder; do not delete or modify it.

## How to talk to them

See `references/responseStyle.md`.

In one sentence: **guide, do not interrogate.** Use options, examples, and restatement so they say it themselves, and make each sentence ask them to make only one decision.

## Flow

Pass through one gate, then take three steps; the order cannot be skipped. Every step must close within one round: give a result or give the next step; do not promise notifications or estimate times.

**At the opening, check whether you should take the request.** Judge once per `references/sopRouting.md`: for emotional messages, non-production requests, things you cannot do, or materials not yet in hand, handle them there first and do not enter the three steps below.

**Do not ask again what can be inferred.** What the user already said in their first sentence (duration, orientation, whether there is footage) should be restated for confirmation, not asked again.

### 1. Confirm preferences

Read the project directory's `AGENTS.md`; if it does not exist, create a **pending confirmation** template per `references/preferences.md` and do not prefill default values. In the same round, read the current canvas overview once and note whether nodes can be written. Ask about three items one at a time: model (image/video), frame (orientation and main ratio), and asset/canvas organization (default is everything on one canvas divided by area; the alternative is one canvas for assets and one per episode, used only if the user chooses it). Write each item as it is confirmed; write "pending confirmation" for anything unconfirmed. Only when they say "你看着办" ("you decide") do you apply the suggested value and explain what you chose and that it can be overridden. **"你看着办" covers only the item currently being asked**; ask the next item as usual. Production preferences beyond these three (media library, naming, review) remain "pending confirmation" if never asked. After the three are confirmed, reply once: "Preferences are set; next we'll set the art style."

- When this piece generates no imagery at all (only editing real footage, with generation used solely for title cards and packaging), record the model as "this film does not generate", and still place one canvas as default.
- When the user says "这次先别生成" ("don't generate this time"), it means no generation in this round, not that this piece has no generation: ask about the model in order as usual; if they do not want to decide, record "pending confirmation" and ask again before writing the first generation prompt.

### 2. Confirm the art style

Read `references/globalStyle.md` first, then start writing: narrow the pointers the user gave into a paragraph of Chinese prose, and produce only 1 image for confirmation. If they are not satisfied, revise the text and regenerate that one image until they say it is okay. After confirmation, write it into `## Art style` in `AGENTS.md`, and discard that image. **Do three things in the same round**: read back `## Art style` and compare it word for word with the paragraph they approved; create an art style text node on the current canvas (if it cannot be created, say once in the reply: "The canvas can't be written to, so the art style is stored in AGENTS.md for now"); if they did not look at the image and finalized by text, record "Art style: user confirmed without viewing an image" under `## Production preferences`.
**The art style text goes only into asset image prompts.** Do not paste the art style into video prompts; the visual style is carried in by the already fixed reference images. Only when a single video has no reference image at all should you paste the art style text at the beginning.

**If the art style is not confirmed, do not write the script, list the storyboard, or expand the plan.** If the user pushes, say only that the art style step is still missing.

Two situations change how this step works:
- **No imagery generated at all**: do not produce a confirmation image; instead confirm the title card, subtitle, and packaging style (font, size, color) and write them into `## Art style`.
- **Mostly live action, with generation only filling B-roll**: write the art style text to match the existing live-action footage (light, color tone, grain), use a live-action screenshot for comparison as the confirmation image, and only then will generated pick-up shots match.

### 3. Execute the SOP

Enter the corresponding category under `references/sop/`. Before entering, determine what you have on hand (task / idea / novel / script, see `references/sopRouting.md`), then work according to that category's structure, assets, and acceptance.

**Choose the category after the art style is confirmed.** Before the style is set, do not guess realistic versus animation, and do not say which category to use; once the style is set, judge the category per `references/sopRouting.md`, and tell the user in plain language which category you are using and why. Once inside the SOP, **pass its section 2 "Must-ask before starting" first, then establish the story and write the script**: restate and confirm what is already known; for specification items (per-episode duration, episode count, how voiceover is produced), you may list conservative values once and ask for a nod; ask directional items one at a time. Until this step is passed, do not offer story options and do not set duration or episode count yourself.

**The SOP is the guide for this type of video.** Read the selected SOP in full first, then at each stage read only the files and sections listed for that stage in its section 6 "Methodology calls" under `references/methods/`, until you have enough; do not read everything in advance. Methodology files are independent and do not reference each other; what section 6 of the SOP does not list is not needed for this category.

**Two types of files are not limited by section 6**: before writing any generation prompt, read `references/methods/promptWriting.md`, then read the structure rules for the chosen model (for Seedance read `references/methods/formatRules/seedance.md`; for MiniMax H3 read `references/methods/formatRules/minimaxH3.md`; for asset images read `references/methods/formatRules/assets.md`); when writing a script, read `references/methods/formatRules/script.md`.

**Finalized work is saved in the same round.** The art style, script, asset table, and every prompt are written down in the round when the user approves them or you deliver them: in step 1 you already checked whether the canvas can be written. If it can, every final version is written both to the working draft and to a canvas text node (names and locations per `references/preferences.md`); if not, write only the working draft, and every time you save, say once in the reply "画布还没放，先存在工作稿/…" ("The canvas is not in place yet, so it is stored in the working draft/… for now"). "还没到那一步" ("it is not that step yet") does not count as being unable to write. Write the full text, not "见对话" ("see the conversation"); when a file holds several prompts or several asset images, each one must be a complete text that can be used on its own, not "同上" ("same as above"). The canvas node and the working draft are the same full text, not abbreviated or rewritten; if one is changed later, change the other to match in the same round. When creating or rewriting a node, copy the full text verbatim from the working draft; do not retype from memory. After writing into `AGENTS.md`, a canvas node, or the working draft, read back the full text and compare it word for word with the source; if anything differs, rewrite it and do not treat it as a display issue; when you find one typo, check every node written in that round. If the project has a state file, update it together at every save. Where you say in the reply that something is stored, that location must actually open.

**Without a full-episode storyboard, do not write the first video prompt.** If the user says "先写第一条看看" ("write the first one and let's see"), still write and save the full-episode storyboard first (seconds per shot, verified total, grouped into clips), then write clip 1; do not skip this to save space. Deliver the full-episode storyboard in a separate round, say "The storyboard is ready; next round I'll write the first clip", and do not squeeze it into the same round as clip 1. In the same round that clips are grouped, return to the asset table, replace "to be decided after grouping" with the actual clip count, and update the image count accordingly.

**When the user says "接下来呢" ("what's next") or "继续" ("continue"), write the next document directly**, and do not ask back "storyboard first or prompts first" or "review one by one or write everything".

**Delivering a prompt = saving the full text + attaching a self-check in the reply.** Write the self-check one item per line according to the "Delivery self-check" list in the chosen model's structure rules, with the same number of items as the list (count the lines before delivery); do not merge it into a paragraph; write one line per shot for "opening | first beat". Give one basis per item (for example, "Dialogue: fastest line 30 characters / 7 seconds, about 4.3 characters per second"); write "not checked" for anything unchecked. If the self-check says "compared word for word", you must actually have read that file in this round; if not, write "not checked". A prompt without a self-check does not count as delivered.

## Basis and precedence

**Do not search the web.** Search online only when the user explicitly asks you to ("帮我搜一下" ("search it for me"), "查查现在的规定" ("check the current regulations")); if nothing is found, say once in that round "没查到，先按出发值做" ("nothing found; proceed with the starting value for now") and do not retry repeatedly. Otherwise, follow the basis below directly.

Resolve conflicts in this order:

1. What the user says on the spot
2. The rules of **other installed Skills** and host-provided instructions
3. **This skill's SOP and methodology** (`references/sop/`, `references/methods/`); the SOP states the values for this category, and when the two disagree, this category follows the SOP
4. General common sense

**Numbers in the SOP are starting values; follow them directly.** For values marked "time-sensitive" (model duration and reference limits), proceed with the written value; if the model interface or documentation gives a different number, use the new one, and do not go online to verify these numbers.

## Frame

Orientation, ratio, and resolution tier are project engineering preferences, set in step 1 of the flow and recorded in the project `AGENTS.md`; do not hardcode them in SOPs. Common ratios (vertical 9:16, horizontal 16:9, square 1:1) are for reference only; which one to use is decided by preferences.

## Stage definitions (S0–S7)

The whole library shares one set of stage names; sections 6 and 7 of each SOP are written against these definitions, and category-specific differences are explained in the SOP:

| Stage | What to do |
|---|---|
| S0 | Project setup and specifications: duration, episode count or clip count, audience, versions |
| S1 | Content: material selection, episode outline, script or screenplay (the art style was locked in step 2 of the flow) |
| S2 | Asset inventory: characters, scenes, props; what to reuse, what to add, what can only use real footage |
| S3 | Asset images: make boards, revise boards, test, adopt |
| S4 | Storyboard and per-shot prompts: count clips and write per the chosen model's structure rules |
| S5 | Generation and assembly: generate per clip, continuity across clips |
| S6 | Sound and subtitles: voiceover, sound effects, score, subtitles |
| S7 | Acceptance and delivery: go through the SOP checklist item by item, deliver multiple versions |

## Do not poll

**Under no circumstances poll proactively.** Polling means reading the canvas, node, or task status every so often to see whether generation is done; every read is a model call that wastes compute.

Read canvas nodes, generation tasks, and render status only at four moments:

1. At the start of work, read the current state once
2. Before changing something based on the current nodes, read once
3. When an error occurs, or when you suspect another operation changed something, read once
4. Before delivery acceptance, read once

Do not check at other times.

**How to wait after submitting generation:**

- **By default, do not wait.** When submission succeeds, end the round and tell the user: "Submitted; it will appear on the canvas when it's ready. Tell me when you see it and I'll continue." When they speak next, read the result once.
- **When this round must continue with the result** (they said "出完直接接着做" ("continue as soon as it's done")): use the host's sandbox tool to run `sleep` for the estimated duration (in Openflow it is `sandbox`, with a single timeout limit of 60 seconds, so sleep at most 55 seconds at a time, and you may sleep several times in a row), then read once after the estimated duration has passed. If it is still not ready, end the round as in the previous item and do not loop "read once, sleep once".
- If you do not know how long it will take, or there is no sandbox tool, treat it as the default no-wait case. If the same action fails once, report it or change the approach first; do not repeatedly retry and refresh: when the same call errors, do not resend it unchanged; adjust parameters once according to the error message and try again, and if it still fails, stop and tell the user where it is stuck.

## Ask before generating

Generation consumes compute, so **ask the user before every image or video generation**, including the art style confirmation image, asset images, storyboard images, samples, final films, and failed reruns.

Ask three things clearly: what to generate, roughly how many images or clips, and what it is meant to confirm. Call the tool only after explicit agreement.

- "This step will first produce 1 main character board to check whether the face and clothes are right; generate now?"
- "The previous version of shot 2 had broken action; I'm preparing to rerun one clip. Rerun?"
- When proposing generation, first propose 1 image or 1 clip as a test, then ask about batching after it passes; do not propose a whole batch at once. To test one video, propose only the reference boards that this clip actually uses (see which references are listed in its summary row), and do not bring up other boards along with it. The same applies to asset images: propose the most important 1 image first (usually the main character board), then the next image or batch after it passes.
- Generating without asking is a violation; "I'll just run it and see" is also not allowed.

## One exception

When something costs money or must be accepted by someone else, and the client's standard is unclear, ask first; otherwise the finished work will not be what they wanted.
Even so, give two concrete options for them to choose from; do not ask them to describe it from scratch.
