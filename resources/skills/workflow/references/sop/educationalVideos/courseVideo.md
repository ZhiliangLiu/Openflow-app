# Course video

Deliver **a structure that can actually be completed**: chapter → lesson → knowledge point. The smallest unit is "one lesson". Criterion: after finishing this lesson, can the learner pass this lesson's check and connect to the next lesson? Courses die from structural collapse — one lesson stuffed with three knowledge points, longer than attention, no review, no checkpoint.

## 1. Applicable / not applicable

- Applicable: systematic courses with lesson planning, MOOCs, corporate training, paid courses, and knowledge transfer that needs assignments and quizzes; 5–15 minutes per lesson.
- Not applicable: a single video explaining one principle → `scienceExplainer.md`; a single video teaching one operation → `skillTutorial.md`; recutting an already-finished livestream → `lectureClips.md`; admissions promotion → `promotionalVideos/`.
- **Premise: first have one sentence of "what you can do after learning".** If you cannot write it, the chapters will be arranged by the textbook table of contents, and learners will fall behind.

## 2. Questions to ask before starting

One at a time, each with two concrete options.

1. **What can they do after learning?** "Independently make a balance sheet, or pass chapter 2 of an exam?" — decides chapter order and the acceptance method.
2. **How long is one lesson, and how many lessons?** "A 6–8 minute micro-lesson, or a 12–15 minute systematic course?" — decides how many knowledge points fit in each lesson.
3. **Do you have existing handouts or slides?** — decides where S2 starts.
4. **Do you want to appear on camera?** "Instructor on camera throughout, or voice + slides only?" — decides assets and post-production scale.
5. **How do you check whether they learned it?** "In-class quiz, homework, or hands-on screen recording?" — without checkpoints, it is just a collection of long videos.

If the user says "use your judgment", apply: 8 minutes per lesson, instructor + slides, 2–3 knowledge points per lesson, a checkpoint every 6 minutes, and state that it can be overridden.

## 3. Specifications

| Item | Starting value | Notes |
|---|---|---|
| Lesson duration | 5–15 minutes (example 8 minutes) | Over 15 minutes must split |
| Weekly total | 1–2 hours | Over that, split by week |
| Course length | ≤ 15 weeks | Over that, split into two courses |
| Opening / ending | ≤ 10 seconds each | Opening includes course name, lesson number, instructor; ending includes production unit |
| Checkpoints | Interval ≤ 6 minutes | The 8-minute version places them at 3:00 (question) and 6:00 (quiz) |
| Subtitles | Separate subtitle file, one line per screen, horizontal ≤ 20 Chinese characters per line, typo rate ≤ 1% | Not burned into the image |

## 4. Structure

8 minutes per lesson:

| Segment | Duration | Percentage | What this segment must accomplish |
|---|---|---|---|
| Lesson goal | 0:00–0:24 | 0–5% | One sentence: "what you can do after this lesson" |
| Previous review | 0:24–0:48 | 5–10% | One sentence hooking back to the previous conclusion; new learners can follow |
| Knowledge points 1–3 | 0:48–4:48 | 10–60% | 80 seconds each: what → why → example; transitions use "so we can..." |
| Demo / worked example | 4:48–6:00 | 60–75% | Walk through one complete process; the line between "can do" and "have heard" |
| Checkpoint | 6:00–6:24 | 75–80% | One question or prompt, with thinking time |
| Summary | 6:24–7:36 | 80–95% | Within three points, each corresponding to the lesson goal, no new content |
| Next lesson preview | 7:36–8:00 | 95–100% | What the next lesson solves and why it is needed |

The opening does not occupy the structure table's duration; add it before the lesson goal. When there are fewer than 3 knowledge points, each still gets 80 seconds, and the freed time goes to the demo. Chapter level: the first lesson of each chapter is only a "map" (what this chapter solves, how many lessons), and the last lesson is a recap + chapter test.

Three hard constraints: 2–3 knowledge points per lesson; checkpoint interval ≤ 6 minutes; the same slide template, instructor image, and terminology throughout the course.

## 5. Asset list

| Asset | Needed? | Make a sheet? | Notes |
|---|---|---|---|
| Instructor image | Needed if on camera | Yes (character sheet) | Real instructor shot live; digital instructor gets a character sheet, same face throughout |
| Slide template | Required | Graphic spec | Title position, page number, color scheme, fonts, diagram language all frozen |
| Charts / diagrams | Per knowledge point | Graphic spec | Units, scale, and source written on the image |
| Opening and ending templates | Required | Graphic + motion templates | Made once, reused throughout the course |
| Subtitle style | Required | Spec | Font size, line width, position |

Slides, diagrams, formulas, and processes are made with motion graphics and do not enter the generation pipeline; generation only handles instructor shots (for a digital instructor), live-action scenery, and illustrative images.

## 6. Methodology references

Files below are in `references/methods/`.

| Stage | Read | How this category uses it |
|---|---|---|
| S1 | [Script and narration](../../methods/scriptsAndNarration.md) 1, 2, 4, 5 | Write the course map (three-level outline of chapters, lessons, knowledge points) first, then the single-lesson script; build a glossary, one term throughout |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 2, 4; [Light and color](../../methods/lightingAndColor.md) 7 | Freeze slide templates and opening/ending first; the whole course shares one color and value base, not re-graded per lesson |
| S4 | [Segmentation and assembly](../../methods/segmentationAndAssembly.md) 2, 8, 10; [Shot design](../../methods/shotDesign.md) 2, 4; [Sound](../../methods/sound.md) 4, 5 | Instructor shot fixed at "medium shot, eye level, soft light", unchanged throughout; initial blocking hard-coded; one semantic unit per shot for speech; timbre block unchanged word for word throughout |
| S5 | [Canvas and delivery](../../methods/canvasAndDelivery.md) 4, 5 | Make the complete first lesson as a template and accept it, then batch |
| S6 | [Sound](../../methods/sound.md) 9; [Script and narration](../../methods/scriptsAndNarration.md) 6 | Separate subtitle file; opening and ending volume aligned with the main content |

This category does not use: story and dramaturgy, or group scenes in performance and action.

## 7. Production workflow

| Stage | What this category does | Output |
|---|---|---|
| S0 | Decide "what you can do after learning", total lessons, lesson duration, and check method; all four are required before S1 | Specs |
| S1 | Course map → single-lesson script | Map + first lesson script |
| S2 | Inventory instructor, slides, charts, templates | Asset table |
| S3 | Freeze slide templates and opening/ending templates; instructor sheet | Adopted assets |
| S4 | Schedule instructor shots separately from slide shots; no more than 2 camera positions within one lesson | Storyboard |
| S5 | Complete first lesson → acceptance → batch | First lesson + remaining lessons |
| S6 | Subtitle files, terminology consistency, loudness alignment | Subtitles + mix |
| S7 | Section 8 checklist + watch two lessons in a row (does it connect, is it tiring) | Full course |

## 8. Acceptance checklist

- [ ] The whole course has one sentence of "what you can do after learning"
- [ ] The three-level outline is complete with no skipped numbers
- [ ] Each lesson has 2–3 knowledge points, all seven segments present, and the landing point matches the structure table
- [ ] Checkpoint interval ≤ 6 minutes
- [ ] Each lesson is 5–15 minutes; overlong lessons have been split
- [ ] Opening and ending ≤ 10 seconds each; subtitles are a separate file, typo rate ≤ 1%
- [ ] Instructor image, slide template, colors and fonts, and terminology are consistent throughout
- [ ] Charts and citations state their sources

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| Learners fall behind at lesson 3 | No review segment; lessons do not connect | Add a review to every lesson; add a map lesson at the start of each chapter |
| One lesson stuffed with three things | Cut according to the textbook table of contents | Split the lesson; insert a checkpoint every 6 minutes |
| Understands but cannot do it | Missing demo or worked example | Add one complete process, including one place that is easy to get wrong |
| Every lesson feels like a different course | Templates and colors not frozen | Freeze templates and palette; change only content |
| Terminology changes from lesson to lesson | No glossary | Build a glossary; sync subtitles and speech |
| Text in the screen recording is too small to read | Recorded the full screen at native resolution | Enlarge the interface to 125–150% before recording; use a magnified shot for key operation areas |
| The worked example and the knowledge point use different data | Found material on the fly | Use the same exercise file throughout the lesson, downloadable so learners can follow along |

## 10. Example

The example only demonstrates usage; it is not a template, and project content is written according to reality.

- Requirement: "公司内训，给财务新人做 Excel 透视表的课，一共 6 节。" ("Corporate training: an Excel pivot table course for junior finance staff, 6 lessons in total.")
- Values: 8 minutes per lesson, instructor on camera + screen-recorded slides, 2–3 knowledge points per lesson; assessment is an in-class quiz.
- Course map: Chapter 1 Organizing data (lessons 1–2) / Chapter 2 Pivot tables (lessons 3–5) / Chapter 3 Recap and chapter test (lesson 6).

Lesson 3, "第一张透视表" ("The first pivot table"):

| Time | Segment | What goes here |
|---|---|---|
| 0:00–0:24 | Lesson goal | "这节学完，你能 30 秒做出按部门汇总的报销表。" ("After this lesson, you can produce a reimbursement summary by department in 30 seconds.") |
| 0:24–0:48 | Previous review | "上节我们把表整理成一行一条记录——今天就用这张表。" ("Last lesson we organized the table into one record per row — today we use this table.") |
| 0:48–4:48 | Knowledge points 1–3 | 插入透视表 / 把字段拖进行和值 / 改汇总方式 (insert a pivot table / drag fields into rows and values / change the summary method), 80 seconds each; verbal question at 3:00: "放进'值'和放进'行'有什么区别？" ("What is the difference between putting it in Values and putting it in Rows?") |
| 4:48–6:00 | Demo / worked example | Walk through a 200-row reimbursement record completely, deliberately dragging the amount into Rows first, then changing it back |
| 6:00–6:24 | Checkpoint | "要看每个人每月报销多少，字段该放哪？" ("To see how much each person reimburses per month, where should the field go?") Pause 10 seconds |
| 6:24–7:36 | Summary | Three points, corresponding to the lesson goal |
| 7:36–8:00 | Next lesson preview | "原始表更新了，透视表怎么跟着变？" ("When the source table updates, how does the pivot table follow?") |

The easiest mistake: casually also covering conditional formatting and charts. That is the knowledge point of another lesson; stuffing it in makes this lesson overlong.
