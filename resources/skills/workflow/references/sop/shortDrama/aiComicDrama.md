# AI comic drama

A serialised comic drama that generates continuous pictures with a video model: characters really move and perform, and the same face stays across shots. Its skeleton is a rule that repeatedly forces characters to make choices. Test: is the art style non-realistic anime, Chinese animation or Japanese anime? If yes, this file; realistic live action or simulated people go to `references/sop/shortDrama/portraitDrama.md` (over 5 minutes per episode → `references/sop/shortDrama/landscapeDrama.md`).

## Applies / does not apply

- Applies: non-realistic art styles such as anime, Chinese animation (guoman) and Japanese anime generated continuously with a video model; serials of 60–120 seconds per episode and more than 60 episodes; also trailers and clips. The story contains a rule that repeatedly forces characters to make choices (world rules, identity dislocation, professional mechanisms, relationship mechanisms).
- Does not apply: realistic live-action or AI-simulated short dramas → `references/sop/shortDrama/portraitDrama.md` (over 5 minutes per episode → `references/sop/shortDrama/landscapeDrama.md`); real live action or face replacement → not per this file; still frames with push-ins and local animation → `references/sop/shortDrama/motionComic.md`; single brand films and promos → `references/sop/promotionalVideos/companyPromo.md`.
- Story check: delete the rule and how much story is left? If it falls apart the skeleton holds; if the rule can be deleted, add one that repeatedly forces choices rather than changing category.

## Must ask before starting

1. What setting and tone within the locked art style: modern urban, historical, fantasy, school, or another? — decides scene masters, props, costume design, and palette.
2. How long is an episode, and how many episodes? — decides clip count and production volume.
3. What is the core rule in the story, and what does using it once cost? — decides whether the first episode holds up.
4. How is the voice produced: native model audio, or external TTS or real people? — decides how lip-sync shots are written.

Conservative defaults if unanswered: 90 seconds, a 3-episode pilot first (1 episode when an episode runs over 5 minutes), and native audio. State they can be overridden. If the core rule cannot be drawn out, give two mechanisms to choose from.

## What makes it work

- 90-second beats: The rule peeks out → Situation and cost → Win the first small round → The rule bites back → The opponent strikes back. The rule peeks out as one anomaly where it works for the first time without explaining nouns; situation and cost show why the protagonist cannot live an ordinary life and what not using the rule costs; the first round offers an opportunity in one hand and trouble in the other, and the protagonist uses the rule to get one thing; the rule bites back as the cost lands—winning this round loses something else; the opponent counters reasonably, leaving one question that must be answered. The 60- and 120-second versions compress or stretch the same beats (episode duration 60–120 seconds).
- Rule curve across episodes: novelty/opportunity → verification/repeatable → misjudgement/thought benefit → cost/debts collect → limits/rewritten or ultimate price. When the same rule returns it must make people re-understand the first time. Every episode brings at least one new change of the rule (new use, cost or limit), shown through the picture rather than explained by subtitles; once the pilot works, a 12–20 episode batch is the safe way to decide whether to go full length.
- Hard constraints: delete the rule and the story falls apart; every shot has an action start, end and result inside it, not "a picture breathing", because a breathing shot has no event; fights and effects have physical reactions so hits carry weight. Make the setup a visible event—rule stops someone entering, hiding, puts them on the wrong side or takes resources away—rather than explained by subtitles, and land the rule's cost on a visible behaviour because a stated cost has no dramatic weight.
- Methods: [story and screenwriting](references/methods/storyDevelopment.md), [novel adaptation](references/methods/novelAdaptation.md) when the source is a novel, [asset design](references/methods/assetDesign.md), [segmentation and assembly](references/methods/segmentationAndAssembly.md), [shot design](references/methods/shotDesign.md), [performance and action](references/methods/actingAndMovement.md), [light and color](references/methods/lightingAndColor.md), [sound](references/methods/sound.md).

## AI-generation specifics and pitfalls

- All pictures are generated; one face keeps only one identity source because competing descriptions average the face away. Test the four core sheets in motion first—protagonist, opponent, main scene, rule prop—because they carry identity, space and the look of the rule. Compare the opponent's outline, palette and mass side by side with the protagonist so they stay distinct in the same frame; comic-drama viewers recognize people by colour blocks, so supporting-character palettes must not clash.
- Storyboard the whole episode first, then group into clips and write per-clip prompts so clip boundaries follow shots and dialogue; give a long frontal lip-sync line its own clip and keep continuous action, reactions and rapid short exchanges in one clip (`references/methods/segmentationAndAssembly.md` section 3) instead of cutting evenly after a fixed clip count; after grouping, resolve asset items marked "to decide after clip grouping" by the actual clip count.
- Put sound effects on rule trigger points to mark the rule firing; for dialogue-shot and dubbing timing follow `references/methods/sound.md`.
- Fights and effects: write the stages of contact and the sense of impact; keep real time throughout, slowing only at the instant of impact. A fight that looks like slow motion has omitted contact and reaction.
- Pitfalls: the same payoff repeats → change stage along the rule curve because the same payoff loses surprise; a shot of "a picture breathing" is passed off as comic drama → the shot needs an action start, end and result, or move to `references/sop/shortDrama/motionComic.md`.

## Assets and reference sheets

Reference sheets are needed for the protagonist (four-view sheet + two close-ups, neutral and smiling), the opponent (compared side by side with the protagonist by outline, palette and mass), regular supporting cast (palettes must not clash), scene masters and rule props (the rule must be seen through them).
