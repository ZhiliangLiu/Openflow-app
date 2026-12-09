# Legacy sources and current migration

The source is fixed as [Openflow-app v1.1.8](https://github.com/ZhiliangLiu/Openflow-app/tree/cd3e7c4e83963bea255be2e621eb78d2cd1c2188), with the checked tag dereferencing to commit `cd3e7c4e83963bea255be2e621eb78d2cd1c2188`. The paths below are all relative to this commit; later versions are not cited as if they were the legacy flow. Executing a task does not require fetching these sources online every time; this skill already distills the methods needed.

## Sub-flow sources

| Reference in this skill | v1.1.8 source file |
| --- | --- |
| projectSetup | `data/skills/script_agent_decision.md`; `src/routes/project/addProject.ts` |
| sourceEvents | `src/routes/novel/event/generateEvents.ts`; `src/utils/cleanNovel.ts`; the chapter event prompts in `src/lib/initDB.ts` |
| storySkeleton | `data/skills/script_execution_skeleton.md`; `data/skills/script_agent_supervision.md` |
| adaptationStrategy | `data/skills/script_execution_adaptation.md`; `data/skills/script_agent_supervision.md` |
| episodeScript | `data/skills/script_execution_script.md`; `src/agents/scriptAgent/index.ts` |
| baseAssets | `src/routes/script/extractAssets.ts`; the asset extraction prompts in `src/lib/initDB.ts`, `src/lib/fixDB.ts` |
| generateAssets | `src/routes/assetsGenerate/polishAssetsPrompt.ts`, `generateAssets.ts`; `data/skills/art_skills/{style}/art_prompt/art_character.md`, `art_scene.md`, `art_prop.md`; `data/skills/production_execution_generate_assets.md`; `src/routes/production/assets/batchGenerateAssetsImage.ts` |
| directorPlan | `data/skills/production_execution_director_plan.md` |
| deriveAssets | `data/skills/production_execution_derive_assets.md` |
| storyboardTable | `data/skills/production_execution_storyboard_table.md`; `data/skills/production_agent_supervision.md` |
| storyboardPanel | `data/skills/production_execution_storyboard_panel.md`; `data/skills/production_skills/storyboard_prompt_techniques.md` |
| storyboardImages | `data/skills/production_execution_storyboard_gen.md`; `src/routes/production/storyboard/batchGenerateImage.ts` |
| videoProduction | `src/routes/production/workbench/generateVideoPrompt.ts`, `generateVideo.ts`, `batchGenerateVideo.ts`, `selectVideo.ts`; the model/mode prompts under `data/modelPrompt/video/` |

Legacy screenwriting decision entry point: `data/skills/script_agent_decision.md`. Legacy production decision entry point: `data/skills/production_agent_decision.md`. The real legacy runtime implementation: `src/agents/scriptAgent/`, `src/agents/productionAgent/`.

## Stage output contract comparison

Consistency is judged by the same confirmed inputs, scope, storyboards and actually supported modes; what is checked is output structure, content fidelity, quantity, mapping and usable status. Generative models make creative choices, and even the legacy execution skills state that storyboards do not pursue a unique solution; there is no guarantee that a regenerated script, prompt or media will be identical word for word or frame for frame.

| Stage | Valid output in v1.1.8 | Contract the current canvas must preserve |
| --- | --- | --- |
| Chapter events | One seven-field summary per chapter, stored in the corresponding `o_novel.event` | Script canvas, one row per chapter: chapter, characters, core event, mainline relationship, density, seconds, emotion tags; details are attached separately and must not change the number of summary rows |
| Story skeleton | Story core, character arc, three acts, N-episode allocation and cuts | Exactly N episodes in the overview, each episode traceable to sources and trade-offs; chapter count does not equal episode count |
| Adaptation strategy | Principles, trade-offs and world-building presentation based on events and skeleton | Standalone strategy text that can constrain subsequent episode writing; do not replace it with a title or summary |
| Per-episode script | One complete `scriptItem` at a time, updating the formal script by project and episode name | One complete body per episode, with continuous source, scope and previous-episode state; revisions update in place and do not become a new episode |
| Base assets | Character/scene/prop entities linked to the episodes they appear in; polished prompts generated separately | Unique entities in the asset canvas, name/aliases, category, description, appearance episodes/scenes, real node references; the list must not masquerade as images |
| Director plan | Six-column scene breakdown table, per-scene notes, necessary transition table | Scene coverage, line count/word count, 0–10 emotion and tone complete; do not split shots in advance |
| Derivatives and images | Parent-child records, change descriptions, and independently generated results | Each variant has a real parent asset, requirement basis and status; only adopted images are formal image references, partial/skipped handled per the derivative handoff rules |
| Storyboard table | Scene → segment → shot, segment-level references, seven columns per shot, segment ≤ 15 seconds | Original events and lines complete and in the right order, numeric duration per shot, segment duration totals and actual references; default 4 characters/second plus pauses and margin, other performance calibers explicitly confirmed |
| Plain-text multi-reference panel | One storyboard record per segment, independent track; description contains all sub-shots, no storyboard image by default | One video unit per segment, completely preserving the original shot numbers, sub-shot text, lines/sound effects and segment duration; still has real asset references, not equal to pure text-to-video without references |
| First-frame panel and image generation | One record per shot, independent track, generate a first-frame image per shot | One video unit and one first frame per shot; original shot numbers and single-shot durations unchanged. Append a last frame only when the actually selected mode requires it |
| Video prompts/generation/adoption | Generate prompts and candidate videos by track, then bind the adopted videoId to the track | One execution prompt per unit; candidate count and adopted count kept separate; each completed unit explicitly adopts one version, recording original shot/segment attribution and the real file |

Quantity accounting for the two routes: the confirmed storyboard has segment A (shot 1 = 4 seconds, shot 2 = 5 seconds, shot 3 = 3 seconds, 12 seconds total) and segment B (shot 4 = 6 seconds, shot 5 = 4 seconds, 10 seconds total), and the model supports these durations, with one generation per unit the first time:

| Output | Plain-text multi-reference | First frame |
| --- | --- | --- |
| Production units/independent tracks | 2, preserving shots 1–3 and shots 4–5 respectively | 5, preserving shots 1 through 5 respectively |
| Default storyboard images | 0 | 5 first frames |
| Video prompts | 2 | 5 |
| First batch of candidates/final one version selected per unit | 2 / 2 | 5 / 5 |
| Planned total duration | 12+10=22 seconds | 4+5+3+6+4=22 seconds |

Retries add candidates and must not change production unit attribution; when the model does not support a duration, reconfirm the plan first, and do not delete shots or silently change durations to make the table numbers work. Partial production must list the gaps separately; do not count a usable subset as completion of the whole film or the whole episode.

Actual evidence chain: `production_execution_storyboard_panel.md:56–75,103–130` defines the write unit → `add_flowData_storyboard` in `src/agents/productionAgent/tools.ts` sends `addStoryboard` → the tag-packaged frontend `data/web/index.html` converts the fields and calls `src/routes/production/storyboard/batchAddStoryboardInfo.ts` → group by track, sum duration and associate `o_videoTrack` → `workbench/getGenerateData.ts` supplies the workbench by track → `generateVideoPrompt.ts` / `batchGeneratePrompt.ts` generate prompts by track → `generateVideo.ts` / `batchGenerateVideo.ts` create candidates for the track → `selectVideo.ts` records adoption separately.

Legacy runtime defects cannot be treated as equivalent output requirements: the panel agent still appends XML instructions, but the packaged frontend does not handle `storyboardItem` in the XML callback, and the effective write chain is the structured tool above; the legacy video interface clamps durations into the model range, and the generation status also has a "generated successfully/completed" inconsistency. Currently you must actually write and read back, confirm incompatible parameters first, and distinguish generation from adoption. Legacy behaviors such as initiating a derivative without a parent image, or filtering out references instead of falling back to the parent when an image is missing, are also not inherited.

Therefore "the core output contracts are consistent" does not mean the operating behavior is exactly the same: this skill also explicitly adds three types of canvas archiving, per-stage confirmation, parent image/reference integrity and media acceptance, and retains the content method adjustments listed at the end of the document. To report strict reproduction, you must also list these migration differences and the steps not actually run.

## How the knowledge previously relied on is merged

The legacy version did not rely on execution steps alone. The knowledge groups below have been converted into in-package references, and stage files require reading them before actual creation; the source directory is used only for tracing, and execution does not require installing the old skill separately.

| In-package knowledge | Substance | Legacy knowledge source |
| --- | --- | --- |
| [scriptCraft](knowledge/scriptCraft.md) | Characters and conflict, three acts/episodes, emotional/informational/plot density, expectation and reversal, adaptation trade-offs, performable script and review | Knowledge body of `script_execution_skeleton.md`, `script_execution_adaptation.md`, `script_execution_script.md`, `script_agent_supervision.md` |
| [narrativeGenres](knowledge/narrativeGenres.md) | Beats, information release, performance, shot size/camera movement, sound and applicable boundaries of 12 narrative genres | `data/skills/story_skills/{genre}/driector_skills/director_planning_narrative.md`, `director_storyboard_table_narrative.md`, 12 × 2 files |
| [visualStyles](knowledge/visualStyles.md) | Form, color scheme, lighting, material, composition, emotional expression and video presentation of 11 visual styles | Each `data/skills/art_skills/{style}/prefix.md`, 3 visual technique files in `driector_skills/`, `art_prompt/art_storyboard_video.md` |
| [assetDesign](knowledge/assetDesign.md) | Structured design and prompts for characters/scenes/props, reference identity preservation, base/derivative differences and acceptance | `art_prompt/art_character.md`, `art_scene.md`, `art_prop.md` and their respective `_derivative.md` for 11 styles, combined with the corresponding prefix |
| [shotCraft](knowledge/shotCraft.md) | Narrative shot grammar, spatial/axis/action continuity, shot splitting and merging, dialogue timing, transitions and concrete review | `data/skills/production_skills/storyboard_table_techniques.md`, director/table/panel execution skills and `production_agent_supervision.md` |
| [imagePromptCraft](knowledge/imagePromptCraft.md) | Shot-size vocabulary, first-frame semantics, blocking/orientation/reflective surfaces, reference binding, Seedream and Nanobanana prompt templates | `data/skills/production_skills/storyboard_prompt_techniques.md`, `production_execution_storyboard_panel.md`, combined with the selected visual technique |
| [videoPromptCraft](knowledge/videoPromptCraft.md) | Motion/camera/sound/reference structure and model templates for first-frame, first-last-frame and multi-reference modes | The four documents under `data/modelPrompt/video/`: generic first-last frame, generic multi-reference, Wan 2.6, Seedance 2, combined with the selected style's `art_storyboard_video.md` |

The actual loading chain has also been checked:

1. `src/agents/scriptAgent/index.ts` reads the screenwriting execution skill separately; the knowledge is in the body of the execution document, not just stage tool descriptions.
2. `createArtSkills` in `src/agents/productionAgent/index.ts` scans the visual and narrative `driector_skills` directories according to the project's `artStyle` and `directorManual`; `useProductionSkills` also adds the generic `production_skills` to the storyboard table and panel stages.
3. `src/routes/assetsGenerate/polishAssetsPrompt.ts` selects the base/derivative manual by character/scene/prop and whether there is a parent asset; `src/utils/getArtPrompt.ts` concatenates the style `prefix.md` with that manual.
4. The single and batch video prompt routes select the model/mode template first, then inject `getArtPrompt(artStyle, "art_skills", "art_storyboard_video")`, so video prompts must also inherit the art style, not just list lines and durations.

The 12 genre source directories are `Comedy_humor`, `Coming_of_age`, `Family_warmth`, `Historical_epic`, `Horror_supernatural`, `Hot_blooded_action`, `Mystery_thriller`, `Psychological_drama`, `Scifi_post_apocalypse`, `Sweet_romance_novel`, `Urban_workplace_drama`, `Xianxia_fantasy`.

The 11 art source directories are `2D_90s_japanese_anime`, `2D_chinese_guofeng`, `2D_flat_design`, `2D_mature_urban_romance`, `3D_anime_render`, `3D_chinese_traditional`, `3D_clay_stopmotion`, `3D_guofeng_cyber`, `realpeople_ancient_chinese`, `realpeople_modern_city`, `realpeople_urban_modern`. Each style was checked for the prefix, 7 art_prompt files and 3 director visual technique files, 121 files in total; they are merged according to common methods and style special cases, and each production round is not required to read all 121 originals in full.

## Retained and adjusted

- **Retain stage responsibilities.** Chapter events → story skeleton (including episode outline) → adaptation strategy → per-episode script; production is director plan → derivative analysis → optional image generation → storyboard table → storyboard placement → conditional image generation, finally connecting to the video workbench.
- **Per-stage confirmation is a requirement of this migration.** The legacy version only automatically supervised some stages, and the script could be generated continuously without notice. Here it is unified as results written to the canvas, read-back check, user confirmation; inputs and batches the user has already confirmed are not confirmed again.
- **The unified canvas is a new storage mapping.** The legacy planData, SQLite, script text XML and structured storyboard panel writes are changed to script/asset/per-episode production canvases. The storyboard panel XML is only a conflict residue, and it is not claimed that it can reliably persist to the database on its own; the legacy invocation protocol is not retained, nor does the current environment require a subagent with the same name to exist.
- **Resolve legacy conflicts by execution responsibility.** The director only does planning such as scene breakdown; derivative analysis reads the script and assets, and does not hard-depend on the "derivative pre-planning" that has been removed from the director execution skill. The storyboard is based on the new execution skill's "scene → segment → seven-column table", and the leftover "group" in the panel maps to a segment; do not additionally fabricate an independent orientation column.
- **Real references first.** The legacy production chain does not handle missing base assets; this skill has an independent base asset step that can return to the asset canvas to fill in and confirm, does not fabricate asset IDs, and does not secretly build another asset library within an episode.
- **Retain v1.1.8's 15-second segment planning caliber and default time estimates.** By default, follow the execution layer's 4 characters/second, and the review layer's pauses and head/tail margins; the general technique's 3/2 characters/second is an option for confirmed performance, and does not silently change shot length and segment count. At the same time, obey the actual model's shorter upper limit, and reconfirm when incompatible or when the caliber changes. Values such as speech rate are estimates only, not promises of runtime capability.
- **Content before commercial templates.** Old commercial short-drama preferences such as vertical-only, fixed payment rhythm and "golden finger" density are not forcibly applied; retain the genre, aspect ratio, story and adaptation boundaries the user has confirmed. Do not arbitrarily change original on-screen text into newly added voiceover; necessary transition proposals are confirmed first.
- **Retain the knowledge, remove ineffective execution control.** The old documents' instructions such as "must not load skills / must not read again" conflict with the actually injected technique library and the current staged reading mechanism, and these runtime restrictions are not inherited. Knowledge such as orientation and visual axis in shot techniques maps into the image description and camera movement of the seven-column table; do not delete the professional content along with the old columns.
- **Interpret rhythm by genre.** Fast-paced single-thread and commercial beats are retained as methods for applicable projects; the dual-thread/fragmented structure of youth, the ensemble of epic, the everyday of family, and the poetic blank space of xianxia are also retained. The numbers are legacy empirical calibers and do not replace actual dialogue, action durations and the rhythm the user has confirmed.
- **Distinguish design knowledge and automatic extraction scope by stage.** Weather/angle/damage in the scene manual and the prop derivative method can still be used for designs the user explicitly requests; the default production SOP only automatically extracts overall character changes and scene time-of-day changes, and does not thereby erase other existing design knowledge.
- **Separate the common asset template from style differences.** The character four-view sheet is the unified identification material scheme of this skill; the old `3D_guofeng_cyber/art_character.md` is actually a facial super close-up template, and it is not claimed that every old style already has the same four-view sheet. Character skin tone/height and modern/ancient elements follow the user-confirmed identity and world setting, and must not be overridden by an example in some prefix.
- **Retain the Guofeng Cyber four-direction scene material.** This style's `art_prompt/art_scene.md:95–117,150–151` and `art_scene_derivative.md:124–129,173–174` require a 2×2 design around the same center point with front/right/back/left, applicable to both base and derivative; the other 10 styles use a single scene image. The actual aspect ratio follows the current model, and derivatives inherit the parent image's viewpoint height; do not let the old derivative document's fixed 1.6 meters override a high-altitude parent image; the four cells are only used for asset material, not as a storyboard layout.
- **Prompt templates are not tool protocols.** Image English JSON and legacy video reference markers are historical content templates, converted into current node prompts and real media references; do not treat template fields as node configuration, and do not treat the old image count, video duration or assumptions such as "does not support a certain action" as current model facts.
- **The model is determined by real capabilities.** The legacy video prompts have model binding, Wan, Seedance, generic first-last frame and multi-reference branches, and are not forced to Seedance; do not apply the default model of other current workflows.
- **Do not fabricate final-film capability.** The old README mentions splice export, but the verified production routes are not enough to prove there is a corresponding generic interface; currently only compose through actually available tools, or honestly deliver ordered segments and a list.

## Sources of the current execution contract

The following are the migration basis of the current repository when this skill was created, **not v1.1.8 files**; execution is still governed by the real-time tool schema:

- `packages/tools/canvas/src/runtime.ts`: canvas, node and connection tool parameters.
- `apps/web/src/pages/workspace/panels/canvas/useCanvasTools.ts`, `canvasHost.vue`, `components/canvasMenu.vue`: this round's context, canvas switching and file tree operation coordination.
- `packages/tools/workspace/src/index.ts`: built-in workspace file tool scope.
- `packages/nodes/videoGenerationNode/src/index.vue`: query the current model capabilities via the node's `getConfig`.
- `packages/nodes/textNode/src/index.vue`, `imageNode/src/index.vue`, `imageGenerationNode/src/index.vue`, `videoGenerationNode/src/index.vue`: node public functions and outputs.
- `apps/server/src/agent/assets.ts`, `apps/server/src/utils/assets/index.ts`: global asset import and workspace paths.
- `apps/server/src/agent/skills/index.ts`, `apps/server/src/utils/skills/files.ts`: skill reading, creation and editing contract.

The skill keeps the current directory and frontmatter name `v118workflow`, and all knowledge is located in that package's `references/knowledge/`, without depending on another installed old-version skill package.
