# Motion comic

A comic video made with still frames + deterministic layer motion: panel-to-panel progression, push-pull and pans, local motion effects (blinking, strands of hair, lip movement), voice acting and subtitles. The cost is in drawing and layout, not generation. Test: is there a continuous process in the picture that moves from A to B? Only scaling, displacement and layer parallax → this file; a character completes a full continuous action → `references/sop/shortDrama/aiComicDrama.md`.

## Applies / does not apply

- Applies: existing comics, webtoons and IP illustrations turned into video; or when the budget cycle is insufficient for continuous generation. A serial vertical series with 60–90 seconds per episode.
- Does not apply: needing continuous performance, large movements and long fight shots → `references/sop/shortDrama/aiComicDrama.md`; real live action → not this document; single brand, product or city films → `references/sop/promotionalVideos/companyPromo.md`, `references/sop/promotionalVideos/productPromo.md`, `references/sop/promotionalVideos/cityTourism.md`.

## Must ask before starting

1. Where do the picture materials come from: existing comics or illustrations on hand, or do they need to be drawn new? — determines workload and consistency baseline.
2. How long is a single episode, and how many episodes? — determines panel density and production capacity.
3. To what level should the motion go: micro motion (breathing, hair), medium motion (push-pull + local), or close to animation? — determines cost and failure rate.
4. How should the voice be produced: TTS, a real person, or first silent to check the rhythm? — determines lip movement and pauses.

Conservative defaults if unanswered: new drawings, 60 seconds, medium motion, and TTS. State they can be overridden. If the creative direction cannot be drawn out, offer two versions to choose from.

## What makes it work

- 60-second beats: Still-frame hook → Three-panel progression → Dialogue and motion effects → Reversal freeze → Episode end. The hook is the picture with the most information: the character at the scene of conflict, not scenery; three panels and three lines each change the information (who, wants what, blocked by what); one picture change every 3–5 seconds (panel change, push-pull, local motion) with lines advancing the conflict; the reversal freeze is one large panel flipping the earlier understanding; the episode end is one line or action leaving a question that must be answered. The 90-second version uses the same beats with more panels, giving the extra panels to the reversal and episode end.
- Series layer: within 10 seconds of episode 1 make clear "what rules, what relationships"; a small settlement every few episodes; the last episode answers the main question.
- Hard constraints: one picture change every 3–5 seconds, each panel 3–5 seconds and none over 6 seconds without camera movement or dialogue holding it so the image does not freeze; keep the line count low with one short line per panel so each line can be read in panel time; the episode ends on an unfinished sentence or action to hook the next episode; never put two lines in one panel, especially the reversal.
- Panel script first, not a storyboard: each panel gets one line and one picture task.
- Motion-effect loops (blinking, lip movement, hair, rain/snow, light spots) stay behind the character layer or avoid faces so particles do not cover faces. Fix the voice first, then lay out panels and match lip movement so panel timing matches speech; dialogue has priority over score; subtitles do not cover faces or press the bottom and right edges.
- Methods: [story and screenwriting](references/methods/storyDevelopment.md), [asset design](references/methods/assetDesign.md), [shot design](references/methods/shotDesign.md), [light and color](references/methods/lightingAndColor.md), [sound](references/methods/sound.md).

## AI-generation specifics and pitfalls

- Layering is a hard requirement: split foreground, midground and background layers so parallax and push-pull work. Without layers you can only push-pull the whole image and viewers feel it is a slideshow. Export layers with the same composition and a small edge margin so moving layers do not reveal cut edges or misalign; keep the same composition and light direction when splitting.
- Generation is used only for asset images and a few local motion-effect shots (rain, smoke, light). Picture motion relies on compositing parameters, not video generation, so the motion stays deterministic and cheap: write per-panel start and end scale, displacement, duration, easing and loop; keep motion small and eased because excessive displacement or scale reads like a slide transition.
- Keep characters consistent across panels: hair color, eye color, clothing and scar or mole positions. Prepare enough expressions (happy, angry, sad, surprised, awkward, cold, smiling, crying) so expressions do not have to be carried by lines.
- Pitfalls: one image holds for 10 seconds like a slideshow → add the panel count and give each panel push-pull or local motion; not enough expressions so lines carry everything → add expressions first; the same character changes size between panels → fix one character height proportion per shot size for the episode; background perspective does not match the characters → fix the scene at one 3/4 viewpoint and place characters to it; the second half of the 90-second version drags → re-layout with more panels instead of copying the 60-second count.

## Assets and reference sheets

Reference sheets are needed for the protagonist design (three-view + expression set), supporting characters distinguished by hair color, silhouette and clothing color blocks, scenes split into foreground, midground and background layers from one 3/4 viewpoint, and plot-critical props that move independently.
