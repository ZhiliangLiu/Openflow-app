# SOP template

Write new or revised category SOPs according to this file. Do not read this file when executing production.

The SOP writes only **the values and deviations for this category**. General practice always references `references/methods/` and is not repeated: no rim light on sheets, ten tests, conditions for last-frame handoff, how to write negatives, the stop-loss ladder... all of these are fully written in the methodology; the SOP writes only "what value this category takes here, and where it differs from general practice".

## Fixed structure

```markdown
# {Subcategory name}

{Two or three sentences: what this category delivers; a one-sentence criterion.}

## 1. Applicable / not applicable

- Applicable: ...
- Not applicable: ... → which SOP; state clearly what does not belong to this skill
- **One-sentence criterion**: ...

## 2. Must-ask before starting

One at a time, in order, skip what is known; at most five questions, and after each write "— decides what". Ask only questions that affect the film's content, structure, and production.
Final line: the conservative values to apply when there is no answer, and state that they can be overridden. Conservative values apply only to specification-type values (duration, ratio, clip count, version); when the direction of the film (story, proposition, style) cannot be elicited, give two versions for the user to choose from, and do not decide for them.

## 3. Specifications

| Item | Starting value | Notes |
Write only numbers that decide structure: duration, episode or clip count, number of segments, word count, version.
Do not write model duration limits or reference counts (reference the "capacity" of structure rules); do not hard-code aspect ratio (aspect ratio follows project preference; write only this category's requirement on ratio, such as "vertical needs recomposition").

## 4. Structure

| Segment | Duration | Percentage | What this segment must accomplish |
One table based on the base duration, with intervals meeting end to end from 0 to 100%; other durations are converted by percentage in one sentence.
Three hard constraints.

## 5. Asset list

| Type | Quantity | Must make a sheet | Notes |
One sentence stating clearly: which are generated, which use real footage, which are never generated.

## 6. Methodology references

The following files are in `references/methods/`.
| Stage | Read | How this category uses it |
List by S1 / S2–S3 / S4 / S5 / S6; "Read" goes down to the section, "how to use" writes only this category's values or deviations.
Final line: methods this category does not use.

## 7. Production workflow

| Stage | What this category does | Output |
All eight rows S0–S7 are present. If this category does not do a stage, write "does not do" and the reason.

## 8. Acceptance checklist

- [ ] Checkable items; numbers consistent with sections 3 and 4

## 9. Common failures and fixes

| Symptom | Cause | Fix |
Write only what is specific to this category; do not write general failures (face swap, axis crossing, flat light, lip drift...) — go to [Generation and rework](../methods/generationAndRevision.md) 2.

## 10. Example

Opening sentence: the example only demonstrates usage, it is not a template, and project content is written according to reality.
- Requirement: one sentence in the user's own words
- Values: the specs decided after the section 2 questions
- One sentence: what this category's criterion looks like on this example
- Structural execution: per the base duration in section 4, write segment by segment what images and sound this clip actually contains
- First output: the key product of S1 or S4 in this category (prompt opening, shot card, evidence table, beat table, step card...), only a short excerpt
- The easiest place to go wrong: where this example is most likely to fail and the countermeasure
```

## Writing rules

1. **Do not restate methodology.** When you want to write a general rule, check whether it is already in the methodology; if it is, cite it in section 6; if not, add it to the methodology first, then cite it.
2. **One value per number.** The numbers for the same item in sections 3, 4, 7, and 8 must agree; time-code intervals meet end to end.
3. **Keep real and generated separate.** For categories where authenticity comes first, such as documentary, promotion, e-commerce, and sports events, state clearly what generation only supplements; do not use generated faces, readings, or scenes to pass as real.
4. **The example must match the numbers in this file.** The time codes in section 10 fall within the intervals in section 4, and the specs fall within the range in section 3; prompts in the example follow the structure rules of the selected model.
5. **Plain human language.** Write for the executor in the tone of `references/responseStyle.md`, and do not write "this plan", "dimension", or "closed-loop link".
