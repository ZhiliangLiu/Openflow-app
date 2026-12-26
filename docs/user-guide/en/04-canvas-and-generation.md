# Canvas and Generation

The Openflow Canvas is an infinite, pure-view visual workspace stored in `canvases/<canvas>/canvas.json`. It projects your project's semantic entities and generation nodes into a spatial graph where connections stay synchronized with your recipes and prompts.

## Pure-View Canvas and Viewport Navigation

`canvases/<canvas>/canvas.json` version 3 stores only the canvas identity, a `layout` map with positions (and optional sizes or collapsed state) for the canvas's generation-node cards, free-form canvas nodes (`media`, `note`), and canvas view state. Generation cards are not stored in `canvas.json`: one file under `canvases/<canvas>/nodes/*.xml` is one generation card, and Openflow derives each card from that node file and pairs it with its layout entry (auto-placing a node that has no layout entry yet).

Deleting a canvas generation card (`Delete`/`Backspace` or context menu `Delete`) trashes that node file and its result files in one undoable transaction and removes the layout entry; it asks for confirmation when other references point at the node. Free-form `media` and `note` cards are removed from the canvas file only. Deleting a card never deletes an entity or other library file; entities are deleted from the `Library` tab. Global Library entities (entity roots and variants) are not stored as cards; they appear in the derived reference rail described below. Document roots and sections are never derived as rail cards.

![Openflow Semantic Canvas](../assets/screenshots/en/semantic-canvas.png)

### Navigation Controls

At desktop window widths the left and right side panels float over the full-width canvas and each has a draggable handle on its inner edge. Opening, closing or resizing a panel only changes the overlay, so cards stay where they are on screen. The canvas toolbar, minimap, notices, context menus, inline prompt bar, candidate takes strip, download capture confirmation bar, loading and empty states, and the Assemble film panel inset stay within the uncovered canvas area, and `Fit view`, `Locate on Canvas` and other centering actions center on that uncovered area. `Fit view` keeps the framed cards clear of the canvas toolbar and inside the visible canvas viewport with room for selection outlines and ports. When the candidate takes strip first opens for a selected generation card, the view reveals that card and, when space allows, a nearby card directly below it once, clear of the toolbar, minimap and canvas edges; manual pan and zoom afterwards stay untouched.

| Interaction | Behavior |
| :--- | :--- |
| Select / Marquee | Click a card to select it; generation cards, populated `Media` cards and derived reference-rail cards also show their details in the `Inspector` (a closed right panel opens), while empty `Media` placeholders and `Note` cards only select. `Shift`+click adds or removes a card from the selection; `Shift`+drag across empty canvas space to marquee-select multiple cards (`N selected`). |
| Stacking order | Clicking or dragging a card brings it to the front, above cards it overlaps, and it stays there when you deselect it. Moving a card saves that stacking order in the canvas file; selecting without moving only changes the current session. |
| Open a card preview | Double-click a card with a previewable image, video, or audio file, or choose `Preview` from its context menu, to open it in the [media viewer](09-assets-and-media-viewer.md#media-viewer). Double-click stays preview, not rename. |
| Pan | Drag empty canvas space, hold `Space` and drag, or use middle-mouse / trackpad pan to move across the infinite canvas. |
| Zoom (`0.2x`–`8.0x`) | Scroll or pinch to zoom continuously from **0.2x** (macro overview) to **8.0x** (close inspection). |
| Card detail while zooming | Cards choose their layout from the on-screen card size (canvas size × zoom), so zooming reveals or hides whole rows instead of squeezing text. A standard-width card shows its full layout at about `0.72x` and keeps fewer rows as it shrinks; below `0.45x` cards collapse to compact category-colored blocks so large graphs stay fast and legible. |
| Fit view (`Cmd/Ctrl+0`) | Frames every card inside the uncovered canvas area. It does nothing on an empty canvas. |
| Reset zoom (`Cmd/Ctrl+1`) | Returns to `1.0x` around the center of the visible canvas. |
| Snap to grid (`Alt+Shift+G`, macOS `Option+Shift+G`) | Turns optional grid snapping on or off. While it is on, dragged cards align to the grid. |
| Minimap | When the graph extends beyond the viewport and there is room beside the run bar, drag the viewport on the minimap to pan. Widen the canvas to make room. |
| Arrange canvas (`Alt+Shift+F`) | Arranges the whole canvas, or the current selection when two or more cards are selected. See [Canvas Arrangement](#canvas-arrangement). |

### Canvas Arrangement

Three entry points run the same arrangement engine:

| Entry point | Scope |
| :--- | :--- |
| `Arrange canvas` in the top-left canvas toolbar, or `Alt+Shift+F` (macOS `Option+Shift+F`) | The whole canvas, or the current selection when two or more cards are selected. |
| `Arrange canvas` in the empty-canvas context menu | The whole canvas, or the current selection when two or more cards are selected. |
| `Arrange` in the multi-selection card context menu | The current selection, with `Smart arrange`, `Arrange horizontally`, `Arrange vertically`, and `Arrange in grid`. |

`Arrange canvas` and `Smart arrange` place cards in four fixed zones from left to right, with or without videos on the canvas. A zone without cards takes no space.

| Zone | What it holds | How it is ordered |
| :--- | :--- | :--- |
| References | The [reference rail](#reference-rail) with the characters, locations, props, styles, voices and other entities the canvas uses | By type, then next to the shots that use them, then by name |
| Images | Generated images, imported images, and imported videos used as input | An image used by one shot sits in the row of that shot: first frame, last frame, reference, prompt, then by name. After six images, the row continues in another column to the left. An image used by several shots sits at the left of the zone, near the middle one of those shots. An image linked only to an entity in the reference rail is placed the same way, next to the shots that use that entity; if no shot uses it, the image goes below the shots. An image made from another image stands to the right of its source. |
| Videos | All video generation cards | One column from top to bottom in [shot order](07-creative-studio-workflows.md#shots-and-order), with a larger gap between groups of shots that no `Sequence` link or bridging image connects |
| Audio | Generated and imported audio | In the row of its shot; several cards stack |

An image that takes the end of one shot and starts the next shot sits in the row of the next shot. When you add an image to a shot and arrange again, the rows above that shot stay where they are.

Cards without any link, notes included, go below the zones. Each type starts a new line and is sorted by name. Names sort numbers by value, so `Shot 2` comes before `Shot 10`.

The videos keep their current top-left corner; without videos, the arranged cards keep theirs. The size of the window does not matter, and `Snap to grid` applies when it is on. Arranging a selection uses the same zones for the selected cards only.

On the canvas, long forward edges route around intervening cards instead of crossing their bodies, and parallel edges from the same source take separate lanes. `Input` connections are the clearest; `Prompt` connections are thinner and quieter, and `Sequence` connections are quiet and dashed. Connections from reference cards, connections from a card with many of them, and long connections are dimmed. Hover a card, or move the keyboard focus to it, to highlight its connections and lower all others; selecting a card does the same. The hover highlight pauses while you pan, zoom, or drag. When you zoom far out, the weaker connections fade. A small arrowhead at the end of each connection shows its direction; it is hidden when you zoom far out.

The more cards a card feeds, the more its connections are dimmed, and reference cards reach the quietest level sooner. An `Input` connection from a card that feeds only one other card is never dimmed this way, however long it is.

Smart arrangement never changes the finished film: the [shot order](07-creative-studio-workflows.md#shots-and-order) is the same before and after. If arranging only the selected shots would change it, for example because a shot between them is not selected, nothing moves and the canvas shows `Arranging only these shots would change the film order, so nothing moved. Arrange the whole canvas instead.` with an `Arrange canvas` button.

`Arrange horizontally`, `Arrange vertically`, and `Arrange in grid` place the selected cards along the chosen axis in their current position order; they do not regroup them by type. When only video generation cards are selected, they are placed in shot order instead, and the grid fills column by column. These three commands always run, so a shot that is not selected can end up at another place in the film.

After arranging, the view fits the result automatically so the arranged cards stay in frame.

When the AI Assistant edits the same canvas while you work, dragging and arranging rebase your layout changes onto the latest canvas and keep their positions saved; if the Assistant removed a card you moved, a brief in-canvas notice reads `The Assistant just changed this canvas; some positions weren't saved.` and dismisses itself. Other canvas edits that conflict with the Assistant's changes reload the latest canvas and show `The Assistant just changed this canvas. Your last change wasn't applied.` instead of the global error banner. Arranging retries once to include cards the Assistant added and, if it still cannot converge, shows an in-canvas `Arrange again` action.

### Card Detail Tiers and Preview

Cards choose a layout from their on-screen size, which is their canvas size multiplied by the zoom level. Zooming out therefore changes the layout, and text is drawn at the scaled font size instead of being clipped.

| Tier | Card content |
| :--- | :--- |
| Full | Up to two title lines, a thumbnail when present, and, on generation and reference-rail cards, a metadata row with the localized node type and ID on the left and the state on the right when shown. Plain media and Note cards show no metadata row. |
| Compact | Up to two title lines, a thumbnail when present, and the state when shown. The type and ID metadata row is hidden. |
| Minimal | Type icon and up to two title lines. A generation or reference card with an image thumbnail shows it with the title as an overlay; plain media cards keep their media surface without text. A state dot appears on the icon or preview when shown. |
| Glyph | A neutral block with a type icon, or the thumbnail for an image card. No text is drawn; a state dot appears when shown. |

When a card runs out of room, rows drop in this order: metadata row (node type, ID, and state), then thumbnail, then the title drops from two lines to one. The title stays. Hover a shortened title, type, or identifier to read it in full, or open the `Inspector`.

Plain media cards keep their media surface at the Minimal and Glyph tiers; an empty placeholder simplifies to a centered category-tinted icon badge without text. Plain image cards adapt their thumbnail aspect ratio to the image itself, clamped between portrait `3:4` and landscape `16:9`. Plain audio cards use a compact horizontal `3.2:1` strip whose height is shorter than the `16:9` video and image frame. Image thumbnails use `Contain` framing without cropping, and the card re-measures smoothly when the image metadata arrives; smart, horizontal, vertical, and grid arrangement use the measured card sizes.

Double-click a populated plain `Image node`, `Video node`, or `Audio node` card, or choose `Preview` from its context menu, to open it in the [media viewer](09-assets-and-media-viewer.md#media-viewer), the same preview used everywhere in Openflow. The card’s thumbnail shows immediately, then the sharp image replaces it. Populated image cards show their thumbnail with `Contain` framing, a zoom-scaled corner radius, a subtle inner hairline border, and no text overlay. Populated video cards show a dark cinema-toned backdrop with a centered circular Play badge and a bottom-right format pill (`MP4`, `MOV`, `WEBM`, or the fallback media kind). Populated audio cards show a compact horizontal strip with a circular Play badge, a static waveform, and a right-aligned format tag (`WAV`, `MP3`, `FLAC`, or the fallback media kind). Use `Choose file…` or `Replace file…` to load or replace the asset. You can also double-click a generation card with a previewable adopted result. A video generation card with an adopted output shows its extracted poster frame, a bottom-left circular Play badge, and a bottom-right duration badge; the poster is cached and refreshes when the output file changes. An image generation card with an adopted output shows the result with `Contain` framing inside a preview frame that follows the image's aspect ratio, clamped between portrait `3:4` and landscape `16:9`. Clicking the Play badge, double-clicking the card, or choosing `Preview` opens the media viewer without starting inline playback on the canvas, while a single click on the poster still selects the card. The media fits the window at its aspect ratio; images keep their proportions, and video and audio play in the viewer. Use `Close viewer`, `Escape`, or the area outside the dialog to dismiss it; closing stops video or audio playback and releases the player session. Double-clicking a card without previewable media keeps its existing behavior.

A plain media card's display name (label) is used consistently in the card title, the Inspector header, the media viewer title, and generation input slots/results; the file name stays visible as secondary metadata. Rename a plain media card by selecting it and pressing `F2`, choosing `Rename…` from its context menu, or typing in the always-visible name field at the top of its Inspector. The card title edits inline: `Enter` or clicking away saves, `Escape` cancels, and saving an empty name restores the default file-name title. Renaming is undoable, changes only the display name, and never renames the file on disk or changes its canonical `@{media:...}` reference address. `Copy reference` in the plain media context menu copies that canonical braced `@{media:...}` reference to the clipboard and shows a confirmation toast.

### Card Details in the Inspector

Single-clicking a card selects it and opens the right-panel `Inspector` when it is closed for generation cards, populated `Media` cards and derived reference-rail cards:

- `Generation card`: opens that generation node's recipe editor (prompt, inputs, model parameters, candidates and identity). Deleting it from the canvas trashes the node file and its results.
- `Reference-rail card`: opens the entity or variant in the `Inspector` with its usual editing fields.
- `Media`: an always-visible editable display name in the header (press `Enter` or leave the field to save, `Escape` to cancel, and leave it empty to restore the default file name), a preview thumbnail (click it to open the same preview as a double-click), with any generated prompt next to it, followed by file name, project-relative path with `Copy path`, media type, format (MIME type), file size, image or video dimensions, video or audio duration, the generation source, and a `Show in file manager` action for a readable file. Generated media shows `Generated` with the provider, model, parameters, and generation time; other media shows `Imported`. Missing metadata rows are omitted, and a missing or unreadable file shows a warning instead of failing.

Every Inspector mode has `Locate on Canvas` in its sticky header. It switches the center panel to the canvas when needed, pans smoothly to the card, selects and raises it, and focuses the canvas. Inspecting a variant locates its reference-rail card; inspecting a generation node locates its generation card when it is on the active canvas. When the object is not on the active canvas, a brief message appears and the view stays where it is.
- `Note`: selection only.

The leading edge of every Inspector header has `Back` and `Forward` history buttons before the kind icon and title. `Back` (`Cmd+[` on macOS, `Ctrl+[` elsewhere) and `Forward` (`Cmd+]` on macOS, `Ctrl+]` elsewhere) move between recently inspected objects, skip objects deleted from the project, and clear forward history when you open a different object. Hovering a button names its destination, for example `Back: Hero`. History is kept in memory for the current project and is cleared when the project changes or closes. Switching targets while the Inspector has unsaved description, prompt, or recipe edits saves or commits those edits before moving on; the shortcuts do not fire while a text editor or input is consuming the keys.

### Reference Rail

Every canvas shows a derived **reference rail** on its left: the global `Library` entity roots or variants that the canvas's generation nodes depend on through prompt `@{...}` references and `<inputs>` bindings. Document roots and sections do not become rail cards. Entity cards show their primary image thumbnail, and all rail cards use a subtle dashed, sunken style to mark them as global.

- **Order and placement.** Entries are grouped by type: characters, locations, props, styles, voices, then other entities. Inside a type they follow the generation cards that use them from top to bottom, then the display name. Each entry stands next to the middle one of the cards that use it, or below the entry above it. The rail is always left of the leftmost canvas card. It starts another column after eight entries, or when an entry would end up far below the cards that use it. It is recomputed whenever cards move or the projection rebuilds.
- **Never saved.** Rail cards are derived from the semantic snapshot and are never written to `canvas.json`, undo history or the clipboard. They cannot be moved, deleted, copied or renamed from the canvas, and marquee selection deletion ignores them. Global entities are never stored as `Reference` cards, so every referenced global entity appears once in the rail.
- **Interactions.** Clicking a rail card opens its entity or variant in the Inspector. Projection lines connect rail cards to their consumer generation nodes with the same `Input`, `Prompt` and `Sequence` styles, labels and hover behavior. Dragging from a rail card to a generation node's input handle uses the existing role selector and binding transaction. Rail cards are keyboard-focusable in reading order before the generation cards; press `Enter` to open the Inspector.

## Canvas Node Types

Press `Tab`, click `Add node`, or choose `Add node` from the empty-canvas context menu to open the node creation menu. On an empty canvas, the centered empty-state panel offers the same `Add node` action. The creation menu includes a `Media` submenu with `Image node`, `Video node`, `Audio node`, and `Import media file…` alongside the generation node entries; create entities from the `Library` tab.

Dropping a `Library` item works by target:

- Dropping an entity or variant onto empty canvas opens a small menu with `New image node with this` and `New video node with this`. The chosen image or video generation node is created at the drop point with the entity bound: an entity with a primary image binds as a `reference-image` input targeting `<id>#image`; an entity without a primary image binds only as a prompt reference `@{<id>#desc}`.
- Dropping a document or document section onto empty canvas shows `This item cannot be added to the canvas.` and writes nothing. Generation prompts cannot reference documents or sections, so write the needed content into the prompt.
- The created node, its layout entry and the binding form one undo step. Dropping a Library item onto an existing generation card keeps the prompt-append and input-role binding behavior for references that node accepts; documents and sections are never appended to a prompt. Generation nodes are not listed in the `Library`; create them from a canvas or an entity. Dropping other Library categories shows an invalid-drop notice and writes nothing.

Dropping image, video, or audio files from your OS onto the canvas still imports them directly as plain media nodes. `Import media file…` opens a file picker for image, video, and audio files and creates plain media nodes in one step.

![Canvas Add Node Menu](../assets/screenshots/en/canvas-add-node-menu.png)

| Card / Node Type | Description |
| :--- | :--- |
| Generation cards | One `canvases/<canvas>/nodes/*.xml` file is one card for an `Image`, `Video` or `Audio` generation node. Position and optional size live in the canvas `layout` map; deleting the card trashes the node file and its results. |
| `Media` | Plain `Image node`, `Video node`, and `Audio node` cards that reference one-off assets without creating entity variants. Empty placeholders show a zoom-scaled dashed drop area with a kind-specific prompt (`Drop or click to add image`, `Drop or click to add video`, or `Drop or click to add audio`) and a compact `Choose file…` chip; drop a matching file onto the card or click anywhere on the drop area to pick one. Populated image cards show their thumbnail with `Contain` framing, a subtle inner hairline border, no text overlay, and an aspect ratio adapted to the image. Populated video cards show a dark cinema-toned backdrop with a centered circular Play badge and a bottom-right format pill; populated audio cards use a compact horizontal `3.2:1` strip with a circular Play badge, a static waveform, and a right-aligned format tag. The card title uses the display name (label), falling back to the file name. Double-click, right-click `Preview`, or the inspector preview opens the media viewer. The context menu also offers `Copy reference`, `Replace file…` or `Choose file…`, `Rename…`, and `Delete`; press `F2` with the card selected to rename inline. |
| `Note` | Freeform canvas sticky note for director remarks, checklists, or section callouts. |
| `Image generation` | Generates still images (portraits, turnarounds, keyframes, concept art) from prompts and visual input slots. |
| `Video generation` | Generates video clips from prompts, start/end frames, reference images, control maps, or reference audio/video. |
| `Audio generation` | Generates audio in three modes: **Text-to-Speech (`tts`)**, **Music (`music`)**, and **Sound Effect (`sfx`)**. |

## Automatic Edge Projection and Typed Input Roles

Openflow does not maintain fragile manual-only wiring that drifts out of sync with your prompts. Instead, canvas edges are projected automatically from two sources inside each generation node (`canvases/<canvas>/nodes/*.xml`):

- **`Input` edges**: Projected from explicit `<inputs>` role bindings on the generation node. Dragging a card onto a generation node lets you choose an accepting input role (or replace an existing single-slot binding).
- **`Prompt` edges**: Projected automatically from `@{...}` references written inside the node's prompt text. Prompt edges are read-only on the canvas (`Prompt links are changed in the prompt editor.`), and dropping a card onto a node can also offer `Append this reference to the prompt`.
- **`Sequence` edges**: Projected from `<ref role="sequence" target="..." />` as a distinct dashed secondary edge. A sequence link is narrative/storyboard ordering only: it emits zero media slots, adds no prompt text or prompt marker, creates no execution dependency (downstream nodes can run before the upstream is generated), never conflicts with model input rules, and participates in canvas arrangement and film assembly ordering.

Global entities referenced by a generation node are not stored as cards; their projection lines begin at the derived reference-rail cards on the left.

### Video-to-Video Wire Connection

When you wire an upstream video card into a downstream `<video-gen>` node's input port, the role picker opens grouped video-frame options. By default, pick `Reference image` for a cut or angle change where the opening frame may be regenerated; pick `First frame` only for a seamless continuation from the same camera position.

- **Frame / Media link**:
  - `Reference image ← Previous last frame (#last) · For cuts` — binds `role="reference-image" target="<upstream>#last"`; by default, use the previous clip's tail frame as an ordinary reference image when cutting to a new shot or angle that allows slight drift.
  - `First frame ← Previous last frame (#last) · Seamless continuation` — binds `role="first-frame" target="<upstream>#last"` and locks frame 0 for a seamless one-take from the same camera position.
  - `First frame ← Previous first frame (#first)` — binds `role="first-frame" target="<upstream>#first"`.
  - `First frame ← Specific time/frame…` — binds `role="first-frame" target="<upstream>#last"` and opens the Inspector Inputs panel focused on that binding's frame selector so you can switch to a time or frame.
  - `Last frame ← Previous first frame (#first)` / `Last frame ← Previous last frame (#last)` — binds `role="last-frame"` with the chosen selector.
  - `Reference video (full clip)` — binds `role="reference-video" target="<upstream>"` for semantic R2V conditioning.
- **Order only (no frame passed)**:
  - `Sequence only (no frame)` — binds `role="sequence" target="<upstream>"`; ordering only, no pixels passed.

When the downstream shot already has a first or last frame, the options that would replace it end with `· replace`.

A new `First frame` binding to a video uses the video's last frame (`#last`) unless you choose another frame. An entity or variant whose cover is a video still uses its first frame. An existing binding without a frame selector keeps using the first frame.

Video frame wires show clear edge labels such as `First · Last`, `First · 2.5s`, or `Sequence` so the relationship is readable without opening XML. For takes longer than the model's single-generation cap, multiple segments, clean handover frames and anti-drift re-anchoring, use the built-in `long-video-chaining` skill (see [Chapter 6](06-ai-assistant-skills-and-templates.md)).

### Seam Inspection

`Seam inspection` shows how two adjacent video shots meet and offers repairs for the join. Opening it uses no AI and no credits. It also works before the incoming shot is generated. Select one video generation card on a canvas with at least two of them, then click `Inspect seams` in the canvas toolbar or in the Inspector's `Shot sequence` section.

The dialog puts the last frame of the outgoing shot on the left and the first frame of the incoming shot on the right, with each shot's title and frame time. `Continues` means the incoming shot's `First frame` input is the last frame of the outgoing shot; every other join is a `Cut`. Adjacent shots come from `First frame` links and from [shot order](07-creative-studio-workflows.md#shots-and-order); when the selected shot has more than one seam, choose it from the list at the top.

| Control | Effect |
| :--- | :--- |
| `Play seam` / `Play again` | Plays the last second of the outgoing shot, then the first second of the incoming shot. Both shots need a result. In-app playback is unavailable on Windows (see [Chapter 9](09-assets-and-media-viewer.md)). |
| `Show frames` | Returns from playback to the two frames. |
| `Locate outgoing shot` / `Locate incoming shot` | Closes the dialog and selects that card on the canvas. |
| `Open Assemble film` | Closes the dialog and opens the `Assemble film` panel, where you can trim the clips. |
| `AI help for incoming shot` | Closes the dialog and opens `AI help` on the incoming shot's prompt. A locked shot opens in the Inspector without `AI help`. |
| `Analyze seam with AI` | Closes the dialog and sends the Assistant a read-only request to look at the real frames: the outgoing shot's last frame and, when the incoming shot has a result, its first, middle, and last frames. It answers short questions about people, poses, held items, light, screen sides, and on-screen text with `Pass`, `Fail`, or `Uncertain`, describes each difference from the storyboard, and proposes one smallest correction and one repair option. When a frame cannot be viewed, it says so and answers `Uncertain`. Available when the outgoing shot has a result. It runs only when you click it and uses your language model quota; it does not change the project or generate media. |

Reading frames requires FFmpeg. When a frame cannot be read, its side shows the reason and `Retry`.

#### Repair Options

`Repair options` lists four ways to connect the shots. Every option uses the real last frame of the outgoing shot, so generate that shot first.

| Option | What it changes on the incoming shot | Use it for |
| :--- | :--- | :--- |
| `Continue from the last frame` | Connects the last frame as `First frame`, which locks the opening | One unbroken take: same camera, moment, action, and framing, with every needed face clear in the last frame. You confirm this with a checkbox. |
| `Use the last frame as a reference` | Connects the last frame as `Reference image` | A cut, a new angle, or a new face |
| `Bridge opening frame` | Creates an image card from the last frame and the Library looks of the incoming shot, connected as `First frame` | An opening that needs a new composition or clean faces |
| `Guide image` | Creates the same image card, connected as `Reference image` | Keeping other references or audio that the model cannot combine with a first frame. It guides the opening without locking it. |

1. Click `Choose` on an option. The dialog lists what is added and what is removed.
2. Click `Apply repair`. Nothing is generated and no result is adopted.
3. For `Bridge opening frame` or `Guide image`, click `Locate new image card`, check its prompt, and generate the image yourself. For options connected as a reference, `Ask AI to update the prompt` asks the Assistant to propose the matching wording.

`Undo` removes the whole change in one step. An option that does not fit is unavailable and shows the reason, for example a locked shot, a storyboard row that is not a continuation, a different aspect ratio, inputs the model cannot combine, or an outgoing shot that already uses the incoming one. Openflow never removes conflicting references for you: choose an option that keeps them, or remove them yourself. If the two shots change while the dialog is open, the repair is not applied and the options are read again. `Undo` is offered only while the repair is the latest change to undo. `Repair applied` disappears when the repair is undone elsewhere or the incoming shot is edited.

MiniMax H3 cannot combine a first or last frame with any reference image, video, or audio, including references written in the prompt. Gemini Omni cannot combine frames with reference images and takes no audio reference.

### Locking a Keyframe First

`Lock Keyframe First` creates a still image card for a video shot, so you can settle the composition before paying for video. Right-click a video generation card, open `Lock Keyframe First`, and choose `Opening frame`, `Ending frame`, or `Opening and ending frames`. The canvas toolbar button creates an opening frame directly.

- The new image generation cards appear to the left of the video. Their prompts already reference the video's characters, locations, and props, plus the previous shot's last frame when the video is linked to one.
- If the video already has a `First frame`, the new opening frame replaces it. When that was the previous shot's last frame, the video keeps its place in the shot order.
- Openflow connects the card as `First frame` or `Last frame`. When the video already uses reference images that its model cannot mix with frame inputs, or the model has no such frame input, the card is connected as `Reference image` instead, and a notice asks you to name the frame in the video prompt. If no input is free, the card stays unconnected and a notice says so.
- Nothing is generated until you click `Generate`. One Undo removes the cards and their connections.

### The 14 Typed `InputRole` Slots

The 13 media slots below are joined by the non-media `sequence` ordering role.

| UI Label | XML Role ID | Typical Use |
| :--- | :--- | :--- |
| `First frame` | `first-frame` | Starting keyframe image for image-to-video or shot continuation |
| `Last frame` | `last-frame` | Ending keyframe image for start-to-end video interpolation |
| `Reference image` | `reference-image` | Character, prop, or location visual anchor image |
| `Style reference` | `style-reference` | Art direction or look-development image |
| `Inpaint mask` | `inpaint-mask` | Binary/alpha mask defining the region to regenerate |
| `Depth control` | `control-depth` | Depth map guiding spatial composition |
| `Pose control` | `control-pose` | Skeleton or pose guide constraining character posture |
| `Reference video` | `reference-video` | Motion, camera, or video-to-video source clip |
| `Voice reference` | `voice-reference` | Speaker timbre sample for voice cloning or TTS |
| `Audio reference` | `audio-reference` | General audio conditioning clip |
| `Background audio` | `background-audio` | Ambience or score track layered under generation |
| `Lip-sync audio` | `lip-sync-audio` | Dialogue track driving facial lip synchronization |
| `Attachment` | `attachment` | General media attachment for models that accept one; written in the node XML, not offered by the role menus |
| `Sequence` | `sequence` | Narrative/storyboard ordering link between shots; passes no pixels, emits no media slot or prompt text, creates no execution dependency, and never conflicts with model role rules |

### Prompt Reference Compilation and Pending Upstream Slots

Inside a generation node's `<prompt>`, `@{...}` references are resolved and compiled into model-native reference markers:

- Always write neutral `@{...}` references in the prompt; Openflow translates them to the selected model's native markers. Preview compile shows the prompt with these markers, before any [translation to English](03-semantic-library-and-entities.md#translating-video-prompts-before-sending): Qwen Image 2.1 `<imageN>`, MiniMax H3 `<Picture N>` / `<Video N>` / `<Audio N>`, Seedance `{{ref N}}`, Kling `<<<image_N>>>`, Google Nano Banana `Image N`, and clean semantic text for Google Gemini Omni / Veo. `N` is 1-based and follows the attached reference order. Do not hand-write model-specific markers such as `{{ref 1}}`, `Image 1`, `<Picture 1>`, or `<image1>`. The one exception is the first line of a MiniMax H3 prompt with a first or last frame: it names that picture as `<Picture 1>`, because a frame input has no inline reference.
- Narrative references to entities or upstream image, video, or audio generation nodes belong inline in `<prompt>` (for example `Same face as @{su-bai-village}`). Do not duplicate the same narrative reference in `<inputs>`, and do not append `#output` to it. Text prompts keep an entity's name and description, with the marker after them when a reference image is bound, such as `Lin Xiao: ... Image 1`. In image and video prompts, a Character reference compiles to the bound reference's native marker followed by its visual description, with no character name: `@{A/winter}` becomes `<marker> <visual description>`. When the selected model has no inline marker, the visual description remains alone; when the character has no description, the marker remains alone; when neither exists, Openflow falls back to the character name and emits a warning. Generation models know a character through its bound reference image and visual description, and a name is only words; descriptive nicknames or diminutives such as `小桃子` can be read literally as peaches, a pink tint or a younger-looking person. On a character's first appearance use `@{id#image}` or bare `@{id}` with one fixed visual anchor phrase for hair, outfit and build, reuse that phrase verbatim across shots, and afterwards refer to the character by the same visual role (`红衣女子`), repeating it wherever a pronoun could mean two people. Use names only inside quoted spoken dialogue.
- Other entity kinds compile in image and video prompts as follows. A Location reference adds only its description, never its name, because a name such as `Lin Xiao's bedroom` can put a person into an empty room. A Prop reference keeps its name unless the name contains a character's name or alias; then only the description is added. A Style reference (`@{film-style}`) adds the short cue from the base variant and attaches the style image, as `Style reference` when the model has that slot and otherwise as the lowest-priority `Reference image` with a note that it supplies only the style. `@{film-style#image}` attaches the same image without the cue. See [Style cue and art bible](03-semantic-library-and-entities.md#style-cue-and-art-bible).
- `project_model.prompt.character_name` (warning) appears in image and video prompts when `@{character#name}` is used outside quoted dialogue, or when the display name or an alias of a Character entity resolvable in the node's scope appears as plain text outside quoted dialogue (plain-text matching ignores names shorter than two characters). It also covers the text that references expand to, such as a location description that mentions a character; in that case, edit the entity's description. The warning carries the character name and recommends `@{…#image}` with a look description. It does not block compilation or generation. Quoted dialogue is text inside `“”`, `「」`, `『』`, `""` or `''`.
- Generation prompts never reference documents or sections; the needed script or storyboard content is written directly into the prompt.
- Reserve `<inputs>` for structural slots such as `first-frame`, `last-frame`, `control-pose`, `inpaint-mask`, `control-depth`, `style-reference`, `background-audio`, and `lip-sync-audio`, plus `sequence` for ordering links that pass no frame.
- When the same prompt also references an explicit visual media of an entity or variant (for example `@{A/default/full-body}`), Openflow keeps the bare reference's visual description text (and the name for the kinds that keep it) but does not also attach its default primary image. Explicit `#image` selectors, audio or voice media references, and explicit `<inputs>` bindings are unaffected.
- Some models cannot combine different input role groups in one generation, for example first-frame or last-frame with reference images or audio (MiniMax H3 has separate `fl2va` / `ref2va` weights; Seedance 2.5 and Google Gemini Omni 1.2 enforce the same mutual exclusion). When you click generate, Openflow rejects those combinations before sending a request and explains which two roles conflict (media referenced with `@` in the prompt counts too); the Inspector Inputs panel also shows an inline warning as soon as active `<inputs>` violate the active model's capability or mutual-exclusion rules. Oversized reference images are automatically re-encoded to stay under the model's per-role byte limit.

When an inline or `<inputs>` reference, including one with a frame selector such as `#last`, points to an upstream generation node that has not generated or adopted an output yet, `Preview compile` still succeeds: it shows the compiled prompt text, lists pending slots with `Pending upstream`, and displays an `upstream_output_pending` warning whose `Jump to definition` action locates the upstream node. A single-node generation run does not silently drop the pending reference; it stops with the `upstream_output_pending` error and names the node to generate first. Cascade runs build the dependency edge automatically and execute the upstream layer first.

Explicit `<inputs>` diagnostics distinguish the cause instead of reporting a generic missing-reference error:

| Diagnostic code | Meaning |
| :--- | :--- |
| `unsupported_input_role` | The selected model does not accept the input role (`field` is the role). |
| `incompatible_input_media` | The referenced media type or frame/range selector does not match the input role (`field` is the role, `expected` is the required media type). |
| `upstream_output_pending` | The referenced upstream generation node has no adopted output yet (`field` is the node display name, `expected` is the role). |
| `mutually_exclusive_roles` | Two input roles cannot be combined for the selected model (`field` and `expected` are the conflicting roles). |
| `no_variant_media` | The referenced entity or variant has no media for the role. |
| `missing_output` | Another referenced object has no adopted output for the input. |

### Outfit or Alternate Look References

To try an outfit or alternate look without attaching the character's primary image, keep the look in a canvas `Image node` with a clear label rather than adding it to the entity. In the generation prompt, type `@` and choose the character's `description only` row to insert `@{A#desc}`, then choose the image node from the `This canvas` group to insert its direct media reference such as `@{media:imports/outfit.png}`. The prompt then carries the character description and the canvas image, without sending the character's primary image as a reference.

Use the entity's own variants instead when the look is used across multiple canvases: add the look as a variant with its description and media so every canvas and reference can target `@{A/variant}` consistently.

## Generation Recipe Editor (`Inspector`)

Selecting a generation node opens the focused **Generation recipe** editor in the right-panel `Inspector`. The sticky header holds `Back` and `Forward`, the editable `Name`, the generation kind tag, `Locate on Canvas`, and `Send to Assistant`. The scrollable body shows the prompt and model selection; identity and advanced controls stay collapsed under **Identity & Advanced**. When the node was created from an entity in this session, or its prompt references an entity or variant, a `For: <entity name>` link appears above the prompt; clicking it opens that entity (or variant) in the Inspector and adds the current node to history.

- **`Output`**: When the node has an adopted output, an `Output` block appears near the top of the generation recipe. Video outputs show the extracted poster, a Play badge, and the duration; image outputs show the image; audio outputs show a compact row with the file name and duration. Clicking the block opens the same preview as the canvas card, and the `Show in Finder` / platform file-manager action reveals the output file on disk. When there is no output yet the block is omitted; running progress and failure messages keep their existing states.
- **`Prompt`**: Defaults to about four lines (scrollable); use **Expand prompt** / **Collapse prompt** below it to switch between four and eight lines. It supports live `@` autocomplete for project entities, variants, nodes, and `#selectors` (including `#t=`, `#f=`, `#at=` frame templates for videos); it never offers documents or document sections, so write the needed script or storyboard content directly into the prompt. The hint line shows `@ reference · ⌘↵ save` on macOS and `@ reference · Ctrl+↵ save` elsewhere. Below it, an action row holds `AI help` immediately before `Save recipe` (`Cmd/Ctrl+Enter`; highlighted in the accent color when the recipe has unsaved changes) and `Preview compile`; see [AI Prompt Help](#ai-prompt-help). `Save recipe` writes pending edits immediately, and `Preview compile` compiles without spending credits. Clicking a reference chip opens the reference details editor; `Cmd`-click on macOS or `Ctrl`-click elsewhere, as named in the chip's hover tooltip, opens the referenced entity or variant in the Inspector through history while preserving the caret and chip selection.
- **`Provider` and `Model`**: Two cascading dropdowns list only the configured providers and models for this node's kind (image, video, or audio). Choosing a provider immediately selects its first available model, and changing the model reloads **Model parameters** right away. Parameters the new model rejects are reset to that model's default (or removed when it has no default) in the same undoable edit as the model switch; accepted values are untouched, unknown parameters are left unchanged, and one toast lists each adjustment (`Adjusted unsupported parameters: Resolution 768p → 720p`). A provider or model ID stored in the recipe but missing from the configured list stays selectable and is marked `(unavailable)` instead of being dropped. Providers contributed by plugins appear after the plugin is installed and its media provider is added in **Settings > Media models**. Audio results from plugin providers are WAV only; Openflow does not transcode audio.
- **`Inputs` panel**: A focused visual editor for the node's `<inputs>` model input bindings. It holds only actual model inputs; `sequence` ordering links have their own **Shot sequence** section below. Its header shows a compact model input capability strip read from the active model schema (for example `First frame · Last frame`, `Reference image ≤ 9 (excludes First frame / Last frame)`), plus an inline warning banner whenever active bindings violate model role support, per-role limits or mutual-exclusion rules, and an empty-state note that references in the prompt still compile automatically. Each binding renders as a compact card with a thumbnail or a typed placeholder icon, a role badge, the target display name, a compact icon-only locate button (`Jump to definition`), and a remove `×` button. The locate button selects a matching media node on the current canvas, opens the owning entity in the `Inspector` and reveals it in the `Library` when the media belongs to an entity or variant, selects a project media file in the `Files` tab, or otherwise shows a notice that the definition could not be found. Image, entity primary image, and video targets resolve a framed thumbnail — including adopted video outputs from upstream generation nodes and direct video media — while pending upstream targets use typed placeholder icons. Media targets resolve their display name from the active canvas first and fall back to the file name; when the display name differs from the file name, the row shows `Name · file name`. For video targets, a single-row frame dropdown offers `Last frame`, `First frame`, `Specific time`, and `Specific frame`; the closed dropdown also shows the time of the frame in use, for example `First frame (0.00s)` or `Last frame (t=4.96s)`. Choosing `Specific time` or `Specific frame` shows a compact inline value on the same row (for example `13.5s` or `Frame 24`); clicking that value reopens its inline time or frame input. The `+ Add input` dropdown lists only the model input roles supported by this node (for example `First frame`, `Last frame`, `Reference image`, `Reference video`); choosing a role opens the centered **Add Reference image** picker dialog. The dialog has role chips to switch roles without closing, an auto-focused search field (`Search by name, ID, or file name`), source filters (`All`, `Entities`, `Canvas`, `Nodes`, `Media`) with counts, and a scrollable thumbnail grid listing every eligible entity, variant, generation node, project media item, and plain media node on the active canvas. Each card shows an image or video thumbnail or typed placeholder, a truncated title and subtitle, an `Added` checkmark when the target is already bound to that role, and a tooltip with the full title and target; canvas media candidates bind to their canonical `@{media:...}` address. Single-value roles (`First frame`, `Last frame`, `Inpaint mask`, `Depth control`, `Pose control`, `Voice reference`, `Background audio`, `Lip-sync audio`) bind immediately when you click a card, while multi-value roles (`Reference image`, `Style reference`, `Reference video`, `Audio reference`) toggle a selection in pick order, bind on double-click, and show an `N selected` count with an `Add N` action.
- **`Shot sequence` panel**: Video generation nodes show a dedicated `Shot sequence` section directly below `Inputs`, with the muted caption `Controls storyboard layout and film assembly order only; sends no frames to the model.` Each `<ref role="sequence" target="..." />` binding renders as a compact single-row card with a video poster thumbnail or a typed placeholder while pending, the target display name and canonical ID, a `Jump to definition` icon button, and a `Remove previous shot` icon button; there is no frame-mode selector. `+ Add previous shot` opens the **Add previous shot** picker with a search field, source filters, and a thumbnail grid focused on video nodes and video media, without the model-input role chips. Sequence bindings remain narrative ordering links only and keep driving storyboard arrangement and film assembly ordering.
- **`Model parameters`**: A disclosure, expanded by default when the model schema has fields, generated dynamically from the selected model's schema with `required` markers, `default` values, allowed enums (`one of`), numeric `range`, and character limits (`up to N characters`). A parameter whose current value the selected model rejects is marked as a field error with the current value and the allowed values or range (for example `Resolution "768p" is not supported by the current model; allowed: 1080p, 720p`), and the same localized message is carried into run diagnostics. Unsupported fields also appear as `Not accepted by this model` with a one-click `Remove incompatible parameters` fix. Under the schema controls, the default-collapsed **Advanced parameters** disclosure opens a lossless `key=value` editor (one entry per line, with an example in the hint) that includes unknown or extra parameters, preserves values containing `=`, and expands automatically when unknown parameters are present. While the schema is loading, unavailable, or has no fields, this editable `key=value` editor is shown directly as the fallback; the inline scratch generation section for entities uses the same fallback and schema controls. Editing parameters never rewrites the prompt or its `@{...}` references.
- **`Preview compile`**: Compiles the recipe without spending credits, showing the compiled prompt text (with the exact model-native markers; labeled `Compiled prompt, before translation` when the prompt will be [translated before sending](03-semantic-library-and-entities.md#translating-video-prompts-before-sending)), deterministic recipe fingerprint, number of bound slots, whether media inputs are `content bound`, `content not yet bound`, or `Waiting for media facts`, and any pending upstream slots marked `Pending upstream` with an `upstream_output_pending` warning. The compiled prompt supports text selection (drag to select any portion and copy with `Cmd/Ctrl+C`) and one-click copy via its `Copy compiled prompt` button, which copies the raw compiled prompt without Markdown interpretation. Compiled slots are shown as visual cards with a localized role tag (`First frame` / `Last frame` / `Reference image` / `Reference video` / `Audio reference`), a transform badge when relevant (`Last` / `First` / `13.5s` / `Frame 24` / `90%`), a local image or video thumbnail or a clean pending-upstream/pending-media icon placeholder, the target display name, and a jump-to-source button. The preview renders in a collapsible panel whose header summarizes the status (`Waiting for media facts`, the fingerprint and bound-slot summary, or `Does not compile` with the diagnostics count). While expanded, the toggle button reads `Hide preview`; the panel header also folds or unfolds it, `Refresh preview` recompiles on demand, and `Close preview` removes the panel. While the preview is expanded, editing the unsaved prompt draft refreshes it automatically (debounced while typing, immediately after accepting or editing a reference); saving the recipe or editing inputs also refreshes an already-open preview in place without forcing it open. A collapsed preview stays collapsed when compilation finishes or is still waiting for media facts, a compile error automatically expands the panel so diagnostics are visible, and a preview you never opened stays closed when compilation succeeds.
- **`Save recipe` (`Cmd/Ctrl+Enter`)**: Writes the updated recipe file atomically to `canvases/<canvas>/nodes/*.xml`. The footer's **`Generate Image`**, **`Generate Video`**, or **`Generate Audio`** button saves pending prompt, provider, model, and parameter edits first, then generates only this node using the current upstream output without running upstream or downstream nodes. If the plan contains an error-level diagnostic (for example a rejected parameter value or a missing upstream output), the Inspector shows the localized reason in its error banner and toast, does not start the node, and does not open the Run Bar. A locked node reports `This node is locked; unlock it before generating`. Generated takes enter the node's candidate takes strip for you to adopt manually.
- **Missing or unavailable models**: A recipe that does not save both a provider and a model shows one warning, `No model configured`, with the hint `Choose a provider and model, or configure a default model in Settings.`; its footer generation button (**`Generate Image`**, **`Generate Video`**, or **`Generate Audio`**) stays disabled with that hint as its tooltip until both a provider and a model are selected. A recipe whose saved provider and model are no longer served shows only the single unavailable-model warning, never both warnings at once. After the model choices for the node's generation kind (image, video, or audio) have loaded successfully, if the saved provider and model pair is not available for that kind, clicking the footer generation button sends no request, and the Inspector shows `The selected model is unavailable; choose another model or check its provider in Settings` in an error banner and a toast; while a single-node generation from the Inspector is in progress, clicking `Generate again` shows the same error and queues nothing. While model choices are loading, the `Provider` and `Model` dropdowns are disabled and use `Loading models…` as the placeholder; otherwise, unless the recipe is being saved or a generation is being started, the `Provider` dropdown is enabled and `Model` is enabled once a provider is selected, so you can choose another available provider or model. `Save recipe` and `Preview compile` remain available unless the recipe is being saved or a generation is being started, and once you choose a matching available provider and model, you can generate.
- **Running**: While this node is queued or generating, the header badge switches to `Queued` or `Generating`, a compact status banner appears at the top of the generation section with stage, elapsed time or progress when available and a `Cancel` button, and the footer swaps the button for a running indicator and `Cancel`. While a node is generating, click `Generate again` next to `Cancel` to save pending recipe edits and queue another take; queued takes start automatically one after another, the footer shows how many are queued, and `Cancel` stops the current generation and clears the queue. After you click `Cancel`, the state switches to `Cancelling…` and the cancel button is disabled until the provider answers. When the provider confirms remote cancellation, or when nothing was submitted, the node returns cleanly to idle with no error. When the provider cannot confirm cancellation, Openflow stops waiting and shows `The result status is unknown. Check the provider console before retrying.`, keeps the saved remote task checkpoint, and does not resume polling automatically; a confirmed-cancelled record cannot be resumed.
- **`Identity & Advanced`**: Collapsed by default; holds the ID, `Change ID`, ID details, aliases, reference count, diagnostics, and the hold-to-confirm delete action.

### AI Prompt Help

Select a generation node and click `AI help` next to `Save recipe` and `Preview compile` to open the inline prompt-help bar under the prompt editor. The action is disabled on a locked node with the tooltip `Unlock this node to use AI help` and while the node is saving or generating with the tooltip `Finish saving first`.

- **Describe the change**: Type an instruction in your own language in the input (`Describe the image you want…`) or use the quick chips. You don't need to write in the language of the prompt. `Write it fully` writes a complete prompt around the existing references, including when the prompt contains only `@{lan#desc}`; `Match neighbors` rewrites only the opening and ending so the shot joins the ones around it, and appears on video nodes when the canvas has more than one; `Add detail` extends the description; `More cinematic` strengthens lighting, lens and framing; `Shorter` condenses the text; `Change scene…` selects the scene-change intent and focuses the input, then sends once you type the new scene. The immediate chips send a turn even when the input is empty; any other chip or a send clears a pending `Change scene…` intent.
- **Mentions**: Type `@` in the bar to insert project entities, variants, media, the current canvas image group, and built-in or project templates through the shared mention picker. Entity and variant mentions insert `@{...}` references; templates and canvas image mentions appear as removable chips and are expanded into the turn.
- **Neighboring shots**: On a video node, every turn includes the shots right before and after it in [shot order](07-creative-studio-workflows.md#shots-and-order): their prompts, the last frame of the previous clip and the first frame of the next one, so the assistant can write an opening and ending that join them. A shot without a clip contributes its own `Last frame` or `First frame` input instead, and a next shot that starts from this shot's own picture contributes only its prompt.
- **Prompt language**: MiniMax H3 and Google Gemini Omni expect English. When [`Translate video prompts to English before sending`](03-semantic-library-and-entities.md#translating-video-prompts-before-sending) or `Keep my wording in its original language` applies to the video, `AI help` writes the fixed parts of the format in English and the description in your language. Otherwise it writes new prompts for these models in English. Spoken lines and on-screen text keep their own language, and the reply sums up the opening, action and ending in your language. A small edit keeps the language the prompt already has. To get another language, say so in the instruction.
- **Proposals, not writes**: The assistant proposes a complete prompt and never modifies the node file. A valid proposal appears as an inline word-level diff over the prompt editor headed `Proposed prompt`, with reference chips and added or removed spans highlighted. Use `Edit prompt` to return to the editor, `View changes` to show the diff again, `Accept` to write the proposed prompt to the node, `Discard` to reject it without writing, or `Refine` to focus the input for a follow-up instruction. `AI's change note` is the assistant's own one-sentence account of what it changed; to see what the whole prompt now says, use [Read Back in Your Language](#read-back-in-your-language). Accepting writes the node prompt once as one project undo step and shows an `Undo` toast. An invalid proposal shows localized diagnostics with `Refine` and no `Accept`.
- **Live prompt and stale proposals**: The prompt in the editor, including unsaved edits, is the base of every turn. If you edit the prompt while a proposal is pending, the proposal shows `The prompt changed since this proposal. Refine to update it.` and `Accept` is disabled until the live prompt matches the proposal base again or you ask the assistant to refine it.
- **Keyboard**: `Enter` sends the turn unless the mention picker is open; `Shift+Enter` inserts a new line; `Esc` closes the mention picker first and then closes the bar while keeping an undecided proposal in the session; `Cmd/Ctrl+Enter` accepts a valid pending proposal while the diff or proposal action row has focus. While the prompt editor itself has focus, `Cmd/Ctrl+Enter` remains `Save recipe`. During a run the send button becomes `Stop`, then `Stopping…` and `Stopped` when cancelled, keeping partial text; a failed turn shows an error alert with `Retry` when retryable. With no text model configured, the bar shows an explanation and disables sending.
- **Open in Assistant**: Click `Open in Assistant` to switch the right panel to the Assistant on the same session file; the conversation and proposal card appear there with `Apply` and `Discard`, and applying writes the same node prompt and updates the Inspector. Reopening the node restores the conversation. Changing the node display name keeps the conversation, changing the node ID moves it, and deleting the node leaves the conversation in Assistant history so a new node with the same ID starts fresh. The inline bar disables its actions with a reason if the node becomes locked or is deleted while open.

### Read Back in Your Language

On a video generation node, expand `Read back in your language` below the prompt to check what the prompt actually says without reading it in the model's language. It also works on locked nodes and never changes the prompt.

- **Choose what to read**: `Current prompt` covers the text in the editor, including unsaved prompt edits. While AI help has a valid proposal, `Proposed draft` appears next to it, so you can read the proposal before you accept it. The line below names the prompt being read. A readback covers saved parameters, models and inputs only. While one of these has unsaved changes, the readback shows `Out of date` and `Read back` is unavailable until you click `Save recipe` or finish editing the input.
- **Read back**: Click `Read back` to send one request to the text model selected in the Assistant. Nothing is sent when you expand the section, edit the prompt or receive a proposal. The request contains only the compiled prompt before any translation to English, the ordered list of its inputs with the selected frames, and your interface language. It leaves out the storyboard, your instructions, the change note, the conversation, file paths and the media itself. Click `Cancel` to stop it.
- **What you get**: `Join`, `Opening`, `Action`, `Ending`, `Contact` and `Speaker` in your interface language, and `Dialogue, word for word` and `On-screen text, word for word` in their original language. Anything the prompt leaves out shows `Not stated in the prompt`. The matching `Storyboard` cells appear under each field when exactly one storyboard document lists the shot, and `Your latest AI help request` appears above them while AI help is open.
- **Exact wording differs**: Openflow compares exact wording itself, without a model. It lists storyboard lines and quoted on-screen text missing from the prompt, and quoted wording that differs between the prompt and the readback. A storyboard line counts when it has a speaker label (`Lin: Wait.`) or quotation marks. A note tells you when the shot has no storyboard, when its storyboard rows are ambiguous, or when the sound cell holds text that could not be compared.
- **Status**: `Not read back yet`, `Up to date` or `Out of date`. A readback goes out of date when the text, parameters, inputs, selected frames, the content of a referenced file, or the model changes. Returning to content you already read shows its readback again without a new request. Readbacks stay in memory until you close the project or quit Openflow. A readback still running when you close the project is dropped.

`Compiled prompt, before any translation` at the bottom shows the exact compiled text and its inputs. If the prompt is [translated before sending](03-semantic-library-and-entities.md#translating-video-prompts-before-sending), the video model receives an English version of this text, which is not shown here. A readback is an AI model's reading of the text. It does not check the generated video, and it can be wrong. To change the prompt, edit it or use `AI help`; the readback itself is not editable.

## Local Title Cards

`Openflow Local` → `Title card` is a free, local video model that turns a still image (or a solid color) plus optional overlay text into a video clip with FFmpeg. It needs no API key or network connection and appears in the `Model` dropdown alongside the other video models. Use it for intertitles and chapter titles, time or place stamps, photo memories with slow motion, freeze-frame captions, and end cards. Its output is a normal video take with a silent audio track, so Assemble Film joins it with other clips without breaking audio continuity.

A title card is a regular `<video-gen>` node whose asset is the node's `Text on screen` field plus an optional background image:

- **`Text on screen`**: The exact text drawn on screen, line breaks included. It is literal text: `@{...}` references are not expanded for this model, and writing them is rejected by the compiler. Leave it empty to draw no text. The placeholder shows `Twenty years earlier`.
- **Background image**: The `Picture` group's single background image slot binds `<ref role="first-frame" target="..." />`, so it accepts an entity image, a keyframe node, imported media, or a frame of a video node; for a video target, the frame selector offers `Last frame`, `First frame`, `Specific time`, and `Specific frame`. With no background image, the card uses the solid `Background color`.
- **Font**: Optional font family override; leave it empty for automatic selection. Chinese text requires a CJK-capable font and an FFmpeg build with the `drawtext` filter.

Selecting a title-card node opens a focused layout in the `Inspector`:

- **Preview frame**: A live preview at the node's aspect ratio renders the first second (or the middle of shorter clips). When no explicit `Aspect ratio` is set, the node uses the project canvas aspect ratio. It refreshes after changes to the text, parameters, or background image. While rendering, the previous frame stays visible dimmed with a small spinner; superseded requests are cancelled. If FFmpeg or a required font or filter is unavailable, the frame explains the problem, offers `Retry`, and adds `Open Settings` when FFmpeg or font settings may resolve it.
- **Grouped parameters**: Instead of one flat schema list, title-card settings are grouped as `Text`, `Picture`, `Timing`, and `Output`. Short choices use segmented controls, colors use swatches with a hex field, and seconds use compact number fields with an `s` suffix.

| Group | Control | Options or default |
| :--- | :--- | :--- |
| `Text` | `Text on screen` | Literal overlay text, line breaks preserved |
| `Text` | `Layout` | `Center` (default), `Lower`, `Top left`, `Bottom left`, `None` |
| `Text` | `Font size` | `Small`, `Medium`, `Large` (default), `Extra large` |
| `Text` | `Text color` | Hex color with color swatches; default `#FFFFFF` |
| `Text` | `Text style` | `Plain`, `Shadow` (default), `Box` |
| `Text` | `Text fade` | On by default; text fades in shortly after the clip starts |
| `Text` | `Font` | Optional font family override; empty selects automatically |
| `Picture` | `Background image` | One `first-frame` slot; `Choose image` opens the input picker |
| `Picture` | `Fit` | `Cover` (default), `Contain` |
| `Picture` | `Look` | `Original` (default), `Dim`, `Mono`, `Sepia`, `Blur` |
| `Picture` | `Background color` | Solid color when no background image is bound; default `#000000` |
| `Picture` | `Motion` | `Still` (default), `Push in`, `Pull out`, `Pan left`, `Pan right` |
| `Timing` | `Duration` | `5` s default, 0.5–60 s |
| `Timing` | `Fade in` / `Fade out` | `0.5` s each by default, 0–3 s |
| `Output` | `Aspect ratio` | Canvas aspect ratio when unset (fallback `16:9`), `9:16`, `1:1`, `4:3`, `21:9` |
| `Output` | `Resolution` | `720p`, `1080p` (default), `4K` |
| `Output` | `Frame rate` | `24 fps` (default), `25 fps`, `30 fps` |

Title-card edits save automatically after a short pause so the preview follows what you type or select; `Save recipe` and `Cmd/Ctrl+Enter` save immediately. The footer's main button reads `Render` instead of `Generate Video`: it is local and free, so no cost estimate is shown. Rendered takes enter the node's candidate takes strip, where you adopt one as usual.

Typical uses:

- **Time-jump title over an old photo**: bind an old portrait or location image as `Background image`, write `Text on screen` `二十年前`, set `Look` to `Sepia` and `Motion` to `Push in`, keep `Text style` `Shadow` and `Layout` `Center`, choose `Duration` `5` s, then click `Render`.
- **Place and time stamp**: use `Layout` `Lower`, `Font size` `Small`, `Text style` `Box`, and text such as `1937 · Shanghai` over a location image.
- **Chapter card**: leave `Background image` empty, set `Background color` to a dark tone and `Text color` to a warm light tone, and write a two-line chapter title.
- **Freeze-frame end card**: bind a video node's `Last frame` as `Background image`, add `Look` `Dim` for readability, and write a caption such as `The End`.

## Run Bar and Candidate Takes

The **Generation run** bar coordinates layered planning, pricing, execution, and take selection for multi-node runs across upstream and downstream dependencies. The bar stays hidden while idle so the bottom-left of the canvas remains clear; click `Run selected` in the top bar when at least one generation node is selected, or `Run all` when no generation node is selected, to open it with a plan for those targets (every generation node on the current canvas for `Run all`). In every layout the top-bar action names the scope in its visible label. Generating a single node from the Inspector does not open this bar.

![Generation Recipe, Run Bar, and Candidate Takes](../assets/screenshots/en/semantic-generation.png)

### Planning and Layered Execution

1. Select one or more generation nodes on the canvas and click `Run selected` in the top bar, or leave no generation node selected and click `Run all`. The Run Bar opens and plans immediately for the selected targets (or every generation node on the current canvas), including required upstream generation nodes.
2. Openflow groups planned nodes into topological layers (`Layer N · M nodes`), schedules every selected unlocked target and required upstream generation node, reports locked nodes as `Skipped: locked`, and summarizes estimated costs (`quoted` vs `unknown`, or `Waiting for upstream`). A node with an error-level diagnostic shows `Will not run until fixed` together with the localized diagnostic message instead of `Will run`; a prerequisite still waiting for an upstream output shows `Waiting for the upstream node`.
3. Click `Run` to execute the planned layers in order, feeding adopted outputs into the next layer. Blocked nodes fail with their diagnostic and block their descendants while independent branches still run. When the plan has more than one layer, the checkbox `Pause after each layer` appears next to the button and is checked by default: the run pauses after each layer finishes (`Layer N finished. Choose takes, then continue.`) so you can inspect and adopt candidate takes before clicking `Continue` to submit the next layer. Clear it to run every layer without stopping; Openflow then adopts each layer's output automatically. Every new plan starts with the checkbox checked again. Plans with only one layer do not show the checkbox. When no scheduled node can run, the button and checkbox stay disabled and the hover tooltip reads `Fix the blocked nodes before running`.

If a provider's live price differs from the plan at execution time, Openflow uses the actual provider price and continues without an extra confirmation step. The quoted video price does not include the text request for [translating a prompt before sending](03-semantic-library-and-entities.md#translating-video-prompts-before-sending). Changing that switch while a plan is open plans the run again.

A run follows the recipe it was planned with. If you change a planned node's prompt, parameters, model (including an inherited project default), or referenced assets, or the [prompt translation](03-semantic-library-and-entities.md#translating-video-prompts-before-sending) setting that applies to it, after planning, the run stops with `The plan is out of date` before submitting the layer that contains the change; plan the run again to use the new recipe. Results from earlier layers are kept. Adopting takes from an earlier layer of the same run does not make later planned nodes stale.

Clicking `Cancel run` stops new submissions, automatic take adoption, and later layers. Unsubmitted nodes are marked `Cancelled`, already completed node outcomes are kept, and results that finish after cancellation stay in `Candidate takes` without being adopted automatically. If a provider cannot confirm cancellation of an accepted task, that node ends as needing checking (`The result status is unknown. Check the provider console before retrying.`) without automatic polling resume.

### Dismissing the Run Bar

Click the `Close` (`×`) button in the Run Bar header, or press `Escape` while the bar is focused, after the plan is ready, when a run finishes, or when a run fails. The bar returns to idle and clears its plan, quote, outcomes, and error. The close button is unavailable while a plan or run is active or an approval is pending; use `Cancel run` first.

### Finished Summary, Failure Details, and Retry

When a run finishes, the header reports `Completed`, `Run failed`, `Completed with issues`, `Run blocked`, or `Run cancelled` with a matching status dot, and the summary line counts succeeded, failed, blocked, and cancelled nodes. Each outcome row shows its node name and status badge; failed and blocked rows also show a single-line localized diagnostic reason, and hovering the row reveals the complete message. Click any outcome row to center and select that node on the canvas and open its Inspector so you can fix the recipe or prompt; the outcome list stays open while you visit several nodes or change the canvas selection, until you close the bar or start a new plan.

When at least one node failed, was blocked, was cancelled, or needs checking, `Retry failed` plans a new run with only those nodes as targets, following the usual quote and layered-run options. Use `Close` or the header `×` to dismiss the bar.

### Adopting Takes (`Candidate takes`)

Every generation run stores its outputs in the node's **Candidate takes** strip (`CandidateStrip`). Image takes appear as cards with a thumbnail at the top that shows the full composition without cropping; the spec, timestamp, cost, auto-clean countdown, and action buttons sit below the image. In a short window with enough width, media take cards switch to a wider compact layout with the thumbnail on the left and the spec, timestamp, metadata, and action buttons beside it on the right; adjacent takes scroll horizontally. Video takes show a poster frame with a play icon and duration badge, and audio takes show a media type placeholder.

While the node is generating, the strip switches to `Running` and shows `Generating new candidate results…` above any existing takes until the run finishes, then returns to `Awaiting your choice` when takes are available.

- **Preview a take**: Click a previewable take's thumbnail, or its `Preview` button, to select the take and open the media viewer; video and audio takes play in the viewer. You can also select a take and press `Space` to open the viewer. Image takes open with filmstrip or `←` / `→` navigation across all previewable image takes; the viewer also supports zoom and pan, and side-by-side or slider comparison. Clicking the footer text below the thumbnail only selects the take and does not open the viewer.
- **Compare image takes**: When at least two previewable image takes are available, the strip header shows a `Compare` button. It opens the viewer comparing the selected image take with the next image take (or the previous one when the last take is selected).
- Click `Adopt` (shown as `Adopt only` when an entity target is suggested) to promote a take to the node's active `#output` (undoable via `Undo`). Adopting another take replaces the current adoption: the previously adopted take returns to the candidate list as an ordinary take with the usual 7-day trash countdown and can be adopted again. For image takes, use the `Save to entity…` dropdown to add the image to an entity's media list or set it as the primary image; when an entity target is suggested, the **Adopt and save to** button names the target and adopts and saves in one step.
- **Discard takes**: Each non-adopted take has a `Move to trash` icon button in its card action row; with a take selected you can also press `Delete` or `Backspace`. Discarding hides the take from the strip immediately with a short exit transition and lists it in `Trash`. Adopted takes cannot be discarded—their action stays disabled and the tooltip explains `Adopted results can’t be moved to trash`. The strip header shows `Discard other candidates` whenever the node has an adopted take and at least one other take; it moves every non-adopted take to the trash in one go.
- **Undo and trash feedback**: After a discard, an 8-second `Undo` toast appears with `Moved to trash` or `Moved N candidates to trash`, alongside `View trash` to open the Trash panel. `Undo` restores the discarded takes to the node's candidate strip; failures show a localized error toast. A discard in progress blocks repeated submissions. When a demoted take's output file stays in `media/outputs/` because it is still referenced (for example by a checkpoint or entity), discarding hides the take from the strip with a 5-second confirmation toast and leaves the referenced file on disk without `Undo` or `View trash`.
- **Cleanup countdown**: Superseded and unadopted takes keep their 7-day retention and show `Auto-cleans in N days` (`1 day` uses the singular wording). Discarding is separate from adoption and can be undone from the toast.

## Node States

Generation nodes show actionable status badges derived from their adopted output, recipe diagnostics, and lock state:

| Status Badge | Meaning |
| :--- | :--- |
| `No result yet` | The node has not produced an adopted output yet. |
| `Needs a fix` | The recipe has a blocking diagnostic (missing required parameter, broken reference, or incompatible model field). |
| `Locked` | Explicitly locked by you; protected from cascade runs and AI inline edits. |

## Generating Indicators on Cards, Inspector, and Candidate Takes

When any generation node is queued or actively generating, Openflow shows that state consistently across the canvas card, the Inspector, and the candidate takes strip:

| Surface | Queued / Generating display |
| :--- | :--- |
| Canvas card (`Image`, `Video`, `Audio`) | Shows the `Queued` or `Generating` status with elapsed time or progress when reported in the metadata row at Full and Compact, or as a tooltip-bearing state dot on the icon or preview at Minimal and Glyph, together with the `GenerationFrame` placeholder (`16:9` for image and video, compact `16:5` for audio). At Full and Compact, the placeholder has a slow breathing aura that holds still while you pan or zoom. Within those tiers, the running frame or state dot remains visible. |
| Canvas connections | While a card is generating, the `Input` and `Prompt` connections that lead into it glow, and a bright dot travels along each one once when the run starts. `Sequence` connections and connections into queued cards do not glow. See `Connection animation` in [Chapter 11](11-settings-and-customization.md). |
| Inspector | Switches the header badge to `Queued` or `Generating` and shows a compact inline status banner (`Queued for generation…` or `Generating this node…`) with stage, elapsed time or progress when available and a `Cancel` button. |
| Candidate takes | Switches the strip to `Running` and shows `Generating new candidate results…` above existing takes. After completion it returns to `Awaiting your choice` when takes exist, or `No candidate takes` when none exist. |

## Context Menu, Clipboard, and Inline AI Prompt (`Cmd/Ctrl+K`)

Right-click empty canvas space to open the canvas-level context menu:

- `Add node` opens the creation submenu with `Media` and the generation node types.
- `Paste` (`Cmd/Ctrl+V`), `Select All` (`Cmd/Ctrl+A`), `Undo` (`Cmd/Ctrl+Z`), and `Redo` (`Cmd/Ctrl+Shift+Z` / `Ctrl+Y`) act on the canvas and are disabled when unavailable.
- `Fit view` (`Cmd/Ctrl+0`), `Reset zoom` (`Cmd/Ctrl+1`), and `Snap to grid` (`Alt+Shift+G`) adjust the viewport and snapping; `Arrange canvas` (`Alt+Shift+F`) arranges the canvas or the current selection.

![Canvas Background Context Menu](../assets/screenshots/en/canvas-context-menu.png)

Right-click any canvas card or multi-selection to open the **node context menu**:

- `Copy address`: Copies the `@{...}` semantic reference address(es) to your clipboard.
- `Arrange`: Opens `Smart arrange`, `Arrange horizontally`, `Arrange vertically`, and `Arrange in grid` for the selected cards.
- Plain media node actions: `Preview` (when populated), `Copy reference` (copies the canonical `@{media:...}` reference and shows a toast), `Replace file…` or `Choose file…`, `Rename…` (`F2` with the card selected), and `Delete`.
- `Delete`: For a single generation node card, opens a destructive confirmation showing the node's display name and reference count when references exist; confirming trashes the node file and its results and leaves an `Undo` toast. When no references exist it deletes directly. For a free-form `Media` or `Note` card, `Delete` removes the card from the canvas file.

![Canvas Node Context Menu](../assets/screenshots/en/canvas-node-context-menu.png)

When an installed plugin declares node actions for the selected node's media type, the node context menu adds a **Plugin actions** submenu so you can dispatch plugin workflows directly from the card (with an explicit network confirmation dialog if the action contacts external origins; see [Chapter 10](10-models-connectors-and-plugins.md#plugin-actions-and-status)):

![Plugin Actions Submenu in Canvas Node Context Menu](../assets/screenshots/en/canvas-plugin-node-menu.png)

### Clipboard and Undo/Redo

- `Cmd/Ctrl+C` and `Cmd/Ctrl+V`: Copy and paste selected canvas cards. Pasting generation cards clones each node file with a new scoped ID and layout entry; free-form cards are copied around the drop point.
- `Cmd/Ctrl+A`: Select all cards on the current canvas.
- `Cmd/Ctrl+Z` and `Cmd/Ctrl+Shift+Z` (or `Ctrl+Y`): Undo and redo canvas edits.

### Canvas Inline AI Prompt (`Cmd/Ctrl+K`)

Select one or more canvas nodes and press `Cmd/Ctrl+K` (while focus is on the Workspace canvas) to open the **Canvas Inline AI Prompt** bar (`Edit selected nodes with AI (Cmd/Ctrl+K)…`).

- Type a natural-language edit instruction (for example, *"Shift all selected shots to warm sunset rim lighting"* or *"Tighten camera framing to medium close-up"*) and press `Enter` to send the targeted edit to the AI Assistant.
- Locked nodes are automatically respected and excluded from edits; if every selected node is locked, Openflow alerts `All selected nodes are locked and protected from edits`.

---

[← Previous: Semantic Library and Entities](03-semantic-library-and-entities.md) | [Index](README.md) | [Next: Documents and Scripts →](05-documents-and-scripts.md)

## Creating Generation Nodes and Saving Entity References

From the canvas toolbar, pressing `Tab`, or the `Add node` submenu of the empty-canvas context menu, you can create plain media nodes from the `Media` submenu (`Image node`, `Video node`, `Audio node`, or `Import media file…`) or directly create **Image**, **Video**, or **Audio** (Speech TTS, Music, or Sound Effect) generation nodes. New generation nodes inherit project default models by default and commit the node file and its canvas layout entry in a single undoable transaction. An image generation node created from a character, location, prop, or style entity starts with the same default prompt for that kind as [generation in the Inspector](03-semantic-library-and-entities.md#generating-entity-images-in-the-inspector); edit it before you run the node. Empty media placeholders commit in one undoable transaction as well.

To save a generated image as an entity reference asset, explicitly choose **Save to entity...** or **Adopt and save** on a candidate take or adopted output, choosing either **Add to media list** or **Set as primary image**. Regular adoption and generation runs never modify entity assets.
