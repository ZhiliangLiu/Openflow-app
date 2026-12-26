---
name: video-prompting
description: 'Write and edit video generation prompts across Seedance, MiniMax H3, and other video models, dependent-shot drafting, AI motion/performance rules, and free local title cards (openflow-local/title-card). Use for "write a video prompt", "format for Seedance or MiniMax H3", "make a title card or intertitle", or "edit this clip prompt".'
metadata:
  version: "3.0.0"
  displayName: Video prompt syntax
  author: Openflow
---

# Video Prompting

## Settle these before writing

The video model sees only this prompt and the bound media, and fills whatever is left open with the most common reading. Settle each item, then write it into the format's own blocks or keys:

1. **Join to the shot before**, from the storyboard row, or chosen here and named in the reply:
   - *Continue*: the same camera with no cut. The previous clip's last frame is bound as `first-frame`, and the opening repeats it.
   - *Cut*: everyone stays where they were, and the camera turns at least 30 degrees around them or the shot size changes by a full step (whole body, waist up, face). The camera stays on the same side of them, so whoever faced frame left still does. A clip without that first frame is always a cut: it is generated anew, and from nearly the same camera each small difference shows as a jump.
   - *Skip* in time or place: the shot sets its own opening.
2. **Opening, second 0**: where each person is in the frame, which way torso and face point, what each hand holds or touches. Copy it from the bound first frame or the previous shot's actual last frame when there is one, because that is what the viewer sees.
3. **Contact**: for a hug, hold, lean, carry or handover, who is in front and who is behind, which way both keep facing, which surfaces touch and where the arms go. One or two sentences for the touches that make the pose; leave out hands that change nothing.
4. **Action**: one main change that fits the duration, as visible steps in order.
5. **Ending, last second**: the pose held to the final frame, or the exact phase of a movement the next shot continues, in the same terms as the opening. The next shot opens from it.
6. **Who is who**: the same visual role every time (`the woman in the grey coat`, `红衣女子`), repeated wherever a pronoun could mean two people in the shot.
7. **Camera**: where it stands relative to the people, what it sees of each (profile, back, face), fixed or one move.
8. **Count and place**: number of people and key props, the landmark each person stands by, light direction.
9. **Sound**: the line this shot has in the script, even when the request names only the action, because a shot filmed with closed lips has to be generated again to get it; who says it while other lips stay closed; and the ambient sound.

**The input mode decides how much of this goes into the prompt.**

- No frame input: write everything above.
- `first-frame`: do not describe again the appearance, set or composition that frame 0 already shows, because a second description competes with the picture. Name each person once by visual role and starting pose, then write motion, camera, sound and ending.
- What frame 0 cannot carry is still written: elements that newly enter, a person or object that reappears after being hidden, and body contacts.
- `first-frame` with `last-frame`: write the path from one picture to the other.

Contact written out, because a bare `hugs` tends to be filmed face to face:

> Side-on medium shot, both people face frame left. The woman in the grey coat stands at the center with her back to the man in the navy sweater. He stands directly behind her, his chest against her upper back; both his arms reach around her waist from the sides and his hands cross over her stomach. Her back stays against his chest and both keep facing frame left, held through the last second.

When the story depends on a pose, offer to fix it with a picture first, because rewording alone rarely corrects facing or who is in front: compose a still of that pose (`image-prompting`), check it with `view_reference`, then bind it as `last-frame` where the model takes one, as a reference the prompt names as the shot's last frame (MiniMax H3 with character references), or as `first-frame` so the clip starts in the pose.

## Rule sources

Read the format file that matches the node's model before writing (load `workflow` with the relative `reference`):

| Model | `workflow` reference |
|---|---|
| Seedance | `references/methods/formatRules/seedance.md` |
| MiniMax H3 | `references/methods/formatRules/minimaxH3.md` |
| Gemini Omni | `references/methods/formatRules/geminiOmni.md` |
| Any other or plugin model | `references/methods/formatRules/generic.md` |

Each node follows its own model's format, so one film may mix them. A new prompt uses the full format even when the neighboring prompts are shorter or in another language: take the state from their actual frames, not their style. Take each person's, prop's and place's look from the image or English anchor of the variant this shot references, never from a neighbor's wording; when both are missing, say so instead of using another variant.

**Language.** Write one prompt. Its descriptive prose is in the language the user asks for, otherwise in the one the format file sets for that model (English for Veo), otherwise in the project content language. MiniMax H3 and Gemini Omni read English, and still get prose in the user's or project language: with the switch `Translate video prompts to English before sending` (`发送前将视频提示词翻译成英文`) on, Openflow translates the prose each time the video is generated, and the saved prompt stays the text the user can read and edit. The switch is below the prompt in the Inspector of a video node whose model needs English, and it applies to all projects. Never add an English copy or a field for one.

- **English in every language**: the fixed syntax the format file lists. `@{...}` references and a Library variant's `<anchor lang="en">` stay as they are too; the fixed anchor phrase you write in the prompt is prose.
- **Original wording always**: dialogue, lyrics and on-screen text, inside the marks the format file gives them, because translation leaves only marked text alone.
- **In prompt help**, `<node>` says how the prompt is sent to a model whose `<prompt_policy>` has `language="en"`:
  - `keeps_prompt_language="true"`: the text goes out as written. Write prose in the user's or project language, and say once in the summary that the model expects English.
  - `translate_before_send="true"`: Openflow translates the prose. Write editable prose in the user's or project language even when the format file defaults to English, as for Veo, and never add an English copy.
  - Both `"false"`: the text goes out as written, so a new prompt is in English, and the summary says once that the switch allows prose in the user's own language.
- **Elsewhere** you cannot see the switch. After writing a new or fully rewritten non-English prompt for MiniMax H3 or Gemini Omni, remind the user once to choose a text model in the Assistant and turn the switch on, because without it the prompt is blocked or arrives untranslated; each run then also sends a text-model request. `Keep my wording in its original language` (`保留我写的原文语言`), below it, sends a prompt untranslated even when translation is on. Both are the user's choices, so never set them yourself.

A small edit changes only the words it is about and leaves every other part in the language it has. Do not translate a whole prompt as a side effect: when it is in another language than the model reads and `<node>` does not say that the app translates it, mention that once and let the user choose. An English anchor that is missing for a model that needs one is still reported, whatever the prompt's language.

## Writing a prompt for a dependent shot

Camera, lighting, blocking, performance and motion belong to `shot-craft`; prompt syntax is the last step.

1. **Recover the story.** Read the storyboard row with its opening and ending state, the neighboring beats, and the last relevant appearance of each character and prop even when nonadjacent (`getCanvas` for same-canvas nodes, `semantic_query` for script, storyboard, entity and node IDs, `read` for files). Use `continuity` while drafting when lasting states, flashbacks or approved changes affect the shot; it also says how to query the continuity ledger by story time.
2. **Look at the actual frames.** View the relevant adopted clips and the adopted opening still with `view_reference`, as `visual-review` describes; never claim inspection from text or metadata. Match contacts and grip, direction and velocity, camera framing and axis, gaze, and the ending the next shot assumes.
3. **Reconcile intent with footage.** Write from what was actually filmed when it is valid. When it differs from the storyboard, let the user choose between matching it and an approved repair; an identity drift, extra prop or plot mistake never becomes canon by itself (`continuity`).
4. **Write a sealed prompt.** Restate state, action, contacts, camera, light and sound in full, except what a bound frame already shows; "continue from the previous clip" and "same as above" mean nothing to a model that sees one prompt.

`continuity` covers adjacent-state matching; `long-video-chaining` covers the opening role per clip (`first-frame` or `reference-image`) and same-camera handover. If the node's opening input is missing or mismatched, flag it without overriding an approved input.

Mechanical edits (a typo, spacing, a label, block order) skip these reads; any change to state, action, contact, camera or shot meaning does them.

Prompt-only edits and prompt-help proposals change only prompt text. They may flag an input mismatch in the reply or summary, but never rewrite the storyboard, change `<inputs>`, adopt an input, create a node, spend compute, retry or promise continuity; those need their own authorization.

## Source versus compiled examples

In a node XML file write semantic `@{...}` references in `<prompt>` and plain **unbraced** addresses in `<inputs>` targets (for example `<ref role="first-frame" target="shot01#t=4.2s" />`). `protocol/mentions` owns the syntax; `image-prompting` covers choosing references, selectors and input roles.

The compiler renders each reference as the model's own marker (Seedance `{{ref N}}`, MiniMax H3 `<Picture N>` / `<Video N>` / `<Audio N>`, Kling `<<<image_N>>>`, nothing for Gemini Omni and Veo); Preview compile in the Inspector shows the result. Never hand-write markers or copy compiled prose into XML, except a literal tag the format file tells you to type, such as MiniMax H3's frame line.

Give each character one fixed visual anchor phrase (hair, outfit, build), repeat it verbatim across shots, then use the visual role from item 6. Names appear only inside quoted dialogue, because media models draw bare names and literal-meaning nicknames (`小X`) as text or objects; `#name` warns outside quotes. Sentence wording belongs to `workflow` reference `references/methods/promptWriting.md`.

Image, video and audio prompts never reference documents or sections; write the needed script and storyboard content into the prompt.

## Literal visual language

Describe only what the camera can see: shape, proportion, color, material, texture, light, pose and motion. Text encoders draw metaphors, similes, idioms, chengyu and literary epithets literally, so rewrite them as visible facts. Name a thing only when it should be in the frame, and replace abstract quality words (`高级感`, `cinematic`, `beautiful`) with the light, lens, material and framing they stand for. Quoted dialogue is exempt. `image-prompting` section "Literal visual language" lists common rewrites.

## Local title cards

The free local `openflow-local` / `title-card` model renders a still or solid color plus optional text into a silent MP4. Use it for intertitles, chapter titles, time or place stamps, freeze-frame captions, photo memory shots and end cards. `<prompt>` is the literal on-screen text with no `@{...}` references (an empty prompt draws none). Parameters, XML example and FFmpeg/Inspector notes: `video-prompting` reference `references/title-card.md`.

## Delivery check

1. Reread the prompt as the video model does, without knowing the story. If a person, a facing, a contact or the ending can be pictured two ways, fix that sentence. Then go through the request and the shot's script or storyboard row: every action, line, prop and state is in the prompt or is left out on purpose.
2. Save the complete prompt in its semantic file: `canvases/<canvas>/nodes/<id>.xml`, which creates the card, or `docs/<id>.md` for a standalone prompt. Add a canvas `note` with `addCanvasNode` only when a readable copy is needed.
3. Run the format file's "Pre-handoff self-check" internally and fix what fails. Report only items that still fail or could not be checked, each with its reason, never a list of passed items, and keep analysis, revision notes and check lines out of the prompt body.
4. Reply in this order: the join, opening, action and ending in the user's language, so the user can check the picture without reading the prompt; what you left out on purpose; failed or unchecked items, if any; the translation reminder when it applies; and, for a hug, a carry or another pose the story depends on, the offer of a still first.
5. This is not a visual review: after an authorized generation run, inspect actual frames with `visual-review`, the last second included, and never claim visual inspection from the prompt or metadata.
