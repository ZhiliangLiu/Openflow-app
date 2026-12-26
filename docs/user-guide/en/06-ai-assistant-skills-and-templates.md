# AI Assistant, Skills, and Templates

Openflow integrates a project-aware **AI assistant** directly into the Workspace right panel alongside reusable **Skills**, **Templates**, persistent **Memory**, **Background tasks**, and scheduled **Automations**.

## The Assistant Panel

Open the `Assistant` tab in the Workspace right panel (`Cmd/Ctrl+J` toggles the panel). An empty conversation shows a rounded theme-tinted panel aligned with the composer, with compact Openflow artwork beside the `How can I help?` title and description, and three starter suggestions in one quiet group (`Draft the first shot of this scene`, `Break this scene into a shot list`, `Check the story for plot holes`). Clicking a suggestion, or focusing it and pressing `Enter` or `Space`, inserts that prompt into the composer for editing without sending it. Suggestions wrap instead of truncating when the panel is narrow or text is enlarged. The header stays visible on an empty conversation, showing the short `New chat` title on the left for the untitled new state while the `New chat` button, `Conversation history` and the `⋯` conversation menu stay on the right. Replies follow the language and script you use in your message or specify as your preference; creative deliverables use the project's content language unless you request another language.

![Assistant conversation in the right panel](../assets/screenshots/en/assistant-panel.png)

The composer is one bordered frame: automatic context and pending mentions sit in a tray at the top inside the frame, the text field grows below it up to eight lines, and the model and thinking selectors, execution permission, context gauge and `Send`/`Stop` controls share the toolbar inside the same frame. The toolbar wraps into two rows inside the frame when space is tight instead of overflowing. Automatic context alone leaves the outlined `Send` button disabled. Type a message to highlight `Send`. During a run use `Stop` to interrupt it. Themed Markdown renders `@{…}` references in replies as inline chips that flow with the text while keeping code literal: a resolved chip shows the name with its selector and opens the target on click or when focused with `Enter` or `Space`, and warning or error chips mark ambiguous or missing targets with a tooltip reason. A partial `@{…` that has not closed yet stays plain text while the reply streams, and copying the message or selecting text keeps the original `@{…}` source. Each message has quiet icon-only `Copy` and `Fork from here` buttons with hover tooltips and accessible labels, and your own messages also offer `Edit and resend`: they sit below the message without adding an empty row to the conversation, the latest assistant reply keeps its actions visible below it, and other messages reveal them on pointer hover or keyboard focus into the existing gap, so revealing them never shifts the transcript. `Copy` briefly swaps its icon to confirm. Copying your message preserves the original addresses. Use `Copy` below a long reply to copy all its text, including the original reference addresses. Thinking and tool details are excluded.

Assistant replies list their referenced items under `References` as chips. A neutral chip is valid: it shows the resolved name with its selector, such as `镜头名 · Frame at 95%`, and clicking it jumps to the node on the correct canvas tab, selects and reveals it, and opens `Inspector`. A valid node that belongs to another canvas is prefixed with that canvas name (`ep01 / 镜头名 · Frame at 95%`) and its tooltip names the canvas. An amber warning chip keeps the raw address as its label and means the address matches nodes on several canvases; its tooltip lists those canvases, and clicking opens the first matching canvas and reports the full list in a toast. A red chip with the danger icon means the reference was not found and its tooltip explains that it could not be located. Hover any chip for its full preview and text; long chips wrap onto new lines and truncate in the middle with an ellipsis while keeping the beginning and selector suffix readable.

All chat text is selectable with the mouse cursor: user messages, assistant replies, thinking and tool details, code blocks, tables, errors, status notices, plan checklists, and prompt-proposal summaries, diagnostics, and diffs show an I-beam cursor and highlight when dragged. Double-click selects a word (including underscores and contiguous CJK text), triple-click selects the whole block, and `Cmd+C` / `Ctrl+C` copies the selection, joining separate blocks and messages with line breaks. Buttons, mention chips, attachments, and disclosure toggles keep receiving clicks as usual.

### Model and Reasoning Level Selector

The model and thinking selectors sit in the unified composer toolbar with execution permission, context usage and `Send`/`Stop`; their tooltips and accessible labels keep them distinct as `Model: <selection>` and `Thinking: <level>`. When space is tight, the toolbar wraps into two rows inside the frame instead of overflowing: the model label takes width priority, the thinking label appears when width allows and otherwise collapses to its icon, and full labels remain in tooltips and accessible names. Choose `Default model` (configured in `Settings`) or override it with any connected text provider/model for the current conversation. The app remembers the selected model and each model's own reasoning level: starting a new chat, reopening the project or restarting Openflow restores your last selection, and reopening an existing conversation shows the model and level recorded in that conversation.

For models that support extended reasoning (`Long thinking`), choose a reasoning level. The first entry, `Model default`, sends no thinking parameter at all, so the provider uses the model's native behavior; the second entry, `Off`, explicitly disables thinking. When the model's API cannot disable thinking, `Off` appears as `Off (not supported by this model)` and cannot be selected, while `Model default` stays available.

| Level | UI Label |
| :--- | :--- |
| Model default | `Model default` |
| Off | `Off` |
| Minimal | `Minimal reasoning` |
| Low | `Low reasoning` |
| Medium | `Medium reasoning` |
| High | `High reasoning` |
| Extra High | `Extra high reasoning` |
| Maximum | `Maximum reasoning` |

Reasoning blocks show a live elapsed time (`Thinking…` under one second, then `Thinking for N s`) and collapse to one compact line when complete, such as `Thought for 350 ms`, `Thought for 12 s`, `Thought for 2m 5s`, or `Thought for 1h 2m 5s`. Legacy history without a recorded duration shows `Thought` instead of a fake zero. Expanding one renders the reasoning as muted Markdown. The first part of a long block renders immediately; `Show more` reveals the rest without blocking the transcript, and `Show less` folds the expanded preview back.

### Execution Permission Selector

A compact execution-permission button in the composer toolbar, between the model and reasoning selectors and the context gauge and `Send` button, chooses how the Assistant asks for execution permission; it shows the current mode beside the icon when the toolbar fits on one row and stays icon-only when it wraps into two rows. Hover the button to see the current mode and a one-line explanation.

| Mode | Icon | Behavior |
| :--- | :--- | :--- |
| `Auto in sandbox` | Lucide `ShieldCheck` | The default. Runs sandboxed commands and project edits directly, and asks before a command leaves the sandbox. |
| `Full access` | Lucide `ShieldAlert` in the warning color | Runs commands without the sandbox or approval prompts in normal interactive conversations. Commands can read saved keys. Plugin write tools still ask every time. |

Choosing a mode takes effect immediately for the active conversation and is saved globally in settings, so it applies to new conversations and survives app restarts. Opening or switching a conversation synchronizes its runtime policy with the saved choice.

Sandboxed commands can write only to the project folder and a temporary folder, cannot change canvas files, `openflow.toml` or `results`, have no network access, and cannot read the keys, settings and logs Openflow saves (`credentials.json`, the media connections folder, `settings.json` and `logs`). In your home folder they also cannot read `.ssh`, `.aws`, `.gnupg`, `.netrc`, `.npmrc`, `.pypirc`, `.docker`, `.kube`, `.git-credentials`, `.azure`, `.claude`, `.codex`, `.zsh_history`, `.bash_history`, `.config` (except Git's `config`, `ignore` and `attributes` files), `Library` (except the `Python` and `pnpm` tool folders), `Desktop`, `Documents`, `Downloads`, `Movies`, `Music` and `Pictures`. A project stored inside one of these folders stays usable. When the Assistant needs a file from one of them, it can ask to run the command outside the sandbox; macOS may then ask whether Openflow can access that data. Project edits do not ask each time because you can undo them.

Safety boundaries always take precedence over the selected mode: Plan mode keeps read-only restrictions regardless of `Full access`, and scheduled automation runs never receive unsandboxed execution automatically, preserving their sandbox isolation. Sub-agents follow the same limits at every level: while the main conversation is in Plan mode they are read-only too, and sub-agents started by a scheduled automation keep its read-only sandbox and cannot ask you questions or request approval, even if you continue their conversation later.

### Thinking and Tool Rows

Thinking and tool-use rows form one compact list in the transcript and update while the assistant is still running: new tool rows appear as the call starts, and status changes (`Running`, `Done`, `Failed`, `Interrupted`) appear when the call finishes. Each tool call stays a compact summary row with a status dot, a tool label (the localized tool name or a short summary), a target object when known and the current status; expanding it reveals the tool-specific detail view below:

| Tool | Expanded content |
| :--- | :--- |
| `Read skill` | One card per skill with its localized name, description, and source (`Built-in`, the project-relative `SKILL.md` path, or the `plugin://` location for a plugin skill), plus `Open` for project skills |
| `Run command`, `List folder` | The command line with a hover tooltip and copy button, the labeled working directory, and the captured output with a copy button |
| `Apply patch` | Changed files with `Added` / `Changed` / `Deleted` and line counts, then the annotated diff |
| `Write file` | The target path and the file content |
| Plugin tools | The plugin name, tool name, arguments and result; a write tool shows the `Plugin tool` approval card when approval is required |
| Other tools | Arguments and result in separate labeled sections, with string values shown as readable text |

A batched skill read shows `Read skills` with up to three names and a `+N` count for the rest; a single skill with a relative reference shows `Read skill reference` and the reference path. Skill rows never show the skill body. A collapsed tool row shows only the tool label, its status, and, when known, one safe target: a file path for file read, edit, write, patch, directory and search tools, or a session ID for command input; structured `Request input` rows instead keep their `Asked N questions` summary described below. Long targets elide from the leading edge so the file name stays visible, and hovering the target shows the full path or session ID in a tooltip. Commands, search patterns, URLs, arguments, and failure previews never appear in the collapsed summary; expanding a failed tool shows its failure reason together with the details. Expanding a command tool shows the full command, including multi-line commands, in a `Command` section. Long command, patch, and JSON results render the first part only and offer `Show more`; expanded output offers `Show less` to return to the preview.

In addition to thinking and tool rows, multi-step turns render inline **Plan checklists** (the plan title, every step with a completed, in-progress, or pending status icon, and a segmented progress bar) and clickable **Sub-agent** delegation cards directly inside the transcript stream:

![Assistant Transcript with Expanded Chain of Thought, Tool Calls, Command Output, Plan Checklist, and Sub-Agent](../assets/screenshots/en/assistant-thinking-tools.png)

### Edit Routing and Verification

For a small, clear edit—correcting a line, adjusting a field, or replacing text you supplied—the Assistant usually edits directly without loading the full production workflow, reuses context already in the conversation, and asks only for missing details. Symbolic ID renames use the project's rename action so references stay linked, and the matching protocol skill still applies to project edits.

For end-to-end production the Assistant reads the `workflow` skill and only the references each stage needs. For a standalone task—such as checking reference images, designing one asset, writing one prompt, checking an earlier clip before continuing, or reviewing a shot—it reads only the matching standalone skill and relevant supporting skills on demand instead of loading `workflow` or the whole skill graph. A reference path resolves only inside the single skill that owns it (so video-prompting format rules are read through `workflow`), and skill or reference text still visible in the conversation is reused until it changes, is missing, or is compacted away.

### Visual Inspection and Limitations

For visual decisions about existing media, the Assistant inspects the actual reference images supplied in the conversation or calls the read-only `view_reference` tool; when no references exist, it creates from your brief and confirmed style without claiming inspection. `view_reference` takes 1–8 unbraced semantic addresses, such as `{"canvas":"episode01","references":["alice/winter#image","shot07#at=80%","shot07#last"]}`; `canvas` is required for local nodes and omitted for global media. It returns ordered, labelled images with each source address, the actual frame index or time, and available video facts, lists per-item omissions explicitly, and refers duplicate requests back to the first result. Addresses can point to entity or variant media, adopted node outputs, selected clip frames, or media files such as `media:imports/...`. Frame selectors include `#first`, `#last`, `#f=0`, `#t=2.5s`, and `#at=50%`; use percentages before exact timing is known.

Viewing is separate from binding media to generation. The Assistant does not infer what an image or clip shows from names, descriptions, metadata, or paths, and does not claim to have inspected a frame it did not actually see; it states omitted items and uninspected parts honestly. Visible, unambiguous images are not re-read without a reason, and when earlier image bytes are missing or removed by context limits the Assistant re-reads the specific addresses it still needs even if a label or metadata remains, rather than trusting a silently shifted order. `view_reference` is read-only: it does not generate media or change node prompts, inputs, or settings.

For example, ask the Assistant to continue `shot01` while two characters are still embracing: inspect a few ending frames and preserve their contact until the release you describe is shown. The image's role follows what it is: a composed, inspected opening still is the `first-frame`, while the previous tail frame is an ordinary reference by default, carrying scene layout, blocking, wardrobe, lighting and colour alongside canonical portraits `@{alice/default#image}` and `@{bob/default#image}` (the IDs are illustrative). Use a tail frame as `first-frame` only for a continuous take whose inspected handover frame already shows every face that will be identifiable in the new clip and is sharp enough; when a new face appears, keep the tail as a reference and plan a cut, occlusion or entrance, or compose an inspected opening still containing everyone when the face is on screen from frame 0. Use `#last` only if inspected and suitable; otherwise choose another inspected sharp frame at the intended cut. Do not mix roles that the model treats as mutually exclusive; ordinary references do not lock frame 0, so the opening can drift and no provider guarantees an exact match. `AI help` proposes prompt text only, without changing structured inputs or starting generation, and composing an opening image is optional and needs your approval.

Unique inline changes use the single-span edit action, including separate inline changes across files; complete-line changes across files can use an `Apply patch` file patch. Project writes take effect directly and can be undone; if you changed the same place at the same time, the Assistant receives the conflict and the latest content instead of overwriting your edit. Text search matches literal content and can target a single file or directory. It searches the whole of every UTF-8 text file up to 20 MiB and shortens very long matching lines around the match. Files it cannot search, such as media, non-UTF-8 text, or larger files, are named with the reason (the first 20, then a count), and each result reports how many files and lines were searched and whether coverage was complete; a search stops after 200 matches. After writing, the Assistant checks tool results, omitted diagnostics, and whether the intended targets changed. A clean diagnostics result does not by itself prove that the structure or content is correct, so review the changes before accepting them.

### Script, Storyboard, Prompt, and Entity Checks

The Assistant has a built-in read-only tool, `check_creative_document`, that finds mechanical errors in a script, a storyboard, the prompt of a generation node, or an entity file. It applies fixed rules without calling a model, so the same text in the same project always gives the same result. You can ask for it directly, for example: "Check `docs/ep01-storyboard.md` against its script". It is also available in prompt help sessions.

| Document | What it checks |
| :--- | :--- |
| Script (`kind: script` in the front matter) | Scene header form and numbering, `出场人物` / `Cast` that differs from `人物` / `Characters`, dialogue lines over 38 characters, `△` action lines over 80 characters, camera and post-production tags such as `[BGM]`, and likely misspellings of character or location names (one character apart), also across the project's other scripts |
| Storyboard (`kind: storyboard` in the front matter) | Missing columns, unreadable durations, clips over the length limit, a total more than 10% off the target, `接着演` / `Continue` rows whose opening state is empty or does not match the row above, `@{...}` references that do not resolve, and scripted dialogue left out or repeated |
| Prompt (generation node `.xml`) | Character names outside dialogue, wording that points to another clip such as `same as above`, cut times that do not increase, trigger words such as `softly` or `god rays`, and, when the Assistant supplies a limit, prompt length |
| Entity (`entities/*.xml`) | Character names left in the text of locations, props, and styles, which would otherwise reach every prompt that references the entity, and a base style description over 80 characters |

- **Results**: Each finding gives its line and is an error or a warning. The result also lists checks that were skipped because something was missing, such as a target duration or a script.
- **Storyboard inputs**: The script defaults to the first one the storyboard references, the target comes from a line such as `目标时长：50 秒` or `Target duration: 50 s`, and the clip limit is 15 seconds. Name another script, target, or limit in your message when these do not fit.
- **Limits**: The tool does not change files, start generation, or judge the writing. A result without findings does not mean that the work is good, and a warning can be a deliberate choice.

### Composer: `@` Mentions, `/` Skills, Context Chips, and Attachments

The unified composer uses one concise placeholder (`Ask anything · @ reference, / skill`) that works for both new and continuing conversations, keeping both the `@` reference and `/` skill cues visible on one line in narrow panels. It supports rich structured context and grows with your message up to eight lines; longer text scrolls inside the input and a vertical scrollbar appears.

- **`@` mentions (`Insert mention`)**: Reference `Project references` or `Browse context` across `Templates`, `Canvases` (`Current canvas`, `Other canvases`), and `Assets` (`Global assets`). The project references offered by completion follow the active scope: global entities and documents plus nodes from the active canvas when a canvas is open, otherwise global symbols only; the picker never offers nodes from another canvas. Selected mentions appear as removable chips (`Remove <label>`). Pressing `↑`/`↓` moves the highlight immediately, and built-in template names and descriptions follow the app language. The picker shares the same `/` or `→` drill-down, `#` selector list, `←` step-back, and post-chip `/` or `#` reopening with `Esc` restore described in `Semantic Library and Entities`. A mentioned image asset or canvas image output is sent to the model as an image along with your message; an image that is also attached to the same message is sent once.
- **`/` skills**: Type `/` at the start of a message (optionally after leading whitespace) to open the skill picker, which lists built-in and custom skills and hides `protocol/*` protocol skills. Filter by name, skill ID, or description; use `↑`/`↓` to move the highlight and press `Enter` or `Tab`, or click a row, to replace the slash text with `/skill:<name> ` and close the picker. Press `Esc` to close the picker without inserting. A `/` inside text such as `16/9` stays ordinary text.
- **Attachments**: Attach up to **20** files per message.
- **Context gauge**: Displays current context usage as a percentage of the effective max context (`Context N% of used/limit tokens` for assistive technology). The toolbar shows the percentage beside the ring when the width and text scale leave room; tighter layouts keep the ring only, while the hover tooltip always keeps the full breakdown and the accessible label keeps the `Context N% of used/limit tokens` summary. Hover the gauge to see a consistent breakdown: `Used` tokens and percentage, `Max context`, `Auto-compact at`, and `Remaining`, where `Used` plus `Remaining` equals `Max context`. `Max context` shows the effective window; when the session limit is below the model window it also shows the model window, for example `400k / 1M tokens`, and token counts use `k` and `M` formatting such as `124k tokens (31%)`, `276k tokens`, and a `352k tokens` auto-compact threshold. The gauge warns when usage reaches the auto-compact threshold or 80%. Click the gauge to open the **Max context for this session** menu. `Auto` is the default: the conversation uses at most 400k tokens, or the model window when that is smaller, and the label shows the resulting limit (`Auto (400k tokens)`, or `Auto (200k tokens)` for a 200k model). `Model maximum (<model window>)` appears only when the model window exceeds 400k. Choose a preset lower than the model window (`32k tokens`, `64k tokens`, `128k tokens`, `200k tokens`, or `500k tokens`) or `Custom…` to enter a value from `8k` tokens up to the model window (for example `48k`). The limit is saved in the conversation and immediately recalculates the gauge, and switching models recalculates it against the new model window; conversations that saved the former model-default setting use `Auto`. The auto-compact threshold is the limit minus the output reserve (at most 32k tokens) and a safety buffer (at most 16k tokens): 352k for a 400k limit, and 152k for a 200k model window with a 64k maximum output. At 70% of that threshold, older tool outputs are replaced with short summaries in what the model sees while the full outputs stay in the conversation record. The same menu has a `Compact context` action. A round arrow button appears at the lower right when you scroll up; hover it for `Jump to latest` (or the number of new messages) and click to return to the bottom of a long stream, or click `Stop` to interrupt an active run.

### Plugin Slash Commands

Plugins can add slash commands to the composer. Type `/` at the start of a message and the picker title becomes `Skills and commands`; it lists plugin commands in a `Plugin commands` group alongside the skills, in the form `/<short-name>:<command>`, with the command label, plugin name badge, and description in the preview pane. Select a command to insert its text; anything typed after the command on that line is passed to the plugin as its arguments (at most 4,096 characters). Arguments over the limit are not sent to the plugin: the composer shows `Command arguments are too long (at most 4,096 characters).` and keeps your text unchanged. Press Enter to run the command. Commands run directly in the plugin without sending a message to the model and do not incur model cost. A command can clear the composer, replace the command text with prepared text for you to review and send (up to 100,000 characters), or show a short notification (up to 200 characters). Output shown to you is plain text. If the plugin is busy running a node action, the composer shows `Plugin is busy` and runs nothing; if a command is no longer available, it shows `This plugin command is unavailable.` If the plugin's **Slash commands** switch is turned off or the plugin is disabled, its commands disappear from the picker.

![Plugin slash commands in the composer completion](../assets/screenshots/en/assistant-plugin-commands.png)

### Plugin Processing, Rewrites, and Context

Plugins can take part in a message before it is sent and after a reply finishes. The assistant shows which plugins participate in the conversation and marks what each one changes or adds.

- **Processing state and cancel**: When an enabled plugin processes your message before it is sent, the send control shows `Processing with plugins…` next to a `Cancel` button while it waits. Choosing `Cancel` stops the processing and returns your message to the composer without sending it. Processing is limited to 5 seconds per plugin by default and 20 seconds across all plugins; a slow plugin does not hold the conversation indefinitely.
- **Rejected sends**: If a plugin rejects your message, the message returns to the composer unchanged and an error explains the reason as `<plugin> declined to send: <reason>`. If a plugin that blocks failures times out or fails, the same recovery path uses the host reason `Plugin <name> could not process this message`. Fix the message or turn off the plugin's **Before-send hook** switch under **Settings > Plugins**, then send again.
- **Rewritten messages**: When a plugin changes the text of your message before sending, the message shows the plugins that rewrote it (`Rewritten by <plugin>`); expand it to view the original text under `Original message`. Rewrites are saved with the message and are what later steps and replays use.
- **Plugin context items**: After a reply ends, a plugin can attach a context item for the next turn. It appears as its own conversation item labelled `Context from <plugin>` with the plugin's text, and carries a `Pending` badge until it is used. The model reads it as reference information, not instructions. The next turn uses it at the position where it was added; if the plugin finished after the next request was already built, the item applies to the following turn instead. A late context appears in the open conversation as soon as it is stored. Context items persist across restarts; if the same plugin adds another item before the previous one is used, the newer text replaces its earlier pending item.
- **Participating plugins and prompt banners**: The top of the conversation shows `Plugins in this session` with the participating plugin names. If a plugin replaces the assistant's whole system prompt, a banner at the top of the conversation reads `System prompt provided by <plugin>` and offers `Turn off`; turning it off disables that plugin's whole-prompt replacement globally, the same switch shown in Settings, shows the toast `Turned off the system prompt provided by <plugin>` with `Undo`, and can be restored with `Undo`. If a plugin's prompt content is too long to fit, the conversation warns `<plugin>'s system prompt content was not applied because it exceeded the length limit`; if the content could not be produced, it warns `<plugin>'s system prompt content could not be produced and was not applied`. Prompt Help sessions and context compaction do not use plugin prompt sections or replacement.

![Plugin processing state with cancel while sending a message](../assets/screenshots/en/assistant-plugin-processing.png)

![Conversation transcript with plugin participation, rewrite, context, and prompt warnings](../assets/screenshots/en/assistant-plugin-transcript.png)

### Model Request Overlays and Parameter Adjustments

When a plugin's **Model request hook** runs before a model request, it can add context, adjust model parameters, and rewrite the request view sent to the model for that request only. These changes never modify saved conversation history, message text, attachments, or project files.

- **Request view changes**: Each applied request-view change shows a soft badge at the top of the conversation reading `Model request view modified by <plugin> (this request only, not saved to history)`. Expanding it shows `Edits`, `Inserted messages`, `Tools` (`<before> → <after>`, with `None` for an empty list), `Dropped tool messages` (`Yes` or `No`), `Host repairs`, `Base digest`, and `Effective digest` (the first 12 characters of each SHA-256 digest, or `None`). If a plugin's change would exceed the context or provider limit, Openflow rolls back the most recently applied plugin change instead of truncating content, so reverted changes are not shown as applied.
- **Parameter adjustments**: Each applied model parameter change shows a soft badge `Parameters adjusted by <plugin>` followed by `<id>: <requested> → <effective>`. When the host clamps a value to the model or provider range, the line ends with ` · Clamped`. The model receives the effective value while saved conversation history and settings keep their original values.

### Stream Checking, Retries, and Replayed Replies

Plugins with **Stream gate** can inspect assistant replies and visible thinking before they appear.

- **Stream checking**: While a plugin holds streamed output for review, the assistant shows `Checking with plugins…`. Output appears as the plugin releases it; held output is forced to continue when its hold limit or time budget runs out.
- **Automatic retries**: When a stream-gate plugin asks to retry a model request, the retry runs only if that plugin's **Allow automatic model retries** switch is on under **Settings > Plugins** and the plugin has the retry permission. The attempt is labelled `Retrying with plugin (attempt <n>)`. Retries happen within the same turn and are bounded: at most 4 plugin retries per request and 8 per turn, within shared stream-gate budgets of 15 seconds per request and 30 seconds per turn. Retries can make extra model calls and increase token usage.
- **Extra usage badge**: When plugin retries or extra retry tokens were recorded in the conversation, a warning badge at the top of the conversation reads `Plugin retries: <count> · extra tokens: +<input> in / +<output> out`; hovering it shows the latest `Retrying with plugin (attempt <n>)` tooltip.
- **Replayed replies**: If a stream-gate plugin falls back to a replayed reply instead of a retried model call, Openflow shows a `Plugin replayed` badge with the plugin identifier at the top of the conversation. A replay uses only buffered answer text (no thinking or tool calls), is refused once answer text has already been displayed or when the model requires reasoning replay, and does not count the discarded attempt's usage in the replayed message.

### Tool Result Rewrites

Plugins with **Tool result hook** can read and rewrite a tool result before the model sees it. Under a rewritten tool call row, Openflow shows the toggle chip `Original / Rewritten`, the caption `Rewritten by <plugin>`, and a view label `Original` or `Rewritten`. The row starts on `Original`; activate `Original / Rewritten` to switch between the original output and the rewritten text the model received. If either version is unavailable, the view shows `This version of the tool result is not available.`

### Plugin-Injected Context Usage

Plugin prompt sections, request context, and plugin context items count toward the conversation's context usage. When plugins add tokens beyond the base conversation estimate, the composer toolbar shows a soft `+<tokens> plugin` badge beside the context gauge, and the gauge tooltip includes a `Plugin-injected` row with the extra token count. The gauge percentage, `Used`, `Max context`, `Auto-compact at`, and `Remaining` values still report the full request including plugin content; `Plugin-injected` shows how much of that total came from plugins rather than the conversation itself.

### Assistant Plugin Panels and Actions

Plugins with **Panels and actions** add host-rendered declarative controls in three slots. Plugin panels cannot inject HTML, scripts, styles, or arbitrary URLs.

- **Sidebar pages**: Plugin sidebar pages appear as toggle chips labeled with the page title in the conversation header; hovering shows `<title> (from <plugin>)`. Selecting one opens a panel above the conversation with the page title, `From <plugin>`, and a `Close plugin panel` button; selecting the header toggle again closes it.
- **Composer accessories**: Plugin accessories render in a wrapping row at the top of the composer frame, above your text field. While loading they show `Checking with plugins…`; an empty accessory shows `This plugin panel has no content yet.`; a failed render shows `Plugin surface unavailable` with a `Retry` action.
- **Message actions**: Each plugin message action adds an icon-only button to the message's action row alongside the host controls, with the tooltip `<title> (from <plugin>)` and the title as its accessible label. Selecting it opens the plugin panel above the conversation; selecting it again or using `Close plugin panel` closes it.

Native message controls `Copy`, `Edit and resend`, and `Fork from here` remain host-owned and stay available; plugin panels and actions cannot replace, hide, or suppress them. Panels appear only while the plugin is enabled and active and its **Panels and actions** switch is on; disabling the plugin, turning off the switch, or hiding the surface removes the panel. A failed panel render shows `Plugin surface unavailable` with `Retry`, and error text returned by the plugin appears in an alert inside the panel.

### Message Queue, Branching, Editing, and Compaction

- **Message queue**: While the Assistant is running, pressing `Enter` or clicking the `Queue` button adds a text message to the queue above the composer instead of failing. The queue is a docked, collapsible tray above the composer with the header `Queued · N`, a collapse/expand toggle (`Collapse queue` / `Expand queue`), and the hint `Runs in order after the current reply`. When two or more items are queued, `Clear all` removes every local queued message and deletes every runtime follow-up without stopping the active run. Each row starts with a numbered badge (`1`, `2`, `3`…), shows its text on one line (hover for the full text), and marks local-only messages with an attachment icon. The tray body caps its height and scrolls when the queue grows. Actions run from left to right as `Steer`, `Edit`, and `Delete`, with `Delete` at the far right: `Steer` moves the message into the current run now (completed work is not undone) and appears as a compact labeled action when available or a muted icon-only action with a reason tooltip when unavailable; `Edit` takes the message back into the composer, only when the composer is empty; `Delete` removes the row. Messages with @ mentions or attachments cannot be steered by the runtime, so their `Steer` action is disabled with the tooltip `Messages with mentions or attachments can only be queued`, and the panel sends them normally, in order, after the run ends. The tray resets to expanded when the queue empties. After `Stop`, the composer shows `Stopping` until the runtime confirms the run ended; messages sent during that window are queued, and queued messages stay visible and are sent after the stop finishes.
- **Error banner**: When a reply fails or stops before finishing, an error banner appears above the composer. Where a retry applies, the banner offers `Retry`; when the Assistant pauses because the model reached its output length limit three times in a row, it offers `Continue`, which asks the Assistant to finish the unfinished task with the current model selection. Opening a conversation restores the banner for a run that ended with a failure, an output-limit pause, or an unknown tool result. While a reply is pending, a status line above the composer shows `Waiting for response…` until the first output arrives. Automatic provider retries clear partial thinking, text, and tool rows from the failed attempt before the retried reply appears, and the status line shows the reason with a countdown such as `Provider temporarily unavailable, retrying in 2 s (1/3)`, the current attempt count, and `Retrying (1/3)` when the wait ends; `Stop` remains available throughout. Close the banner with × once you have read it; a stale already-running notice clears itself when the run ends or you open another conversation.
- **Conversation controls**: Use the header `New chat` button (`Cmd/Ctrl+Shift+N`) or the `New chat` button at the top of the history view to start an empty conversation with the composer focused; an empty conversation stays in memory only and is not written to disk or shown in history until you send the first message, and a previous reply keeps running in the background. The header keeps `New chat`, `Conversation history` and the `⋯` conversation menu in the same right-side group; an empty untitled new conversation shows the short `New chat` title on the left, an existing conversation without a title shows `Untitled conversation`, and a long conversation title truncates in the header and shows its full text on hover. After the first message is sent, the Assistant generates a concise conversation title from that message in your language using the selected model while it writes the reply; you can rename the conversation whenever it is idle, and a manual title is never overwritten by an automatic one. Choose `Rename` from the header `⋯` menu to rename the current conversation: the header title becomes an editable field with its text selected, `Enter` or leaving the field with a changed title saves the rename, and `Escape`, an empty title or leaving it unchanged cancels; an empty conversation cannot be renamed until its first message is sent. Open `Conversation history` from the header to browse every conversation in the project, newest first, grouped by `Today`, `Yesterday`, `Last 7 days` and `Older`; the history view uses the short localized `History` heading with a full `Conversation history` tooltip so it stays readable in a narrow panel. Use `Search conversations` to filter by title; each row shows its conversation title on the first line (hover for the full title) with any `Running`, `Readonly` or `Current` badge beside it, and its relative time and message count on the second line (hover the time for the full timestamp). The row `⋯` menu appears on hover or while the row is highlighted or focused: open the conversation from the row or `Open` in the menu, choose `Rename` from the menu or press `F2` on the highlighted row to select its title for editing (the same `Enter`, `Escape` and empty-title rules apply), `Fork` it into a new copy, or `Delete` it after confirmation; running or read-only conversations cannot be forked or renamed, and running conversations cannot be deleted. Use the back arrow or Escape to return to the chat. You can also copy a message with its `Copy` icon button.
- **Fork from here**: Hover any message and click the `Fork from here` icon button. Forking an assistant reply starts a new session that keeps every turn up to and including that reply. Forking your own message starts a new session before that message and puts the original text back in the composer for editing and resending. The action is disabled while a reply is still streaming. The new session becomes the current conversation.
- **Edit and resend (rewind)**: Hover one of your own messages and click the `Edit and resend` icon button to take its text and `@` mentions back into the composer and show the banner `Editing a message. Sending will regenerate from here.` with `Cancel`. Sending truncates that message and every later turn from the conversation and runs the edited message as a new turn. `Cancel` clears the composer and leaves the conversation unchanged. The action is hidden in read-only and prompt-help sessions and for steering, queued, and automated messages. It is disabled with a tooltip reason while the conversation is busy, the message queue is not empty, or the composer already contains text. Rewinding changes only the conversation, not project files already edited by the Assistant; attachments on the original message are kept unchanged, while prompts with mentions or attachments remain editable only for their text and mentions.
- **Session compaction (`Compact context`)**: When a conversation approaches the auto-compact threshold, the Assistant first replaces older tool outputs with short summaries in what the model sees (the full outputs stay in the conversation record), then summarizes older turns into a compact checkpoint while preserving essential project decisions. Compaction sends only the older entries that are about to leave the context, together with the previous summary once, and asks the model for a structured summary covering the goal, constraints and preferences, progress, key decisions, next steps, and key context. The program adds the list of files read and modified and the most recent user messages verbatim, keeps roughly the last 32k tokens of conversation unchanged (proportionally less on small windows), and provides the current todo checklist with the summary. If the summary is truncated or does not free enough space, the Assistant abandons that compaction and keeps the original context; after three consecutive automatic compaction failures it pauses automatic compaction until you run `Compact context` manually or switch models, and after a failed automatic attempt it waits a few steps before trying again. Compaction also runs inside long single-prompt tool-call loops, cuts only at user or assistant boundaries so a tool call stays with its results, and retries after a request-size or context-overflow error. Near the limit, the output cap for a single reply shrinks automatically. After a reply is cut off by the output limit, the Assistant continues from there, and after a successful turn it can compact and continue again as long as each compaction frees space. Compaction reserves 32k tokens for output (a quarter of the window on small models). Subagents inherit the parent conversation's limit and adjust it to their own model window. Messages that a compaction kept and that you later delete are no longer sent to the model. You can also run `Compact context` manually from the context gauge menu, and when the conversation has too little older context to reclaim it reports `Nothing to compact yet` instead of failing.

![Assistant Conversation History Drawer](../assets/screenshots/en/assistant-history.png)

### Prompt Help Sessions

Each generation node can have one node-bound prompt-help session shared by the Inspector `AI help` bar and the Assistant. Open it inline with `AI help` or switch to the Assistant with `Open in Assistant`; both surfaces show the same conversation and pending proposal card. Prompt-help sessions appear in `Conversation history` like other conversations: changing the node display name keeps the conversation, changing the node ID moves it, and deleting the node leaves the conversation in history while a new node with the same ID starts a fresh session.

A prompt-help turn sends the live prompt editor text, including unsaved edits, as the base prompt, together with the node's model, parameters, input slots, compile preview, referenced entities and variants, style entities, attached templates, and earlier accepted or discarded decisions; a video node also sends the prompts and meeting frames of its [neighboring shots](04-canvas-and-generation.md#ai-prompt-help). The assistant runs in a restricted read-only tool scope with no built-in commands, no connector tools, and no file or canvas mutations; it proposes a complete prompt through `propose_prompt` and never writes the node. For video nodes the context pack includes the built-in `video-prompting` skill and the prompt format rules of the node's model; other nodes include `image-prompting`. When exactly one storyboard document names the video node's ID, its rows for that node are sent too. Openflow checks each proposal against the model's format. These make a proposal `Invalid`: a hand-written model marker, Chinese text outside dialogue or quotation marks in a MiniMax H3 or Gemini Omni prompt while both `Translate video prompts to English before sending` and `Keep my wording in its original language` are off, a missing or unfilled MiniMax H3 frame alignment sentence, and a storyboard viewing task copied into the prompt. A very short viewing task only warns the assistant and does not block `Apply`. Attached reference images carry matching `image_id` labels, and each visual structured input includes the `image_id` of the image actually attached or points to a direct `view_reference` lookup when that image is unavailable, with frame selectors for video inputs. In the Assistant, a proposal renders as a card with the target node name, summary, status badge (`Proposed`, `Invalid`, `Accepted`, `Discarded`, `Superseded`), a collapsible diff (`Show changes` / `Hide changes`), and `Apply` / `Discard` actions; invalid proposals show diagnostics and cannot be applied. Proposal summaries, diagnostics, and diff lines are selectable like the rest of the chat.

`Apply` uses the live draft when the node editor is open and the saved prompt otherwise; if the live prompt no longer matches the proposal base prompt, the card disables `Apply` with the stale reason. Applying writes the node prompt as one project undo step and records an `Accepted` decision; discarding records a `Discarded` decision without writing the node. While a prompt-help run is active, messages typed in the Assistant composer queue locally and are sent in order after the run finishes so every turn gets fresh context and a fresh base prompt.

## Plan Mode and Goal Mode

- **`Plan` Mode**: Toggle `Plan` in the Assistant to have the Assistant draft a structured execution plan before touching project files. When the plan is ready, a **Plan review** card appears with three choices:
  - `Discuss`: Ask questions or debate trade-offs before changing the plan.
  - `Keep planning`: Revise and refine the plan further.
  - `Approve & run`: Execute the approved plan.
- **Goal Mode**: Enables autonomous multi-round execution toward a multi-step creative objective (such as building entities, drafting shot tables, and wiring generation nodes), pausing automatically for any required approvals or user questions.

## Approvals, Sandbox, and Interactive Questions

Sensitive or cost-bearing actions pause execution and present an inline **Approval card** (which also surfaces under `Needs attention` on `Home`):

| Approval Category | Prompt / Safeguard |
| :--- | :--- |
| MCP & external runtimes | `Allow launching the configured MCP process?`, `Allow a non-loopback HTTP connection?`, `Install this MCP bundle?`, `Remove this MCP bundle?`, `Probe the configured runtime?` |
| Shell commands | `Run command` — shows the command in a borderless monospace block with a copy button and its labeled working directory, and when the Assistant supplies one, its reason. The card appears when a command asks to leave the sandbox and carries the `Runs outside sandbox` badge. On macOS, other commands run directly inside the **macOS Seatbelt** sandbox without a card. |
| Plugin tools | A `Plugin tool` card showing the plugin name with a `Read` or `Write` badge, `Tool: <tool>`, `Source: <plugin id>`, and the formatted arguments preview. Read-only plugin tools never ask. Plugin write tools ask every time in both modes, including `Full access`, because plugin writes run outside the host sandbox. Plan mode hides write tools from the assistant. A scheduled automation run cannot show a prompt, so a write tool never runs there in either mode; it fails because user confirmation in the foreground is required. |
| Memory deletion | `Edit files` — shown when the Assistant asks to delete a project memory; lists each affected file with its change type (`Added`, `Changed`, `Deleted`, or `Moved`) and added and removed line counts before anything is deleted. Click a file row, or focus it and press `Enter` or `Space`, to expand its diff with line numbers; the first file starts expanded, while binary files show `Binary file, no preview`. Long diffs show the first 20 lines with `Show all N lines`, and `Show less` collapses them back; files beyond the line limit end with the caption `N more lines not shown`. When the available height is short, the file list and diff area scroll inside the card while the approval header and actions stay pinned, and the card can use up to 70% of the measured panel height, capped by the space above the composer, so changed lines stay reachable before `Approve`. |
| Generation cost | `Approve this generation cost?` — confirms estimated media spend before dispatching paid provider calls. |

Plugin tools provided by installed plugins appear in tool lists according to the plugin's tools switch, the current scope, and the active execution permission. A plugin write tool asks for approval every time, under `Auto in sandbox` and `Full access` alike; read-only plugin tools run without a prompt. Denying a plugin tool approval returns a denied tool result to the assistant instead of running the tool. While a plugin is running a node action, its tools are unavailable to the assistant, which is told to try later instead of retrying repeatedly.

![Plugin tool approval card with plugin, tool, arguments, and source](../assets/screenshots/en/assistant-plugin-tool-approval.png)

When several requests are pending, the first available approval is highlighted. Scroll to review each request. `Approve` and `Reject` apply to that request. `Abort` stops the whole run. Nothing is approved until you press `Approve`; selecting or focusing another control never approves a request. Switch between `Auto in sandbox` and `Full access` at any time from the composer permission button; connector and plugin write tool approvals always ask, and Plan mode and scheduled runs keep the read-only and sandbox safety boundaries described above regardless of the selected mode. Commands that run directly still appear in the transcript as ordinary command calls.

When you answer a card, it disappears from the conversation immediately. A card shows `This request is no longer active.` only when the request really expired before it could be answered, for example because its run ended or the project changed; a repeated or late answer raises no error. If the answer fails for another reason, the card comes back and the error appears above the composer.

When the Assistant needs a creative decision or clarification, it displays a question card with the request title (the decision object), the question text (the consequence), the step chips and the fields in one scrollable body while the action row stays pinned at the bottom behind a subtle divider. The pinned row keeps the single primary `Submit answer` or `Next` action on the right and `Skip` on the left (`Back` appears on later steps), while the keyboard hint scrolls with the body below the fields so choices get the space first. Selecting an option only changes the answer; it never submits the answer or approves the request. `Skip` sends a skipped answer without approving the request. The body scrolls and shows a thin vertical scrollbar at rest only when its content overflows, with a reserved gutter so the bar never covers the fields; keyboard focus keeps the focused option in view, and the dock can use up to 70% of the measured panel height, capped by the space above the composer, so choices have room to stay visible in short windows.

- **Option cards**: Single-choice and multi-choice questions show vertical option cards with radio or checkbox indicators, descriptions and a `Recommended` badge when an option is recommended. The selected card uses an accent border and subtle accent fill. Options with a resolved image show a rounded 4:3 thumbnail, which shrinks to a compact thumbnail in a narrow panel so the label and badge stay readable alongside it; a missing image shows a dashed image-off placeholder with an `Image unavailable` tooltip. When every option has an image, cards switch to a two-column image-first grid with the thumbnail above the label, badge and description, falling back to one column when the panel is narrow.
- **References**: `@{…}` references in question prompts, option labels and descriptions render as inline chips in the current canvas scope, matching Assistant messages; ambiguous and unresolved references show the same warning or invalid states with their reason in the tooltip instead of raw syntax. References in question text and Markdown previews resolve to their display names.
- **`Other…`**: When custom answers are allowed, the last row is `Other…`. Selecting it reveals an inline input inside the card and focuses it automatically; the typed text becomes the custom answer. In single-choice questions it replaces the other selection, while in multi-choice questions it is additive.
- **Previews**: Focusing, hovering or selecting an option with a Markdown preview shows the preview below the option list in an inset surface captioned with the option name. Selection pins the preview while hover shows it temporarily. Long previews are clipped and expand with `Show more` / `Show less`.
- **Notes**: For choice and confirm questions, a left-aligned ghost `Add note` button with a plus icon reveals a single-line note input the same width as the options; it stays visible once opened, and an empty note is not submitted.
- **Confirm and text questions**: Yes/No confirmations appear as `Yes` / `No` option cards; text and number fields keep their input or text area.
- **Multiple questions**: Two to four questions with prompts show a compact step strip of header chips marked current, answered with a check, or invalid with a dot. Only the current question is visible, and the pinned action row adds `Back` and `Next`, with `Submit answer` on the last step. Submitting validates every step: every invalid step keeps its inline error and a danger dot, and the card jumps to the first invalid step.
- **Keyboard**: `↑` / `↓` move between option cards, `1`–`9` select option N of the current question, `Space` toggles the focused option, `Enter` continues to the next step or submits from an option card, `Cmd/Ctrl+Enter` does the same from any text field or text area, and `Alt/Option+←/→` switches questions from an option card. Text inputs keep their editing keys.
- **Answered summary**: After the request settles, the `Request input` tool row summarizes structured requests as `Asked N questions` with the first question header beside it. Expanding the row lists each header chip, question text and answer: selected labels joined with commas, plus `Other: …`, `Note: …`, or `Skipped` when present. Legacy single-question calls show the truncated question and its text answer; unrecognized older output falls back to the raw arguments and result.

![Assistant Patch Approval, Command Approval, and Interactive Question Cards](../assets/screenshots/en/assistant-approval-question.png)

## Subagents and Teams (`storyboardTeam`)

The Assistant can delegate specialized work to isolated **subagents**. Each sub-agent card in the transcript shows its name, a status badge (`Running`, `Completed`, `Failed`, `Limit reached`, `Cancelled`, or `Awaiting input`), the task summary, and any result preview; click the card to open its transcript, and click `Back to parent Assistant` in the header to return to the main thread.

Openflow ships with the built-in **`storyboardTeam` (`Storyboard Team`)** multi-agent team:

| Role | Responsibility |
| :--- | :--- |
| `director` (entry) | Defines creative boundaries, assigns writing and review tasks, delegates to `writer` and `reviewer`, and delivers a unified written storyboard plan. |
| `writer` | Drafts the structured written storyboard from the plot, characters, and duration constraints. |
| `reviewer` | Audits the storyboard against shared continuity rules (`continuity.md`) and story constraints before final handoff. |

Plugins can also provide teams. Plugin teams are available to the assistant like workspace teams, with the plugin reported as their source, and they are read-only: tools cannot edit their resources. Project teams take precedence over plugin teams with the same name; among plugins, assistant extension order decides which plugin's team wins. Disabling the plugin or turning off its Teams switch hides its teams.

## Skills Tab

Open the `Skills` tab in the Workspace left panel to inspect the skills available to the Assistant:

![Workspace Left Panel Skills Tab](../assets/screenshots/en/skills-tab.png)

| Skill Display Name | Skill ID | Purpose |
| :--- | :--- | :--- |
| `Video production workflow` | `workflow` | Turns an idea, novel, script, or assignment into a video from brief to delivery; starts or continues videos, short dramas, comic dramas, animations, and films |
| `Asset design` | `asset-design` | Extracts, defines, and maintains reusable Library entities (character, location, prop, style, voice) under `entities/**/*.xml`, including reference-sheet nodes and design rules |
| `Storyboard and shot design` | `storyboard-shot` | Breaks scripts into shot tables under `docs/` and materializes approved shots as generation nodes on a canvas |
| `Video prompt syntax` | `video-prompting` | Writes and edits video generation prompts for Seedance, MiniMax H3 and other video models, including dependent-shot drafting, AI motion/performance rules, and free local title cards (`openflow-local/title-card`) |
| `Image prompt writing` | `image-prompting` | Writes and minimally edits image generation prompts with `@{...}` references, selector/role binding, literal visual phrasing, and multi-reference first-frame composition |
| `Long video chaining & continuity` | `long-video-chaining` | Chains multi-segment long takes beyond a model's single-generation cap: per-clip first-frame versus reference-image decisions, clean handover frames, anti-drift keyframe re-anchoring, and `sequence` ordering |
| `Project migration guide` | `project-migration` | Guides supervised migration from a read-only legacy project into a new semantic V3 Openflow project, covering Library entities and docs, V3 canvases and nodes, media import, the migration report, and finish checks |
| `Create template` | `template-authoring` | Turns a repeated writing or prompting pattern into a reusable project template saved under `.agents/templates` |

### Standalone Creative Skills

These consolidated standalone craft skills cover visual review, shot craft, and shot and narrative continuity.

| Skill Display Name | Skill ID | Purpose |
| :--- | :--- | :--- |
| `Visual review` | `visual-review` | Inspects actual reference images, video clip frames, and generated outputs with `view_reference` to assign visual roles, resolve conflicts, sample handover frames, verify opening stills, and diagnose targeted repairs. |
| `Shot craft` | `shot-craft` | Applies AI-generation-specific visual craft for framing, scale, perspective, camera axes, three-layer lighting and color, blocking, natural motion, and observable performance. |
| `Shot & narrative continuity` | `continuity` | Tracks cross-scene story events, persistent and temporary character/prop states, adjacent-shot handover matching, reverse-angle reprojection, and actual-footage-versus-intent reconciliation. |

Plugins can add skills to this tab. Plugin skills appear like other skills and are read-only; the assistant reads them with `Read skill`, whose source line shows the skill's `plugin://<plugin-id>/skills/<skill>/SKILL.md` location and resolves references inside the same skill. Project, user, and built-in skills take precedence over plugin skills with the same name; among plugins, assistant extension order decides and the first match wins. Disabling the plugin or turning off its Skills switch removes its skills from the tab and from the assistant's skill list.

When the Assistant writes generation nodes, it writes the needed script, storyboard, dialogue, and action content directly into each prompt and never links prompts to documents or document sections. A video prompt states where each person stands, which way they face and what touches what in the first second, and the pose held in the last second, so the next shot can open from it.

A recurring person's, prop's or place's look comes from the image of its Library variant, or from the variant's [English visual anchor](03-semantic-library-and-entities.md#english-visual-anchor), and not from a neighboring prompt. The Assistant tells you when both are missing. When a neighboring clip shows something the storyboard does not plan, it names the conflict and does not carry it on.

When a story time is recorded for a shot, the Assistant can look up injuries, held items and other states from any earlier scene in the continuity ledger. It does not guess story time from shot numbers, reports missing states as unknown, and adds ledger entries only after you confirm them. After a change it lists the affected shots it knows of and reruns none of them.

The Assistant writes each video prompt in the format of the node's model:

| Model | Prompt the Assistant writes |
| :--- | :--- |
| Seedance | Labeled blocks in a fixed order, in the project language |
| MiniMax H3 | Descriptions in your language under fixed English keys: three keys for text only or a first or last frame, six keys with reference images. Shot markers, speaker numbers, camera names, and the frame alignment sentence also stay in English. Spoken lines keep their language |
| Gemini Omni | Plain descriptions in your language with time spans and a few fixed English phrases. Omni cuts between shots by default, so a one-take says `In a single continuous shot, no scene cuts.` Prompts with spoken lines ask for no subtitles, because Omni may draw them into the picture. Google has not evaluated Chinese dialogue, so listen to the result |
| Any other model, including plugin models | A generic format: plain sentences from the opening to the held ending, within the limits the model declares. The Assistant tells you that the model has no format of its own and suggests trying one clip first |

MiniMax H3 and Gemini Omni expect English, but you can write and edit their prompts in your own language. Choose the text model that translates in the `Assistant`, then turn on `Translate video prompts to English before sending` below the prompt in the `Inspector`. The switch appears for [video models that need an English prompt](03-semantic-library-and-entities.md#prompt-rules-of-the-selected-video-model) and applies to all projects. Openflow then translates the descriptions when you generate a video, alone or in a batch:

- You keep one prompt, in the language you wrote it. Editing, `Preview compile`, `Read back in your language`, and `AI help` proposals never translate it.
- Dialogue, lyrics, on-screen text, references, and the format's fixed English words are not translated.
- Each new run can send one more request to the text model, which uses that model's quota.
- Videos made before Openflow checked prompts are sent as they are until you change their text and save in the `Inspector` while the switch is on, accept a proposal from `AI help`, or have the Assistant rewrite the whole prompt.
- Prompts for other video models, images, and audio are not translated.

When translation is off, `AI help` writes new prompts for these models in English and tells you about the switch. It does not translate an existing prompt in another language; it asks you to choose. In a normal conversation the Assistant writes in your project language and reminds you to turn translation on. [`Keep my wording in its original language`](03-semantic-library-and-entities.md#prompt-rules-of-the-selected-video-model) comes first: a video with `Keep my wording in its original language` on is sent in your language without translation. A small edit changes only the words you asked about.

When a node has a first frame, the prompt does not describe the people and the place in the picture again; it covers the motion, camera, sound, ending, and anything that newly enters. With a first and a last frame it describes the path between them. The Assistant checks each prompt itself and mentions only what failed or could not be checked.

Sound for a video follows one of three routes:

- **Native audio** is the default: the model speaks the lines and moves the lips in the same generation.
- **A fixed voice** works on MiniMax H3 and Seedance: bind audio clips as `audio-reference`, without a first or last frame. MiniMax H3 takes up to 3 and also needs at least one image or video reference. Gemini Omni does not take audio references.
- **An external voice** added in editing suits narration, back views, and wide shots. When lips are visible, use a lip-sync tool outside Openflow, because the Seedance, MiniMax H3, and Gemini Omni nodes have no lip-sync input.

The Assistant plans a storyboard so that one clip is one video node with one or more table rows. The [storyboard table](05-documents-and-scripts.md#storyboard-table-columns) has 11 columns; `片段/生成方式` shows which rows belong to the same clip.

The join column of a storyboard table (`接上一镜` in the built-in template) states how each shot follows the one before, in one of three ways:

- **Continue** (`接着演`): the same camera with no cut, opening on the last frame of the previous shot.
- **Cut** (`切镜头`): everyone stays in place and faces the same side of the frame, while the angle or shot size clearly changes. Each clip is generated on its own, so from nearly the same camera small differences look like a jump in the picture.
- **Skip** (`跳时间`): time or place changes, and the shot opens on a new picture.

Before a batch of videos, the Assistant suggests trying the hardest body contact or join first, because the storyboard has to change if that one cannot be filmed. Clips of 15 to 30 seconds are not the default: the scene decides the length, and the Assistant merges shots into a longer clip only when the action is simple and similar shots have not kept failing.

Review runs in three tiers:

1. **Single shot**: ask the Assistant to check each clip against the storyboard.
2. **Seam**: ask it to check the joins, where it compares the last frame of each clip with the first frame of the next, or open [Seam Inspection](04-canvas-and-generation.md#seam-inspection) to play the join yourself and choose a repair.
3. **Full episode**: play the [preview in Assemble film](07-creative-studio-workflows.md#previewing-selected-clips) once from start to end and judge hook, rhythm, voice, and length. The Assistant cannot watch the film, so it needs your answer here.

The Assistant gives each rejected item one reason, so repeated failures are easy to spot: `identity` (person or outfit), `location` (space, scale, or light), `contact-action` (touch, grip, or movement), `audio-lipsync` (line, voice, or lips), or `pacing` (rhythm or cut point).

When the Assistant reviews a clip, it answers 5 to 8 questions taken from the storyboard with Pass, Fail, or Uncertain and names the frame it looked at. Camera movement, lip sync, and acting stay Uncertain until you play the clip. After 4 repair rounds on one shot it stops and leaves the decision to you. When the story depends on a pose, such as a hug from behind, the Assistant can suggest making a still of it first, because wording alone may not hold the pose.

The `workflow` skill also governs how image prompts use the project style. The project style is saved as a Library style entity under `entities/<style-id>.xml` with two variants: a one-sentence cue with the style image, and an `Art bible` with the full guidelines (see [Style cue and art bible](03-semantic-library-and-entities.md#style-cue-and-art-bible)). Asset image prompts start with the short cue, the style image itself is generated from the art bible, and retouching uses neither.

### Novel Adaptation

Give the Assistant a novel and ask, for example, `Turn this novel into a comic drama`. The `workflow` skill then works in this order:

1. **Initial reading**: the Assistant reads the opening, the main turns, and the ending or latest chapter.
2. **One question card**: it asks for format and look, episode length and count, how freely to adapt (follow, strengthen, or rebuild the source), and voice, with a cautious default first.
3. **Art style**: a style entity the project already has is reused without a new confirmation image.
4. **Full reading and outline**: every chapter is read before the outline of several episodes is locked. Episodes are cut where a character's situation changes, not by chapter or word count. Each source event is kept, merged, moved forward, rewritten, or cut with a reason and a chapter citation, and added beats are tagged as new.
5. **Pilot**: 3 episodes when an episode runs 5 minutes or less, 1 episode when it runs longer. Only the characters, locations, and props that appear in the pilot are made first.

For each location, the Assistant first collects the spatial facts with their chapter citations, then rewrites them as an empty set without character names or actions. The location gets a neutral name, and the name used in the novel, such as `Lin Xiao's bedroom`, becomes an alias.

You do not need to split a long novel yourself. Add it to the project as one UTF-8 `.txt` or `.md` file and ask the Assistant to import it: its `import_novel_source` tool saves each chapter as a `source` document under `docs/source/`, splits long chapters so the Assistant can read each document in one call, and creates a coverage index (see [Importing a Novel as Source Documents](05-documents-and-scripts.md#importing-a-novel-as-source-documents)). The Assistant keeps the alias table, the list of planted hooks and their payoff episodes, and the continuity notes in `docs/` and checks them by reading; Openflow has no automatic check for an adaptation, so review these lists yourself before you approve the outline.

A script gets at most two rounds of structural review and one round of wording review before the Assistant asks for your approval. Sharp or risky ideas cut along the way go into an Idea Bank document (template `doc/idea-bank`), which is reread once before the script is locked.

The Assistant prepares the generation nodes. When it has no tool to generate media, it asks you to select the nodes, click `Run selected`, and confirm the plan in the [Run Bar](04-canvas-and-generation.md#run-bar-and-candidate-takes); nothing is generated until you click `Run`.

### V3 Project Protocol Reference Skills

Openflow also ships with 6 built-in protocol skills that keep the Assistant on the V3 data contracts when it reads and writes project files:

- `protocol/manifest`: Project manifest protocol (`openflow.toml`)
- `protocol/entity`: Entity XML protocol (`entities/*.xml`)
- `protocol/gen-node`: Generation node XML protocol (`canvases/<canvas>/nodes/*.xml`)
- `protocol/doc`: Document Markdown protocol (`docs/*.md`)
- `protocol/canvas`: Canvas V3 view protocol (`canvases/<canvas>/canvas.json`)
- `protocol/mentions`: Mentions and selectors protocol (`@{...}`)

Each skill row shows a concept icon and its full wrapped description (hover for the same localized description); built-in skill names follow the app language, and custom skills always show their own name and description. Clicking a skill opens the Assistant panel and inserts `/skill:<id> ` at the cursor so you can add details before sending.

## Templates Tab

Open the `Templates` tab in the Workspace left panel to browse reusable writing and prompt templates, filtered by kind (`All`, `Drafting`, `Fragment`) and search text (`Filter templates`). Built-in template names and descriptions follow the app language, and search matches both languages; custom templates always show their own name and description.

![Templates Tab and Template Preview Panel](../assets/screenshots/en/templates-tab-preview.png)

### Template Kinds and Scopes

- **Kinds**:
  - `Drafting` (`Drafting templates`): Full structural skeletons for entity descriptions, scripts, storyboard tables, and the Idea Bank.
  - `Fragment` (`Fragment templates`): Reusable prompt blocks (framing, lighting, portrait, turnaround sheets) composed into generation prompts.
- **Scopes**: `Built-in` (shipped with Openflow), `Global` (shared across all your projects), and `Project` (customized inside the current project).

### Create a Template with the Assistant

Ask the Assistant to turn a pattern you reuse into a template, for example `Create a lighting template for rainy neon streets`. The built-in `Create template` skill (`template-authoring`) clarifies the kind, language and fields, checks existing project and built-in templates, and writes the result to `.agents/templates/<category>/<slug>.md` in the current project. Templates created this way are project-scoped: the Assistant does not write to the global template folder or to `.openflow/templates`.

The new template appears in the `Templates` tab and in the `@` mention list of the Assistant composer without restarting the app. Use `@template:<category>/<slug>` to attach it, or select it in the `Templates` tab.

### Template Preview Panel (`TemplatePreviewPanel`)

Select a template to see its content under the `Template` heading; the selected template stays highlighted in the left list while its preview is open. The preview header shows the localized built-in name and description, or the custom template's own name and trimmed description (omitted when empty), followed by `Drafting` or `Fragment` and `Built-in`, `Global`, or `Project` tags. Built-in templates hide the file location and refresh control. `Global` and `Project` templates show their file path, middle-elided with the full path in a tooltip, alongside a `Reveal in Finder` button; the refresh button by the title re-reads the template and disables with a `Refreshing…` tooltip while loading. If loading, opening the editor, or revealing fails, the error alert shows `Retry`, which repeats that failed action.

The preview body is selectable and scrolls inside the panel with a scrollbar; wide tables scroll horizontally, and the scroll position resets when you switch templates. The action footer stays pinned under the body. Available actions depend on the template scope:

- `Edit in editor` (`Global` and `Project`): Opens the writable template in your local text editor.
- `Copy & edit locally` (`Built-in`): Copies the read-only built-in template to a writable local copy and opens it in your local text editor.
- `Open in workspace` (`Project` only): Opens the template directly in the Openflow Document Editor.
- `Attach to chat`: Adds the template to the Assistant composer as a context reference chip without sending a message.

### All 15 Built-In Templates

| Template Name | Kind | Path | Purpose |
| :--- | :--- | :--- | :--- |
| `Character profile` | `Drafting` | `character/profile.md` | Describe a character’s face, hair, build, and posture for an entity description, in any style |
| `Character variant state` | `Drafting` | `character/variant-state.md` | Complete visible state of a costume, age, or injury variant: age and build, clothing, hair and makeup, accessories, and marks |
| `Script scene` | `Drafting` | `doc/script-scene.md` | Standard screenplay scene format with visible actions and dialogue |
| `Storyboard table` | `Drafting` | `doc/storyboard-table.md` | Structured 11-column shot breakdown table for `docs/*.md`, with a scene header and each shot's clip and input mode, join, viewing task, camera, and opening and ending state |
| `Idea bank` | `Drafting` | `doc/idea-bank.md` | List of sharp or risky ideas cut in review, with the reason and a final verdict for each |
| `Location scene design` | `Drafting` | `location/scene-design.md` | Spatial layout, architecture, materials, and fixed light source positions for location entities |
| `Prop design` | `Drafting` | `prop/design.md` | Object category, shape, scale, material, and marking skeleton for story-critical prop entities |
| `Global art direction` | `Drafting` | `style/art-direction.md` | Art bible skeleton for style entities: four required axes, an optional shape and line axis, and an optional line for the look to keep |
| `Voice profile` | `Drafting` | `voice/profile.md` | Speaker timbre, pacing, and delivery skeleton for voice entities |
| `Location establishing shot` | `Fragment` | `framing/location-establishing.md` | 3/4 wide spatial establishing view preset for empty location reference images |
| `Cinematic mood lighting` | `Fragment` | `lighting/cinematic-mood.md` | Directional key and rim lighting preset for narrative keyframes |
| `Studio neutral lighting` | `Fragment` | `lighting/studio-neutral.md` | Even, color-accurate studio softbox lighting preset for asset references |
| `Front portrait close-up` | `Fragment` | `portrait/front-closeup.md` | Clean front-facing head portrait framing preset for character reference images |
| `Character turnaround sheet` | `Fragment` | `sheet/character-turnaround.md` | Horizontal four-view character reference sheet preset |
| `Prop 2x2 reference sheet` | `Fragment` | `sheet/prop-2x2.md` | 2×2 multi-angle prop reference sheet preset |

## Project and Global Memory

The Assistant maintains persistent **Memory** entries at two scopes:

- **Project Memory**: Stores project-specific continuity decisions, naming conventions, and creative rules scoped strictly to the active project.
- **Global Memory**: Stores your cross-project preferences (such as default writing tone, prompt language, or preferred workflow habits) shared across workspaces.

Relevant memory summaries are indexed automatically into new Assistant sessions so you do not have to repeat standing instructions.

## Background Tasks (`Background tasks`)

Click `Tasks` in the bottom status bar to open the **Background tasks** center (`TaskCenter`). The number counts queued and running tasks. A separate warning dot indicates a failure, interruption, or result that needs review, even when no tasks are active.

![Background Tasks Center](../assets/screenshots/en/task-center.png)

Active tasks stay above recent ones while the header keeps the active count and `Clear completed` in view. Each row leads with the task identity—the specific name or safe project, node, or asset context—followed by its state, queue position, deduplicated source context, and elapsed time when available; active rows also show their current phase, and queued tasks omit elapsed time. A progress bar and percentage appear only while an active task reports a fraction. Action buttons (`Cancel`, `Retry`, `Check again`, `Dismiss`, `Open result`) sit in a right-aligned footer row and wrap when space is tight. Elapsed time is shown in `Background tasks`, not in the Home `Task queue`. Durations under a second appear as `<1 s`. Click the close button or press `Esc` to dismiss the panel.

`Background tasks` tracks every asynchronous job across Openflow: `Image generation`, `Video generation`, `Audio generation`, `Canvas run`, `Assistant run`, `Asset import`, `Project export`, `Project clone`, `Project search`, `Project replace`, `Price estimate`, `Provider setup`, and `App update`.

- **States**: `Queued` (with queue position), `Running`, `Completed`, `Failed`, `Cancelled`, `Interrupted`, and `Result needs review`.
- **Result needs review**: A generation appears as `Result needs review` when the provider accepted it but the result did not come back, or when the app cannot confirm whether the request was accepted after a restart. The title shows the generation type and node label, for example `Image generation · Hero shot`. The row explains the state in plain words:
  - Accepted with a saved remote task id: `Provider accepted it but the result didn't come back. It may be billed.`
  - Not accepted: `Not sure the request reached the provider. Check your provider dashboard for charges.`

  Clicking a `Result needs review` row opens the project, selects and reveals the node on its canvas, and opens it in the `Inspector`. Requests rejected before submission (for example rate limits, insufficient balance, or invalid configuration) are recorded as `Failed` instead of `Result needs review`.
- **Task actions**:
  - `Check again`: Shown only when the provider accepted the request and saved a remote task id. It checks the existing provider job without resubmitting or double-charging (`Ask the provider for the result without resubmitting`). If the result comes back, normal candidate takes are restored; if the result is still unknown, the row stays with a short note.
  - `Dismiss`: Hides the `Result needs review` task permanently for the project. Dismissing does not cancel or confirm the provider job, so check your provider dashboard for charges when you are unsure.
  - `Retry`: Re-runs a failed task.
  - `Open result`: Opens the completed media output directly in the viewer.

## Automations

Click `Automations` in the Assistant panel header to configure scheduled Assistant runs for a project. Each automation combines a prompt with one of four schedule types:

| Schedule Type | Behavior |
| :--- | :--- |
| **Once** | Executes once at a specific scheduled date and time. |
| **Interval** | Repeats on a fixed time interval. |
| **Daily** | Runs once per day at a configured local time and timezone. |
| **Weekly** | Runs on selected days of the week at a configured local time and timezone. |

From the `Automations` sheet, you can create, edit, manually trigger, pause, resume, cancel an active run, or delete any scheduled automation.

---

[← Previous: Documents and Scripts](05-documents-and-scripts.md) | [Index](README.md) | [Next: Assemble Film →](07-creative-studio-workflows.md)
