# Models, Connectors, and Plugins

This chapter explains how to configure **Text models** and **Media models**, connect external tools and services through **Connectors** (MCP servers, `.mcpb` bundles, A2A teams, browser automation, web search, and web fetch), and understand the current status of **Plugins** and **Local models**.

Open **Settings** with `Cmd+,` (macOS) or `Ctrl+,` (Windows/Linux), or select **Settings** in the sidebar.

---

## Text Models

Open **Settings > Text models** to manage the language model providers that power the AI assistant, text generation nodes, and script/canvas workflows.

> **[Screenshot Placeholder: `settings-text-models`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/settings-text-models.png`
> - **Capture method:** `ui_snapshot --routes settings-text-models`
> - **What to show:** Settings > Text models showing the Providers list, Add provider button, model table (Model, Provider, Context, Max output, Reasoning columns), and the Model details panel.
> - **Replace this block with:** `![Text models settings page showing providers and model table](../assets/screenshots/en/settings-text-models.png)`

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
   - **API key** — Stored securely in your operating system keyring. When editing an existing provider, leave this field empty to keep the stored key (`Leave empty to keep the stored key.`).
   - **Custom request headers** — Optional extra HTTP headers entered one per line as `Name: value`. Every header requires a unique, valid name.
4. Save the provider (`Model settings saved`).

### Discovering and Configuring Models

- **Fetch models**: Click **Fetch models** on a provider to query its endpoint and list available models (`Found {count} available models`). Click **Stop** to cancel an in-progress fetch, or **Retry fetch** if the request fails. Select the models you want and click **Add selected models ({count})**.
- **Add model manually**: Click **Add model** (or **Edit model…** on an existing row) to configure:
  - **Model ID** and **Model name** (Model ID must be non-empty and unique per provider).
  - **Context** and **Max output** token limits (positive integers, or leave empty to **Inherit** the model catalog value).
  - **Reasoning**: Choose **From model catalog**, **Disabled**, or **Custom levels** (where every enabled reasoning level other than `off` specifies its **Wire value**).

### Secure Credential Storage

Openflow never writes API keys in plain text to project files or logs. Provider keys and connector secrets are stored in your operating system's native credential store:

- **macOS**: Keychain
- **Windows**: Credential Manager
- **Linux**: Secret Service (for example, GNOME Keyring or KWallet)

---

## Media Models

Open **Settings > Media models** to configure image, video, and audio generation providers, monitor balances, and set spending reminders.

> **[Screenshot Placeholder: `settings-media-models`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/settings-media-models.png`
> - **Capture method:** `ui_snapshot --routes settings-media-models`
> - **What to show:** Settings > Media models showing the provider and media type filters (All, Image, Video, Audio), built-in Volcengine models (Seedream 5.5, Seedance 2.5), Ready / Setup needed status badges, Balance and Cost reminder controls, and Model details pane.
> - **Replace this block with:** `![Media models settings page showing Volcengine and template providers](../assets/screenshots/en/settings-media-models.png)`

### Built-In and Template HTTP Providers

- **Built-in Volcengine provider**: Ships pre-configured with **Seedream 5.5** (**Image**) and **Seedance 2.5** (**Video**). Click **Configure provider…** to enter your **API key** and activate the provider (status changes from **Setup needed** to **Ready**).
- **Declarative Template HTTP media providers**: Define custom HTTP media generation endpoints declaratively without executing arbitrary script code. Filter the model catalog by **All providers** or a specific provider, and by **Media type** (**All**, **Image**, **Video**, **Audio**). Select any model to inspect its **Model details**, **Supported inputs**, **Status**, and **Media type**.

### Balance, Cost Reminders, and Duplicate-Charge Protection

- **Balance**: Click **Refresh balance** to fetch your current provider credit balance (`{amount} {unit}`).
- **Cost reminder**: Click **Cost reminder…** to toggle **Show a reminder above this amount** and set a threshold **Amount**. When a generation request exceeds that amount, Openflow prompts you to approve the cost (`Approve this generation cost.`) before submitting.
- **Checkpoint Resume and Duplicate-Charge Protection**: During asynchronous generation (`Submitting request…` -> `Generating…` -> `Downloading result…`), Openflow saves a recovery checkpoint (`Saving recovery checkpoint…`). If the app closes mid-generation (`The app closed during generation`) or a response times out (`No result received. The provider may still be generating`), use **Check result** to poll the existing provider job rather than blindly resubmitting and risking a duplicate charge.

### Cleaning Up Legacy `.ts` Providers

If your data directory contains **Legacy .ts providers** from earlier builds, Openflow lists them in **Media models** so you can remove them safely. Click **Delete file**, type the exact filename (`Type "{file}" to confirm deletion.`), and confirm to remove the file from disk.

---

## Connectors

Open **Settings > Connectors** to grant the AI assistant access to external MCP tools, remote A2A teams, browser automation, web search, and web fetching. Changes to connector configurations take effect on the next Assistant turn (`Takes effect on the next Assistant turn.`).

> **[Screenshot Placeholder: `settings-connectors`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/settings-connectors.png`
> - **Capture method:** `ui_snapshot --routes settings-connectors`
> - **What to show:** Settings > Connectors showing the MCP servers list with Enabled/Running/Stopped status and authorization state, A2A teams section, Browser executable path configuration, Web search provider settings, and Web fetch network controls.
> - **Replace this block with:** `![Connectors settings page showing MCP, A2A, Browser, and Web tools](../assets/screenshots/en/settings-connectors.png)`

### Outbound MCP Servers

Model Context Protocol (**MCP**) servers expose external tools and data sources to the AI assistant.

> **[Screenshot Placeholder: `settings-add-connector`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/settings-add-connector.png`
> - **Capture method:** `ui_snapshot --overlays settings-add-connector`
> - **What to show:** The Add connector dialog showing Name, Transport selector (stdio vs Streamable HTTP), Launch command / Service URL fields, Arguments, Environment variables / Request headers, and Import JSON action.
> - **Replace this block with:** `![Add connector modal for configuring an MCP server](../assets/screenshots/en/settings-add-connector.png)`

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

Both the **Plugins** sidebar route and **Settings > Plugins** currently display an unavailability notice (`This build doesn’t support plugin management. Use Connectors to connect external services.`) with an **Open Connectors** button. The Wasmtime plugin host is in progress; use **Connectors** (MCP servers, `.mcpb` bundles, and A2A teams) to integrate external tools today.

> **[Screenshot Placeholder: `plugins-view`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/plugins-view.png`
> - **Capture method:** `ui_snapshot --routes plugins`
> - **What to show:** The Plugins sidebar route displaying the unavailable notice redirecting users to Connectors via the Open Connectors button.
> - **Replace this block with:** `![Plugins page displaying the unavailable notice and Open Connectors action](../assets/screenshots/en/plugins-view.png)`

### Local Models

The sidebar status indicator shows `Local model · Off`. The Local Models runtime crate is not yet active in **Settings**; all text and media generation runs through configured **Text models** and **Media models** providers.

---

**Navigation:** [Previous: Assets and Media Viewer](09-assets-and-media-viewer.md) · [Index](README.md) · [Next: Settings and Customization](11-settings-and-customization.md)
