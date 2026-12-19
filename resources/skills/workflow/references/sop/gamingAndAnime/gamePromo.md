# Game promo

Do one thing only: make people want to play. Whether the material is real gameplay or CG decides credibility, and a single selling point is enough to leave a memory.

## Applies / does not apply

- Applies: concept trailers, gameplay trailers, launch trailers, update trailers, in-engine demos; the goal is to make people pre-register, add to a wishlist, download, update, or come back; 15–180 seconds.
- Does not apply: the process of playing and highlights → `gameplayEdit.md`; only one character → `characterShort.md`; re-cutting existing footage → `fanEdit.md`; selling, lead capture, ad feeds → `ecommerceAds/`.
- Criterion: after watching, do they know "how this game plays" and "what to do next"? If there is only atmosphere and no action, add the core gameplay and a call to action first. If the game has not a single segment that can be recorded, produce a concept piece first and mark it "not real gameplay".

## Must-ask before starting

1. Which kind of trailer is this—concept, gameplay demo, launch, update, or a short? — decides ratios, duration, and pacing.
2. What should they do after watching—pre-register, add to wishlist, download, update, or just remember? — decides the last 5 seconds.
3. Is the material real gameplay, CG, or both? — decides the division of shots and credibility tagging.
4. What is the single core gameplay or selling point to highlight? — one film sells one.

Conservative defaults if unanswered: a 60-second horizontal launch trailer. State they can be overridden; if the selling point cannot be drawn out, give two directions for the user to choose from.

## What makes it work

- Duration by purpose: concept 60–120 seconds; gameplay 60–180 seconds; launch 60 seconds; update 45 seconds; short 30 seconds; short-film style 20–45 seconds. One master each in horizontal and vertical; re-compose the vertical so key information stays in the middle 60%. Main shots 1–3 seconds, highlight shots 0.5–1 second; movement from frame 1 and one understandable line within 2 seconds.
- Structure (60-second launch trailer): Hook → World and identity → Core loop → Escalation → Peak → Close. Hook is the most intense frame in the film with a short line, no explanation, no logo; World and identity says where this is, who you are, what you have to do in one sentence; Core loop shows what the player actually does (fight, run, solve, build, draw), one action per section; Escalation makes "there is more" visible with bigger enemies, deeper maps, higher stakes; Peak is the most expensive shot with the music's heaviest beat; Close gives title card + date + one action instruction.
- The 30-second placement version keeps hook, core loop, peak (the most expensive shot hits twice in a row), close. Concept and gameplay trailers lengthen the core loop and compress the escalation, saying plainly "not real gameplay" if there is none; update trailers write from the veteran player's view—"what is new, when, and why come back"; short-film-style keeps only hook, core loop, and close.
- Three hard constraints: one film sells one selling point; let viewers tell real gameplay from CG; give "what to do next" in the last 5 seconds. Fix the music first and cut to the beat; sound effects only fill what the picture lacks. No logo opening, no black screen; movement within the first 2 seconds.
- Shared writing, reference-sheet, clip-count, performance and sound rules follow [script and voice-over](../../methods/scriptsAndNarration.md), [asset design](../../methods/assetDesign.md), [segmentation and assembly](../../methods/segmentationAndAssembly.md), [performance and action](../../methods/actingAndMovement.md) and [sound](../../methods/sound.md).

## AI-generation specifics and pitfalls

- When real gameplay dominates, make no new sheets; generation only fills CG sections and atmosphere shots that gameplay cannot capture. When filling in CG, align character sheets with the in-game model—the sheet's identity takes priority over style, and do not create a second version—and keep one scene master per location for main scenes so the CG matches the game. A signature weapon/prop gets a sheet only when a close-up must show its structure.
- Logo and title card use vector source files and are composited in post, never drawn by the model, because generated lettering smears. Music, sound effects, and fonts are production assets. Give highlight shots their own clip so a failed peak can be rerun without regenerating the rest.
- Run CG and gameplay separately so the two sources stay distinct. Record a clean dedicated gameplay capture or mask extra UI/debug overlays in post so UI does not cover the subject. Real gameplay and CG must be visibly distinguished by corner tags ("real gameplay" / "not real gameplay"), because viewers must not mistake CG for gameplay; release the gameplay section as early as possible. Get written confirmation of the final launch date from the publisher because old material may carry a wrong date.
- Pitfalls: after watching you do not know how to play because there is only atmosphere—add a section of what you actually do; CG is taken for real gameplay—tag it clearly or bring gameplay earlier; vertical version cuts the health bar—re-compose; music is loud but has no punch—fix track and beat points first then place shots; ending stops on atmosphere—fix title card, date, and action in the close; UI covers the subject (record clean or mask); launch date wrong from old material (confirm in writing).

## Assets and reference sheets

Required references are character sheets and scene master sheets only when filling in CG (aligned with the in-game model, one location per section), a prop sheet only when a close-up shows structure, and vector logo/title-card sources composited in post; real gameplay dominates as captured footage and needs no new sheets. Real material is real gameplay and real title/logo assets; generated material is limited to CG sections and atmosphere shots gameplay cannot capture—never the logo/title drawn by the model, never CG passed off as real gameplay, and never an unconfirmed date or UI left covering the action.
