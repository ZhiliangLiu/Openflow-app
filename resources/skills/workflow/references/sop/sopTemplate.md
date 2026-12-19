# SOP template

Write new or revised category SOPs according to this file. Do not read this file during production.

An SOP states only the values, judgement criteria and deviations for one category. General practice is owned by `references/methods/`; do not restate it—when a category value depends on a method, link to that method once. Aim for 30–50 lines. Hard facts that exist today stay even when they push the file longer.

## Fixed structure

```markdown
# {Subcategory name}

{One or two sentences: what this genre delivers, and the one-sentence test for whether it applies.}

## Applies / does not apply

- Applies: ...
- Does not apply: ... → relative path to the neighbouring SOP; state what does not belong here.

## Must ask before starting

1. ... — decides ...
2. ... — decides ...

At most four questions. Ask one at a time, skip what is known, and ask only questions about content, structure or production. End with the conservative defaults for specification-type values (duration, ratio, version, episode count) to use when there is no answer. If the creative direction (story, proposition, style) cannot be drawn out, offer two versions to choose from instead of deciding for the user. State that defaults can be overridden.

## What makes it work

- The core idea and the judgement criteria.
- Structure: **Beat one → Beat two → ...** in named beats, in order. One rough duration range only if it decides structure. No percentage or second-by-second tables and no fixed item quotas.
- Category-specific pitfalls that are not general production practice.

## AI-generation specifics and pitfalls

- Put the most important rule first: what goes wrong when generating this genre (identity drift, lip sync, text in frame, invented readings, real people or products that must not be generated, and similar).
- Keep every such rule that exists today and every per-model fact (prompt formats, limits, unsupported features). Keep Openflow-specific syntax, schemas and tool behaviour exactly.
- Each rule learned from a production failure states its one-line reason so it can be applied to new cases.

## Assets and reference sheets

One or two sentences: which assets need a reference sheet, what is generated, what must be real footage, and what is never generated. No quantity tables.
```

## Writing rules

1. **Do not restate methodology.** When a rule is general, leave it in `references/methods/`; link to that method once when the SOP depends on it, and write only this category's value or deviation.
2. **State goals, principles and judgement criteria.** Put the most important rules first; give every rule learned from a production failure its one-line reason. Remove general film-craft knowledge, enumerations that only illustrate a principle, false precision, repetition, hedging and cross-reference chains. Keep at most one pointer per concept.
3. **Every route is a valid relative path.** When a heading or file name changes, update every referrer in skills, crates and docs.
4. **Keep real and generated separate.** Authenticity-first categories (documentary, promotion, e-commerce, sports events) state what generation only supplements; generated faces, readings or scenes never pass as real.
5. **Plain human language.** Write for the executor in the tone of `references/responseStyle.md`; avoid "this plan", "dimension" and "closed-loop link". Do not shout with all-capital labels, critical-style warnings or repeated emphasis; state current limits as current facts and say where to recheck them.
6. **Any inline example follows the current reference style**: character references use `@{id#image}` plus a fixed look phrase, with no character names in image or video prompts.
