# Getting Started

This chapter introduces Openflow, its supported desktop platforms, the first-run onboarding wizard, Global Sidebar navigation, and the `Home` screen.

## What Openflow Is

Openflow is a local-first desktop creative studio for developing ideas, novels, and scripts into reusable visual assets, storyboards, and generated images, videos, and audio on an infinite canvas. Every project is stored as a plain folder on your disk containing human-readable XML, Markdown, JSON, and media files, backed by local Git checkpoints and an integrated AI assistant.

## Supported Platforms and Window Requirements

Openflow runs natively as a desktop application on:

| Platform | Support Notes |
| :--- | :--- |
| macOS | Full desktop experience including native media playback and macOS Seatbelt command sandboxing |
| Linux | Full desktop experience including native media playback |
| Windows | Full desktop authoring and generation; native in-app video and audio playback is unavailable on Windows (see [Chapter 9](09-assets-and-media-viewer.md)) |

The application enforces a minimum window size of **960 × 700** pixels and defaults to **1280 × 800** pixels. Window position and size are restored across launches and clamped to connected displays.

## Launching Openflow and the Welcome Wizard

Openflow opens on `Home` after launch instead of reopening your last project; recent projects are listed under `Continue creating` on `Home`. To reopen the last project automatically when Openflow starts, turn on **Restore last project on launch** in **Settings > General**. When you launch Openflow for the first time (before a project has been opened), the **Welcome to Openflow** wizard guides you through three setup steps (`Step 1 of 3` through `Step 3 of 3`). The progress label appears at the top; `Skip` moves past the current step, and `Back` returns to the previous one. The wizard fills the window without the sidebar. A rounded 4:3 illustration sits beside the first step and shrinks to a smaller side card in a narrow window.

1. **Choose interface language**: Use the language dropdown at the top right; it shows the current language. Choose `System` (follows your OS locale), `English`, or `简体中文`. You can change this later in `Settings`.
2. **Connect a text model**: Click `Connect a text model…` to configure an AI provider so the Assistant can help write scripts, break down storyboards, and edit nodes. You can click the `Skip` button at the top right to configure models later, or `Continue` once the status shows `A text model is connected.`.
3. **Start your first project**: On the first step, `New project…` comes first, `Continue last project` comes next when a recent project exists, and `Open folder…` follows; `Continue last project` reopens the most recently registered project. On the third step, choose `New project…` to create a fresh project folder or `Open folder…` to open an existing Openflow project directory.

![Openflow First-Run Welcome Wizard](../assets/screenshots/en/welcome-wizard.png)

## Navigating the Global Sidebar

The Global Sidebar sits on the left edge of the window and provides top-level navigation across the application. Collapse or expand it at any time with the `Collapse sidebar` / `Expand sidebar` button or `Cmd/Ctrl+\`. Groups with a heading show a smaller, dimmer heading aligned with the navigation labels; the headings are hidden when the sidebar collapses to icons.

| Sidebar Item | Description |
| :--- | :--- |
| `Search projects, assets, commands` | Opens the Command Palette (`Cmd/Ctrl+K`) to search projects and commands. `Cmd/Ctrl+P` opens Quick Open in Files mode for the current project's files; a read-only mode badge (for example `@ Files`) appears above the search field. Type `@` for files or `>` for commands. |
| `Home` | Opens the launchpad with the prompt composer, `Continue creating` recent projects when available, `Quick start` templates, `Get started` checklist, `Task queue`, and `Assistant activity`. |
| `Projects` | Opens the full Projects directory to create, open, filter, sort, rename, export, relocate, or remove recent projects. |
| `Assets` | Opens the Asset library to browse and manage media belonging to the active project. |
| `Plugins` | Opens the Plugins directory to install, enable, inspect permissions for, or uninstall extensions (including plugin-provided media providers and canvas node actions). |
| `Recent` | Lists recently opened projects for one-click switching. |
| `Local workspace` | Status footer indicating local workspace mode. |
| `Settings` | Opens application settings (`Cmd/Ctrl+,`) for appearance, language, text and media providers, connectors, and logs. |

Use `F6` and `Shift+F6` to cycle keyboard focus forward and backward across major application regions.

## Using the Home Screen

The `Home` screen greets you by time of day (`Good morning`, `Good afternoon`, or `Good evening`) and puts every common starting point in one place.

![Openflow Home Screen Overview](../assets/screenshots/en/home-overview.png)

### Prompt Composer

At the top of `Home`, the composer (`Describe what you want to create and let the inspiration begin…`) lets you launch directly into a project and start an Assistant session:

- **Project selector (`Project`)**: Target an existing project or choose `New project` to create one from your prompt.
- **Model selector (`Text model`)**: Choose which configured text model handles the request. If none is configured, Openflow prompts `Configure a text model to start creating.`.
- **Attachments (`Attach files`)**: Attach up to **20** files per message. Attaching files requires selecting an existing project (`Open an existing project to attach files`). Pasted long text attachments can be converted back into inline input via `Restore to input`.
- **Submit (`Start creating`)**: Opens the target project workspace and dispatches your prompt to the AI Assistant.

### Quick Start Cards

`Quick start` offers four one-click entry workflows. When recent projects exist, it sits below `Continue creating`; otherwise it follows the composer directly. Each card shows a title, a short description, and an action caption: `Blank canvas` shows `New project`, while the other three show `Fill prompt` and place their prompt in the composer. The cards are equal size: four across when there is room, otherwise a 2×2 grid; a narrow window always shows two columns.

| Card | Purpose |
| :--- | :--- |
| `Blank canvas` | Shows the `New project` action label and opens the `New project` dialog to create a project that starts from an empty canvas (`Start from an empty canvas`). |
| `Novel to storyboard` | Pre-fills a novel adaptation prompt (`Import chapters and let the Assistant split shots`). The Assistant first summarizes the story facts and character relationships, then proposes an adaptation direction with a 3-episode outline, and waits for your confirmation before it drafts the script and storyboard. For a short excerpt, it confirms the adaptation plan first, then writes a single-scene storyboard in the standard 11 columns. See [Novel Adaptation](06-ai-assistant-skills-and-templates.md#novel-adaptation). |
| `Character sheet` | Pre-fills a character design prompt (`Keep looks and anchor images consistent`) to define appearance, outfit, personality, and front/side/back turnarounds. |
| `Image to video` | Pre-fills a video motion prompt (`Turn first frames into video in batches`) to animate attached images with camera movement and scene motion. |

### Continue Creating

`Continue creating` appears directly below the composer and above `Quick start` when you have recent projects, showing your most recent projects so you can jump back into a workspace immediately. In a narrow window it becomes a row you can scroll sideways. Click `All projects` to open the full `Projects` directory.

### Get Started Checklist

The `Get started` checklist tracks initial setup milestones:

1. `Connect a model` — Configure a text model provider.
2. `Create a project` — Initialize or open your first project folder.
3. `Complete the first generation` — Choose a media model (`Open media models`) and run a generation node on a canvas.

Completed items are marked automatically, and the checklist hides itself once all three are complete. Click `Dismiss getting started` to hide the checklist at any time.

### Task Queue and Assistant Activity

Two live feeds on `Home` keep long-running work visible across projects:

- **`Task queue`**: Displays active and queued background jobs (such as image, video, and audio generation, canvas runs, assistant runs, asset imports, and project exports) with each task's identity, queue position or current phase, determinate progress when reported, and the cancel action; cancellation requests show a disabled cancel control (`Cancellation requested`). The Home queue shows active and queued tasks only and omits elapsed time.
- **`Assistant activity`**: This bordered panel shows at most five recent Assistant actions under the active `All` / `Needs attention` filter. Each row shows the task type, project or node name, and the specific status or error. With no activity yet, it offers actions to create or open a project; with nothing to review, it shows a short message. In a narrow window it appears below the rest of the Home content. `Waiting for approval` rows include the concrete request and open the project when clicked, where its approval card is ready; `Result needs review` rows show the generation type and node label (for example `Image generation · Hero shot`) and explain whether the provider accepted the request and whether it may be billed; clicking a row opens the project, selects and reveals the node on its canvas, and opens it in the `Inspector`, with `Check again` offered when a remote task id was saved and `Dismiss` always available. Failed and interrupted rows show the localized error and offer `Retry` when the backend allows it, or `Open task` otherwise.

![Home Screen Active Task Queue and Assistant Activity](../assets/screenshots/en/home-activity.png)

---

[← Back to Index](README.md) | [Next: Projects and Workspace →](02-projects-and-workspace.md)
