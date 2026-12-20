# SOP template

Write new or revised category SOPs according to this file. Do not read this file during production.

An SOP states only the values, judgement criteria and deviations for one category. General practice is owned by `references/methods/`; per-model format facts are owned by `references/methods/formatRules/`, and Openflow syntax, schemas and selectors by `protocol/*`. Do not restate any of them—when a category value depends on a method, format rule or protocol, link to the owner once. Aim for 30–50 lines. Hard facts that exist today stay even when they push the file longer.

## Fixed structure

```markdown
# {Subcategory name}

{One or two sentences: what this genre delivers, and the one-sentence test for whether it applies.}

## Applies / does not apply

- Applies: ...
- Does not apply: ... → skill-root path to the neighbouring SOP (`references/sop/<category>/<file>.md`); state what does not belong here.

## Must ask before starting

1. ... — decides ...
2. ... — decides ...

At most four questions. Ask one at a time, skip what is known, and ask only questions about content, structure or production. End with "Conservative defaults if unanswered: ..." for specification-type values (duration, ratio, version, episode count) to use when there is no answer. If the creative direction (story, proposition, style) cannot be drawn out, offer two versions to choose from instead of deciding for the user. State that defaults can be overridden.

## What makes it work

- The core idea and the judgement criteria.
- Structure: **Beat one → Beat two → ...** in named beats, in order. One rough duration range only if it decides structure. No percentage or second-by-second tables and no fixed item quotas.
- Category-specific pitfalls that are not general production practice.

## AI-generation specifics and pitfalls

- Put the most important rule first: what goes wrong when generating this genre (identity drift, lip sync, text in frame, invented readings, real people or products that must not be generated, and similar).
- Do not restate per-model facts (prompt formats, limits, unsupported features) or Openflow syntax, schemas and tool behavior: per-model facts belong in `references/methods/formatRules/`, and Openflow syntax and schemas belong in `protocol/*`. Record only category-specific values, deviations, and AI-generation pitfalls, linking to owners with exact `references/...` paths or owning skill names.
- Each rule learned from a production failure states its one-line reason so it can be applied to new cases. Place the category's `Pitfalls:` bullet at the end of this section and keep live-shooting-only notes out of it.

## Assets and reference sheets

One or two sentences: which assets need a reference sheet, what is generated, what must be real footage, and what is never generated. No quantity tables.
```

## Writing rules

1. **Do not restate methodology.** When a rule is general, leave it in `references/methods/`; link to that method once when the SOP depends on it, and write only this category's value or deviation.
2. **State goals, principles and judgement criteria.** Put the most important rules first; give every rule learned from a production failure its one-line reason. Remove general film-craft knowledge, enumerations that only illustrate a principle, false precision, repetition, hedging and cross-reference chains. Keep at most one pointer per concept.
3. **Every intra-workflow route uses its exact skill-root path.** Use `references/methods/...`, `references/globalStyle.md`, `references/sopRouting.md`, or `references/sop/<category>/<file>.md`; never use parent-relative paths or a bare file name. Cross-skill pointers name the owning skill. When a heading or file name changes, update every referrer in skills, crates and docs.
4. **Keep real and generated separate.** Authenticity-first categories (documentary, promotion, e-commerce, sports events) state what generation only supplements; generated faces, readings or scenes never pass as real.
5. **Plain human language.** Write for the executor in the tone of `references/responseStyle.md`; avoid "this plan", "dimension" and similar jargon. Do not shout with all-capital labels, critical-style warnings or repeated emphasis; state current limits as current facts and say where to recheck them (the active model schema or Inspector UI for model limits).
6. **Any inline example follows the current reference style**: character references use `@{id#image}` plus a fixed look phrase, with no character names in image or video prompts.
