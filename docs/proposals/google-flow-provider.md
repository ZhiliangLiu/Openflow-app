# Google Flow media providers

This proposal describes how Openflow can generate video, images and music with the Google Flow and Google Flow Music web apps, so that a Google AI Pro subscription's credits are spent from canvas nodes. It covers feasibility, the design on top of existing crates, risks, and the validation that gates implementation.

## Constraint

Google AI Pro credits for Google Flow (video and images) and Google Flow Music (music) are consumed only by the web apps on labs.google. The Gemini API does not accept them and bills separately. Observed 2026-12-10; recheck at the sources below.

* [Developer forum: AI Pro does not include API access](https://discuss.ai.google.dev/t/does-google-one-ai-pro-include-api-access-for-veo-3-or-is-it-limited-to-flow-only/110794)
* [Manage your Google Flow credits](https://support.google.com/flow/answer/16526234)
* [Manage your AI credits and Google Flow Music plan](https://support.google.com/flow/answer/17083870): Flow Music credits are separate from Flow credits; AI Pro maps to the Flow Music Plus plan.

Spending these credits from the app therefore requires driving the web UI in a browser signed in to the user's Google account.

## Design

Two built-in media providers, `google-flow` (video, image) and `google-flow-music` (audio), drive the sites in Chrome over the Chrome DevTools Protocol. To the canvas they look like any other media provider.

| Concern | Existing code reused | Required change |
| --- | --- | --- |
| Browser control | `chromiumoxide` driver in `crates/connectors/src/browser.rs` | `BrowserOptions` gains a persistent profile directory (today `create_profile_directory` makes a temporary one) and a download directory (today downloads are denied with `SetDownloadBehaviorBehavior::Deny`) |
| In-app browser | Screencast and input forwarding in `crates/app/src/adapters/browser_view.rs` | None; used for sign-in |
| Provider contract | `MediaProviderPlugin` in `crates/providers/src/contracts.rs` | Two implementations in `crates/app/src/adapters/` with injected step scripts |
| Registration | `MediaCoordinator::install_plugin` in `crates/app/src/media_generation.rs` | Install both providers at startup |
| Result storage and canvas update | `run_media_node` → `attach_media` in `crates/app/src/canvas_run.rs`, then `save_canvas` in `crates/app/src/save.rs` | None |
| Settings | Configure dialog of `MediaModelsPage` in `crates/ui/src/settings/models.rs` | "Sign in to Google" action and a signed-in / credit balance status; no API key field |

The design keeps the hard constraints in [`../migration/AGENTS.md`](../migration/AGENTS.md#hard-constraints): Chrome is a supervised child process, not an embedded WebView, and no local HTTP listener is added.

### Sign-in

The configure dialog opens the in-app browser on `accounts.google.com`, bound to a persistent Chrome profile under the app data directory. The user signs in once. The app stores no Google password or token; the session lives only in that profile.

Google blocks sign-in from embedded or automated browsers inconsistently ([Sign in with a supported browser](https://support.google.com/accounts/answer/7675428)). If that block applies, sign-in instead launches a plain Chrome window on the same profile without `--remote-debugging-port`, using the same keychain flags as automated runs so the cookies stay readable.

### Generation

`generate` performs these steps without user interaction:

1. Take the per-profile driver lock.
2. Open a headless tab on the site and run the step scripts: fill the prompt, select model and aspect ratio, submit.
3. Wait for completion, honouring the request's cancellation token.
4. Trigger the download into a staging directory and return the file as `MediaSource::Bytes`. Bytes are required because `download_asset` sends no cookies and rejects loopback URLs.

`balance` reports remaining credits when the page exposes them. `price` uses a static credits-per-model table from the Google help pages.

Each failure maps to a distinct provider error: not signed in, site changed (a step script cannot find its element), out of credits, content policy rejection.

### First version limits

* One job runs at a time per profile.
* `generate` returns `MediaSubmission::Complete` and does not use `Accepted` / `resume`, so an app restart during a generation loses that job.
* The browser stays hidden during generation.
* Not packaged as a plugin; `crates/plugins` has no runtime yet ([plugins specification](../migration/modules/plugins.md)).

## Risks

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Automating labs.google likely breaks Google's terms of service | The Google account or AI Pro subscription may be restricted | Single job at a time, no unattended bulk runs; the user decides whether to accept the risk |
| Google refuses sign-in in an automated browser | The design cannot work | Plain Chrome fallback for sign-in; validation gate below |
| Flow or Flow Music changes its page structure | Generation fails until the scripts are updated | Step scripts kept in separate files; "site changed" error names the failing step |
| The signed-in session expires | Generation fails until the user signs in again | "Not signed in" error links to the settings action |

## Validation gate

Implementation starts only after a throwaway prototype confirms, on macOS:

1. Google sign-in succeeds in a CDP-launched Chrome on a persistent profile, headful or through the plain Chrome fallback.
2. A later headless CDP run on that profile is still signed in, and the session lasts several days.
3. A Flow video, a Flow image and a Flow Music track can each be generated and downloaded by script, with completion detectable from the DOM or from CDP network events.
4. Whether the remaining credit balance can be read from either page.

If item 1 fails both ways, the design is not viable and this proposal is dropped.

## Acceptance

* Connector tests cover the persistent profile and download directory options.
* Step scripts run against a local fixture page that reproduces the Flow controls, driven by the real connector; the tests skip when Chrome is missing, like the existing browser tests. Error mapping for a missing element and a signed-out page is tested.
* On macOS: sign in from settings, then generate a video, an image and a music node on a canvas. The files appear under `assets/<nodeId>/`, the node previews update, and the Flow credit balance decreases.

## Open questions

| Question | Options | Owner |
| --- | --- | --- |
| Accept the terms-of-service risk to the Google account | Proceed with the validation gate; or drop the proposal and use the paid Gemini API for Veo and Lyria instead | Repository owner |
| Add concurrency and restart recovery after the first version | One tab per job plus `Accepted` / `resume` keyed by the Flow project URL; or keep serial jobs | Repository owner, after first-version use |
