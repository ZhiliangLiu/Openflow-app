# Google Flow semi-automatic web bridge

This document states the requirements for a manually installed plugin. The plugin bridges Openflow canvas nodes to the Google Flow (video, image) and Google Flow Music (music) web apps through a visible, managed Chrome window. It also states the general host capabilities the plugin runtime must provide for it.

The bridge targets interactive, one-at-a-time creation. It removes the manual steps between the canvas and the web pages: copying prompts, uploading reference images by hand, and dragging downloaded results back onto the canvas. It also makes a personal Google AI Pro subscription's credits usable from the canvas workflow.

## Constraint

Google AI Pro credits for Google Flow and Google Flow Music are consumed only by the web apps on labs.google. The Gemini API bills separately and does not accept them. Observed 2026-12-10; recheck at the sources below.

* [Developer forum: AI Pro does not include API access](https://discuss.ai.google.dev/t/does-google-one-ai-pro-include-api-access-for-veo-3-or-is-it-limited-to-flow-only/110794)
* [Manage your Google Flow credits](https://support.google.com/flow/answer/16526234)
* [Manage your AI credits and Google Flow Music plan](https://support.google.com/flow/answer/17083870): Flow Music credits are counted separately; AI Pro maps to the Flow Music Plus plan.

## Packaging and distribution

| ID | Requirement |
| --- | --- |
| P1 | The bridge is a WebAssembly plugin package (`.ofplugin`, see the [plugins specification](../../architecture/modules/plugins.md#data-format)). It is neither bundled with the app nor installed by default; the user installs it by hand from a local file. |
| P2 | The app binary and repository build contain no Google-specific code, URLs or page scripts. All Flow-specific knowledge lives in the plugin package: target URLs, page scripts, labels and settings UI. |
| P3 | Uninstalling the plugin removes its node actions and settings entry. It does not delete its browser profile without separate confirmation. Captured files already in `assets/` stay in place. |
| P4 | The plugin's manifest declares every permission it uses. Installation shows them and requires the user's confirmation. |

## Host capabilities required from the plugin runtime

The plugin runtime in `crates/plugins` exists only as a specification today. Its permissions and host imports cover HTTP, constrained files, configuration, clipboard and notification. The bridge needs the general capabilities below in addition. They are generic, not Google-specific, and any browser-bridge plugin can use them. When this proposal is accepted, they are specified in the [plugins specification](../../architecture/modules/plugins.md), which then owns them.

| ID | Capability | Requirement |
| --- | --- | --- |
| H1 | `browser` permission | Declares a domain allowlist. The managed browser may navigate and run scripts only on allowlisted domains, plus the sign-in domains the user is redirected to. Undeclared or ungranted use returns `plugins.permission_denied`. |
| H2 | Managed visible browser | One visible (headful) Chrome window per plugin, run as a supervised child process. The window uses a persistent profile under the app data directory dedicated to that plugin. It is opened on request, stays resident, and does not take focus on each operation. The host owns the Chrome process; the plugin only issues requests. No embedded WebView, no local HTTP listener. |
| H3 | Page operations | Open or focus a tab on an allowlisted URL. Run a script packaged in the plugin against the page and return its JSON result. Attach host-provided local files to a file input (CDP `DOM.setFileInputFiles`). Report whether the page is reachable and which URL it shows. |
| H4 | Download capture | The browser downloads into a host-owned staging directory (`Browser.setDownloadBehavior` with `eventsEnabled: true`). The host reports a download to the plugin only after `Browser.downloadProgress` reaches `completed`. Partial `.crdownload` files are never exposed. |
| H5 | Node actions | The plugin contributes actions to the menus of chosen node types (video, image, audio). Invoking an action gives the plugin the node's compiled text prompt and handles to its linked reference media. The plugin gets handles, not raw paths or file contents, and passes them back to H3 for file attachment. |
| H6 | Output delivery | The plugin hands a completed download to the host as the output of a target `(canvasId, nodeId)`. The host moves the file into `assets/<nodeId>/` through the `workspace` module without reading it fully into memory. It then records the file as the node's current output and refreshes the node preview. |
| H7 | Node status | The plugin can set and clear a status on a node ("Waiting for download from Flow") with a cancel action that calls back into the plugin. |
| H8 | Sign-in fallback | If Google refuses sign-in in the CDP-launched window ([Sign in with a supported browser](https://support.google.com/accounts/answer/7675428)), the host closes the managed process, waits for the profile's `SingletonLock` to be released, and opens plain Chrome on the same profile for sign-in. On macOS both launches access the Keychain the same way, so the cookies remain readable. |
| H9 | Cancellation and limits | Every browser operation is a cancellable host import that respects the call deadline, as required for all host imports. A crashed browser or plugin affects only that plugin. |

## Plugin behavior

### Scope and non-goals

* **Interactive only.** One generation at a time, with the user adjusting the prompt and picking a take in between. The plugin is not a provider in automatic DAG runs and offers no batch or unattended mode.
* **Minimal page control.** The plugin does not operate volatile controls (model picker, aspect ratio, camera motion), does not read the credit balance and keeps no credit price table. It depends on exactly two page anchors: the prompt input and the reference-file input.
* **Two targets.** Google Flow (video, image) and Google Flow Music (music).

### Settings and sign-in

| ID | Requirement |
| --- | --- |
| S1 | The plugin's settings page, a declarative UI, offers "Open Flow window" and shows whether the session is signed in. It has no API key field. |
| S2 | The user signs in to Google by hand in the visible window. Neither the plugin nor the app stores a Google password or token; the session exists only in the plugin's browser profile. |

### Send to Flow

| ID | Requirement |
| --- | --- |
| F1 | Video, image and audio nodes offer "Send to Flow". Audio nodes target Flow Music; the others target Flow. |
| F2 | The action takes the plugin's single-task lock, then makes sure the target tab is open and signed in. If it is not signed in, the action asks the user to sign in in the visible window and stops. |
| F3 | The action fills the node's compiled text prompt into the page's prompt input. If the node links reference images or first/last frames, it attaches them to the page's file input. |
| F4 | The action stops before submission. The user reviews the parameters and clicks Generate in Flow, and also handles any verification step, CAPTCHA or pop-up there. |
| F5 | If an anchor cannot be found, the action reports which step failed. Download capture (C1–C4) still works after the user pastes the prompt by hand. |

### Download capture

| ID | Requirement |
| --- | --- |
| C1 | "Send to Flow" sets that node as the single active capture target, and the node shows the waiting status with a cancel action (H7). |
| C2 | When the user downloads a take with Flow's own download button, the completed file (H4) is delivered to the active capture target (H6) and the waiting status clears. |
| C3 | Sending another node while a capture is pending moves the capture target to the new node. |
| C4 | Cancelling the waiting status clears the capture target. Later downloads land in the staging directory and are not attached to any node. |
| C5 | No automatic reruns, retries or recovery across restarts. A take generated in Flow stays in the visible browser, so downloading it again after a restart captures it once the user has sent the node again. |

## Risks

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Driving labs.google over CDP may violate the [Google Terms of Service](https://policies.google.com/terms?hl=en-US) | The Google account or AI Pro subscription may be rate-limited or restricted | Not distributed with the app; manual install for personal use; one generation at a time at a human pace; a separate, non-primary Google account is recommended |
| Google refuses sign-in in CDP-launched Chrome | No initial session | Plain Chrome fallback (H8); checked by the validation gate |
| A Flow redesign moves the two anchors | One-click fill stops working | Page scripts ship in the plugin package and are fixed by a plugin update, without an app release; download capture keeps working (F5) |
| The resident window steals focus | Canvas editing is interrupted | The window opens without focus (H2) and is brought forward only for sign-in or an error |

## Validation gate

Before the plugin runtime capabilities above are built for this plugin, a throwaway prototype on macOS must pass all four checks. If any check fails, the design is adjusted or dropped.

1. **Sign-in and session persistence.** Sign-in succeeds in a visible Chrome window on a dedicated persistent profile, either launched over CDP or through the plain Chrome fallback. After restarting the managed process, the session is still signed in without repeated macOS Keychain prompts, and it lasts several days.
2. **Filling.** A script fills a prompt and attaches one or two local reference images with `DOM.setFileInputFiles` on Flow image, Flow video and Flow Music.
3. **Download capture.** After a manual click on Flow's download button, a `Browser.downloadProgress` `completed` event arrives reliably and the complete file is moved intact, with no `.crdownload` race.
4. **Human-pace stability.** Three to five consecutive generate-and-download rounds at real creative intervals complete without risk-control interception.

## Acceptance

* **Host capabilities, in `crates/plugins` and `crates/connectors` tests:**
  * `browser` permission enforcement (undeclared, ungranted and off-allowlist navigation all rejected);
  * persistent profile and headful configuration;
  * staging downloads and the completed-only event;
  * node action invocation, output delivery through `workspace`, node status;
  * cancellation and deadline behavior.
* **Plugin, against a local fixture page that reproduces the Flow controls, driven by the real host:**
  * prompt filling and file attachment;
  * signed-out detection;
  * the missing-anchor error.

  Tests skip when Chrome is missing, like the existing browser tests.
* **Distribution:** a release build of the app contains no Google Flow strings or scripts, and without the plugin installed no Flow action or setting appears.
* **End to end on macOS:**
  1. Install the `.ofplugin` by hand and confirm its permissions.
  2. Sign in through the settings page.
  3. Send a video node with a reference image, an image node and an audio node.
  4. Generate, pick a take and download each in the web page.
  5. Each file lands in its node's `assets/<nodeId>/` and the preview refreshes.

## Open questions

| Question | Options | Owner |
| --- | --- | --- |
| Which plugin world carries node actions and capture | Extend the `tool` world with node actions; or add a dedicated `bridge` world | Repository owner, with the plugins specification |
| Submit automatically after filling | Keep stopping before submission; or add an opt-in "submit after fill" plugin setting once filling proves stable | Repository owner |
| Confirmation when the capture target moves | Move silently (C3); or ask first | Repository owner |
