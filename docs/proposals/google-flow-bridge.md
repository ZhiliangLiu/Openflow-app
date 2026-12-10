# Google Flow semi-automatic web bridge

This proposal describes a local, personal, experimental extension that bridges Openflow canvas nodes to the Google Flow (video, image) and Google Flow Music (music) web apps through a visible, managed Chrome window. It targets interactive, one-at-a-time creation. It removes the manual steps between the canvas and the web pages: copying prompts, uploading reference images by hand, and dragging downloaded results back onto the canvas. It also makes a personal Google AI Pro subscription's credits usable from the canvas workflow. The document covers scope, design, risks, the validation gate that precedes implementation, and acceptance.

## Constraint

Google AI Pro credits for Google Flow and Google Flow Music are consumed only by the web apps on labs.google. The Gemini API bills separately and does not accept them. Observed 2026-12-10; recheck at the sources below.

* [Developer forum: AI Pro does not include API access](https://discuss.ai.google.dev/t/does-google-one-ai-pro-include-api-access-for-veo-3-or-is-it-limited-to-flow-only/110794)
* [Manage your Google Flow credits](https://support.google.com/flow/answer/16526234)
* [Manage your AI credits and Google Flow Music plan](https://support.google.com/flow/answer/17083870): Flow Music credits are counted separately; AI Pro maps to the Flow Music Plus plan.

## Scope and non-goals

* **Not shipped or distributed with the app.** The bridge is a personal, local, experimental module. Until the `crates/plugins` runtime exists ([plugins specification](../migration/modules/plugins.md)), it sits behind a Cargo feature flag that is off by default, so release builds neither compile nor register it.
* **No unattended batch automation.** The bridge serves interactive creation only: one generation at a time, with the user adjusting the prompt and picking a take in between. It must not be wired into automatic DAG cascades or batch runs.
* **No full control of the web page.** The bridge does not operate volatile UI controls such as the model picker, aspect ratio or camera motion. It does not scrape the credit balance or keep a static credit price table. DOM dependencies are kept to a minimum.

## Design

The bridge runs a visible (headful) Chrome window and works semi-automatically: one click fills the form, and the user's own download is captured back into the canvas. It provides two local bridge adapters: `google-flow` (video, image) and `google-flow-music` (music).

| Concern | Existing code reused | Required change |
| --- | --- | --- |
| Browser driver | `chromiumoxide` driver in `crates/connectors/src/browser.rs` | `BrowserOptions` gains a persistent profile directory, a resident headful window mode that does not steal focus on each operation, and a dedicated staging download directory (`Browser.setDownloadBehavior` with `eventsEnabled: true` instead of today's `SetDownloadBehaviorBehavior::Deny`) |
| Sign-in and display | `crates/app/src/adapters/browser_view.rs` (optional), or a separate managed Chrome window | One visible managed Chrome process is reused throughout; no switching between plain Chrome and headless Chrome |
| Bridge execution and file handoff | `crates/providers/src/contracts.rs`, `crates/app/src/media_generation.rs` | New local experimental bridge adapter. `MediaSource` gains a staged local file variant (such as `LocalStagedFile(PathBuf)`) so large videos are moved rather than read fully into memory as `MediaSource::Bytes` |
| Canvas binding and storage | `run_media_node` → `attach_media` in `crates/app/src/canvas_run.rs`, then `save_canvas` in `crates/app/src/save.rs` | Reused as is; the captured download is stored under `assets/<nodeId>/` through the `workspace` module and the node preview refreshes |
| Settings entry | `MediaModelsPage` in `crates/ui/src/settings/models.rs` | Visible only when the local experimental flag is on; an "Open Flow window to sign in" action and a status line; no API key field |

The design keeps the hard constraints in [`../migration/AGENTS.md`](../migration/AGENTS.md#hard-constraints): Chrome runs as a supervised child process, no embedded WebView is introduced, and no local HTTP listener is added. Every write of user data goes through the `workspace` module.

### Sign-in and resident session

In settings, "Open Flow window" starts a visible Chrome window bound to a dedicated persistent profile under the app data directory, and the user signs in to Google by hand. Openflow stores no Google password or token; the session lives only in that profile.

If Google blocks sign-in in the CDP-launched window ([Sign in with a supported browser](https://support.google.com/accounts/answer/7675428)), the bridge closes the managed process, confirms the profile's `SingletonLock` is released, and launches plain headful Chrome on the same profile for sign-in. On macOS both launches must access the Keychain the same way, or the cookies cannot be decrypted.

### Outbound: push to Flow

When the user clicks "Send to Flow" on a video, image or music node, the bridge:

1. Takes the profile's single-task session lock and makes sure the target tab (Flow or Flow Music) is open and signed in. If it is not signed in, the user is told to sign in in the visible window.
2. Receives the node's final compiled text prompt and the local paths of its linked reference images or video frames.
3. Runs a minimal injected script that fills the prompt input and, when reference images or first/last frames exist, attaches the local files to the page's file input with `DOM.setFileInputFiles`.
4. Stops before submission. The user checks the parameters (model, aspect ratio, camera motion) in the visible Flow window and clicks Generate. Verification prompts, CAPTCHAs or feature pop-ups are handled by the user in the same window.

### Return: download capture

1. "Send to Flow" sets the canvas's `(canvasId, nodeId)` as the active capture target. The node shows "Waiting for download from Flow" with a cancel action.
2. After generation, the user previews and compares takes in Flow, picks one and clicks Flow's own download button.
3. The bridge listens for CDP `Browser.downloadProgress` events and acts only on `state == "completed"`, so partial `.crdownload` files are never read. It then moves the finished file from the staging directory into `assets/<nodeId>/`, refreshes the node preview and records the file as the node's current output.
4. If the user sends a different node to Flow while a capture is pending, the active capture target switches to the new node, or the user is asked to confirm the switch.

### First-version limits

* One active capture target at a time; single-task interactive use.
* No credit balance (`balance`) and no static credit price table (`price`).
* No automatic reruns, unattended retries or recovery across restarts. The browser window is visible, so a result generated in Flow survives an app restart; downloading it again captures it.

## Risks

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Driving labs.google over CDP may violate the [Google Terms of Service](https://policies.google.com/terms?hl=en-US) | The personal Google account or AI Pro subscription may be rate-limited or restricted | Not shipped with the app, personal local use only; one generation at a time at a human pace, no batch runs; use a separate, non-primary Google account for the AI Pro subscription |
| Google refuses sign-in in CDP-launched Chrome | No initial session can be established | Plain Chrome fallback on the same profile with matching macOS Keychain access; checked by the validation gate |
| A Flow redesign breaks locating the prompt input or file input | One-click fill stops working | Only two DOM anchors are used; scripts live in separate files for quick fixes; the failing step is reported; download capture keeps working after a manual paste |
| The resident Chrome window steals input focus | Canvas editing is interrupted | One resident window, which the user can keep on another screen or in the background; the bridge asks to bring it forward only for sign-in or to handle an error |

## Validation gate

Before integration code is written, a minimal prototype on macOS must pass all four checks. If any check fails, the design is adjusted or dropped.

1. **Sign-in and session persistence.** Sign-in succeeds in a visible Chrome window on a dedicated persistent profile, either launched over CDP or through the plain Chrome fallback. After the managed process restarts, the session is still signed in without repeated macOS Keychain prompts, and it lasts several days.
2. **Text and image filling.** A script fills a text prompt into Flow and uploads one or two local reference images with `DOM.setFileInputFiles`, on all three entry points: Flow image, Flow video and Flow Music.
3. **Download capture reliability.** After the user clicks the Flow download button, a CDP `Browser.downloadProgress` `completed` event arrives reliably and the complete video, image or audio file is moved intact into the target directory, with no `.crdownload` race.
4. **Stability at a human pace.** Three to five consecutive generate-and-download rounds at real creative intervals complete without risk-control interception.

## Acceptance

* Connector unit tests cover the persistent profile directory, headful mode configuration, the download directory and handling of the `downloadProgress` completed event.
* Against a local fixture page, driven by the real connector: prompt filling, file upload injection, signed-out detection and error mapping for a missing element. Tests skip when Chrome is missing, like the existing browser tests.
* On macOS, the full loop works: enable the local experimental flag → sign in to Flow in the visible window → send a video node (with a reference image), an image node and a music node to Flow → generate, pick a take and download in the web page → the file lands in `assets/<nodeId>/` and the node preview refreshes.

## Open questions

| Question | Options | Owner |
| --- | --- | --- |
| Submit automatically after filling | Keep stopping before submission; or add an opt-in "submit after fill" setting once the fill step proves stable | Repository owner |
| Behavior when a second node is sent while a capture is pending | Switch the capture target silently; or ask for confirmation | Repository owner |
