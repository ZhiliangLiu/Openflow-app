# Script format

A script is for the actors, the director, and the production, not the storyboard. It writes only **what can be seen and heard**; it does not write camera position, focal length, camera movement, or edit points—those belong to shot design. This document covers only format and pre-handoff self-check, not whether the drama is well written.

Write the script in the project content language. This document uses the English marker set; in a Chinese-language project, use the corresponding standard Chinese script markers and keep one marker set throughout. Character counts in this file refer to the project language and are calibrated for Chinese scripts. Save scripts as Openflow documents under `docs/**/*.md` with YAML front matter and `{#anchor}` headings (`protocol/doc`), and start from the `doc/script-scene` template with `read_template("doc/script-scene")`.

## 1. Overall structure

```text
Episode 1

1-1 Night · Exterior Base of the apartment block
Characters: Lao Chen, Xiao Zhou
△Lao Chen folds the envelope twice and puts it back in his pocket.
Xiao Zhou: You waited three hours just to tell me no?
△Lao Chen takes his hand off his pocket, turns and presses the elevator button.
Lao Chen: What I said was, I can't give you this money in front of you.

Cast: Lao Chen, Xiao Zhou
```

| Level | Writing | Purpose |
|---|---|---|
| Episode | `Episode 1` on its own line | Episode division |
| Scene | `1-1 Night · Exterior Base of the apartment block` | Scene number + time + interior/exterior + location |
| Character line | `Characters: Lao Chen, Xiao Zhou` | People who actually appear in this scene |
| Action line | `△…` | Visible and functional actions and reactions |
| Dialogue line | `Lao Chen: …` | Character name + colon + line |
| Scene end | `Cast: Lao Chen, Xiao Zhou` | Summary for production |

If notes are needed after the script body, start a new line with `<!-- end of script -->`, so that an `Episode 3` in the notes is not taken as a new episode.

## 2. Scene header

Format: `scene number time · interior/exterior location`

In a script document under `docs/`, write the header as a heading with an anchor, `## 1-1 Night · Exterior Base of the apartment block {#s01}`, because only an anchored heading can be referenced. Anchors stay unique in the document even when scene numbers restart.

| Item | Value |
|---|---|
| Scene number | `episode number-scene number`, e.g. `1-1`; consecutive within an episode, no skips, no repeats; restart from 1 in each episode |
| Time | Day / Night / Dawn / Dusk |
| Interior/exterior | Interior / Exterior; judge by the space the shot is in: stairwell, corridor, elevator, inside a car and inside a shop count as interior; outside the building, street side and rooftop count as exterior |
| Location | A proper name may be used, e.g. "base of the apartment block", "ticket hall"; the same location keeps the same name throughout |

When the setting changes, write a new scene header; do not replace a cut with "later" or "then". The scene header line contains all four items in fixed order, with `·` between time and interior/exterior, and without labels such as "Scene one" or "Scene:". The same location uses the same name in the script, asset table, and prompts: if the script says "base of Building 6", the asset table must not call it "door of Building 6, Room 402"; if they really are two locations, open separate scenes and create separate assets.

## 3. Character line and scene-end summary

- `Characters:` lists only the people who **actually appear** in this scene; do not write characters who are only mentioned.
- The scene-end `Cast:` matches the scene's `Characters:`; notes may be added when production needs them (e.g. "one child actor").
- The same person has one name throughout the film; aliases and changes of address are merged in the asset table, not mixed in the script. A character name is at most 12 characters.

## 4. Action lines

Start each action line with `△`, one thing per line; write only what can be seen or heard, with one visible change per line, and split a line that stacks several actions. Do not write camera language (close-up, push in, cut to), shot sizes, performance adjectives (angrily, awkwardly), or post-production tags. Aura release, ability triggers, or exaggerated reactions in motion comics (only when the project's art style allows) are written with `△` as visible forms and light/shadow results; do not paste `[Effect]` or `[Chibi]`. Do not smuggle in `[Close-up]`, `[BGM]`, `[Sound effect]`, or `(OS)` tags.

## 5. Dialogue and sound-source markers

Format: `Character name: line`

- Keep single lines short, leaving room for voice acting, breathing, and the other party's reaction; fast-paced vertical short dramas regularly use short lines under 15 characters (the hard single-line limit is the 38 characters checked in section 7, D01).
- Do not explain actions inside a line; actions belong to `△`. If a line needs a reaction, start a new line with `△`.
- Express tone with actions when possible; when a short parenthesis is needed, put it after the character name: `The attendant (in a low voice): The window is about to close.` Do not write the parenthesis into the line body.
- Diegetic sounds that drive the plot are written into `△`; the score is left to post-production, and the script body does not paste `[BGM]` or `[Sound effect]` tags.

**Sound-source markers** are written in the character-name position, using one set throughout the film:

| Marker | Use |
|---|---|
| `voice-over` | The person speaks while not in frame |
| `narration` | Narrator |
| `inner voice` | Character's inner monologue |
| `read-aloud text` | A letter or document in the picture is read aloud |
| `system voice` | Broadcast, notification tone, electronic announcement |
| `on-screen text` | Text appearing on screen (subtitles, signs, messages) |

On-screen text quotes the verbatim text with English double quotes, without translation or rewriting: `On-screen text: "Closed tomorrow"`.

| Situation | Writing |
|---|---|
| Two people speaking at once | `Xiao Zhou, Lao Chen (overlapping): …` |
| Interrupted | Add `—` at the interruption point; the cut-off line gets no period |
| Silence or pause | Write a visible pause with `△` ("△Lao Chen does not answer and turns the cup around once"), do not write "(silence)" |
| Phone, intercom, broadcast | Use the sound-source markers (`voice-over` / `system voice`), and write the other side's reaction with `△` |

## 6. Writing multiple episodes

One `Episode N` section per episode; scene numbers restart from 1 in each episode, with no continuous numbering across episodes. An episode ends at the last line of the last scene. For duration and visible-beat estimation, use `references/methods/segmentationAndAssembly.md`.

## 7. Pre-handoff self-check

Save the script and run `check_creative_document` with its path, or pass the unsaved draft as `text`. It covers the form of numbered scene headers, scene numbering, a `Cast:` that differs from `Characters:`, single lines over 38 characters (D01), `△` lines over 80 (V02), camera and post-production tags, and likely misspellings of a character or location name (one character apart), also against the project's other scripts. Do not count characters by hand.

Fix its errors and run it again. Its warnings are hints, not a pass line, because the story may be denser or quieter when it needs to be: split a long `△` into clearer performance or shot emphasis, and test-read a long line to confirm room for voice acting, breathing, and the other party's reaction. A clean result does not mean the drama is good.

It does not check the following, so read for them:

| Number | Check | Handling |
|---|---|---|
| S01 | Every scene has a header that starts with its scene number | Add one if missing; without the number the check reads the line as part of the scene above |
| F01 | Every scene has `Characters:` | Fill it in |
| F02 | Every scene has `Cast:` | Fill it in from `Characters:` |
| V01 | There are `△` lines | If the whole episode has no `△`, add visible basis for performance, space, or transition |
| D02 | Parenthetical tone in the line body | Change to a visible action, or move it after the character name |

Also check two things. The same character has one name throughout the film; the check does not recognize an alias or another form of address. The script agrees with the asset table: a location has the same name in both (word for word—"fourth-floor corridor" and "fourth-floor corridor of Building 7" count as two names), and numbers such as house numbers and order numbers use the same notation (do not mix spelled-out words and Arabic numerals).

When submitting the script, write the self-check result on a new line after the script body, for example "Self-check: check_creative_document found no errors and one D01 warning, kept because the line is a shouted list; S01, F01 and F02 present in all four scenes; V01 every scene has △ lines; D02 unchecked". Give a reason for each finding you keep, and write "unchecked" for what you did not read. This line does not go into the script body.

## 8. Example

```text
Episode 2

2-1 Day · Interior Ticket hall
Characters: Lao Chen, Xiao Zhou, the attendant
△Lao Chen places two tickets on the counter without pushing them across.
Xiao Zhou: You said last night there were none.
△Lao Chen glances at the attendant.
Lao Chen: There are now.
Read-aloud text: "Refunds must be handled by the person in charge with an ID card"
△Xiao Zhou pushes the tickets back, fingers pressing the corners.
Xiao Zhou: Then go refund them yourself.
△The attendant looks up, then lowers her head again.
The attendant (in a low voice): The window is about to close.

Cast: Lao Chen, Xiao Zhou, the attendant
```
