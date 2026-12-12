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
| Windows | Full desktop authoring and generation; native video playback support is currently limited compared with macOS and Linux |

The application enforces a minimum window size of **960 × 700** pixels and defaults to **1280 × 800** pixels. Window position and size are restored across launches and clamped to connected displays.

## Launching Openflow and the Welcome Wizard

When you launch Openflow for the first time (before a project has been opened), the **Welcome to Openflow** wizard guides you through three setup steps (`Step 1 of 3` through `Step 3 of 3`):

1. **Choose interface language**: Under `Language`, select `System` (follows your OS locale), `English`, or `简体中文`. You can change this later in `Settings`.
2. **Connect a text model**: Click `Connect a text model…` to configure an AI provider so the Assistant can help write scripts, break down storyboards, and edit nodes. You can click `Skip` to configure models later, or `Continue` once the status shows `A text model is connected.`.
3. **Start your first project**: Choose `New project…` to create a fresh project folder, `Open folder…` to open an existing Openflow project directory, or `Continue last project` if a previous project is already registered.

> **[Screenshot Placeholder: `welcome-wizard`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/welcome-wizard.png`
> - **Capture method:** `cargo run -p ui --example ui_snapshot -- --routes welcome --locale en --modes light --size 1280x800`
> - **What to show:** The First-Run Welcome Wizard in light mode at 1280×800 showing the Welcome to Openflow heading, language selector, text model setup prompt, and project creation/open actions.
> - **Replace this block with:** `![Openflow First-Run Welcome Wizard](../assets/screenshots/en/welcome-wizard.png)`

## Navigating the Global Sidebar

The Global Sidebar sits on the left edge of the window and provides top-level navigation across the application. Collapse or expand it at any time with the `Collapse sidebar` / `Expand sidebar` button or `Cmd/Ctrl+\`.

| Sidebar Item | Description |
| :--- | :--- |
| `Search projects, assets, commands` | Opens the Command Palette (`Cmd/Ctrl+K`, or `Cmd/Ctrl+P` for `Quick Open…`) to search projects, files, canvas nodes, assets, skills, and commands. Prefix with `>` to filter commands only. |
| `Home` | Opens the launchpad with the prompt composer, `Quick start` templates, recent projects, `Get started` checklist, `Task queue`, and `Assistant activity`. |
| `Projects` | Opens the full Projects directory to create, open, filter, sort, rename, export, relocate, or remove recent projects. |
| `Assets` | Opens the global Asset Library shared across projects. |
| `Plugins` | Currently unavailable in this build; displays a notice with an `Open Connectors` button that opens `Settings` -> `Connectors` for external services. |
| `Previz` | Displays the standalone `Previz` view with `Aspect ratio` and `Duration` controls; standalone previz generation is not yet enabled. |
| `Recent` | Lists recently opened projects for one-click switching. |
| `Local workspace` / `Local model · Off` | Status footer indicating local workspace mode and that local model execution is currently disabled. |
| `Settings` | Opens application settings (`Cmd/Ctrl+,`) for appearance, language, text and media providers, connectors, and logs. |

Use `F6` and `Shift+F6` to cycle keyboard focus forward and backward across major application regions.

## Using the Home Screen

The `Home` screen greets you by time of day (`Good morning`, `Good afternoon`, or `Good evening`) and puts every common starting point in one place.

> **[Screenshot Placeholder: `home-overview`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/home-overview.png`
> - **Capture method:** `cargo run -p ui --example ui_snapshot -- --routes home --locale en --modes light --size 1280x800`
> - **What to show:** The Home screen in light mode at 1280×800 displaying the Global Sidebar, central prompt composer with project and text model selectors, four Quick start cards, Continue creating strip, Get started checklist, Task queue, and Assistant activity feed.
> - **Replace this block with:** `![Openflow Home Screen Overview](../assets/screenshots/en/home-overview.png)`

### Prompt Composer

At the top of `Home`, the composer (`Describe what you want to create and let the inspiration begin…`) lets you launch directly into a project and start an Assistant session:

- **Project selector (`Project`)**: Target an existing project or choose `New project` to create one from your prompt.
- **Model selector (`Text model`)**: Choose which configured text model handles the request. If none is configured, Openflow prompts `Configure a text model to start creating.`.
- **Attachments (`Attach files`)**: Attach up to **20** files per message. Attaching files requires selecting an existing project (`Open an existing project to attach files`). Pasted long text attachments can be converted back into inline input via `Restore to input`.
- **Submit (`Start creating`)**: Opens the target project workspace and dispatches your prompt to the AI Assistant.

### Quick Start Cards

Below the composer, `Quick start` offers four one-click entry workflows:

| Card | Purpose |
| :--- | :--- |
| `Blank canvas` | Start from an empty canvas (`Start from an empty canvas`) and place entities or generation nodes manually. |
| `Novel to storyboard` | Pre-fills a storyboard breakdown prompt (`Import chapters and let the Assistant split shots`) to turn a novel excerpt into per-shot framing, action, and dialogue. |
| `Character sheet` | Pre-fills a character design prompt (`Keep looks and anchor images consistent`) to define appearance, outfit, personality, and front/side/back turnarounds. |
| `Image to video` | Pre-fills a video motion prompt (`Turn first frames into video in batches`) to animate attached images with camera movement and scene motion. |

### Continue Creating

`Continue creating` shows your most recent projects so you can jump back into a workspace immediately. Click `All projects` to open the full `Projects` directory.

### Get Started Checklist

The `Get started` checklist tracks initial setup milestones:

1. `Connect a model` — Configure a text model provider.
2. `Create a project` — Initialize or open your first project folder.
3. `Complete the first generation` — Choose a media model (`Open media models`) and run a generation node on a canvas.

Completed items are marked automatically. Click `Dismiss getting started` to hide the checklist at any time.

### Task Queue and Assistant Activity

Two live feeds on `Home` keep long-running work visible across projects:

- **`Task queue`**: Displays active and queued background jobs (image, video, and audio generation, canvas runs, exports) and reflects cancellation requests (`Cancellation requested`).
- **`Assistant activity`**: Lists recent Assistant actions with an `All` / `Needs attention` filter. Status badges highlight items that are `Waiting for approval`, `Completed`, `Cancelled`, `Interrupted`, or `Result needs review`.

---

[← Back to Index](README.md) | [Next: Projects and Workspace →](02-projects-and-workspace.md)
