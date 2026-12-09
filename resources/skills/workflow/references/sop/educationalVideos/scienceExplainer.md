# Science explainer

Deliver **an explanatory chain that can be retold**: phenomenon → why → why that why → when it does not hold. Criterion: can the audience, in their own words, explain this video's causality to a third person? If not, it is just reciting an encyclopedia. Science explains "why this happens"; a tutorial explains "how I should operate".

## 1. Applicable / not applicable

- Applicable: explaining a phenomenon, principle, mechanism, or misconception; debunking; conceptual science; "why does X do Y" topics.
- Not applicable: teaching someone to complete a specific task → `skillTutorial.md`; systematic courses with lessons, chapters, and assessment → `courseVideo.md`; discussing a film or television work → `filmCommentary.md`; product selling point display → `ecommerceAds/productVideo.md`.
- **One-sentence criterion: with the images removed and only the spoken track left, can the audience still retell the causality?** If yes, it is a science explainer; if they must watch the operation to follow, it is a tutorial.
- Premise: the wrong belief being dismantled must be stated clearly first — if the audience does not know what they are wrong about, the explanation has no landing point.

## 2. Questions to ask before starting

One at a time, each with two concrete options.

1. **Which specific misconception is being corrected?** "'Bone broth can supplement calcium', or 'overnight water causes cancer'?" — one misconception per video.
2. **Who is it for?** "People with no background at all, or people with some common sense who remember it wrong?" — decides whether the first line enters from common sense or from a counterexample.
3. **Is there evidence that can be seen with one's own eyes?** "Experiment, microscopy, cross-section, slow motion, comparison — which can be produced?" — if none, switch to an interview.
4. **Which sentence should the conclusion land on?** — if you cannot write it, do not enter S1.
5. **How long?** "A 60–180 second short version, or a 5–10 minute medium-long version?" — decides how many links to unpack, not how deep to go.

If the user says "use your judgment", apply: dismantle one misconception, explain to zero-background viewers, one set of comparison experiments, 90 seconds, and state that it can be overridden.

## 3. Specifications

| Item | Starting value | Notes |
|---|---|---|
| Short video duration | 60–180 seconds | Over 180 seconds, use the medium-long version or split |
| Medium-long duration | 5–10 minutes | Over 8 minutes, add a subheading every 3–4 minutes |
| Image change | Every 7–10 seconds | Changing shots, charts, or experiment footage all count |
| Knowledge point ratio | 1 core + 2–3 supporting points | Each point ≤ 30 seconds |
| Speech | 4–5 Chinese characters per second | Add a plain-language note when a term first appears |
| Rigor boundary | Do not present correlation as causation; do not cite untraceable "studies show"; conclusions carry conditions | Mark sources for material and data |

## 4. Structure

90-second base; the medium-long version expands links at "one mechanism link 45–90 seconds", without adding supporting points:

| Segment | Duration | Percentage | What this segment must accomplish |
|---|---|---|---|
| Anti-common-sense conclusion | 0–9 s | 0–10% | A conclusion opposite to common sense or an abnormal image; do not say "hello everyone, today let's talk about" |
| Phenomenon anchoring | 9–18 s | 10–20% | A concrete scene that lets the audience confirm "this is about me" |
| Mechanism link one | 18–45 s | 20–50% | The direct cause; one cause and one effect per sentence |
| Mechanism link two | 45–63 s | 50–70% | Ask one layer further, "then why" — this is the line between explaining thoroughly and reciting an encyclopedia |
| Analogy anchor | 63–72 s | 70–80% | A daily object for comparison, and explain where the analogy does not map |
| Boundaries and counterexamples | 72–81 s | 80–90% | When it does not hold; without this segment, the conclusion is a new superstition |
| Retellable conclusion | 81–90 s | 90–100% | One sentence that can be retold, not a repetition of the whole film |

Medium-long version: keep the seven segments, expand each of the two mechanism links into 2–3 links, and do not expand the other segments.

Three hard constraints: connectives between mechanism segments must be causal (because, so, therefore), not "also, besides"; at least three causal statements land on the image in the whole film; there is a boundary segment.

## 5. Asset list

| Asset | Needed? | Make a sheet? | Notes |
|---|---|---|---|
| Diagram / principle diagram | Required (≥ 2) | Graphic spec | Reuse the same image across shots; colors do not change with scene light |
| Explainer | Needed only if on camera | Recommended (character sheet) | Keep the same image for the same account |
| Experiment / demo props | Needed if there is evidence | Sheet for key props | Must actually produce a visible change |
| Data charts | Needed if there is data | Graphic spec | Units, scale, and source written on the image |
| Subtitle cards | Required | Graphic spec | One template each for term cards, number cards, and conclusion cards |

Graphic assets do not enter the generation pipeline; make them in post. Generation is used for principle animation, microscopic illustration, and analogy scenes; result shots of real experiments are preferably shot live, and generated illustrative shots must be recognizable as illustrations.

## 6. Methodology references

Files below are in `references/methods/`.

| Stage | Read | How this category uses it |
|---|---|---|
| S1 | [Script and narration](../../methods/scriptsAndNarration.md) 1, 2, 3, 4, 8 | Produce the explanatory chain table: conclusion / phenomenon / first link / second link / analogy / boundary / conclusion sentence; if the seven cells cannot be filled, the idea is not yet clear |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 1, 3 (props); [Light and color](../../methods/lightingAndColor.md) 6 | The diagram's color scheme is a proposal, fixed once; chart style, arrow language, and fonts frozen |
| S4 | [Shot design](../../methods/shotDesign.md) 1, 7, 8; [Performance and action](../../methods/actingAndMovement.md) 11; [Prompt writing](../../methods/promptWriting.md) 1 | Demo shots write three beats "before change → during change → after change"; microscopic and cross-section shots give a fixed viewpoint and distance ("5 cm from the surface, looking straight down"); bubbles, dissolution, and expansion write the material's real response |
| S5 | [Generation and rework](../../methods/generationAndRevision.md) 1 | Produce demo shots first; confirm the change is visible, then add the explanation shots |
| S6 | [Sound](../../methods/sound.md) 9; [Script and narration](../../methods/scriptsAndNarration.md) 4, 6 | Speech 4–5 Chinese characters per second; the conclusion sentence gets its own screen and holds ≥ 2 seconds; subtitles throughout |

This category does not use: story and dramaturgy, or the main track and group scenes of performance and action.

## 7. Production workflow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Get the two sentences "misconception to dismantle" and "conclusion to land", and set the duration version | Specs |
| S1 | Explanatory chain table → spoken script | Explanatory chain table + spoken script |
| S2 | Inventory graphic assets, demo props, explainer | Asset table |
| S3 | Make graphic assets first (≥ 2 diagrams, charts, subtitle card templates) | Adopted assets |
| S4 | One piece of information per shot; alternate illustrative and live-action shots, no single image longer than 10 seconds | Storyboard prompts |
| S5 | Demo shots → explanation shots → assembly | Rough cut |
| S6 | Speech, subtitles, conclusion card | Mixed version |
| S7 | Section 8 checklist + retelling test (find someone to watch it, ask them to retell it in their own words, note the missing links) | Final cut |

## 8. Acceptance checklist

- [ ] The first 3 seconds give a counterintuitive conclusion or abnormal image, with no self-introduction
- [ ] Only one misconception; supporting points ≤ 3, each ≤ 30 seconds
- [ ] The mechanism follows at least two layers of "why"
- [ ] One everyday-object analogy, with a note on where it does not map
- [ ] A boundary or counterexample segment
- [ ] Retelling test passed
- [ ] The image changes every 7–10 seconds; connectives in mechanism segments are all causal
- [ ] Data and research have visible sources; terms have plain-language notes on first appearance
- [ ] Correlation is not presented as causation; conclusions include conditions

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| Cannot say what it was about after watching | Only knowledge points, no causal chain | Rewrite the explanatory chain, connecting each segment with "because... so..." |
| Drop-off in the first 3 seconds | Opening is background setup | Move the conclusion to second 0 |
| Abandonment in the middle | The image has not changed for 10 seconds | Insert charts, cross-sections, slow motion, analogy animation |
| The audience learns a more wrong version | No boundary segment | Add boundaries: under what conditions it does not hold |
| The analogy misleads | The analogy object and the mechanism do not map | Switch to a mapped everyday object, add "where it is different is..." |
| The argument does not stand | Empty citations of research, correlation treated as causation | Add sources; change "causes" to "correlates"; delete numbers with no source |
| Illustrative animation mistaken for real microscopy | Not labeled as illustration | Mark "illustration" in the corner of generated microscopic and cross-section images |
| The second link is just the first link reworded | Did not really ask further | The second link must answer "then why", with a deeper cause |

## 10. Example

The example only demonstrates usage; it is not a template, and project content is written according to reality; numbers are filled from user-provided or measured data, with sources noted.

- Requirement: "想做个视频辟谣'喝骨头汤补钙'。" ("Want to make a video debunking 'drinking bone broth supplements calcium'.")
- Values: dismantle one misconception, explain to zero-background viewers, one set of comparison experiments (calcium content of the same pot of broth vs. a glass of milk, using public measurement data), 90 seconds.
- One sentence: the audience can retell "white broth does not mean more calcium; the calcium is locked in the bone and cannot get out".

Explanatory chain table (S1 output):

| Cell | Content |
|---|---|
| Conclusion | A bowl of bone broth simmered for three hours has far less calcium than a glass of milk |
| Phenomenon | Elderly family members simmer broth for children to "supplement calcium"; the whiter the broth, the more nutritious they think it is |
| First link | Because the calcium in bone is a crystal that does not dissolve in water, even long simmering dissolves very little |
| Second link | Then why does it not dissolve? Because it only breaks down under acidic conditions, and the broth is neutral |
| Analogy | Like soaking a piece of limestone in hot water hoping to get lime out — but the difference is that collagen and fat in the bone do dissolve |
| Boundary | Adding vinegar and simmering longer dissolves a bit more, but still far less than a glass of milk; the protein and fat in the broth are not zero either |
| Conclusion sentence | White broth is fat, not calcium |

0–9 second image: a pot of milky white bone broth next to a glass of milk, subtitle "哪个钙多？" ("Which has more calcium?"); the crystal illustration at 45–63 seconds is generated, with "示意" ("illustration") marked in the corner.

The easiest mistake: writing "studies show bone broth has almost no calcium" without a source. Every number must point to a checkable measurement.
