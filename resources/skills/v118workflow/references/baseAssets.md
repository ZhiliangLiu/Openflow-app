# Base asset inventory

This stage extracts characters, scenes, and props from the confirmed script and builds a single asset inventory for the whole project; it does not generate images automatically.

## Inputs

- The confirmed script nodes included in this pass, with their episode and scene numbers.
- Existing assets in the asset master canvas, with canonical names, aliases, visual definitions, and confirmation status.
- The confirmed art style, era, aspect ratio, and any character or scene references provided by the user.

## Knowledge to load before execution

- Read "Design basis and canvas records" in [Asset design methods](knowledge/assetDesign.md), then the character, scene, or prop sections for the categories to extract.
- Read the common rules and the currently confirmed art style section in [Art style and visual rules](knowledge/visualStyles.md); when no style is selected, first propose distinct options and do not default to a particular aesthetic.
- Record the specific medium, color palette, character silhouette boundaries, scene light sources, and material expression as the "project visual conventions" of the asset canvas; do not register only the name of a style.

## Execution method

1. Per [Canvas operations](canvasOperations.md), read back the script and the asset master canvas, identify existing assets first, then add new items.
2. Scene by scene, identify the characters, locations, and props that actually appear and have their own narrative or visual function.
3. For multiple names used for the same character, unify the name and register aliases; different entities with the same name must be clearly distinguished and must not be merged on the basis of string equality alone.
4. New character descriptions include known appearance, clothing, and temperament; confirmed information such as gender follows the script, and unknown information is marked TBD.
5. Scene descriptions include space, lighting, fixed furnishings, and color tone; states of the same location such as day and night are first registered as variation requirements, and no duplicate base asset is created.
6. Prop descriptions include shape, color, material, size, or special effects; fixed furnishings and generic items are listed separately only when they independently affect the story.
7. Each record notes the episodes and scene numbers where it appears and the script source; one asset is reused across episodes, and a new script only adds associations and necessary variant requirements.
8. Appearance choices without basis are listed as design proposals pending confirmation; guesses must not be treated as established facts of the script.
9. Complete the design card from the knowledge file for each item: core recognition, presentation method, facts and proposals, scope of application; characters avoid sharing a face, scenes have a readable layout, props have readable structure and function. Write only the design here; do not start image generation.

## Writing to the asset master canvas

The default location is `画布/资产.json` in the workspace; the whole project maintains only this one asset master canvas.

- The "base asset index" node records category, name, appearance scope, and the actual asset node locations.
- Save asset description nodes grouped by character, scene, and prop; each base asset has a unique record that can be referenced persistently.
- Project visual conventions and every design decision are stored in the asset master canvas; asset references use the same convention version; script facts, user references, and pending proposals are recorded separately.
- For existing assets, update appearance relationships in place and keep confirmed visual definitions; never rebuild the same asset because a new episode arrives.
- The script canvas stores the source location of the asset inventory; each episode production canvas registers only the references for that episode and does not copy the standalone master version.
- All node locations use actual tool return values and are verified by reading back per [Canvas operations](canvasOperations.md).

The inventory contains at least:

| Canonical name/alias | Category | Visual description and basis | Episodes/scenes | Variation requirements | Confirmation status |
|---|---|---|---|---|---|
| Unique entity name | Character/scene/prop | Known features and TBD items | Actual script location | Day/night, costume changes, etc. | Pending/confirmed |

## Quality gate and confirmation

- The entire inventory comes from the confirmed scripts in this pass; do not list story text itself as an asset, and do not invent assets that never appear.
- No key characters, scenes, or story props are missing; aliases are merged, and different entities sharing a name are not merged by mistake.
- Base assets and variation requirements are clearly separated; descriptions serve subsequent visual design, and known facts are separated from proposals.
- The relevant art style knowledge has been applied; materials and presentation methods for characters, scenes, and props do not mix mutually exclusive media, and visual decisions have concrete content for confirmation.
- Episode and scene numbers and script nodes are traceable; existing assets are reused without losing confirmed definitions.
- After writing, read back the index and asset nodes, and check counts, categories, duplicates, and appearance associations.
- Show new assets, reused assets, variation requirements, and pending designs, and wait for explicit user confirmation.
- When the user makes local changes, update only the affected assets and check the affected episodes; do not rebuild the entire asset library.

After confirmation, proceed to [Asset image production](generateAssets.md); inventory confirmation is not the same as authorization to generate images or acceptance of images.

## Legacy basis

`src/routes/script/extractAssets.ts`, `src/lib/initDB.ts`, and `scriptAssetExtraction` in `src/lib/fixDB.ts`.
