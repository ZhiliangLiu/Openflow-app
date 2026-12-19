# AGENTS.md — Built-in skills under `resources/skills/`

Applies to every skill here and its `references/`. The root `AGENTS.md` applies too. These skills ship in the app and are read by
the in-app agent. Project and user skills can shadow a creative skill; `protocol/*` skills are built in and read-only.

## What a skill is and how it is loaded

A skill is a folder with a `SKILL.md` and optional `references/*.md`. Every skill body and registered reference is embedded at
build time by `include_str!` in [`crates/app/src/builtin_assets.rs`](../../crates/app/src/builtin_assets.rs), so an edit reaches
the app only after a rebuild.

The system prompt carries only the catalog entry: `name`, `display_name`, `description` and `location`
([`crates/agent/src/context.rs:2087`](../../crates/agent/src/context.rs)). The body loads on demand through `read_skill`
([`crates/app/src/adapters/skill_tools.rs:26`](../../crates/app/src/adapters/skill_tools.rs)), which accepts up to eight
names, or one name with one relative `reference` path owned by that skill. A built-in reference resolves only when it is
listed in `BUILTIN_SKILL_REFERENCES` ([`builtin_assets.rs:397`](../../crates/app/src/builtin_assets.rs)); links do not
discover files. Prompt-help injects the full `image-prompting` or `video-prompting` body into every context pack
([`crates/app/src/prompt_help.rs:2213`](../../crates/app/src/prompt_help.rs)).

Consequences:

- The description is the only text the model sees before choosing the skill. Say what the skill does and when to use it,
  including trigger phrases users actually type.
- Keep `name`, `displayName`/`display_name`, `description` and headings stable when code, tests or other skills link to them;
  grep before renaming. Built-in catalog metadata lives in `BUILTIN_SKILLS` and tests assert it in `builtin_assets.rs`;
  update it there, not only in front matter.
- Register a new `references/` file in `BUILTIN_SKILL_REFERENCES`. Cross-skill pointers name the owning skill and its relative
  reference; a path passed under another skill resolves nothing.
- The body loads on demand: put the overview and pointers first, details in references one level deep, and never assume a
  reference is already in context.

## What to write and what to leave out

Assume the model is smart and already knows general writing, craft, cinematography and tool use. Add only context it cannot
get elsewhere: Openflow facts, product rules, owner pointers and judgement this product has learned. Challenge every paragraph
with "does the model need this?" and delete what it would do anyway.

Aim for the smallest set of high-signal tokens that fully specifies the behaviour; minimal is not short. Write at the right
altitude: neither brittle if-else steps nor vague advice that assumes shared context. Match freedom to fragility: give exact
steps, order and format only where an error is costly or syntax is strict; elsewhere give goals and criteria. Offer one
default, not a menu.

Do not list every edge case; use one representative example that shows the expected shape, because examples are copied
closely. Do not restate a rule another file owns.

## Hard facts vs judgement

The in-app agent may run on a weaker, user-configured model (for example a small DeepSeek or Qwen model), not only a frontier
model. "Trust the model" applies to craft and judgement. Product facts still need plain statements: Openflow syntax, file
schemas, tool behaviour, per-model formats, limits, fixed sentences and required labels. Leave craft principles as goals and
criteria.

Rules learned from production failures stay, each with its one-line reason. Examples: no character names or literal nicknames
in image/video prompts (text encoders draw the name or its literal meaning); no metaphors or idioms (generators render them
literally); the per-clip first-frame versus tail-frame decision tree (a fixed frame 0 cannot invent an absent or blurred
face); one identity source per face (competing descriptions average the face away); verify images with `view_reference` (a
filename or metadata never proves what a picture shows). A rule without its reason is easy to drop or over-apply.

## Structure and length

Overview first, then the most important rules: adherence drops as instruction count grows and earlier instructions carry more
weight. Prefer short paragraphs and a compact table to prose walls. Split a long skill; focused guidance with two or three
references beats one comprehensive document. Avoid near-duplicate wording: similar-but-different text distracts the model and
causes context rot. Use checklists for a real pre-delivery gate, not as a wrapper around every sentence. Keep the language
each file already uses; do not translate a file as a side effect of an edit.

## Wording

Explain why a rule exists so the model can apply it to cases the rule did not anticipate. Say what to do rather than only what
not to do, because a negative names the concept to avoid. Do not shout: no ALL-CAPS, `CRITICAL`, `MUST` chains or repeated
emphasis; modern models over-apply shouted rules. Use one term for one thing and match names used by the code and UI. State
current limits as current facts and say where to recheck them (model schema, platform UI), not as timeless claims.

## Ownership and cross-references

Each concept has one owning file. Craft skills own craft principles. `workflow/references/methods` own workflow steps, stages
and starting values. `formatRules/` owns per-model facts: format, order, limits and fixed sentences. `protocol/*` owns syntax,
schemas and selectors. Other files point to the owner with a skill name and relative reference instead of copying it; a
pointer is conditional, not a prerequisite. An SOP adds only its category's values and deviations and links to the method.
When ownership moves, move the content, update the owner, then delete the old copy.

## Change checklist

- [ ] Read the changed skill, its references, its registration in `builtin_assets.rs` and the skills that link to it.
- [ ] Every rule is needed, true now and at the right altitude; no duplicate of another owner; no time-bound wording or document history.
- [ ] Names, front matter, headings and catalog entries are unchanged or updated everywhere, including tests; new `references/` files
      have a `builtin_reference!` entry.
- [ ] The description still says what the skill does and when to use it.
- [ ] Run the regression check in [`docs/skill-evals/README.md`](../../docs/skill-evals/README.md): 3–5 realistic requests on the
      weakest supported model before and after; compare outputs, fix regressions, judge model-written skills by outcomes.
- [ ] Update `docs/user-guide/` (en and zh-CN) when the change alters a user-facing skill name, behavior or flow.

## Sources

- Anthropic, "Skill authoring best practices": https://platform.claude.com/docs/en/agents-and-tools/agent-skills/best-practices
- Anthropic, "Effective context engineering for AI agents": https://anthropic.com/engineering/effective-context-engineering-for-ai-agents
- SkillsBench, arXiv:2602.12670: https://arxiv.org/abs/2602.12670
- IFScale, "How Many Instructions Can LLMs Follow at Once?", arXiv:2507.11538: https://arxiv.org/abs/2507.11538
- Chroma, "Context rot": https://research.trychroma.com/context-rot
- Anthropic and OpenAI prompting guides for current models
