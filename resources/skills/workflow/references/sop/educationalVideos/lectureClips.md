# Lecture clips

Re-cut a class that has already been taught into things that can be watched independently: a livestream, a screen recording, a replay. Do not reteach; only decide where the knife falls. Criterion: hand any cut segment to someone who has not attended—within 6 seconds, do they know what they are watching? If not, the boundary was cut wrong, not the editing insufficiently flashy.

## Applies / does not apply

- Applies: secondary editing of livestream replays, screen-recorded classes, internal training recordings, talks, and open classes; the same material must produce both a "complete chapter version" and several clips.
- Does not apply: a class that has not happened yet → `references/sop/educationalVideos/courseVideo.md` / `references/sop/educationalVideos/skillTutorial.md`; live sales with co-hosts → `references/sop/ecommerceAds/livestreamClips.md`; interviews and roundtables → `references/sop/educationalVideos/interviewPodcast.md`.
- The mainline is editing, and generation only fills in diagrams and demonstration animations; if the user wants pure editing with no generation, state that boundary and limit the work accordingly.

## Must ask before starting

1. What must be delivered this time—a chaptered replay, a set of clips, or both? — decides the structure and deliverables.
2. Is there a slide deck? — with a deck, the knife follows the page turns; without it, the knife can only follow speech paragraphs.
3. What do the clips favour—quotable viewpoints, Q&A, cases, or operation demos? — decides which clip candidates to pull.
4. What audience needs the replay and clips, and are there terms or proper nouns to verify? — decides titles and subtitle checks.

Conservative defaults if unanswered: one chaptered replay + six clips, cut at slide-deck boundaries. State they can be overridden.

## What makes it work

- Two deliverables, two structures; do not mix them. The complete replay is 8–15 minute sections (one or two chapters each, each with a few knowledge points), split into 6–10 chapters for 60 minutes with a boundary every 6–10 minutes at a page turn. Opening stays ≤30 seconds (the speaker says "what this class solves", cutting pleasantries); each chapter opens with a chapter card (chapter number + one-sentence conclusion, about 2 seconds); keep lecture and blackboard demonstrations, delete device debugging, drinking water, and searching for files; close with a review checklist + homework or next step and an end card.
- Clip structure (60-second baseline): Hook → Lead-in → Argument → Landing. Hook leads with the conclusion; Lead-in reuses one fixed short lead-in for the whole batch ("which chapter, what it covers"); Argument gives one reason + one demo or piece of data; Landing gives one actionable sentence or "full version on the homepage". Other types stretch the argument segment by duration while hook and landing keep their roles.
- Clip types: quotable viewpoint 30–90 seconds; Q&A 2–5 minutes; case 5–10 minutes; operation demo 3–8 minutes. Each clip must fall into one type. Titles are questions or conclusions, never "shocking" or "must watch".
- Hard constraints: the knife follows page turns, not speech pauses (cut 2–3 seconds before the transition point), so someone is speaking in the first second; never cut mid-sentence; leave 2–3 seconds of buffer before and after each clip; give only one sentence of context at the start of each segment; one batch of clips uses the same lead-in and the same set of parameters. Hard subtitles one line per screen with terms and proper nouns checked; vertical clips get their font size re-decided.
- Methods: [script and voice-over](references/methods/scriptsAndNarration.md), [asset design](references/methods/assetDesign.md), [sound](references/methods/sound.md).

## AI-generation specifics and pitfalls

- Generated diagrams/demonstration animations are made only for abstract mechanisms when a real demo cannot be filmed; if a real demo can be filmed, skip the animation. Generated pictures are marked "schematic" so they are not taken for real footage; the original lecture, slides, and screen recording are real material and are not regenerated. Never generate a lecturer, fake class footage, or non-schematic slides.
- Fix the diagram colour scheme once so it does not drift across shots, and give schematic shots a fixed viewpoint and distance (for example straight down from the desk).
- Chapter cards and keyword cards use one graphic template with the same layout for the whole batch; opening and transitions are uniform across the batch, not customised per clip. Diagrams have visible sources/units where relevant.
- Only written prompts for pickup diagrams and demonstration animations; little or no other generation. Run the chapter pass first, then cut clips and export the batch at once with uniform parameters.
- Pitfalls: clicking a clip and not knowing what it is about because the knife landed on a speech pause mid-sentence—cut at page turns 2–3 seconds before the transition and check against the transcript; a batch looking like separate events because every clip has its own opening—fix one lead-in and reuse it; no information in the first 30 seconds because pleasantries and debugging were kept—start from "what this class solves"; chapter titles are noun phrases copied from the deck—turn them into questions or conclusions.

## Assets and reference sheets

Required references are the slide deck and timecoded transcript (record page-turn points separately as the cut basis), one chapter/keyword-card graphic template shared across the batch, and uniform opening/transition templates; no character sheets are needed. Real material is the original replay, slide deck, and screen recording; generated material is limited to schematic diagrams and demonstration animations for abstract points that cannot be filmed live, marked "schematic".
