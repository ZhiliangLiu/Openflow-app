# Gemini Omni prompt structure

Format and limits of Google Gemini Omni video prompts. What to settle before writing is in skill `video-prompting`; shot craft belongs to `shot-craft`, chaining and handover frames to `long-video-chaining`, and general wording to `references/methods/promptWriting.md`.

Omni takes plain descriptive prose, not blocks or keys. It fills gaps with a story of its own, so shot count, facing, ending, and sound have to be stated.

## 1. Writing conventions

- **Control phrases in English, prose in the language skill `video-prompting` chooses.** Google has evaluated only English, so other prose relies on send-time translation. Always English: the one-take sentence, `[0-2s]`, `Cut to`, picture ordinals (`The first reference image`), `No music.` and the exclusions: `[0-2s] 穿灰裙的女人站在画面中央，面向画面左侧。` Spoken lines and on-screen text keep their original wording inside double quotes. Chinese dialogue is not evaluated either: keep the line short, name the speaker, and have the user listen to it.
- **References leave no marker.** Omni has no inline marker, so Openflow binds the picture of an `@{...}` reference and removes the reference from the sentence. Pictures reach the model in this order: first frame, last frame, then the others as they first appear in the prompt. Ordinals such as `the first reference image` count in that order, so moving a reference to another sentence can make them point at the wrong picture; recount after every edit. Say in words what each one shows and what it is for (`The first reference image shows the woman with ...`), and check that every sentence still reads correctly without the reference.
- For a person use `@{<id>#image}` with an anchor phrase, because a bare reference also pastes the Library text. After that sentence call the person by one short role, always the same (`the woman in grey`), because `she` can mean either of two women.
- Control strings such as `<FIRST_FRAME>` or `<IMAGE_REF_0>` are unsupported; plain words do that job.
- Literal visual language only; see skill `image-prompting` section "Literal visual language".

## 2. Order

About 300 English words, or 480 Chinese characters, in all. When it runs longer, cut repeated appearance and background and the hands that change nothing, never the opening, the touch, or the ending.

1. **Shots and style**: `In a single continuous shot, no scene cuts.`, then the project's approved art style in a few words, shot size, and camera position with one move or `the camera is fixed`. Omni cuts between several shots by default, so a one-take needs this sentence. Leave it out only when cuts are wanted, and then give each cut its second (`[3-6s] Cut to a close-up of ...`).
2. **References**: one sentence per picture.
3. **Timed action**: one line per time span, `[0-2s] ...`. The first line is the opening pose, the last line the ending pose held to the end. Two short sentences per span: the main action and the touch that makes the pose. Whole seconds; the spans add up to the duration.
4. **Light and place**, where the opening line has not already covered them.
5. **Sound**: ambience, sound effects, and who says which line. Omni adds its own track, so write `No music.` or the music you want.
6. **Short exclusions**, such as `No dialogue.` There is no negative prompt field. With spoken lines, Chinese ones above all, add `No subtitles, no on-screen text.`, because Omni may burn the line into the picture; when the shot needs a visible sign, write `No subtitles.` only.

With a first frame, the opening line only names each person and the pose they start from; spend the rest on motion, camera, sound, and ending, because the picture already shows the look. With a first and a last frame, write the path between the two instead of describing both.

From the storyboard row:

| Column | In the prompt |
|---|---|
| 镜号, 画面任务 | Not written |
| 片段/生成方式 | Rows with one node ID are the cuts of one prompt; a single row gets the one-take sentence. The input mode decides between frame inputs and reference sentences |
| 时长 | Time spans; the sum is the node duration |
| 接上一镜 | Inside a clip, `Cut to ...`; between clips, the opening line |
| 镜头 | Shot size, camera position, one move or a fixed camera |
| 开始状态, 画面与动作, 结束状态 | First span, middle spans, last span |
| 台词/声音 | The quoted line in the span where it is spoken; ambience and music under Sound |
| 关联资产 | One reference sentence per picture |

## 3. Capacity

Current limits; when the active model schema or Inspector UI gives different numbers, those win.

| Item | Current value |
|---|---|
| Duration | Whole seconds 3–15; 3–10 with a first and a last frame |
| Aspect ratio | 16:9 or 9:16 |
| Frame inputs | `first-frame`, or `first-frame` with `last-frame`; a last frame alone is not a documented mode, so bind an opening still too. Openflow does not mix frame inputs with reference images, and an inline `@{...}` image counts as one. To keep identity references, bind the opening still as a reference image and say in words that the clip begins from it; that guides the opening and does not lock it |
| Reference images | 6, at most 3 per character and 2 characters |
| Reference videos | Up to 3 s each, 3 for clips of 3–10 s and 1 for 11–15 s; their sound is ignored |
| Reference audio | Not supported |
| Continuing a clip | Openflow nodes do not use Omni's extend and edit modes; bind the previous clip's last frame as `first-frame` |

## 4. Example

Source form, 8 seconds, three reference images:

```text
In a single continuous shot, no scene cuts. Live-action, medium two-shot at chest height, the camera is fixed at the edge of a covered railway platform, light rain, overcast daylight from frame left.

The first reference image @{linxiao#image} shows the woman with a black low ponytail and a grey wool dress. The second @{zhou#image} shows the man with short black hair and a navy sweater. The third @{platform#image} shows only the platform, not the camera angle.

[0-1s] Both people face frame left. The woman in the grey dress stands at the center of the frame, arms folded. The man in the navy sweater stands one step behind her at frame right, holding an open black coat by its collar with both hands.
[1-5s] The man steps forward until he is directly behind her and lowers the coat onto her shoulders from behind. The woman keeps facing frame left; her hands come up and close the front edges of the coat at her chest.
[5-8s] They hold this pose to the end: she is in front with the coat over her shoulders, he is directly behind her with both hands resting on top of her shoulders, both face frame left.

Sound: light rain on the platform roof, a low station hum, the rustle of heavy cloth. No dialogue. No music.
```

## 5. Pre-handoff self-check

Check every item yourself and fix what fails. In the reply name only the items that still fail or could not be checked, each with its reason, and keep the check out of the prompt body.

- [ ] Control phrases are English, the prose keeps to one language, and quoted lines and on-screen text have their original wording
- [ ] The prompt says one continuous shot, or gives the second of every cut
- [ ] The first time span states every person's position, facing, and what they hold; the last one holds the ending pose to the end; the length is within section 2 by estimate
- [ ] The touch that makes a pose names who is in front or behind, which way both face, which surfaces touch, and where the arms go; hands that change nothing are left out
- [ ] Every sentence still reads correctly with the `@{...}` references removed, and each picture's use is stated in slot order
- [ ] Sound is described, with the music wanted or `No music.`; a prompt with spoken lines excludes subtitles
- [ ] Time spans add up to the duration; duration, aspect ratio, and reference counts are within section 3; frame inputs and reference images are not mixed
