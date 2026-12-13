# Models, Connectors, and Plugins

This chapter explains how to configure **Text models** and **Media models**, connect external tools and services through **Connectors** (MCP servers, `.mcpb` bundles, A2A teams, browser automation, web search, and web fetch), and understand the current status of **Plugins** and **Local models**.

Open **Settings** with `Cmd+,` (macOS) or `Ctrl+,` (Windows/Linux), or select **Settings** in the sidebar.

---

## Text Models

Open **Settings > Text models** to manage the language model providers that power the AI assistant, text generation nodes, and script/canvas workflows.

![Text models settings page showing providers and model table](../assets/screenshots/en/settings-text-models.png)

### Adding a Text Model Provider

1. Click **Add provider…** to open the **Add provider** dialog.
2. Choose a **Protocol**:
   - **OpenAI Completions** — Standard OpenAI Chat Completions API and OpenAI-compatible endpoints.
   - **OpenAI Responses** — OpenAI Responses API protocol.
   - **Anthropic Messages** — Anthropic Messages API protocol.
3. Fill in the provider fields:
   - **Provider ID** — Unique identifier for the provider (`Provider ID and display name are required.`).
   - **Display name** — Human-readable label shown across model pickers.
   - **Base URL** — Custom endpoint URL (for proxies, gateways, or self-hosted compatible servers).
   - **API key** — Stored in the local Openflow credentials file. When editing an existing provider, leave this field empty to keep the stored key (`Leave empty to keep the stored key.`).
   - **Custom request headers** — Optional extra HTTP headers entered one per line as `Name: value`. Every header requires a unique, valid name.
4. Save the provider (`Model settings saved`).

### Discovering and Configuring Models

- **Fetch models**: Click **Fetch models** on a provider to query its endpoint and list available models (`Found {count} available models`). Click **Stop** to cancel an in-progress fetch, or **Retry fetch** if the request fails. Select the models you want and click **Add selected models ({count})**.
- **Add model manually**: Click **Add model** (or **Edit model…** on an existing row) to configure:
  - **Model ID** and **Model name** (Model ID must be non-empty and unique per provider).
  - **Context** and **Max output** token limits (positive integers, or leave empty to **Inherit** the model catalog value).
  - **Reasoning**: Choose **From model catalog**, **Disabled**, or **Custom levels** (where every enabled reasoning level other than `off` specifies its **Wire value**).

### Credential Storage

Openflow never writes API keys in plain text to project files or logs. Provider keys and connector secrets are stored in a local credentials file:

- **macOS**: `~/Library/Application Support/Openflow/credentials.json`
- **Windows**: `%LOCALAPPDATA%\Openflow\data\credentials.json`
- **Linux**: `${XDG_DATA_HOME:-~/.local/share}/openflow/data/credentials.json`

The file is created with mode `0600` on macOS and Linux, so only your user account can read it, and every save replaces it atomically. It is stored in plain text: other processes running as the same user, and backups of your home or application-data directory, can read the keys. Protect the file like a password. Openflow migrates entries from the previous OS keychain automatically the first time they are read and removes each old entry after the copy succeeds. Editing an existing provider with an empty API key field keeps the saved key.

---

## Media Models

Open **Settings > Media models** to configure image, video, and audio generation providers, monitor balances, and set spending reminders.

![Media models settings page showing Volcengine and template providers](../assets/screenshots/en/settings-media-models.png)

### Built-In and Template HTTP Providers

- **Built-in Volcengine provider**: Ships pre-configured with **Seedream 5.5** (**Image**) and **Seedance 2.5** (**Video**). Click **Configure provider…** to enter your **API key** and activate the provider (status changes from **Setup needed** to **Ready**).
- **Declarative Template HTTP media providers**: Define custom HTTP media generation endpoints declaratively without executing arbitrary script code. Filter the model catalog by **All providers** or a specific provider, and by **Media type** (**All**, **Image**, **Video**, **Audio**). Select any model to inspect its **Model details**, **Supported inputs**, **Status**, and **Media type**.

### Balance, Cost Reminders, and Duplicate-Charge Protection

- **Balance**: Click **Refresh balance** to fetch your current provider credit balance (`{amount} {unit}`).
- **Cost reminder**: Click **Cost reminder…** to toggle **Show a reminder above this amount** and set a threshold **Amount**. When a generation request exceeds that amount, Openflow prompts you to approve the cost (`Approve this generation cost.`) before submitting.
- **Checkpoint Resume and Duplicate-Charge Protection**: During asynchronous generation (`Submitting request…` -> `Generating…` -> `Downloading result…`), Openflow saves a recovery checkpoint (`Saving recovery checkpoint…`). If the app closes mid-generation (`The app closed during generation`) or a response times out (`No result received. The provider may still be generating`), use **Check result** to poll the existing provider job rather than blindly resubmitting and risking a duplicate charge.

### Cleaning Up Legacy `.ts` Providers

If your data directory contains **Legacy .ts providers** from earlier builds, Openflow lists them in **Media models** with their **Provider ID**, shortened **SHA-256**, and **Config keys** so you can identify each file. Legacy `.ts` providers are no longer executed; replace each one with a built-in provider, a provider template, or a Wasm plugin and verify the replacement before deleting the old file. Click **Delete file**, type the exact filename (`Type "{file}" to confirm deletion.`), and confirm to remove the file from disk.

---

## Connectors

Open **Settings > Connectors** to grant the AI assistant access to external MCP tools, remote A2A teams, browser automation, web search, and web fetching. Changes to connector configurations take effect on the next Assistant turn (`Takes effect on the next Assistant turn.`).

![Connectors settings page showing MCP, A2A, Browser, and Web tools](../assets/screenshots/en/settings-connectors.png)

### Outbound MCP Servers

Model Context Protocol (**MCP**) servers expose external tools and data sources to the AI assistant.

![Add connector modal for configuring an MCP server](../assets/screenshots/en/settings-add-connector.png)

1. Click **Add connector…** to open the **Add connector** dialog, or click **Import JSON** (**Import MCP JSON**) to import an existing MCP server JSON block.
2. Enter a **Name** (up to 100 characters) and choose a **Transport**:
   - **stdio**: Configure **Launch command**, **Arguments, one per line** (`--flag value`), optional **Working directory**, and **Environment variables** (`KEY=value, one per line`).
   - **Streamable HTTP**: Configure **Service URL** and optional **Request headers** (`Header=value, one per line`).
3. Click **Add**, then use **Test connection** to verify connectivity.
4. **SHA-256 Approval Pinning**: Before launching a local `stdio` process (`Allow launching the configured MCP process.`) or connecting to a non-loopback HTTP endpoint (`Allow connecting to a non-loopback HTTP endpoint.`), Openflow opens the **Connector authorization** dialog and pins the approval to the configuration's SHA-256 digest (`Process launch approved` / `Non-loopback HTTP approved`). Approval covers the configuration digest only and does not cover later changes to external executables; if a configuration or bundle digest changes, Openflow prompts for approval again.

### `.mcpb` Bundles

Openflow supports inspecting and installing packaged `.mcpb` (and `.dxt`) MCP bundles across **Node**, **Python**, **Uv**, and **Binary** runtimes:

- Openflow inspects the bundle manifest and runtime requirements before installation (`Install this MCP bundle.`).
- Installed bundles appear under **MCP servers** with their **Bundle** metadata and digest-pinned approval status.
- Removing a bundle prompts for confirmation (`Remove this MCP bundle.`) and cleans up its stored files.

### Outbound A2A Teams

Under **A2A teams**, click **Connect team…** to link remote Agent-to-Agent (**A2A**) teams. Connected teams display **Online** or **Offline** status and can be enabled, disabled, or removed with **Disconnect**.

### Chromium Browser / CDP Connector

Under **Browser**, click **Choose…** to select the **Executable path** of a Chromium-based browser (Chrome, Chromium, Edge, or Brave). When enabled, the AI assistant can drive browser tabs via the Chrome DevTools Protocol (**CDP**) for web research or interactive workflows, and you can take over the live browser session directly whenever manual sign-in, verification, or inspection is needed.

### Web Search and Web Fetch

- **Web search**:
  - **Provider**: Choose **DuckDuckGo** (no API key required), **DeepSeek** (configure **DeepSeek key**), or **Tavily** (configure **Tavily key**).
  - **Max results**: Limit the number of search results returned per query.
  - **Timeout (ms)**: Request timeout in milliseconds.
- **Web fetch**:
  - **Max characters**: Cap the extracted text length returned to the assistant per page.
  - **Timeout (ms)**: Fetch timeout in milliseconds.
  - **Network**: Choose **Direct connection** or **System proxy**.

---

## Plugins and Local Models

### Plugins

The **Plugins** sidebar route manages installed plugin packages. Each card shows the plugin name, id and version, a status badge, an enable switch and a **Configure…** action when the plugin contributes a settings page.

![Plugins page with an installed plugin card](../assets/screenshots/en/plugins-installed.png)

#### Installing a Plugin

1. Click **Install plugin…** and choose a `.ofplugin` package.
2. Review the permission dialog. It names the package, **Plugin ID**, the first 16 characters of the **SHA-256** digest (use **Copy SHA-256** to copy the full value), and every requested permission with the exact origins it may contact.
3. Click **Install** to approve. Cancelling the dialog installs nothing; the inspected package must be selected again.
4. When a newer package replaces an installed version, the dialog warns that the new package must be approved again. If the package bytes differ from the installed version, review every permission again.

#### Enabling, Configuring and Removing

- Use the card switch to disable or enable a plugin. A disabled plugin keeps its approved permissions and can be enabled again without another confirmation.
- Open **Configure…** to load the plugin's own settings page in **Settings > Plugins**. The page comes from the plugin's declarative tree, so it contains only host-rendered headings, text, callouts, badges, buttons, switches, inputs and progress bars. **All plugins** returns to the installed list.
- Open the card overflow menu and choose **Uninstall…** to stop the plugin and revoke its permissions. Configuration, credentials and project content are kept. The uninstall dialog also offers **Delete local data…**, which opens a second confirmation before removing the installed package copy, configuration and credentials. Project content and published media are never deleted by either dialog.

#### Plugin Actions and Status

Plugins that declare node actions add a **Plugin actions** submenu to the semantic node context menu for the single selected node whose media type they support. If an action can contact network origins, Openflow first shows the destinations and asks for confirmation; actions without destinations run directly. While an action runs, the node card shows a read-only status row with the plugin label and a cancel button when the plugin allows cancellation.

#### Browser Bridge Plugins and Download Capture

Plugins that declare browser capabilities request explicit per-origin permissions during installation: controlling browser tabs on specific origins, opening external pages, using a signed-in session, attaching project files, and capturing downloads.

- **Isolated browser profile**: Each browser plugin uses its own dedicated profile directory inside Openflow's data directory rather than your everyday system browser profile. Browser network access is confined to the exact HTTPS origins approved at installation.
- **Download capture confirmation**: When a plugin captures a downloaded file for a canvas node and either the node already has an output or the active capture target changed while the download was in flight, Openflow pauses adoption and shows a confirmation bar at the top of the canvas so you can choose **Adopt output** or **Discard**.

Legacy JavaScript plugins appear in a read-only **Legacy plugins** group with an **Incompatible** badge and an **Open migration guide** action. They cannot run in this version.

If the environment cannot host plugins, the page shows a single InlineAlert with an **Open Connectors** action instead of the installed list.

### Local Models

The sidebar status indicator shows `Local model · Off`. The Local Models runtime crate is not yet active in **Settings**; all text and media generation runs through configured **Text models** and **Media models** providers.

---

**Navigation:** [Previous: Assets and Media Viewer](09-assets-and-media-viewer.md) · [Index](README.md) · [Next: Settings and Customization](11-settings-and-customization.md)
