# Novel adaptation

The S0–S1 method for turning a novel into a series: how to store it, read it, frame the adaptation, cut episodes, and keep promises across them. Scene writing, dialogue, and review belong to `references/methods/storyDevelopment.md`; script format to `references/methods/formatRules/script.md`.

**What the app does not do yet**: documents have no `source` kind, and no linter or event ledger checks an adaptation. Store the novel as `lore` documents, keep the tables below in `notes` documents under `docs/`, and check them by hand; never report a check as automatic.

## 1. Order of work

1. **Store** the text (section 2).
2. **Initial reading**: opening, first real turn, relationship reversal, crisis, ending or latest chapter. It is enough to judge category and adaptation tier, not to lock an outline.
3. **Framing card**: state what you read and what you infer must stay untouched (people, relationships, ending), then make one `requestInput` call with up to four questions, each with the conservative default first: format and look; episode length and count; adaptation tier (section 6); voice route. Skip what the user or project already settled. One card, because these answers depend on each other and one confirmation costs the user less than four.
4. **Art style**, only after the card, because format and look decide which SOP and which style apply. Reuse a valid project style entity as step 2 of the `workflow` skill body says.
5. **Full coverage**: read every chapter and fill the coverage, entity, and event tables. Lock the multi-episode outline only when no chapter is unread; a late chapter can reverse who someone is or remove a scene the outline depends on. For an unfinished novel, record the last chapter read and mark the ending as a proposal.
6. **Outline**, then the **pilot** (section 7).

## 2. Store and read the source

- Split by chapter into `lore` documents (front matter per skill `protocol/doc`) under 256 KiB each (about 80,000 Chinese characters), for example `docs/source/novel-ch001-020.md` with ID `novel-ch001-020`. `read` returns at most 256 KiB per call and `grep` skips larger files, so an oversized file looks searched when it was not.
- Give every chapter a heading with an anchor, `## Chapter 12 {#ch012}`, so a citation such as `novel-ch001-020/ch012` stays stable.
- Copy the text unchanged with a file command, or ask the user to add the files; retyping chapters silently edits them.
- Keep a coverage table: chapter range, document, read or unread, events found, open questions. Update it after every batch, so work can resume in a new session.

## 3. Entities and aliases

Give each person, place, and key object one stable ID at first appearance and reuse it as the Library entity ID later. Keep one table: ID, main name, aliases with the chapter each appears in, first and last chapter, function in the story.

- Merge two names only on evidence in the text (same event, explicit naming, a reveal), and cite the chapter. Suspected matches stay separate and marked unknown, because a wrong merge spreads into the script, the assets, and every shot.
- When the novel hides an identity, keep one ID and record who knows it from which episode; the public and revealed looks become variants (skill `asset-design`).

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
| She finds the ledger | `novel-ch001-020/ch012` | front-load | First proof that the uncle lies; the source waits 12 chapters | Ep 1 |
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

Check by hand and report only what fails or could not be checked: every chapter is read; every event has a decision, reason, and source or a "new" tag; every episode answers the four questions; every hook has a payoff episode, and none pays off before it is planted; no two episodes repeat a trope on three of four fields; every name resolves to one ID. Then log who knows what in the continuity notes of `references/methods/storyDevelopment.md` section 8.
