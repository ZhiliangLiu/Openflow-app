# Script format

A script is for the actors, the director and the production, not the storyboard. It writes only **what can be seen and heard**; it does not write camera position, focal length, camera movement or edit points — those belong to shot design. This document covers only format and pre-handoff self-check, not whether the drama is well written.

Write the script in the project content language. This document uses the English marker set; in a Chinese-language project, use the corresponding standard Chinese script markers and keep one marker set throughout. Character counts in this file refer to the project language and are calibrated for Chinese scripts.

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

| Item | Value |
|---|---|
| Scene number | `episode number-scene number`, e.g. `1-1`; consecutive within an episode, no skips, no repeats; restart from 1 in each episode |
| Time | Day / Night / Dawn / Dusk |
| Interior/exterior | Interior / Exterior; judge by the space the shot is in: stairwell, corridor, elevator, inside a car and inside a shop count as interior; outside the building, street side and rooftop count as exterior |
| Location | A proper name may be used, e.g. "base of the apartment block", "ticket hall"; the same location keeps the same name throughout |

When the setting changes, write a new scene header; do not replace a cut with "later" or "then". The scene header line contains all four items in a fixed order, with `·` between time and interior/exterior, and without labels such as "Scene one" or "Scene:".

The same location uses the same name in the script, the asset table and the prompts: if the script says "base of Building 6", the asset table must not call it "door of Building 6, Room 402"; if they really are two locations, open separate scenes and create separate assets.

## 3. Character line and scene-end summary

- `Characters:` lists only the people who **actually appear** in this scene; do not write characters who are only mentioned.
- The scene-end `Cast:` matches the scene's `Characters:`; notes may be added when production needs them (e.g. "one child actor").
- The same person has one name throughout the film; aliases and changes of address are merged in the asset table, not mixed in the script. A character name is at most 12 characters.

## 4. Action lines

Start with `△`, one thing per line. **Must satisfy**: it is visible; if removed, the character's judgment or next step would change.

May be written: actions and reactions (pushing the door, letting go, stepping back half a step); objects and space (the letter pressed under the cup, the door open only a crack); transitions (the light goes out, the car drives out of frame); details that directly serve the conflict (a one-second pause before signing).

Do not write: inner thoughts ("his heart sank" → change to an action or a pause); judgments that cannot be filmed ("she realized he was lying" → change to her reaction); camera language (close-up, push in, cut to); performance adjectives (angrily, awkwardly). Always turn abstract emotion into visible changes in bodies and objects: write "anger" as "knuckles turn white, the bottom of the cup slams hard onto the table"; write "shock" as "pupils contract slightly, the papers in hand slide to the floor". Aura release, ability triggers or exaggerated reactions in motion comics (only when the project's art style allows) are likewise written with `△` as visible forms and light/shadow results in the picture; do not paste post-production tags such as `[Effect]` or `[Chibi]`.

If one `△` stuffs five things, split it.

## 5. Dialogue and sound-source markers

Format: `Character name: line`

- Write words a person can say aloud, not long written sentences. Keep single lines short, leaving room for voice acting, breathing and the other party's reaction; in fast-paced vertical short dramas, regular confrontations mostly use short lines under 15 characters (the hard single-line limit is still the 38 characters checked in section 9, D01), and one line should ideally complete both "the attack and defense of the moment + incidentally delivering information".
- Do not explain actions inside a line; actions belong to `△`. If a line needs a reaction, start a new line with `△`. Between every 3–5 lines, intersperse a visible action or reaction change; do not line up a dozen dry lines of dialogue.
- Express tone with actions as much as possible; only when it really cannot be expressed, add a short parenthesis **after the character name**: `The attendant (in a low voice): The window is about to close.` Do not write the parenthesis into the line body.
- **Monologue and diegetic sound in moderation**: realistic short dramas should use `inner voice` and `narration` sparingly, preferring to externalize through action; motion comics may moderately use `inner voice` or `narration` to speed up information delivery (within one or two tenths of the episode), but no more than 2 consecutive lines at a time. Diegetic sounds that drive the plot (a glass shattering, a door lock popping open) are written into `△`; the score is left to post-production, and the script body does not paste `[BGM]` or `[Sound effect]` tags.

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

- One `Episode N` section per episode; scene numbers restart from 1 in each episode, no continuous numbering across episodes.
- **Enter the drama directly in the first 3 lines**: the first `△` and the first line directly pick up the previous episode's hook or cut into the conflict of the moment; do not write ineffective transitions such as greeting at the door or pleasantries while sitting down. For actions continuing across episodes, repeat the starting state once in the next episode; do not assume the reader remembers.
- The end of an episode is the last line of the last scene: stop on an unfinished action, a just-thrown bombshell line or a sharply changed reaction, leaving the problem the character must face next; do not write a summarizing exclamation, and do not add `[Cut to black]`, `[Beat]` or a "suspense note".

## 7. Duration estimation

Use this table to estimate the rhythm only when you have a synopsis and no details yet; when complete dialogue and actions exist, estimate by actually expanding and adding item by item. A visible beat = each `△`, line and sound-source marker counts as one beat; line character counts exclude punctuation and parentheses.

| Film length | Visible beats | Line character limit (approx.) |
|---|---|---|
| 60 seconds | 12–24 | 300 |
| 90 seconds | 18–36 | 440 |
| 120 seconds | 24–48 | 580 |
| 180 seconds | 36–72 | 850 |
| 240 seconds | 48–96 | 1100 |

If the beats are below the range, usually some scene was written as one sentence; if above the range, check whether you are rushing through scenes. Including `△`, the whole text of a 60–120 second vertical short-drama episode commonly runs 300–550 characters (dialogue about 60–70%), and a 90–180 second motion comic commonly runs 400–750 characters.

## 8. Common format errors

| Error | Fix |
|---|---|
| Writing the storyboard into the script (shot numbers, shot sizes, camera movement) | Delete it and move it to shot design; the script keeps only visible actions |
| Long stretches of action mixed into a line | Split into `△` lines |
| One `△` writing five things | Split into multiple lines, one visible change per line |
| Scene numbers skipped or repeated | Rearrange in order |
| `Characters:` lists people who do not appear | Keep only those who actually appear |
| Using "later" or "then" instead of a cut | Write a new scene header |
| Parenthetical performance directions in the line body | Change to an action, or move it into the short parenthesis after the character name |
| On-screen text written as a paraphrase | Keep the verbatim text inside the quotes |
| Smuggling in `[Close-up]`, `[BGM]`, `[Sound effect]` or `(OS)` | Move shot size and camera movement to the storyboard, leave the score to post-production, write diegetic sounds into `△`, use the six sound-source markers from section 5 uniformly, and do not tag the episode end |

## 9. Pre-handoff self-check

Go through every item before handing off. The thresholds are hints, not a pass line: the plot may be denser or quieter when it needs to be, but you must know which line you crossed. Passing everything does not mean the drama is good.

| Number | Check | Threshold / handling |
|---|---|---|
| S01 | Every scene has a scene header | Add one in the form `1-1 Day · Interior Location` if missing |
| S02 | Scenes per episode | If more than 6, check scene by scene whether the value changed; if not, merge; if it did, keep it and bear the production cost |
| F01 | Every scene has `Characters:` | Fill it in |
| F02 | Every scene has `Cast:` and it matches `Characters:` | Fill in and align |
| V01 | There are `△` lines | If the whole episode has no `△`, add visible basis for performance, space or transition |
| V02 | Single `△` | If over about 80 characters, split into clearer performance or shot emphasis |
| T01 | Visible beats below the section 7 lower limit | Intentional blank space may be ignored; otherwise add drama |
| T02 | Visible beats above the section 7 upper limit | Check whether you are rushing through scenes |
| T03 | Total line character count over the section 7 upper limit | Do a test read to confirm the voice acting can fit it |
| D01 | Single line | If over about 38 characters, do a test read to confirm the room for voice acting, breathing and the other party's reaction |
| D02 | Parenthetical tone in the line body | Change to a visible action, or move it after the character name |
| C01 | Speakers in a single scene | If more than 5, check staging, talking over each other and intelligibility |

Also check four things: scene numbers restart from 1 and are consecutive within each episode; the same character has the same name throughout the film; the same location has the same name in the script and the asset table (word for word — "fourth-floor corridor" and "fourth-floor corridor of Building 7" count as two names); numbers such as house numbers and order numbers use the same notation in the script and the asset table (do not mix spelled-out words and Arabic numerals).

**The self-check result must be handed over.** When submitting the script, write the result on a new line after the script body, writing a number or basis for each item, for example "Self-check: S01 all four scenes have scene headers; S02 4 scenes; T01/T02 visible beats 34 (90-second range 18–36); T03 lines about 190 characters; D01 longest line 22 characters; F01, F02, C01 unchecked". For items that failed, write the reason or how it was changed; write "unchecked" when unsure, and do not casually write "all passed"; count the numbers line by line; use "about" only for numbers that were counted line by line with an error within one tenth; if not counted line by line, write "unchecked" and do not estimate a plausible-looking number. This line does not go into the script body.

## 10. Example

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

The sample reads: Episode 2; scene 2-1, day · interior, ticket hall; characters Lao Chen, Xiao Zhou and the attendant; the `read-aloud text` line means "refunds must be handled by the person in charge with an ID card". This scene demonstrates: the scene header, `Characters:`, `△` writing visible reactions, the `read-aloud text` marker, the short parenthesis after the character name, and using `△` to carry a pause.
