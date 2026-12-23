# Generic video prompt structure

Fallback for a video model without its own format file, such as Veo, Kling, or a plugin model. The active model schema, its Inspector limits, and the provider's own prompt guide win over every value here. Tell the user that this model has no dedicated format, and try one clip before a batch. What to settle before writing is in skill `video-prompting`; general wording is in `references/methods/promptWriting.md`.

## 1. Before writing

Read from the schema: duration values, input roles and which of them exclude each other, reference count, audio support, prompt length, and whether a negative field exists. Do not promise a capability the schema does not list. Write references as `@{...}` and let the compiler place the model's own marker; Preview compile shows the result. Some models get no marker at all, so every sentence has to read correctly without it.

## 2. Structure

Plain sentences in this order, in the project content language unless the provider asks for English. Spoken lines and on-screen text keep their original language.

1. **Shot**: one continuous shot or the cuts, art style in a few words, shot size, camera position, fixed or one move.
2. **References**: what each picture supplies, in slot order.
3. **Opening**: where each person is, which way they face, what they hold.
4. **Action**: one main change in visible steps, in playback order.
5. **Ending**: the pose held to the last frame.
6. **Place and light**, once.
7. **Sound**, when the model makes audio: the speaker with the line in double quotes, ambience, effects, music or no music.

Write what is visible. Exclusions go into the negative field when the schema has one, otherwise into one short last sentence. Add seconds only when the provider documents timed prompts; otherwise use order words.

## 3. Input modes

| Mode | Write | Leave out |
|---|---|---|
| Text only | Everything in section 2 | — |
| `first-frame` | A short anchor for who is who, then motion, camera, sound, and ending; describe what newly enters or reappears | Appearance, set, and composition the picture shows |
| `first-frame` + `last-frame` | The path between the two pictures: who moves, in which order, how the camera gets there | A second description of either picture |
| Several `reference-image` | The full opening, and what each picture supplies | Pose, framing, and light of the reference pictures |
| `reference-video` | What to take from it (movement, camera, or rhythm) and who performs it | Its people and set, unless wanted |

## 4. Known differences

- **Veo**: English body; 4, 6, or 8 seconds; up to 3 reference images, or a first and a last frame; native audio with the line in double quotes (`The woman in grey says, "..."`). References leave no marker, so say in words what each picture shows.
- **Kling**: image references compile to a marker, so refer to them through `@{...}` only.
- **Other models**: start with one shot, one action, and one camera move, and add complexity only after a clip passes.

## 5. Pre-handoff self-check

Check internally and name only failed or unchecked items in the reply.

- [ ] Duration, roles, and reference count match the schema
- [ ] Opening, contact, and ending can be pictured in only one way
- [ ] A bound frame is not described again
- [ ] Every sentence reads correctly without its reference marker
