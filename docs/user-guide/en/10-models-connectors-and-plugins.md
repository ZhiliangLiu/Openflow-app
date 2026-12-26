# Models, Connectors, and Plugins

This chapter explains how to configure **Text models** and **Media models**, connect external tools and services through **Connectors** (MCP servers, `.mcpb` bundles, browser automation, web search, and web fetch), and understand the current status of **Plugins**.

Open **Settings** with `Cmd+,` (macOS) or `Ctrl+,` (Windows/Linux), or select **Settings** in the sidebar. **Text models**, **Media models**, **Connectors**, and **Plugins** sit under the **Models & extensions** group in the Settings sidebar.

---

## Text Models

Open **Settings > Text models** to manage the language model providers that power the AI assistant, AI prompt help, and script/canvas workflows.

![Text models settings page showing providers and model table](../assets/screenshots/en/settings-text-models.png)

### Adding a Text Model Provider

1. Click **Add provider…** to open the **Add provider** dialog, or select an existing provider in the **Providers** row and click **Edit provider…**.
2. Choose a **Protocol**:
   - **OpenAI Completions** — Standard OpenAI Chat Completions API and OpenAI-compatible endpoints.
   - **OpenAI Responses** — OpenAI Responses API protocol.
   - **Anthropic Messages** — Anthropic Messages API protocol.
3. Fill in the provider fields:
   - **Provider ID** — Unique identifier for the provider; it is editable when adding a provider and read-only when editing an existing one. Required fields show `This field is required.` beneath the field when missing; submitting moves focus to the first invalid field.
   - **Display name** — Required human-readable label shown across model pickers.
   - **Base URL** — Custom endpoint URL (for proxies, gateways, or self-hosted compatible servers).
   - **API key** — Stored in the local Openflow credentials file. When editing an existing provider that already has a stored key, leave this field empty to keep it (`Leave empty to keep the stored key.`); otherwise the field shows how keys are stored (`The app stores this key in the local credentials file, not in project files or logs.`).
   - **Custom request headers** — Optional extra HTTP headers entered one per line as `Name: value`. Every header requires a unique, valid name. Use `{{session_id}}` in a value to send the conversation session ID.
4. Save the provider (`Model settings saved`). Backend errors appear at the top of the dialog. While saving, the primary Save and Delete provider buttons are disabled and `Saving…` appears.

When the base URL host is `opencode.ai` or a subdomain such as `api.opencode.ai`, Openflow automatically sends the conversation session ID in the `x-opencode-session` header. A custom `x-opencode-session` header takes precedence.

![Add or edit text model provider dialog](../assets/screenshots/en/settings-text-provider-editor.png)

### Discovering and Configuring Models

- **Fetch models**: In the provider editor, click **Fetch models** next to **Models** to query the endpoint and list available models (`Found {count} available models`). The button shows **Fetch models** when idle, **Stop** while running, and **Retry fetch** after a failure. Each discovered model row shows the model label above its muted ID with truncation and full-text tooltips; clicking the checkbox toggles selection once, and clicking the row outside the checkbox toggles it once. Select the models you want and click **Add selected models ({count})**.
- **Add model manually**: After saving the provider, click **Add model** next to the provider chips (or **Edit model…** in the model details) to configure:
  - **Model ID** and **Model name**: `Model name` is required in both modes; `Model ID` is required and editable when adding a model, read-only when editing, and must be non-empty and unique per provider.
  - **Context** and **Max output** token limits (positive integers; leave a field empty to **Inherit** the model catalog value).
  - **Reasoning**: Choose **From model catalog**, **Disabled**, or **Custom levels** (where every enabled reasoning level other than `off` specifies its **Wire value**).

Missing, invalid, or duplicate Model ID, Model name, Context, and Max output values appear beneath their fields, and submitting moves focus to the first invalid control. A custom reasoning error or a rejected save appears at the top of the dialog.

The model resolved by **Default model** is marked **Default model** in its details: it is your saved model choice when still configured, otherwise the first model of the first configured provider that has models. Selecting another row only changes the model you inspect and edit.

![Text model editor dialog with token limits and reasoning levels](../assets/screenshots/en/settings-text-model-editor.png)

### Credential Storage

Openflow never writes API keys in plain text to project files or logs. Provider keys and connector secrets are stored in a local credentials file:

- **macOS**: `~/Library/Application Support/Openflow/credentials.json`
- **Windows**: `%LOCALAPPDATA%\Openflow\data\credentials.json`
- **Linux**: `${XDG_DATA_HOME:-~/.local/share}/openflow/data/credentials.json`

The file is created with mode `0600` on macOS and Linux, so only your user account can read it, and every save replaces it atomically. It is stored in plain text: other processes running as the same user, and backups of your home or application-data directory, can read the keys. Protect the file like a password. Openflow migrates entries from the previous OS keychain automatically the first time they are read and removes each old entry after the copy succeeds. Editing an existing provider with an empty API key field keeps the saved key; the field shows `Leave empty to keep the stored key.` only when a key is already stored.

---

## Media Models

Open **Settings > Media models** to configure image, video, and audio generation providers, add providers installed by plugins, monitor balances, and set spending reminders. The header **Add provider…** is the only primary action on this page.

![Media models settings page showing providers, source badges, and status](../assets/screenshots/en/settings-media-models.png)

### Built-In Providers

- **Built-in Volcengine provider**: Ships pre-configured with **Seedream 5.5** (**Image**) and **Seedance 2.5** (**Video**). Click **Configure provider…** to enter your **API key** and activate the provider (status changes from **Needs configuration** to **Ready**).
- **Template HTTP providers**: Providers backed by a declarative template in your data directory appear with a **Template · {digest}** source badge. This page does not create or switch template providers.
- Filter the model catalog by **All providers** or a specific provider, and by **Media type** (**All**, **Image**, **Video**, **Audio**). Select any model to inspect its **Model details**, **Status**, **Media type**, and read-only **Source** badge.

### Adding a Provider Installed by a Plugin

Plugin packages can contribute media providers. Install and enable the package on the **Settings > Plugins** page first; installation and enabling stay on that page.

1. Click **Add provider…**. The dialog lists every media provider from installed and enabled plugins. Each row shows the provider label, the plugin name and version, the model count, and a neutral **Added** badge when the plugin is already recorded as the provider's source. **Added** only means the source has been added; the provider may still require configuration, such as an API key. Its actual readiness is shown separately as **Ready** or **Needs configuration** on the **Media models** page. **Add** is the only primary action.
2. Select a provider (the selected row shows a radio check next to its name) and click **Add**. Openflow records the plugin as the provider's source and opens the configure dialog for it.
3. If no plugin provides a media provider, the empty state explains why and offers **Open plugin settings**, which closes the dialog and opens **Settings > Plugins**.
4. If loading the list fails, the dialog shows the localized error with **Retry**; a load failure does not change any setting. Long provider and plugin labels truncate with full-text tooltips, submit errors appear at the top of the dialog and scroll into view, and **Add** disables while submitting (`Saving…`).

The provider's **Source** badge in the details pane is read-only: **Built-in**, **Template · {digest}**, **Plugin · {name} {version}**, **Source disabled**, or **Unavailable** when the provider cannot be used for another reason. For plugin sources, the details pane also shows the configured **Plugin ID**.

![Add provider dialog listing a plugin media provider](../assets/screenshots/en/settings-media-add-provider.png)

### Switching a Provider to Another Plugin

Uninstalling or disabling a plugin keeps the saved settings and API key of its media providers. When the source is disabled and another installed, enabled media-provider plugin contributes the same provider id, the details pane shows a **Use {plugin name}** action for each such plugin.

1. Select the provider whose source is disabled.
2. Click **Use {plugin name}**. The confirmation dialog names the new plugin and explains that the saved settings and API key will be passed to it.
3. Confirm with **Use provider**. Openflow switches the provider's source plugin and package digest to the new plugin, keeps its saved settings, API key, local service confirmation, and cost reminder, and makes the provider usable immediately without restarting Openflow.

Openflow never switches a provider to another plugin automatically when you install a plugin. If the current plugin is still installed, Openflow keeps its provider and rejects an unconfirmed switch.

### Deleting a Provider

Every configured plugin media provider, including one whose source is disabled, has a **Delete provider** action in the details pane.

1. Select the provider and click **Delete provider**.
2. Review the destructive confirmation. It names the provider and explains that its saved settings and API key are removed and that canvases and nodes referencing it show it as unavailable.
3. Confirm with **Delete provider**. The provider entry disappears and its stored API key is deleted. Canvases and nodes that reference the provider id remain intact and show the normal provider-unavailable state.

Uninstalling a plugin does not delete its media provider configurations; use **Delete provider** to remove them permanently. Normal provider actions (including **Configure provider…**, **Refresh balance**, and **Cost reminder…**) appear in one row; **Clear credential** and **Delete provider** appear on a separate row below them.

### Configuring a Provider

Click **Configure provider…** in the details pane and fill the fields declared by the provider:

- **Text fields** accept the provider value, for example an endpoint URL.
- **Number fields** accept a number inside the range or limit shown below the field.
- **Switch fields** toggle a boolean option.
- **Select fields** choose one of the declared values.

Required fields carry a marker, including required selects. Numeric fields with bounds show the allowed range or one-sided limit below the field; submitting validates every field, marks each invalid field, keeps the dialog open, and moves focus to the first invalid field. A rejected save shows the localized error at the top of the dialog without echoing field values. Backend errors and the loopback confirmation callout scroll into view; while submitting, Save is disabled and `Saving…` appears. Clearing an optional field and saving removes its stored value.

The **API key** field appears only when the provider needs a host-injected secret. The key is stored in the local Openflow credentials file described above, never in project files or settings JSON. When a key is already saved, the field is empty and shows **Leave empty to keep the stored key.** Saving the form without a key keeps the stored one.

![Configure media provider dialog with rule fields and the secret field](../assets/screenshots/en/settings-media-configure.png)

To remove a saved key, select the model and click **Clear credential** in the details pane, then confirm. Generation through that provider stays unavailable until you save a new key; the provider's rule values are kept.

### Provider Status

The status column and the details pane use the same states:

| Status | Meaning |
| :--- | :--- |
| **Ready** | The source is available, the configuration is complete, and the provider can run its models. |
| **Needs configuration** | A required field or the host key is missing. Hover over the status badge or open the details pane to see missing fields and any source error, then open the configure dialog to fill them. |
| **Source disabled** | The selected plugin is disabled, revoked, uninstalled, or its contribution is gone. The details pane shows the reason, keeps the configured values, and offers **Use {plugin name}** for each installed plugin that contributes the same provider id, plus **Delete provider**. |
| **Schema unavailable** | The model schema could not be loaded, so the model cannot be called. |
| **Unavailable** | The provider is known but not callable for another reason. |

Disabling, revoking, or uninstalling a plugin removes its providers from new tasks and shows **Source disabled**, while keeping their saved settings and API keys. Reinstalling the same plugin restores them, and **Use {plugin name}** can bind them to another installed plugin that contributes the same provider id. A generation that is still polling keeps retrying while its plugin is disabled until the provider returns a terminal result or you cancel it; after the app restarts, a generation that may already have been submitted remains **result unknown** and Openflow does not submit it again.

### Prompt Rules Declared by a Plugin

A plugin can declare which prompt format and language each of its video models takes. Openflow uses the declaration for `AI help`, for the text that references expand to, and for the [checks before generating a video](03-semantic-library-and-entities.md#prompt-rules-of-the-selected-video-model). Models without a declaration keep working, with rules inferred from the model name and marked as unverified.

Upgrade Openflow before you install a plugin version that declares prompt rules. Openflow versions without this support can't read the model schema of such a plugin, so its models can't be used. They also can't open video nodes that were created or marked with the new checks.

### Balance, Cost Reminders, and Duplicate-Charge Protection

- **Balance**: Click **Refresh balance** to fetch your current provider credit balance (`{amount} {unit}`). When the provider declares no balance API, the button is disabled and provider and model details show **This provider has no balance API.** Refreshed balances appear in both provider and model details, and a failed refresh keeps the last confirmed value there and marks it **Showing the last confirmed balance**.
- **Cost reminder**: Click **Cost reminder…** to toggle **Show a reminder above this amount** and set a threshold **Amount** (the field shows a currency prefix). When a generation request exceeds that amount, Openflow prompts you to approve the cost (`Approve this generation cost.`) before submitting. When a provider cannot quote a price, the dialog says **Price unknown** and the threshold comparison is unavailable for that run. An invalid amount shows `The cost reminder amount must be a non-negative number.` below **Amount** and keeps the dialog open.

![Media provider cost reminder threshold dialog](../assets/screenshots/en/settings-media-cost-reminder.png)

- **Checkpoint Resume and Duplicate-Charge Protection**: During asynchronous generation (`Submitting request…` -> `Generating…` -> `Downloading result…`), Openflow saves a recovery checkpoint (`Saving recovery checkpoint…`). While a submitted job is being polled, a lost connection or failed poll shows `Connection lost, retrying…`; Openflow keeps retrying with backoff until the provider reports completed, failed, or cancelled, or you cancel the task. After acceptance, cancelling calls the provider's cancel API once; a confirmed cancellation ends as `Cancelled`, while an unconfirmed cancellation ends as unknown with the remote task ID preserved and does not resume automatically. If the app closes mid-generation (`The app closed during generation`) or a response times out (`No result received. The provider may still be generating`), use **Check result** to poll the existing provider job rather than blindly resubmitting and risking a duplicate charge. If the network drops while a request to a plugin provider is being submitted, Openflow distinguishes two cases. When the request never left, it shows `The request was not sent. Check your connection and try again.` and you can retry right away. When the request may have arrived, it shows `The connection dropped and the provider may already have received the request. Check the provider console before retrying.` so that you do not pay twice.

### Audio Output

Plugin media providers can return audio as WAV (`audio/wav`) or MP3 (`audio/mpeg`). MP3 output uses the FFmpeg available to Openflow (the path in settings, or the first `ffmpeg` on your system PATH), and the FFmpeg build must include the `libmp3lame` encoder. When FFmpeg or that encoder is unavailable, the task fails with a clear message and no file; install a compatible FFmpeg build or ask the provider for WAV instead. Openflow never returns WAV data labelled as MP3.

Some plugin providers keep a video request open for several minutes instead of polling a job. Openflow allows that call to run up to the timeout the provider declares and never resubmits it; if the app closes before the result arrives, the task ends as **result unknown** and can be checked or started again according to the provider's recovery rules.

### Local Service Providers

A plugin media provider can run against a service on this computer, such as a generation client that exposes a local address. This works only when all of the following hold:

- The plugin asked for **Connect to services running on this computer** and you approved it at installation.
- The provider is configured with an address in the form `http://127.0.0.1:<port>`. Only `127.0.0.1` and `localhost` are accepted; `localhost` is stored as `127.0.0.1`. `::1`, other IP addresses and network names are not.
- You confirm that exact address for the provider in its configure dialog. Openflow stores the confirmation together with the address and asks again whenever the address changes. The previous address and port stop working immediately.

The configure dialog for such a provider shows its own fields, typically a client address and a key. Enter the raw key without a `Bearer ` prefix; Openflow adds the authentication scheme the provider declares. After the first save, Openflow shows **This provider connects to http://127.0.0.1:{port}. Only allow this if you started that service yourself.** Turn on **Allow connection to this address** and save again to grant the connection. Local traffic uses plain HTTP, so only confirm an address whose service you started yourself; another local program that takes over the port can receive the key if your service is not running.

While the local service is not ready, Openflow keeps retrying without submitting a job for up to the provider's readiness window. If the readiness window runs out, the task ends as **not submitted** and nothing was charged. If you close Openflow during that wait, the task ends as **result unknown** instead, because the last retry may already have reached the provider; check the provider before starting the task again.

### Cleaning Up Legacy `.ts` Providers

If your data directory contains **Legacy .ts providers** from earlier builds, Openflow lists them in **Media models** with their **Provider ID**, shortened **SHA-256**, and **Config keys** so you can identify each file. Legacy `.ts` providers are no longer executed; replace each one with a built-in provider, a provider template, or a Wasm plugin and verify the replacement before deleting the old file. Click **Delete file**, type the exact filename (`Type "{file}" to confirm deletion.`), and confirm to remove the file from disk.

---

## Connectors

Open **Settings > Connectors** to grant the AI assistant access to external MCP tools, browser automation, web search, and web fetching. Changes to connector configurations take effect on the next Assistant turn (`Takes effect on the next Assistant turn.`).

![Connectors settings page showing MCP, Browser, and Web tools](../assets/screenshots/en/settings-connectors.png)

### Outbound MCP Servers

Model Context Protocol (**MCP**) servers expose external tools and data sources to the AI assistant.

![Add connector modal for configuring an MCP server](../assets/screenshots/en/settings-add-connector.png)

1. Click **Add connector…** to open the **Add connector** dialog. To import existing MCP server JSON instead, open the collapsed **Import MCP JSON** section and click **Import JSON** after pasting one server object with a string `name`, an array of such server objects, or an object whose non-empty `mcpServers` object maps names to server objects (up to 128 server entries and 1 MiB, 1,048,576 bytes); entries that use the unsupported `sse` transport are skipped. Empty, malformed, oversized, or over-limit JSON shows an inline error (`Import at most 128 MCP servers at a time.` when it exceeds 128 entries), keeps the dialog open, and focuses the import field.
2. Enter a **Name** (required, up to 100 characters) and choose a **Transport**:
   - **stdio**: Configure **Launch command** (required), **Arguments** (`--flag value, one per line`), optional **Working directory** (`/path/to/project`), and **Environment variables** (`KEY=value, one per line`).
   - **Streamable HTTP**: Configure **Service URL** (required) and optional **Request headers** (`Enter a JSON object or one Header=value per line`). The URL must be a full `http://` or `https://` URL of at most 8192 characters with no NUL character, username, password, or fragment; headers must be a JSON object with string values or one `Header=value` per line (`Use a JSON object with string values or one Header=value per line.` when invalid).
3. Click **Add**. Local validation keeps the dialog open on errors, shows inline messages under each invalid field, scrolls to and focuses the first invalid field, and clears errors as you correct them.
4. Use **Test connection** in the selected server's details to verify connectivity. Success shows `Connection test succeeded.` beside **Target**; failure shows the localized error under **Target** and lets you test again. Changing a server's configuration or removing it clears its previous test result. The **Browser**, **Web search**, and **Web fetch** cards' **Save** buttons stay disabled until a value changes and explain why (`Make a change to enable saving.` or `Saving connector settings…`); a successful save shows `Connector settings saved`.
5. **SHA-256 Approval Pinning**: Before launching a local `stdio` process (`Allow launching the configured MCP process.`) or connecting to a non-loopback HTTP endpoint (`Allow connecting to a non-loopback HTTP endpoint.`), Openflow opens the **Connector authorization** dialog and pins the approval to the configuration's SHA-256 digest (`Process launch approved` / `Non-loopback HTTP approved`). Approval covers the configuration digest only and does not cover later changes to external executables; if a configuration or bundle digest changes, Openflow prompts for approval again.

### `.mcpb` Bundles

Openflow supports inspecting and installing packaged `.mcpb` (and `.dxt`) MCP bundles across **Node**, **Python**, **Uv**, and **Binary** runtimes:

- Openflow inspects the bundle manifest and runtime requirements before installation (`Install this MCP bundle.`).
- Installed bundles appear under **MCP servers** with their **Bundle** metadata and digest-pinned approval status.
- Removing a bundle prompts for confirmation (`Remove this MCP bundle.`) and cleans up its stored files.

### Chromium Browser / CDP Connector

Under **Browser**, click **Choose…** to select the **Executable path** of a Chromium-based browser (Chrome, Chromium, Edge, or Brave), or leave it empty to use the system default (`System default` placeholder). Saving validates that the path is empty or absolute; a relative path shows `Enter an absolute path to the browser executable, or leave it empty to use the system default.` under the field and keeps the setting unchanged. The saved path is shown on one line, truncated when long, with a full-path tooltip. When enabled, the AI assistant can drive browser tabs via the Chrome DevTools Protocol (**CDP**) for web research or interactive workflows, and you can take over the live browser session directly whenever manual sign-in, verification, or inspection is needed.

### Web Search and Web Fetch

- **Web search**:
  - **Provider**: Choose **DuckDuckGo** (no API key required), **DeepSeek** (configure **DeepSeek key**), or **Tavily** (configure **Tavily key**).
  - **Max results**: Whole number from 1 to 20 (`From 1 to 20.`), limiting the search results returned per query.
  - **Timeout (ms)**: Whole number from 1000 to 60000 (`From 1000 to 60000 ms.`).
- **Web fetch**:
  - **Max characters**: Whole number from 1000 to 100000 (`From 1000 to 100000.`), capping the extracted text length returned to the assistant per page.
  - **Timeout (ms)**: Whole number from 1000 to 60000 (`From 1000 to 60000 ms.`).
  - **Network**: Choose **Direct connection** or **System proxy**.

Saving a search or fetch card validates its numbers; an invalid value shows its inline message (`Enter a whole number from 1 to 20.`, `Enter a whole number from 1000 to 100000.`, or `Enter a timeout from 1000 to 60000 ms.`), focuses the first invalid field, and keeps the saved values unchanged.

---

## Plugins

The **Plugins** sidebar route manages installed plugin packages, ordered by display name and then id. Each card shows the plugin name (truncated with a full-name tooltip), its `id · version` line, a status badge (`Enabled`, `Disabled`, `Failed`, or `Incompatible`; `Starting` and `Stopping` appear briefly during state changes), an enable switch, an overflow menu, and **Configure…** when the plugin contributes a settings page. A `Failed` plugin also shows `This plugin stopped after an error. Disable and enable it to try again.`

![Plugins page with an installed plugin card](../assets/screenshots/en/plugins-installed.png)

The same installed plugin list is also accessible under **Settings > Plugins**, which hosts each plugin's declarative configuration page; each row shows the same identity, status badge, enable switch, overflow menu, and **Configure…** action, with a failed plugin's retry hint included in its description.

![Settings Plugins page with installed plugin list](../assets/screenshots/en/settings-plugins-installed.png)

#### Installing a Plugin

1. Click **Install plugin…** and choose a `.ofplugin` package.
2. Review the permission dialog. It shows **Package**, **Plugin ID**, **Version**, and the first 16 characters of the **SHA-256** digest (use **Copy SHA-256** to copy the full value), then every requested permission with the exact origins it may contact; when any permission lists an origin, the dialog notes `Data is sent to these addresses only when you run an action that needs them.` A provider that connects to an app running on this computer also lists **Connect to services running on this computer**. Plugins that can edit node prompts list **Can modify node prompts (undoable)**; plugins that keep their own local data list **Store plugin data on this computer (up to 16 MiB)**. A plugin that extends the assistant can request **Can add content to the assistant's system prompt**, **Can replace the assistant's entire system prompt (you must approve it or turn it on in settings)**, **Can read and modify the messages you send to the assistant**, **Can read the assistant's replies and add context to the next turn**, **Can provide tools to the assistant**, and **Can add slash commands**. A plugin that bundles assistant skills and teams lists them under **Included with this plugin** as `Skill: <name>` and `Team: <name>`, with the note `These resources are read-only and need no extra permission.` If a plugin that can read conversation content (before-send hook, after-reply hook, model request hook, request-view rewrites, conversation history, stream gate, or tool-result hook) also requests network origins, the dialog shows the warning `This plugin can read your conversations and can access these addresses` followed by the addresses it may contact. A plugin built for the WIT 1.5.0 assistant runtime extensions can also request the ten permissions listed after step 4.
3. Click **Install** to approve. Cancelling the dialog installs nothing; the inspected package must be selected again.
4. When a newer package replaces an installed version, the dialog warns that the new package must be approved again. If the package bytes differ from the installed version, review every permission again.

A plugin built for the WIT 1.5.0 assistant runtime extensions requests these ten assistant permissions in the install dialog:

| Permission | Dialog text |
| --- | --- |
| `assistant_step` | Can add content before each model request |
| `assistant_request_view` | Can rewrite the request view sent to the model for a single request (remove, rewrite, or insert messages, remove tools) without changing saved history |
| `assistant_history` | Can read this conversation's message history |
| `assistant_stream` | Can inspect and intercept assistant replies and visible thinking before display |
| `assistant_retry` | Can retry model requests automatically in the same turn (may increase usage) |
| `assistant_model_params` | Can adjust model request parameters |
| `assistant_tool_results` | Can read and rewrite tool results |
| `assistant_policy` | Can request runtime limit changes (you must confirm) |
| `assistant_surface` | Can add assistant panels and actions |
| `workspace_read` | Can read text files in this project (may include project secrets/credentials; excludes .openflow/.agent/.git and default sensitive files) |

When a package requests any of `assistant_step`, `assistant_stream`, `assistant_retry`, or `assistant_tool_results`, the dialog also shows the warning `Runtime hooks can add delay: up to about 10 seconds before a model request, up to 5 seconds of held stream output per attempt, and about 20 + 30 seconds per turn in total. When a budget runs out, hooks are skipped or held output is forced to continue. If automatic retries are enabled, they may make extra model calls and increase usage.`

![Plugin installation permission review dialog](../assets/screenshots/en/plugin-permission.png)

![Plugin installation permission dialog for an assistant extension](../assets/screenshots/en/plugin-install-assistant.png)

#### Enabling, Configuring and Removing

- Use the card switch to disable or enable a plugin. A disabled plugin keeps its approved permissions and can be enabled again without another confirmation.
- Open **Configure…** to load the plugin's own settings page in **Settings > Plugins**. The page comes from the plugin's declarative tree, so it contains only host-rendered headings, text, callouts, badges, buttons, switches, single-line and multiline inputs, selects, lists and progress bars. If the plugin is running a node action, the page instead shows `The plugin is running a node action. Its settings will load when the action finishes.` and reloads automatically when the action finishes. **All plugins** returns to the installed list.
- Open the card overflow menu and choose **Uninstall…** to open a destructive confirmation that shows the plugin's `id · version` and states `The plugin stops running and its permissions are revoked. Configuration, credentials and project content are kept.` **Uninstall** is the primary action; the leading **Delete local data…** action opens a second destructive confirmation that also shows `id · version` and states `This removes the installed package copy, configuration, credentials and plugin data. Project content and published media are kept. This cannot be undone.` Uninstalling keeps any local plugin data until you use **Delete local data…**. Media providers contributed by the plugin keep their saved settings and API key; recover them with **Use {plugin name}** or remove them with **Delete provider** under **Settings > Media models**. Project content and published media are never deleted by either dialog.

![Plugin uninstall confirmation dialog](../assets/screenshots/en/plugin-uninstall.png)

![Plugin delete local data confirmation dialog](../assets/screenshots/en/plugin-delete-data.png)

#### Assistant Extensions

Plugins can extend the assistant with packaged skills and teams, prompt content, whole-prompt replacement, tools, slash commands, message processing before a send, context added after a reply, model request adjustments, stream checking, tool result rewrites, and assistant panels and actions. Plugins built for the WIT 1.5.0 assistant runtime extensions run their prompt, request, stream, and tool-result hooks in separate isolated assistant instances and never modify saved conversation history. Open the plugin's host page under **Settings > Plugins** to manage its **Assistant extensions** section. Each extension the plugin declares has its own switch:

| Extension | Effect when on |
| --- | --- |
| Skills | The plugin's skills appear in the Skills tab and are available to the assistant |
| Teams | The plugin's teams are available to the assistant |
| System prompt sections | The plugin can add text before or after the assistant's standard instructions |
| Replace whole system prompt | The plugin provides the assistant's whole system prompt in place of the built-in one |
| Tools | The plugin's tools appear to the assistant when allowed by the current run |
| Slash commands | The plugin's commands appear in the composer `/` completion as `/<short-name>:<command>` |
| Before-send hook | The plugin can allow, rewrite, or reject each message you send, and shows `Processing with plugins…` and `Cancel` while it runs |
| After-reply hook | The plugin can add a context item for the next turn after a reply finishes |
| Model request hook | Let this plugin add content before each model request and optionally rewrite the request view. |
| Stream gate | Let this plugin inspect and hold, release, or abort assistant replies and thinking before display. |
| Tool result hook | Let this plugin read and rewrite tool results before the model sees them. |
| Panels and actions | Add assistant sidebar pages, composer accessories, and message actions from this plugin. |

All declared switches whose required permission you approved start on at install except **Replace whole system prompt**, which starts off. The per-plugin **Allow automatic model retries** and **Allow runtime limit requests** switches are controlled by their own permissions and also start off. Turning **Replace whole system prompt** on opens a confirmation titled `Replace the system prompt with <name>?` with the body `This plugin will replace the assistant's entire system prompt while enabled.` and action `Turn on`; if an earlier plugin in the assistant extension order already has replacement on, the confirmation and the plugin page warn `Another plugin earlier in the Assistant extension order also replaces the system prompt. Only the first enabled one takes effect.` Only the first plugin in the order that has it on replaces the prompt. Every switch is live and is the same state the plugin's own settings page sees: turning an extension off immediately hides its skills, teams, tools, and commands, stops its prompt, message, request, stream-gate, and tool-result effects, or hides its panels and actions without uninstalling the plugin or changing its selected mode. An extension whose required permission was not approved appears disabled with `Permission not granted: <permission>`. The plugin's own settings page may show an extension as turned off by the host when you switch it off here, and can ask to turn it back on through a confirmation dialog; enabling never grants a permission you did not approve at install.

When the plugin declares any hook extension (**System prompt sections**, **Replace whole system prompt**, **Before-send hook**, **After-reply hook**, **Model request hook**, **Stream gate**, or **Tool result hook**), below the switches the page shows **Hook status**. **Running** means the isolated assistant instance that runs prompt and message hooks is working. **Not enabled** means it has not started or has no enabled hook extension. **Stopped after errors** means it stopped after repeated errors or timeouts. **Not enabled: insufficient resources** means live plugin instances reached their limit, so the assistant instance could not start. The page also shows **Assistant runtime** for WIT 1.5.0 assistant plugins, with the status of the separate runtime instance that executes dynamic prompt layout, request, stream-gate, and tool-result hooks:

| Status badge | Meaning |
| --- | --- |
| `Active` | The runtime instance is running and handling enabled runtime hooks |
| `Inactive` | The runtime instance has not started or no enabled runtime hook needs it |
| `Paused after repeated errors` | The runtime instance stopped after repeated errors or timeouts |
| `Unavailable due to plugin instance limit` | Live plugin instance quota was full, so the runtime instance could not start |

**Re-enable assistant extensions** appears when either **Hook status** is **Stopped after errors** or **Assistant runtime** is **Paused after repeated errors**. It restarts the stopped assistant instances so the plugin's node actions, settings page, tools, and commands keep working in the meantime. Faults are kept in memory and clear on restart, disabling and re-enabling the plugin, or upgrading it; **Unavailable due to plugin instance limit** resolves only when live plugin instances become available again.

When a plugin asks to enable extensions from its own settings page or a slash command, Openflow shows one dialog titled `Allow <name> to change assistant extensions?` with the line `This plugin is asking to turn on these assistant extensions:` and the requested extensions. Rows use the same wording as the install permission dialog, except that **Skills** shows `Use skills bundled with this plugin` and **Teams** shows `Use team definitions bundled with this plugin`. Choosing `Allow` turns on every extension in the request; `Don't allow` or closing the dialog leaves them off. The confirmation does not add permissions; turning on an extension whose permission was not approved fails.

![Assistant extensions section on a plugin settings page](../assets/screenshots/en/settings-plugin-assistant.png)

![Plugin-initiated confirmation to enable assistant extensions](../assets/screenshots/en/plugin-contribution-confirm.png)

Disabling a plugin stops its hook and runtime hooks, hides its skills, teams, tools, commands, and panels, and keeps its assistant switches and extension order; enabling it again restores them without another approval. An upgrade asks for permissions again, keeps switches for extensions that still exist, retry and policy switches while their permissions remain approved, and the plugin's extension order, gives newly declared extensions their defaults, turns off extensions whose permission grant is missing, and removes extensions that no longer exist. Uninstalling removes the plugin's assistant extensions and unpacked resources; reinstalling starts from defaults, while retained configuration and plugin KV data remain until **Delete local data…**. Configuration saved by the plugin, including a selected mode, survives upgrades.

**Automatic retries and runtime limit requests.** When the plugin declares `assistant_retry` or has automatic retries enabled, the page shows **Allow automatic model retries**, with the description `Lets this plugin retry a model request within the same turn when stream gating requests a retry (may increase token usage). Off by default.` While off, a **Stream gate** plugin cannot start an automatic model retry. When the plugin declares `assistant_policy` or has it enabled, the page shows **Allow runtime limit requests**, with the description `Lets this plugin ask you to confirm wider soft runtime limits. Approval mode and sandbox policies can never be changed by plugins. Off by default.` Both switches are stored per plugin, start off, and keep their state across upgrades while the permission stays approved.

When a plugin requests wider limits while **Allow runtime limit requests** is on, Openflow shows a confirmation titled `Allow runtime limit change?` with the body `<plugin> requested wider runtime limits. Review each change below before confirming.` Each requested change appears as `<key>: <old> -> <new> (max <hard>)` using **Tool output size limit**, **Project file read size limit**, and **Per-request plugin context limit**. Choose **Allow changes** to store the confirmed limits for that plugin, or **Keep current limits** or close the dialog to deny the request. The dialog never changes approval mode or sandbox policies. When the plugin declares `assistant_policy` or has confirmed limits, the page shows **Effective runtime limits** with **Reset to defaults**. Before any limit is confirmed it shows `Using host defaults.`; after confirmation it lists each limit's effective value and hard maximum. **Reset to defaults** discards the plugin's confirmed limits and returns it to the host defaults. Confirmed limits survive plugin upgrades and are cleared by **Reset to defaults** or when the plugin's permissions are revoked.

**System prompt character limit.** The **System prompt character limit** section appears on the installed plugins list under **Settings > Plugins** and on assistant plugin pages. It contains an input and **Save limit** (pressing Enter also saves). The allowed range is 8,000–100,000 characters with a default of 100,000; the description reads `Upper bound for WIT 1.5.0 dynamic system prompt budgets (8,000–100,000 characters, default 100,000).` An out-of-range value shows `Enter a number between 8,000 and 100,000.` and is not saved. The setting is the upper bound for WIT 1.5.0 dynamic prompt budgets and counts Unicode characters; oversized plugin sections are dropped whole instead of being truncated, and required host content that does not fit fails the request instead of being silently cut. A conversation where only WIT 1.4.0 assistant extensions are active keeps the earlier request pipeline and its 50,000-character assembly cap. When WIT 1.5.0 plugins and WIT 1.4.0 plugins both have active request-path extensions in the same conversation, the WIT 1.5.0 pipeline applies and 1.4.0 prompt sections are included within the same overall budget.

**Protected workspace files.** The **Protected workspace files** section appears in the same places and lists the fixed sensitive file patterns that plugins with project text read access can never read. Its description is `Plugins with project text read access can never read .openflow, .agent, .git, symlinks, protected project files, or these default sensitive patterns:` followed by badges for `.env`, `.env.*`, `*.pem`, `*.key`, `*.p12`, `*.pfx`, `id_rsa*`, `id_ed25519*`, `.npmrc`, `.pypirc`, `.netrc`, `credentials*`, `secrets*`, `.aws/**`, and `.ssh/**`. Protected project files include `openflow.toml`, semantic canvas files, `legacy/`, and `results/`; symlinks and files larger than 1 MiB are also refused. The list is read-only and cannot be weakened by a plugin.

**Content selection.** A plugin can narrow which of its own bundled resources are exposed to the assistant through host content selection from its own settings page or a slash command. It can select subsets of its bundled skills, teams, tools, and slash commands; the host enforces the stored selection when listing catalogs, tools, and commands and when invoking tools or commands. An omitted selection exposes all declared bundled resources, while an empty selection for one kind exposes none of that kind. Content selection never grants a permission or makes undeclared resources available, has no separate host toggle, and survives plugin upgrades until the plugin changes it, its permissions are revoked, or its local data is deleted.

**Audit storage.** Plugin audit data is stored outside project workspaces in Openflow's application data directory under `plugin-audit/`. It keeps per-session event records in `sessions/<session-id>/events.jsonl`, an `index.json`, and content-addressed `blobs/` for request snapshots and original or rewritten text. The app reads these records to show request-view modifications, parameter adjustments, tool-result rewrites, and retry and replay summaries. Each session's audit blobs have a 64 MiB default quota; when the quota runs out, the session's audit is marked truncated, and when an audit write fails, the session's audit is marked truncated and a gap record is added instead of failing the assistant turn. Deleting a conversation removes its audit session directory and unreferenced blobs. Rewinding or deleting a branch removes only that branch's audit references, and forking copies the audit records referenced by the fork's requests. Uninstalling a plugin or choosing **Delete local data…** does not remove existing plugin audit records.

#### Assistant Extension Order

The **Assistant extension order** section appears on the installed plugins list under **Settings > Plugins**. It lists installed assistant extension plugins in execution order; each row shows the plugin name with its `id · version` and **move up** / **move down** arrow controls (`Move <name> up` / `Move <name> down` tooltips; the first row's move-up and the last row's move-down controls are disabled), and a disabled plugin shows a `Disabled` badge. The controls save the new order, which survives upgrades, and newly installed plugins are added at the end. The order controls two things: which plugin wins when two plugins provide a skill or team with the same name, and the sequence in which plugins add system prompt sections, replace the system prompt, process messages before sending, adjust model request views, gate streams, rewrite tool results, observe replies, and contribute panels and actions. For whole-prompt replacement, only the first plugin in this order with **Replace whole system prompt** on takes effect; if a later plugin also has it on, Openflow marks the conflict on that plugin instead of applying both.

![Assistant extension order list](../assets/screenshots/en/settings-plugins-assistant-order.png)

#### Plugin Actions and Status

Plugins that declare node actions add a **Plugin actions** submenu to the semantic node context menu for the single selected node whose media type they support. If an action can contact network origins, Openflow first opens a confirmation showing the action title and labeled **Plugin**, **Node**, and **Destinations** fields; **Destinations** lists the exact origins, followed by `Data is sent to these addresses only when you run an action that needs them.` Actions without destinations run directly. A plugin can run only one node action at a time, and a node accepts only one plugin action at a time across plugins. While the node is generating, has a running action, or the plugin is already running an action on another node, the unavailable **Plugin actions** entries are greyed out. While an action runs, the node card shows a read-only status row with the plugin label and a cancel button when the plugin allows cancellation. A node action can run for up to 120 seconds.

![Plugin node action network origin confirmation dialog](../assets/screenshots/en/plugin-action-permission.png)

#### Browser Bridge Plugins and Download Capture

Plugins that declare browser capabilities request explicit per-origin permissions during installation: controlling browser tabs on specific origins, opening external pages, using a signed-in session, attaching project files, and capturing downloads. Assistant extension plugins can also bundle skills and teams for the assistant; plugin skills and teams are read-only; see [AI Assistant, Skills, and Templates](06-ai-assistant-skills-and-templates.md).

- **Isolated browser profile**: Each browser plugin uses its own dedicated profile directory inside Openflow's data directory rather than your everyday system browser profile. Browser network access is confined to the exact HTTPS origins approved at installation.
- **Download capture confirmation**: When a plugin captures a downloaded file for a canvas node and either the node already has an output or the active capture target changed while the download was in flight, Openflow pauses adoption and shows a confirmation bar at the top of the canvas so you can choose **Adopt output** or **Discard**.
- **Sign-in and manual submission**: A browser bridge plugin's settings page can open the managed browser window and check the sign-in status without an open project. A node action can fill the node's prompt and attach reference media, then stops before submission so you review and submit in the visible window. The node card then shows a waiting status with **Cancel**; when the page download completes, Openflow adopts the file as the node's output. If a page anchor is missing, the action reports which step failed and keeps the waiting capture active so you can finish that step by hand.

Legacy JavaScript plugins appear in a read-only **Legacy plugins** group with an **Incompatible** badge and an **Open migration guide** action. They cannot run in this version.

If the environment cannot host plugins, the page shows a single InlineAlert with an **Open Connectors** action instead of the installed list.

---

**Navigation:** [Previous: Assets and Media Viewer](09-assets-and-media-viewer.md) · [Index](README.md) · [Next: Settings and Customization](11-settings-and-customization.md)
