# Novel adaptation

The S0–S1 method for turning a novel into a series: how to store it, read it, frame the adaptation, cut episodes, and keep promises across them. Scene writing, dialogue, and review belong to `references/methods/storyDevelopment.md`; script format to `references/methods/formatRules/script.md`.

**What the app does and does not do**: `import_novel_source` splits a novel into `kind: source` documents with citable anchors and creates a coverage index. Nothing marks a chapter as read or checks the adaptation tables below: keep those tables in `notes` documents under `docs/`, check them by hand, and never report a check as automatic.

## 1. Order of work

1. **Import** the text (section 2).
2. **Initial reading**: opening, first real turn, relationship reversal, crisis, ending or latest chapter. It is enough to judge category and adaptation tier, not to lock an outline.
3. **Framing card**: state what you read and what you infer must stay untouched (people, relationships, ending), then make one `requestInput` call with up to four questions, each with the conservative default first: format and look; episode length and count; adaptation tier (section 6); voice route. Skip what the user or project already settled. One card, because these answers depend on each other and one confirmation costs the user less than four.
4. **Art style**, only after the card, because format and look decide which SOP and which style apply. Reuse a valid project style entity as step 2 of the `workflow` skill body says.
5. **Full coverage**: read every chapter, update the coverage index, and fill the entity and event tables. Lock the multi-episode outline only when no index row is `unread`; a late chapter can reverse who someone is or remove a scene the outline depends on. For an unfinished novel, record the last chapter read and mark the ending as a proposal.
6. **Outline**, then the **pilot** (section 7).

## 2. Store and read the source

- Ask the user to add the novel to the project as a UTF-8 `.txt` or `.md` file, then call `import_novel_source` with `title`, `sourcePath`, and a short `slug`. Use `text` only for a passage pasted into the chat; retyping chapters silently edits them.
- The tool writes one document per chapter, `docs/source/<slug>-ch001.md`, and splits a long chapter into `-ch001-p1`, `-ch001-p2`. Text before the first chapter heading becomes `<slug>-ch000`. Compare the returned chapter list with the novel: a missed or false heading merges or splits chapters, so take chapter numbers from the titles, not from the IDs.
- Every document starts with its line range in the original file and groups paragraphs under anchors. Cite a fact as `@{<slug>-ch001/p01}`; each anchor is the number of the first paragraph in its group, so use the anchors in the document instead of guessing one.
- `docs/source/<slug>-index.md` lists every document with title, source lines, character count, and coverage, which starts as `unread`. After reading a document in full, change its row to `read`, so work can resume in a new session. Search hits and summaries do not count as reading.
- An import never replaces existing files or IDs. To import a new version of the novel, use another slug and move the citations deliberately.

## 3. Entities and aliases

Give each person, place, and key object one stable ID at first appearance and reuse it as the Library entity ID later. Keep one table: ID, main name, aliases with the chapter each appears in, first and last chapter, function in the story.

- Merge two names only on evidence in the text (same event, explicit naming, a reveal), and cite the section. Suspected matches stay separate and marked unknown, because a wrong merge spreads into the script, the assets, and every shot.
- When the novel hides an identity, keep one ID and record who knows it from which episode; the public and revealed looks become variants (skill `asset-design`).

**Locations in two passes.** Novels describe a room through its owner and what happens there. Copied into an asset, those names and actions make the image model draw people in an empty set.

1. **Evidence pass**: collect the spatial facts with their citations: layout, entrances, fixed furniture, materials, wear, windows and lamps. Character names are fine here, because this text stays in the working notes and the asset table.
2. **Visual rewrite pass**: write the entity `<desc>` as what a camera sees after every person has left the space. Turn ownership and action into the physical trace they leave, and drop what leaves none. Give the location a neutral spatial `name`, and keep the character-tied name as an `<alias>` so the script's wording still finds it.

| Novel | Evidence note | Entity |
|---|---|---|
| "林晓又在窗边写了一夜的信" | 林晓的卧室；窗边书桌，常熬夜写信 `@{novel-ch003/p04}` | `name`: 东厢卧室; `<alias>`: 林晓的卧室; `<desc>`: 窗下一张旧木书桌，桌面有墨渍，烛台积着蜡泪 |

## 4. Cut episodes by unit of change

A unit ends when desire, knowledge, relationship, risk, or available path has changed. One chapter may hold none, and several chapters may form one. Never divide chapters or word count evenly across episodes: length measures prose, not events.

An episode passes when all four questions have a concrete answer:

1. Whose situation changed, from what to what?
2. What new information did viewers gain?
3. Which question, caused by a character's own choice, ends the episode?
4. Which earlier promise was paid off? (Episode 1: which promise was planted.)

An episode missing an answer is merged with its neighbor or recut, not padded.

## 5. Promises and repeated beats

**Foreshadowing ledger, planned backwards.** Start from the ending and the major reveals, and ask what viewers must already have seen; then place those plants. Every episode-end hook declares its target payoff episode when it is written, because a hook without one becomes a broken promise.

| Promise | Planted in | Target payoff | Paid in | Status |
|---|---|---|---|---|
| Who sent the unsigned letter | Ep 2 end | Ep 5 | | open |

**Used-trope log.** After each episode record trope + trigger + tactic + outcome, for example "public humiliation + forged receipt + exposes it before witnesses + wins the room, loses the job". When a new beat matches an earlier one on three of the four, change the tactic or the outcome; the setting alone does not make it feel new.

## 6. Adaptation tier and event decisions

| Tier | Use when | What it does |
|---|---|---|
| **Follow** (default) | The source already has clear choices and turns | Keeps events and order; cuts repetition, turns thought into visible action |
| **Strengthen** | The core works but the opening, opponents, or aftermath are weak | Keeps emotional core and world rules; sharpens entry, countermeasures, and cost |
| **Rebuild** | The core is good but the events cannot carry episodes | Keeps emotional core and untouchables; re-sequences events and reworks the conflict mechanism |

Recommend another tier only with evidence from the initial reading. In every tier scene goals may change; desire and causality may not (`references/methods/storyDevelopment.md` section 3).

Give each event one decision with a reason:

| Event | Source | Decision | Reason | Episode |
|---|---|---|---|---|
| She finds the ledger | `@{novel-ch012/p07}` | front-load | First proof that the uncle lies; the source waits 12 chapters | Ep 1 |
| Uncle's clerk follows her | new | — | Makes the uncle act before he is accused | Ep 1 |

- Decisions are **keep, merge, front-load, rewrite, cut**. Every beat not in the novel is tagged **new** in this table and in the outline, so the user can tell the author's story from yours.
- Before merging or cutting a character, check that no function disappears: pressure, resources, misunderstanding, witness, bottom line.
- Moving an event changes who knows what; recheck every later scene that relies on that knowledge.
- For a slow-burn source, plan how the first strong conflict, identity contrast, or core hook reaches the first three episodes, and which plants must move with it.

## 7. Pilot before the season

| Episode length | Pilot |
|---|---|
| 5 minutes or less | Episodes 1–3 |
| Over 5 minutes | Episode 1 |

Three short episodes show whether a hook pays off and the next one still pulls; one long episode already contains a full arc. Take the pilot through script, assets, storyboard, and assembly before writing the rest in full. Record what changed, update the outline and ledgers, and ask before expanding.

## 8. Self-check before locking the outline

Check by hand and report only what fails or could not be checked: no row of the coverage index is `unread`; every event has a decision, reason, and source or a "new" tag; every episode answers the four questions; every hook has a payoff episode, and none pays off before it is planted; no two episodes repeat a trope on three of four fields; every name resolves to one ID. Then log who knows what in the continuity notes of `references/methods/storyDevelopment.md` section 8.
