# Semantic Library and Entities

Openflow keeps characters, locations, props, visual styles, and voices consistent across scripts and shots by storing them as typed **semantic entities** under `entities/*.xml`. This chapter covers the `Library` tab, entity structure, Inspector editing, broken-link relinking, and the `@{...}` Semantic Reference Language.

## The Semantic Library Tab

Open the `Library` tab in the Workspace left panel (or run `Open library` from the Command Palette) to browse the project's global semantic objects: entities and documents. Generation nodes belong to a canvas scope and are created from a canvas or an entity, never from the Library.

![Semantic Library Tab](../assets/screenshots/en/semantic-library.png)

### Entity Kinds and Indexed Objects

Every entity belongs to one of six **Entity Kinds**:

| Entity Kind | Library Filter | Inspector Category | Typical Use |
| :--- | :--- | :--- | :--- |
| Character | `Characters` | `Character` | Recurring people or creatures with appearance, outfit variants, and reference portraits/turnarounds |
| Location | `Locations` | `Location` | Environments, interiors, and exteriors with spatial layout and establishing shots |
| Prop | `Props` | `Prop` | Story-critical objects with scale, material, and multi-angle reference sheets |
| Style | `Styles` | `Style` | Project-wide art direction: a short style cue with a style image, and an art bible with the full guidelines |
| Voice | `Voices` | `Voice` | Speaker timbre, pacing, delivery notes, and voice reference audio clips |
| Other | `Other entities` | `Object` | Any custom recurring concept that does not fit the five primary kinds |

In addition to entities, the `Library` tab indexes documents (`Docs`) so you can filter (`All`, `Characters`, `Locations`, `Props`, `Styles`, `Voices`, `Other entities`, `Docs`). Dragging an entity onto an empty canvas creates a generation node bound to it; generation nodes are not listed in the Library and are created on a canvas or from an entity, and dragging a document or another category shows an invalid-drop notice. See [Canvas and Generation](04-canvas-and-generation.md).

### Creating Entities and Batch Image Import

- **Create manually**: Click `New entity` (or run `New entity…` from the Command Palette), enter an `Entity name`, choose an entity kind, and optionally drop an image or press `Space` to pick one (`Drop an image, or press Space to choose one`), then click `Create`.
- **Import images in batch**: Click `Import image` in the library toolbar (or choose `New ▸ Import image`), or drop multiple image files, to queue them (`N images to import`). Openflow derives IDs from filenames, automatically suffixes any colliding ID (`ID conflict, suffixed`), tracks per-file status (`Ready`, `Importing`, `Created`, `Failed`), and provides a `Retry` button for failed items and shows each failed item's error detail beneath its row.

### Searching and Filtering

Type in `Search by name or alias` to match against display names, entity IDs, aliases, and Pinyin/fuzzy queries. Use the category dropdown to switch between `All`, `Characters`, `Locations`, `Props`, `Styles`, `Voices`, `Other entities`, and `Docs`. Library search, counts, filters, and empty states cover only these global objects and never include canvas nodes. Click `Clear filters` to reset the category filter or search term. Selecting one or more cards displays a check badge on each selected card and a footer with the selected name or count and a `Deselect` link.

### Permanently Deleting from the Library

Entities can be removed from the project directly from the `Library` tab:

- Right-click a library card, or click the `More actions` (`...`) button that appears when the card is hovered, focused, or selected.
- Choose `Delete from library…`. Openflow loads the delete impact and opens a confirmation dialog that names the object and states how many references point to it (those references will become broken).
- Click `Delete` to permanently delete the symbol file (a generation node is moved to trash together with its results) and remove its canvas layout entries, or click `Cancel` to make no changes.
- After deletion, the confirmation Toast offers `Undo` to restore the symbol, its results and its canvas layout entries.

## Aliases, Variants, and Media Bindings

Select any entity in `Library` or on a canvas to open it in the right-panel `Inspector` (or run `Open inspector` from the Command Palette).

![Semantic Entity Inspector](../assets/screenshots/en/semantic-inspector.png)

The Inspector keeps creative content first. The sticky header starts with `Back` and `Forward` history buttons and holds the editable `Name`, the entity category tag, `Locate on Canvas`, and `Send to Assistant`. For a generation node, the header metadata also shows its scope (`Canvas: <name>` or `Scratch: <session>`), and references in the node resolve in that scope so jumping to a dependency stays in the same canvas. Below it, the selected variant's `Media` gallery and `Description` come before the collapsed **Identity & Advanced** section, which holds the ID, aliases, reference count, diagnostics, and the hold-to-delete action. Use `Cmd/Ctrl+[` and `Cmd/Ctrl+]` or the header buttons to move between recently inspected objects; deleted objects are skipped and history is kept in memory for the current project.

- **`Locate on Canvas`** switches the center panel to the canvas when needed, pans smoothly to the card for the selected entity or variant, selects and raises it, and focuses the canvas. Inspecting a variant locates its reference-rail card. When the object is not on the active canvas, Openflow shows a brief message instead of changing the view.
- **`Send to Assistant`** inserts the selected object into the AI Assistant composer as a context reference.

Click `Copy ID` beside the entity ID to copy it to the clipboard.

### Aliases

Aliases make entities easy to find in search and `@` autocomplete without changing their stable IDs (`Aliases help search and never change references.`). They live in the collapsed **Identity & Advanced** section.

- Each object supports up to **8 aliases**.
- Each alias must be **1 to 64 characters** with no control characters and cannot duplicate an existing alias on the same object.
- Search and `@` mention pickers support fuzzy matching and Pinyin matching across names and aliases.

### Variants

Entities support multiple **variants** so a single character or location can carry different costumes, ages, weather states, or damage states without creating duplicate entities:

- Every entity has a **base variant** (`default`) that stays first and cannot be deleted (`The base variant stays first and cannot be deleted.`).
- Additional variants have their own `Variant name`, variant ID, `Description`, and media list. A `Variants` section sits directly under the header: its wrapping pill strip lists every variant, the current variant ID sits beside the `Variants` label, and the `Add variant` button stays at the end of the strip. `Delete variant` is inside **Identity & Advanced**.
- Click `Add variant` at the end of the variant strip to open the dialog. The dialog shows `Suggestions` tailored to the entity kind (for example `Casual`, `Battle-worn`, `Formal`, and `Young` for characters; `Day`, `Night`, `Rainy`, and `Ruined` for locations; `Intact`, `Damaged`, and `Close-up` for props). Click a suggestion or enter a `Variant name`, then press `Enter` or click `Add variant`.
- When the current variant has a description, `Copy description from current variant` is checked by default so the new variant starts with that description as escaped `<desc>` text; clear it to create an empty `<desc />` instead.
- Openflow adds the variant before `</entity>` with a unique ID and selects it after saving. The dialog stays open with an error when the name is empty, already used, or contains control characters, so you can correct it and retry.
- References can target either the entity as a whole (`@{lin}`) or a specific variant (`@{lin/raincoat}`).

#### English visual anchor

Characters, locations, props, and styles show an `English visual anchor (optional)` field below `Description`. Enter 8–20 English words that name the visible features to keep the same in every shot, such as `a woman with a low black ponytail and a grey wool coat`. Openflow stores the text in the selected variant:

```xml
<variant id="default" name="Default">
  <desc>低马尾，灰色羊毛大衣</desc>
  <anchor lang="en">a woman with a low black ponytail and a grey wool coat</anchor>
</variant>
```

- Video models with an English prompt body, such as MiniMax H3 and Gemini Omni, receive the anchor verbatim wherever the prompt references the entity or variant (`@{lin}` or `@{lin/raincoat}`). Reference images are still attached as usual.
- Without an anchor, these models receive the description instead. If that puts non-English text into an English prompt, Openflow [reports it before generating](#prompt-rules-of-the-selected-video-model). Other video models, and image models, always use the description.
- Each variant has its own anchor. Clear the field to remove it.

#### Style cue and art bible

A style entity keeps its art direction in two variants, so image prompts stay short while the full guidelines remain available:

| Variant | Holds | Used for |
| :--- | :--- | :--- |
| Base variant (`default`) | One sentence of at most about 40 Chinese characters (or an equally short English cue), plus the approved style image | Asset and scene prompts: `@{film-style}` adds this sentence and the style image |
| `Art bible` (`bible`) | The full guidelines, one line per axis, without media | Sign-off, finding out why a picture drifts, and generating the style image with `@{film-style/bible#desc}` |

- The art bible has four required lines: medium and realism, palette, material and texture, and lighting contrast. Add a shape and line entry for animation, comics, and other non-realistic projects, and optionally one line that states the look to keep. Leave light direction, time of day, and weather to locations and shots.
- In the short cue, name an identifiable medium with one or two visible traits, such as `live-action film look, muted teal-gray palette, fine grain`. Words that only praise, such as `premium` or `cinematic`, do not tell the model what to draw.
- When the base variant of an existing style holds more than 80 characters, click `Split into short cue & bible` in the Inspector. Read both descriptions afterwards and adjust the short cue if a trait is missing.

#### Location and prop names

- Give a location a neutral spatial name such as `East wing bedroom` and add `Lin Xiao's bedroom` as an alias, so search and `@` completion still find it.
- Describe a location as it looks after everyone has left: layout, fixed structures, materials, wear, and where windows and lamps sit. Turn story actions into the traces they leave, such as ink stains on the desk.
- Start a prop description with the kind of object, such as `Brass pocket watch`, and leave the owner's name out of the prop's name and description.

A character name in this text can make an image model draw a person in an empty room. [Prompt Reference Compilation](04-canvas-and-generation.md#prompt-reference-compilation-and-pending-upstream-slots) explains which names reach the model, and [`check_creative_document`](06-ai-assistant-skills-and-templates.md#script-storyboard-prompt-and-entity-checks) finds leftover names in entity files.

### Cover, Primary, and Ordered Media Bindings

Each variant holds an ordered list of bound media files (such as portraits, turnaround sheets, establishing shots, or voice clips):

- The first media item in a variant is its primary image. In the `default` variant it is marked `Cover`; in other variants it is marked `Primary`. References that resolve `#image` without naming a specific media item use it.
- Library entity cards use the `default` variant's first media as their thumbnail. When the `default` variant has no media, the card falls back to the first media item from any other variant of the entity.
- Single-click a media thumbnail to open a preview showing the image at its natural size, scaled down only when it exceeds the window; `Cmd/Ctrl`-click or `Shift`-click selects items for ordering without opening the preview.
- Click `Add image` in the `Media` section and choose one or more `PNG`, `JPEG`, `WebP`, `AVIF`, or `GIF` files. Openflow copies them into `media/imports/` and binds them to the selected variant in one undoable edit; the first image becomes the cover in the `default` variant (or the primary image in other variants) when the variant had no media. If any selected file uses another format, the whole selection is rejected with an error that names the file.
- Select one or more items in the `Media` section to open `Media actions`: `Set as cover` (in the `default` variant) or `Set as primary` (in other variants), `Move up`, `Move down`, `Delete`, `Replace`, `Copy path`, or `Deselect`.
- Non-primary media cards show a one-click `Set as cover` (in the `default` variant) or `Set as primary` (in other variants) button; the same action is also available in each card's `...` menu and in the multi-select bar.
- Each media card's `...` menu also offers `Rename`, `Copy reference`, and `Delete`. You can also double-click a media card's name to rename it inline: press `Enter` or click elsewhere to save, or press `Esc` to cancel. `Rename` changes only the display name; the media ID and all existing references remain intact, and an empty name reverts without saving.
- `Copy reference` copies the canonical `@{entity/variant/media}` address used by `@` mentions and prompts to the clipboard.
- Delete a media entry from the trash button on its card, from `Delete` in its `...` menu, or from `Delete` in the multi-select bar to remove several entries at once. Openflow removes the matching `<media>` entry from the entity XML. If the underlying file is no longer referenced anywhere in the project (including other variants, other entities, the manifest cover, generation inputs, and version history), Openflow moves it to project `Trash` for 7 days; a file that is still referenced elsewhere stays on disk. A missing underlying file does not block removing the entry. The XML edit and any file moves happen in one atomic transaction: the `Undo` action in the confirmation Toast restores both the XML entry and any trashed files, and moved files can also be restored from `Trash`.
- If a bound media file is missing on disk (`The media file is missing.`), the Inspector offers `Restore from trash` (if still within the 7-day Trash window) or `Replace` to bind a new file.

## Inspector Editing, ID Rename, and Conflict Resolution

### Editing and Reference Awareness

The collapsed **Identity & Advanced** section tracks live reference counts (`Referenced N times`), lists any validation issues under `Problems`, and provides:

- **`Send to Assistant`**: The icon in the sticky header inserts the entity into the AI Assistant composer as a context reference.
- **Safe deletion**: Hold the delete button (`Hold to delete <name> (referenced N times)`) inside **Identity & Advanced**. For entities and generation nodes, Openflow checks the deletion impact and opens a destructive confirmation showing the object name and the number of references in the project. Confirming deletes the entity or generation node file and its canvas layout entries in one undoable transaction; an `Undo` toast restores it immediately if needed. Cancel leaves all files and cards unchanged. Deleting a document removes its Markdown file directly after the hold and offers `Undo`.

### Changing an Entity ID (`Change ID`)

Because `@{...}` references bind by ID rather than display name, renaming an entity's display `Name` never breaks links. When you want to change the underlying ID itself:

1. Click `Change ID` next to the `ID` field.
2. Enter a `New ID` using lowercase ASCII characters: start with a letter, followed by letters, digits, hyphens (`-`), or underscores (`_`).
3. Review the cross-file preview (`N references and the file <file> will change.`).
4. Click `Change ID` to atomically rename the file and update every reference across documents, nodes, and canvases.

The project ID and base variant ID (`default`) cannot be changed.

### Disk Conflict Resolution

If the AI Assistant or an external editor modifies the entity file while you have unsaved edits in the Inspector, Openflow flags `The assistant changed this file` and pauses overwriting:

- Click `Compare` (`Hide comparison` to collapse) to inspect your draft alongside the latest disk version.
- Click `Keep mine` to overwrite disk with your Inspector edits.
- Click `Use disk version` to discard your local edits and load the disk version.

### Checking a Video Shot Before Generating

For a video generation node, the Inspector compares the shot with the selected model and with the shots around it. The checks in this list are advice: they never change the shot, choose a model, or block generation.

- **Model fit**: Below `Model`, a status reads `Fits this shot`, `Partly fits this shot`, or `Doesn’t fit this shot`. The lines under it give the reasons, such as an unsupported input, too many reference images, an unsupported duration, or unverified Chinese dialogue.
- **Switching models**: If the new model can't use something in the shot or expects a different prompt format, `The new model handles this shot differently` appears with each difference. Your prompt and inputs stay as they are, and you can undo the switch on the canvas. Click `Rewrite with AI help` to open `AI help`, then ask it to rewrite the prompt from the storyboard. The notice stays until you accept a rewritten prompt, close it, or select another object.
- **`Continuity`**: Expand this read-only section to see the shot's opening and ending states from the storyboard table, how it joins the previous shot, and the entity variants it uses. It lists an issue when one shot's ending state doesn't match the next shot's opening state, when an entity changes variant between neighboring shots, or when a variant has no English visual anchor for a model that uses one. The section is recalculated from the project files and stores nothing.

#### Prompt rules of the selected video model

Before a video is generated, alone or in a batch, Openflow also checks the compiled prompt against the rules that the model's plugin declares:

| Check | What it reports |
| :--- | :--- |
| Language | Text that is not English in a prompt for an English-only model. Spoken lines (`<d>...</d>` for MiniMax H3, quotation marks for Gemini Omni) and quoted on-screen text may stay in their own language. |
| References | An entity whose non-English description would enter the prompt because it has no English visual anchor. |
| Structure | For MiniMax H3, the fixed first line for first and last frames, with the right final shot number and duration, and the required sections in order. |
| Marks | A misspelled dialogue tag, or a dialogue tag or quotation mark without its partner, in the prompt or in the text of a referenced entity. For MiniMax H3, also a recognized spoken line in quotation marks instead of `<d>...</d>`. |
| Length and inputs | A compiled prompt above the 4,000 characters that the Colab service accepts, or more reference inputs than the model accepts. |

- An error blocks generation and a warning does not. Videos made before these checks existed only get warnings about language, references, structure, and marks; editing their prompt does not change that unless [translation before sending](#translating-video-prompts-before-sending) is on. Length and input limits always block generation. New videos, and prompts accepted from `AI help`, are checked in full.
- To write in your own language for an English-only model, turn on [`Translate video prompts to English before sending`](#translating-video-prompts-before-sending).
- To send your own non-English text to an English-only model without translation, turn on `Keep my wording in its original language` below the prompt. The choice is saved with this video for the selected model only. After you switch models, the prompt is checked again until you turn the switch on for the new model. It never hides a missing English visual anchor.
- When a plugin declares no rules for a model, Openflow infers them from the model name. The switch then says `Unverified`, and the checks before generation only warn.
- The language check recognizes Chinese, Japanese, and Korean characters. It does not notice other languages, such as French. A spoken line in quotation marks is recognized by its speaker number, its language tag, or its text in the storyboard table; other quoted text is treated as visible text.

#### Translating video prompts before sending

Some video models, such as Google Gemini Omni and self-hosted MiniMax H3, need an English prompt. `Translate video prompts to English before sending` lets you write the descriptive text in your own language and have a text model translate it when the video is generated. The switch appears below the prompt when the selected video model needs English, and it is off by default.

1. In the Assistant, choose the text model that should translate. If you have only one text model and have not chosen any, that model is offered.
2. Select a video that uses one of these models. The text under the switch names the text model that will receive your prompts.
3. Turn the switch on. It applies to all projects, and to single and batch generation.

- **What is sent, and where**: Each time a video is generated, its compiled prompt goes to the named text model, and the English version goes to the video model. Don't turn the switch on if that text provider must not see your prompts. Image and audio prompts, and prompts for video models that accept your project's language, are never sent for translation.
- **Cost**: Every run makes a new text request, including `Generate again`, each video in a batch, and a retry after a failure. When Openflow resumes a video that was already submitted, it does not translate again. Your text provider may charge for it, and the video price shown before a run does not include it.
- **Your text stays the source**: The prompt you wrote is the only one saved and edited. Editing, `Read back in your language`, `Preview compile` and price quotes never translate. The preview and the readback show the text before translation, so the English that the video model receives can differ in wording.
- **Format rules still apply**: Translation changes descriptive prose only. MiniMax H3 still needs its fixed first line, section names, shot lines, and `<d>...</d>` dialogue tags. Use [`AI help`](04-canvas-and-generation.md#ai-prompt-help) to write that structure with the description in your language. Put spoken lines in dialogue marks and visible text in quotation marks to keep their original wording.
- **Older videos**: A prompt from before the prompt checks is sent as written. It is translated, and checked in full, after you change its text in the Inspector while the switch is on, or accept a proposal from `AI help`. Prompts you don't touch stay as they are.
- **Exceptions**: `Keep my wording in its original language` takes priority. That video is sent without translation, and editing its older prompt does not turn on the full checks.
- **If the setting can't be saved**: Generation, `Save recipe` and `Keep my wording in its original language` wait while Openflow saves the switch. If saving fails, an error appears, the switch returns to its last saved position, and queued video generations are removed. Check the switch, then generate them again.
- **Changing the text model**: Choosing another model in the Assistant does not change where prompts go. If the text model is removed, or its address, key, or other connection settings change, a warning appears and videos that need translation stop with an error instead of using another model. Turn the switch off, check the model chosen in the Assistant, and turn the switch on again.
- **Other warnings**: `The saved translation setting is invalid` means Openflow can't tell which text model to use, and videos that need translation can't be generated. Turn the switch off to fix the setting, then turn it on again if you still want translation. If the text models can't be read, a warning says so; check them in `Settings`, or turn the switch off.

### Inspecting Media Cards

The right-panel `Inspector` also adapts to standalone `Media` cards selected on the canvas:

- **Media card Inspector**: Keeps the clickable preview and, for generated media, the prompt at the top; file name, project-relative path with `Copy path`, media type, file size, dimensions, duration, and provenance (`Generated` with provider, model, parameters, and timestamp, or `Imported`) follow below. Its sticky header offers `Locate on Canvas` to select and center the media card.

![Media Card Details in Inspector](../assets/screenshots/en/semantic-media-inspector.png)

## Broken-Link Relinker

When an entity, node, or document has unresolved references, the Inspector displays a **Broken links** section.

1. Click `Relink` next to a broken reference.
2. Search for a replacement target (`Search by name, pinyin or ID`) among global rows, grouped by `Entities` and `Docs`.
3. Select the replacement target (`Link to <name> (<id>)`) and choose the scope:
   - `Change only this card`: Updates only the selected card or file.
   - `Change all references`: Updates every occurrence of that broken reference across the entire project.

## The `@{...}` Semantic Reference Language

Openflow uses a single unified reference syntax—`@{...}`—across generation prompts, Markdown scripts, storyboard tables, and canvas projections. References resolve at compile time against the live project model so changes to an entity automatically propagate downstream. Generation prompts are written from the script and never reference script or storyboard documents.

### Reference Forms

| Form | Syntax | Example | What It Targets |
| :--- | :--- | :--- | :--- |
| Symbol reference | `@{id}` | `@{lin}` | An entity, generation node, or document by its unique ID |
| Member reference | `@{id/member}` | `@{lin/raincoat}` or `@{ep01/scene-2}` | A specific variant or named media member of an entity, or a section of a document |
| Direct media (imports) | `@{media:imports/<path>}` | `@{media:imports/ref-alley.png}` | A file stored under `media/imports/` |
| Direct media (outputs) | `@{media:outputs/<path>}` | `@{media:outputs/shot-01-take-2.mp4}` | A generated file stored under `media/outputs/` |

Document roots and anchored sections can be referenced from other documents and in the AI Assistant composer, never from generation prompts.

### Selectors (`#...`)

Append a `#selector` to extract a specific text field, image, output artifact, or video frame from a reference (for example, `@{lin/raincoat#image}` or `@{shot-01#last}`):

| Selector | Output Kind | Description |
| :--- | :--- | :--- |
| `#name` | Text | Resolves to the display name of the target symbol or variant. |
| `#summary` | Text | Resolves to the short summary of the target symbol. |
| `#desc` | Text | Resolves to the full description text of the target entity or variant. |
| `#anchor` | Text | Resolves to the English visual anchor of the target entity or variant for any model, without attaching a reference image. If the variant has no anchor, the description is used and a warning appears. |
| `#image` | Image | Resolves to the primary image of the target entity or variant. |
| `#output` | Media / Text | Resolves to the adopted output of a generation node (image, video, audio, or text). |
| `#first` | Image (Frame) | Extracts the first frame of a video target (generation node output or direct media video). |
| `#last` | Image (Frame) | Extracts the last frame of a video target; use it as a reference image for cuts (the default), or as the next shot's `First frame` for a seamless continuation from the same camera position. |
| `#t=<time>` | Image (Frame) | Extracts the video frame at a timestamp (`ms`, `s`, or `mm:ss`, for example `@{shot-01#t=2.5s}` or `@{shot-01#t=2500ms}`). |
| `#f=<index>` | Image (Frame) | Extracts the video frame at a zero-based frame index (for example, `@{shot-01#f=24}`). |
| `#at=<ratio>` | Image (Frame) | Extracts the video frame at a relative position from `0` to `1`, or as a percentage (for example `@{shot-01#at=0.5}` or `@{shot-01#at=50%}`). |

When a video frame selector (`#first`, `#last`, `#t=`, `#f=`, or `#at=`) is compiled for the first time, Openflow probes the video's media metadata and extracts the frame automatically. Image and video models receive the frame at the size of the video, up to 4096 pixels on the longer side. Text models receive a copy of at most 1024 pixels on the longer side.

### Mention Picker and Refinement

The `@` mention picker appears in generation prompt editors, Inspector fields, the Document editor, and the AI Assistant composer. Completion is scope-aware: Document and entity editors are global and offer only global symbols (entities, variants, media, documents, and sections, never generation nodes); a generation prompt editor offers global entities, variants, and media plus nodes from that node's own canvas (or scratch session), never nodes from another canvas, documents, or document sections; the Assistant composer offers global symbols plus nodes from the active canvas when a canvas is open, otherwise global symbols only.

- **Top-level search**: Type `@` or `@{` on its own to list root symbols visible in the editing scope; in a generation prompt editor, the picker also lists the current canvas's image nodes as described below. Starting a query searches both root symbols and nested variants, media, and document sections (documents and sections are offered only by the Document editor and the Assistant composer); root matches rank above nested matches in the same tier, and nested results show their parent path (for example `林霄 / 少年`) as muted metadata.
- **Searching and ranking**: Type Chinese characters, full pinyin, initials, or a mix such as `lin霄`, or a same-sound character to find a name, and heteronym readings are included. Results rank exact name, alias, or ID matches first, then name or alias prefix, full-pinyin or initials prefix, name or alias substring, pinyin starting at a syllable boundary, fuzzy match, and summary or description text. Among ties, recently used mentions rank first, followed by earlier match positions and shorter names; an empty query lists recent mentions first and the rest in pinyin-aware alphabetical order. Matched characters are highlighted in the label, and pinyin-only matches show a small `Pinyin` tag. Direct character matches rank above matches found only through converted pinyin.
- **Result list**: The picker keeps up to 200 results in a scrollable list and scrolls the selected row into view. When the results reach the limit, the last non-selectable row reads `More results, keep typing to narrow down`. Group headers such as `This canvas` separate groups and are not selectable.
- **This canvas images**: In a generation prompt editor whose node belongs to the active canvas, the picker adds a `This canvas` group listing that canvas's image nodes (not video or audio nodes, and not images from other canvases). Each row shows the node's label, falling back to the file name, and matches label and file name with the same ranking rules, including Chinese and pinyin input. Choosing it inserts the node's direct media reference such as `@{media:imports/outfit.png}`. The group matches the node's own canvas and is omitted when the node belongs to another canvas or a scratch session.
- **Description only**: For each visual entity candidate (`character`, `location`, `prop`, `style`, `other`; `voice` is excluded), the picker adds an adjacent row named `<name> · description only`, while keeping the plain entity candidate first. Choosing it inserts `@{entity#desc}`, or `@{entity/variant#desc}` for a variant candidate, which adds the description text without binding the entity's reference image. The preview text states that it adds the description without a reference image.
- **Drilling down**: Press `/` or `→` on a row with children to expand its variants, media, or sections. Press `#` to open the selector list for a symbol that supports selectors. Selector rows show a localized description such as `Name only`, `Summary text only`, `Description text only`, `English anchor only`, `Primary image only`, `Generated output`, `First frame of video`, or `Last frame of video`. For video generation nodes and video media, the list also surfaces the frame templates `#t=` (`Frame at time, e.g. #t=13.5s`), `#f=` (`Frame number, e.g. #f=24`), and `#at=` (`Frame at ratio, e.g. #at=90%`). Choosing a template inserts an unclosed `@{id#t=` so you can type the value and close `}` — or press `Enter` once the value is a valid selector to insert the closed reference.
- **Mouse navigation**: Rows with children show a trailing chevron button with the child count (`Show children`). Click it to drill into that row. When you are inside a parent or selector list, the picker header shows a `Back` button; click the button or breadcrumb, or press `←` while the filter after the last `/` or `#` is empty, to step back one level. Pressing `←` while typing a filter word moves the text caret instead.
- **Post-chip continuation**: After inserting a closed chip such as `@{linxiao}`, type `/` or `#` immediately after it to reopen the picker at that refinement without retyping the reference. Press `Esc` to restore the original closed `@{...}` chip instead of leaving incomplete text behind.
- **Keyboard controls**: Press `↑` or `↓` to move through candidates, `PageUp` or `PageDown` to move by one visible page, `Home` or `End` to jump to the first or last candidate, `Enter` or `Tab` to insert the selected candidate, and `Esc` to close the picker.

### Generating Entity Images in the Inspector

- **From the Canvas**: Use **Add node** on the canvas toolbar or the empty-canvas **Add node** action to create an image, video, or audio generation node (`Audio` requires choosing `Speech (TTS)`, `Music`, or `Sound effect`). The Library **New** menu creates entities and imports images; generation nodes are created from the canvas or an entity.
- **From an Entity or Variant**: For visual entities (`character`, `location`, `prop`, `style`, `other`; excluding `voice`), use the entity-specific generate button in the Inspector (`Generate character image`, `Generate location image`, `Generate prop image`, `Generate style reference`, or `Generate reference image`) to start a temporary image generation in the Inspector. No canvas is required: Openflow creates a scratch generation node owned by that Inspector panel, pre-filled with a default prompt for the entity kind, and runs it immediately. The default prompt takes the subject from the entity's description (`@{entity#desc}` or `@{entity/variant#desc}`) and adds the picture type: a character reference sheet, an empty establishing view of a location, a multi-angle prop sheet, or a style sample. When the project has exactly one style entity, prompts for the other kinds also start with a reference to it. Write the description first, because the prompt has no subject without it; you can edit the prompt and click **Regenerate** at any time. When generating for a non-default variant whose `default` variant already has a primary image, you can choose between **Reference default primary image** and **Use current description only**. The scratch node never creates a canvas card and never appears in the Library, canvas, search, `semantic_query` default results, or Git.
- **Inline Prompt, Settings, and Candidates**: The generation section stays inline in the Inspector while the entity is selected. Edit the prompt, provider, model, and parameters. Provider and model choices mirror the saved generation editor: stored IDs missing from the configured list stay selectable and are marked `(unavailable)`. If either the provider or model is missing, the form shows `No model configured` and disables **Regenerate** and **Retry** with the tooltip `Choose a provider and model, or configure a default model in Settings.` While model choices are loading, the provider and model dropdowns are disabled and use `Loading models…` as the placeholder. After model choices load, if the scratch provider or model is unavailable, clicking **Regenerate** or **Retry** starts no generation and the form shows `The selected model is unavailable; choose another model or check its provider in Settings`; choose an available provider and model from the dropdowns or configure the provider in **Settings > Media models**. This availability check applies only to the scratch generation form; the saved generation editor handles models on its own. An in-progress generation disables **Regenerate** and **Retry** with a wait tooltip, and changing the scratch provider or model resets parameters the new model rejects to its defaults (or removes them) with the same adjustment notice as saved generation; while the new model schema is being resolved, **Regenerate** and **Retry** stay disabled with the `Loading the model schema…` tooltip. When a model schema has fields, parameters use the same schema-driven controls as saved generation, including validation and **Remove incompatible parameters**; open **Advanced parameters** for lossless `key=value` lines (one entry per line, preserving unknown parameters and values containing `=`). While a schema is loading, unavailable, or has no fields, the editable `key=value` fallback is shown directly. Type `@{...}` references in the prompt as usual; editing provider, model, or parameters does not rewrite them. Click **Regenerate** to save the prompt, provider, model, and parameter edits to the scratch recipe before rerunning the same scratch node. If the plan contains a blocking diagnostic, the Inspector shows the localized reason inline and does not start a generation. Progress appears inline while the model runs, candidates appear below the form, and a failure shows the error with **Retry**. Clicking **Continue on canvas** moves the scratch node and its results into the open canvas at the viewport center with a new canvas-scope ID and selects it; the button is disabled with a tooltip when no canvas is open or while the form is saving or a generation is active, and remains available when the provider or model is missing or unavailable. Leaving the entity deletes its scratch session, closing the project removes all scratch sessions, and opening a project sweeps sessions older than seven days. Saved entity media is unaffected.
- **Save to Entity**: Generating or adopting candidates never writes to an entity automatically. Each candidate offers **Save to entity** for the selected entity variant and **Save as new variant** to create a new variant with that image. Both actions save through the adopted-take path: the image is copied into `media/imports/`, the entity XML is updated, and the change is one undoable project transaction. The scratch result record itself is not part of the Library.

![Generation Section in Inspector](../assets/screenshots/en/semantic-inspector-generation.png)

---

[← Previous: Projects and Workspace](02-projects-and-workspace.md) | [Index](README.md) | [Next: Canvas and Generation →](04-canvas-and-generation.md)
