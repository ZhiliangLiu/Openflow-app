### Reference source and interface presentation

Reference source, chat history and structured input store ID addresses. The interface resolves the same address through the current project's semantic snapshot and produces a display path. Editing a name writes only the object's own `name`; when the snapshot updates, every related Chip is redrawn at once, and the file holding the reference and its undo history stay unchanged. Changing an ID goes through the `semantic_rename` project transaction. The agent reads and writes raw IDs, and calls `semantic_query` to find a candidate ID by name or alias before referencing it.

#### Display path

The Chip joins the name path and the selector label with 「 · 」. The name comes from the resolved object; raw media comes from the media entry's name in the snapshot, falling back to the decoded file name when unnamed. Object names, titles and aliases are all user content. The following application vocabulary and the label templates that carry numbers are localized through `t!`.

| Source form | Presentation |
|---|---|
| Bare entity, bare `/default` | The entity name, such as 「林霄」. Both are the same base target. |
| Entity variant, variant media | 「林霄 · 老年」 or 「林霄 · 少年 · 雨夜片段」. When a member path or selector explicitly writes `/default`, the base variant name is shown. |
| Doc, doc section | 「客栈」 or 「客栈 · 转身」; a section uses the heading text with the anchor removed. |
| Generation node, time marker | 「转身」 or 「转身 · 转身定格」. |
| Raw media | The media display name or file name, such as 「雨夜片段.mp4」. |
| `#name`, `#summary`, `#desc`, `#image`, `#output` | Append 「名称」「摘要」「描述」「图」「产出」 (name, summary, description, image, output) after the object path. |
| `#first`, `#last` | Append 「首帧」「尾帧」 (first frame, last frame). |
| `#t=2.4s`, `#f=0`, `#at=0.125` | Append 「2.4s 处的帧」「第 1 帧」「12.5% 处的帧」 (the frame at 2.4s, frame 1, the frame at 12.5%); the Tooltip keeps the zero-based original frame number and the exact address. |

A valid reference shows the name path; while media facts are pending confirmation it keeps the name and shows an accessible waiting state. When the reference cannot be resolved or the selector is invalid, the original ID address is kept in an error style with 「重新链接」 (relink) and the available fixes. Inline code, fenced code and ranges excluded by the DSL keep their original text. Valid and pending Chips are width-constrained by the line content area; when the name is too long they keep the last-level name and the selector, compress the middle levels and truncate by grapheme cluster. The Tooltip and the details opened from the keyboard show the full name path, the raw ID/selector address and the state together; a broken item whose name can be determined gets it added in the details. A screen reader reads 「实体 林霄，变体 少年」 (entity 林霄, variant 少年) plus the selector or waiting state, and on a broken item says the reference is invalid and reads the raw address.

#### Editing, clipboard and find

- A Chip is an atomic inline decoration covering a source range. Left and right cursor movement skips it as a whole; a selection that partly falls in a Chip expands to the full source range. Backspace with the cursor to its right, Delete with the cursor to its left, or the delete key on a selected Chip removes the whole Chip on the first press, as a single undo step.
- Clicking a Chip, or pressing Enter on a selected Chip, edits the variant, media and selector in an anchored lightweight picker. Cmd/Ctrl+click jumps to the definition, and the keyboard can run the same jump from the details. Escape closes it and returns focus and the cursor to the reference; after an option is confirmed, one source patch replaces the whole range.
- Typing `@` in a text area that allows references opens completion. The index matches by name, pinyin, initials, alias and ID, showing the name on the main line and the ID as secondary text. Choosing writes the canonical `@{…}`, leaves the cursor after the Chip and produces one undo step. Dragging in a Library card from the same project goes through the same insertion transaction.
- IME composition is confined to the adjacent text range, and the candidate window appears at the actual position of the composition cursor; during composition the Chip's selection boundary is not recomputed and `@` completion does not trigger. After commit, decorations update by the affected source ranges.
- Every editor offers a 「显示源码」 (show source) action, toggled with Cmd/Ctrl+Alt+I while focus is in the editor. Source mode shows the same buffer as editable `@{…}`; the toggle itself does not write to disk or enter the undo stack, and keeps the source cursor position. Returning to name mode re-resolves and restores valid references plus pending and broken states; a cursor inside a reference snaps to the nearest boundary.
- Copying writes the private clipboard format `application/x-openflow-reference-fragment+json` carrying the source and the origin project ID. The default public `text/plain` in name mode uses the display name, so it pastes into other applications; source mode or 「复制源码」 (copy source) explicitly provides the raw `@{…}`. An Openflow paste in the same project prefers the private source. A private reference across projects follows decision 16; an `@{…}` in external plain text resolves against the current project, a valid reference regenerating a Chip and a broken one offering relink.
- Find matches displayed text by default, and a 「查找源码」 (find in source) option matches IDs, raw selectors and other text. When a result hits a reference, the whole Chip is highlighted. A plain replace, single or all, skips items that intersect reference source and shows the skip count; change the reference through the Chip picker, or edit the source directly in source mode. Literal text in code regions still follows the ordinary editing rules.

#### Presentation surfaces and implementation boundaries

| Surface | Presentation and operations |
|---|---|
| Inspector and node card prompt editor | The same atomic decoration and reference picker, with source toggling. |
| Markdown rich-text editor | Draws Chips from the non-code ranges the parser provides, keeping the original encoding, source and anchors. |
| AI chat input | Keeps the editing buffer's ID text and supports Library drag-in and same-project paste. |
| AI chat history | References in user and Agent messages render against the same snapshot. An ID the model wrote that does not exist renders as broken, with its diagnostic visible and relink available in an editable draft; past messages keep their original text. |
| Canvas card preview | Shares the read-only display path; focus or hover shows the full object and address. |
| Diagnostics and hover | A diagnostic's main text uses the known name and its secondary text lists the ID; an unknown object lists the raw address. Hover shows the full name path, source address, type, state and definition entry point. |
| Compiled prompt preview | Shows exactly the text and bound slots the compiler actually expands, with names following the compilation policy. |
| Version history diff | Raw text and IDs; an optional annotation shows the names under the corresponding commit snapshot, and the raw diff is not rewritten. |
| Candidate takes and task history | Shows the current name for objects that resolve. Historical run details keep the name hints of the time and the text actually compiled, offering the ID as a secondary copyable field. |

The built-in `rich-text` and prompt inputs share one atomic decoration contract over UTF-8 source ranges. The host passes the current buffer revision, non-overlapping ranges, and labels, interactive or read-only state and accessibility information derived from the snapshot. The editor owns source, selection, IME and undo; decorations keep the projection used for display and map selection, deletion and hit testing back to source positions. A modification request carries the expected text and revision, and edits on a stale decoration are rejected. The design references [Zed's crease, fold and inlay](#参考-zed-的实现) and is implemented independently under the GPL rules. When the current snapshot updates, only the visible references that depend on it are redrawn; a keystroke rescans only the affected blocks, and render must not synchronously scan files, fetch media or compile. The budget is p95 ≤16.7 ms for echoing existing input and p95 ≤2 ms for completion, verified per key on a 5k-symbol fixture with long prompts and consecutive Chips.

### Compile by context

**Inheritance and model validation.** A new node omits creative keys it does not override. Compilation first fixes the node's provider/model pair, then evaluates field by field: the node's explicit value → `creative_defaults`. Images and video use aspect ratio and resolution, video uses frame rate; every node may override these four; values that do not apply to the output type stay as creative context and need not reach the provider. When the model pair is missing, the user is asked to choose. The adapter maps applicable values to that model schema's parameters or constraints, then validates the combination together. If the model takes resolution as width and height rather than a tier, convert by ratio and then verify the size and alignment requirements; when the model's spec cannot express them, give a diagnostic. An applicable default the model cannot express or accept produces `generation.invalid_creative_default`, pointing at the manifest key and naming the affected nodes; an explicit override error points at the node parameter. Both the request and the quote stop at that diagnostic; the app neither drops the field nor switches to the model default. The fix is to override the field on the node or change the project default.

**Content language.** The neutral plan produced by compilation keeps the resolved `language`. When the adapter has a language field, it is validated against the schema and filled in; otherwise the corresponding content language requirement is added to the compiled prompt, keeping the user's original prompt and reference expansions. If the model declares a supported language range, both inherited and overridden languages must pass that validation. Preview, quote and the actual request are based on the same plan. The effective model and the inherited fields actually used take part in the recipe fingerprint. Changing the project name, project cover or a default overridden by the affected nodes does not make a node stale.

References are resolved and validated first. On validation failure the original text stays in the editor for diagnostics and generation is blocked; a pure display context does not start media probing just to validate dynamic positions.

Each cell below reads text / slot / fallback; `—` means none, and the letters are explained after the table.

| Target and form | Image generation | Video generation | Audio (TTS / score / sound effect) | Text generation | Structured input | Mention in doc expansion | Entity description | Chat turn | Editor Chip / hover / canvas / completion |
|---|---|---|---|---|---|---|---|---|---|
| Character root (base variant) or explicit variant | D/I/i | D/I/i | N/Aᵛ/i | D/Iᵛ/i | R | N/—/— | N/—/— | C/V/i | U |
| Location root (base variant) or explicit variant | D/I/i | D/I/i | D/—/— | D/Iᵛ/i | R | N/—/— | N/—/— | C/V/i | U |
| Prop and other roots or variants | D/I/i | D/I/i | N/—/— | D/Iᵛ/i | R | N/—/— | N/—/— | C/V/i | U |
| Style root or variant | S/Iˢ/i | S/Iˢ/i | S/—/— | S/Iᵛ/i | R | N/—/— | N/—/— | C/V/i | U |
| Voice root or variant | D/—/— | D/Aᵃ/i | D/Aᵛ+P/i | D/—/— | R | N/—/— | N/—/— | C/—/— | U |
| Explicit `#name`, `#desc`, `#summary` | F | F | F | F | R | N/—/— | E¹ | C/—/— | U |
| Bare reference to a doc root or section | B/—/— | B/—/— | B/—/— | B/—/— | R | N/—/— | E | C/—/— | U |
| Bare reference to a text node or `#output` | O/—/e | O/—/e | O/—/e | O/—/e | R | N/—/— | E | C/—/— | U |
| Bare reference to an image node | N/I/i | N/I/i | N/—/— | N/Iᵛ/i | R | N/—/— | E | C/V/i | U |
| Bare reference to a video node | N/I/i | N/Vᵣ→I/i | N/—/— | N/Iᵛ/i | R | N/—/— | E | C/V/i | U |
| Bare reference to an audio node | N/—/— | N/Aˡ/i | N/Aᵃ/i | N/—/— | R | N/—/— | E | C/—/— | U |
| `#output` of an image, video or audio node, media member, media path, time marker, `#image` or extracted frame | X | X | X | X | R | N/—/— | E | C/V/i | U |

Text:

- **N** The object's `name`; a media binding whose name is omitted falls back to its ID. Aliases and transliterations serve lookup only; they do not enter the compilation result and do not affect its fingerprint. A bare entity or bare `/default` shares the entity display name; an explicit alternate variant carries a breadcrumb, such as 「林霄·老年」.
- **D** N (description), which is just N when the description is empty. A location's description in an audio prompt is used as ambient atmosphere.
- **S** Same as D; when it lands in an ordinary image slot or plain text, `style: ` precedes the description.
- **F** The field's exact content. A missing optional summary is empty and gives a hint.
- **O** The currently adopted text output. A context that uses only the name does not require an existing output.
- **B** Expands the body of a doc or section; every reference inside expands as N, without recursive expansion of content and without binding media. This way a script line does not automatically insert an appearance description or take a reference image slot just because it mentions a character; only references the node itself writes explicitly bind media. `text-gen` may set `doc-glossary=true` to append one deduplicated glossary at the end of the prompt, listing the mentioned entity variants and their descriptions in order of first appearance in the body, still binding no media.
- **C** Each chat turn is deduplicated by canonical address and injected with one compact data card: ID, name, category, and a length-limited description, section excerpt or output summary. The card's content is frozen at send time, and the card is given to the model as data, not instruction.
- **U** Display only: name, address and a read-only preview descriptor; the Chip keeps the original reference text and shows the address when the target is missing.
- **X** Replaces the reference text with a neutral slot token, which a provider renders as, for example, 「图 1」 (image 1). A media member and `#output` bind their original type; an extracted frame gives an image, a range gives a segment of the same type, and an audio time point cannot be bound.
- **R** Produces no prompt text and binds to the selected role; see the role table below.
- **E** A target not allowed in an entity description. **E¹** Only an entity's and variant's `#name` is allowed in an entity description. A bare reference in an entity description takes only the other side's static name and does not expand its description, so mutual references form no cycle.

Slots:

- **I** Binds a reference image; when the target's main media or output is a video, takes the first displayed frame. **Iᵛ** binds only when the model supports vision and the node sets `vision=true`. An explicit image reference (`#image`, media member, extracted frame) is not limited by the `vision` switch on a vision-capable model. **Iˢ** prefers the dedicated style reference slot, falls back to an ordinary image reference when the model has none, and keeps the `style: ` description.
- **Vᵣ→I** Tries a reference video, then a first-frame reference image, then plain text.
- **Aᵛ** In the current TTS, score or sound-effect mode, binds the variant's first audio as the voice reference. A character carries no appearance description in audio. **P** also sets the reference-type voice parameter declared in the parameter schema; an entity ID is never used as the model's voice ID. When the node writes a voice parameter explicitly, the explicit value wins and a warning is given.
- **Aᵃ** An ordinary audio reference; **Aˡ** lip-sync audio. Both require the model to accept the corresponding input role.
- **V** Attaches the main image or a video still with the card for vision models only, counting against the same session's attachment budget. When media explicitly referenced in chat is unavailable, the card is kept and a diagnostic is given.

Fallbacks:

- **i** When binding fails, only the cell's text remains. A variant lacking media or an optional sample gives an info hint (`no_variant_media`); insufficient capacity, an unsupported capability or an unavailable source gives a warning (`implicit_slot_dropped`).
- **e** The required output is missing, which is an error (`missing_output`).
- Explicit slots (`<inputs>` and explicit media references) must bind successfully; otherwise an error is raised before submission and never left for the provider to fail.

| Role | Input value |
|---|---|
| `first-frame`, `last-frame`, `reference-image`, `style-reference` | An image or a video frame. An explicit `#first` or `#last` resolves the frame first, then binds it to the chosen slot. Only a bare video bound to a first-frame or last-frame role takes its first or last displayed frame automatically by role. |
| `inpaint-mask`, `control-depth`, `control-pose` | The original image. |
| `reference-video` | A video or video range. |
| `voice-reference`, `audio-reference`, `background-audio`, `lip-sync-audio` | Audio or an audio range; a bare entity takes the selected variant's audio sample. |
| `system-context` | B, O or an explicit F. |
| `attachment` | The media type declared by the parameter schema. |

**Aggregation.** The pure function `reference_effect` implements the table above: it takes the resolved target, reference form, consuming context and model capabilities, and returns text fragments, candidate slots, parameter effects and diagnostics. The aggregator first reserves mandatory slots in the order of structured inputs and the order in which explicit references appear, then assigns implicit slots in the priority order dedicated voice or lip-sync, style, character, location, other, taking appearance order within a level. When capacity runs short, lower priorities fall back to plain text first with a warning.

**Deduplication.** Repeated bare references, and references equivalent to the base variant, collapse into one target: the first occurrence expands the full text, and later ones output only the name and reuse the bound slot. A doc body or section that has already been expanded outputs only the name when it appears again. Different reference forms compile separately; slots merge only when role, media identity and transform all match. A single-value role receiving two different structured inputs is an error.

**Numbering and limits.** Final slot numbering puts structured inputs first, then follows first-appearance order in the prompt. When model capabilities change, recompilation is deterministic under the same rules. Model-specific combinations, MIME, length and capacity are validated before a run; the core limits are 100,000 characters, 256 slots and 4,096 references. Literal text and slot fragments are stored separately, so braces in the text are not taken by the provider as placeholders.

**Interface with providers.** Video requests reuse `providers::ReferenceSlot` (the existing `Media`, `FirstFrame`, `LastFrame`, `Text`) and `VideoRequest::reference_order`; other request types and new roles add role-carrying slots and ordered transport, and each provider renders its own reference syntax and attachment format. 「预览编译结果」 (preview compiled result) shows the same neutral plan directly: text, slot order, effective parameters and diagnostics; an adapter that can render text then uses the same pure render function to show the actual prompt.

### Media facts and freshness

1. **Parse once, three indexes.** Each file revision is parsed once, producing three indexes: a syntactic usage index; evaluation dependencies located by field and member; and the execution DAG that actually consumes generation outputs. Name leaves, names in doc expansion and opaque outputs are no longer recursed. Strongly connected components find self-loops and execution cycles, the relevant positions are reported, and a run plan that passes through such a component is blocked.
2. **Pure compilation, facts fetched outside.** Compilation returns `Pending` (with deduplicated fact requests: type, length, size, duration, source digest, and the VFR time table when needed), or `Invalid`, or `Ready`. `app` collects facts asynchronously in the background with bounded concurrency and fills them back only for requests whose project epoch, directory version and source revision all match. Diagnostics show the static result first. A transient media error may be retried; a missing capability is reported before submission.
3. **Media backend.** The existing `media::PlaybackBackend::extract` is a queued request that completes with `PlaybackEvent::Extracted`. On top of it, add time tables, frame selection by displayed frame and audio/video range operations. macOS uses AVFoundation, Linux reuses the existing playback backend; Windows' current `playback/windows.rs` only returns `BackendUnavailable`, so semantic extraction is first provided through the existing FFmpeg tool channel. Report unavailability when exact semantics cannot be met. Only preview and actual runs materialize frames or segments; querying facts does not decode frames. FFmpeg, AVFoundation and hashing all run on background worker threads, holding no semantic lock or project write lock while they run.
4. **Input fingerprint.** A versioned, domain-separated, length-prefixed digest combines the effective parameters, the semantic versions of the model and adapter, the final text fragments, the slot order and the identity of the selected media. Media identity is the source file's BLAKE3 hash, the normalized selector and the transform version. The fingerprint excludes hashes of extracted frames, temporary paths, take IDs, snapshot versions and format whitespace. A time marker participates as its resolved point or range; changing a marker's name does not affect the media value.
5. **Merkle composition.** Fields, variants, sections and outputs each have a leaf fingerprint and a composite fingerprint; the base variant's fields and main media selection are dependencies too. The reverse index invalidates only the projections actually read, so changing only a summary or an unrelated variant does not propagate downward. A node goes stale for two reasons: its own recipe differs from the digest of the last run; an upstream is pending update. A locked upstream blocks the propagation of its own stale recipe, but if a locked node's output bytes or time markers are edited directly, downstream still goes stale. A single-node run may explicitly use a saved but outdated upstream output; a cascade run first runs the necessary upstreams. The state is one of `MissingOutput`, `PendingFacts`, `Invalid`, `UnverifiedOutput`, `Fresh`, `Stale`, plus a lock and task state. An unverified output cannot be marked `Fresh`.
6. **Source hash cache.** `.openflow/cache/` stores source file digests by canonical path, size and nanosecond mtime, recording the available file identity. Only a cache miss streams the file, checking metadata once before and once after reading. A media watcher event invalidates the corresponding entry even when the metadata is unchanged; when watching was interrupted or the time precision is unreliable, the related entries are rechecked before their next use. App-managed media paths are immutable (replacement always produces a new path), so the cache is reliable enough on the normal path. Before a paid submission, inputs not rechecked since the last watcher interruption are hashed again; a mismatch with the plan triggers recompilation instead of submission. Frame and segment cache keys include the source digest, selector, materialization version and size, where size only affects the display cache. Normal staleness computation neither extracts frames nor re-reads media.

