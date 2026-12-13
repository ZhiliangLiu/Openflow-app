# Openflow Plugin System Implementation Overview

This directory defines the delivery boundaries for the plugin kernel, custom media providers, and Google Flow Bridge in the Rust + GPUI desktop application. The goal is to let third-party extensions operate strictly within user-granted capabilities while preserving native project and settings persistence paths.

| Sprint | Deliverables | Dependencies and Exit Criteria |
| --- | --- | --- |
| A · Plugin Kernel | Component runtime, packaging, and permissions in `crates/plugins`; installation, lifecycle, and capability assembly in `app`; declarative settings pages, node menus, and node status in `ui`. Freezes the media provider WIT and instance-binding contract in parallel. A5 delivers a self-contained English plugin authoring guide and three runnable examples | Complete install, enable, grant, interaction, disable, and fault recovery using offline components. Verify the ABI with an offline provider component. An LLM agent encountering the repository for the first time builds a plugin from scratch using only the guide, and the real host installs and runs it |
| B · Custom Media Providers | Wasm adapters wired into semantic generation, pricing, and recovery. Add, configure, status, and plugin-source selection on the media models page, plus safe listing and deletion of legacy TS provider files. Declarative templates, preview, test runs and source switching are out of scope | Depends on Sprint A's kernel, WIT, and HTTP grants. Supports the 1.0 and 1.1 media provider worlds, synchronous results, and asynchronous task recovery |
| C · Google Flow Bridge | Generic managed headful browser in `connectors`, controlled bridge in `app`, and a standalone-repository Flow plugin | Scheduled after Sprint B. Technically reuses Sprint A's plugin and interaction contracts. Only Sprint C is gated by live-site and terms-of-service validation |

- [Architecture Review](00-review.md) lists severity-ordered findings grounded in the codebase.
- [Sprint A: Plugin Kernel](01-plugin-kernel.md) specifies packaging, WIT, lifecycle, host interfaces, and UI.
- [Sprint B: Custom Media Providers](02-custom-media-provider.md) specifies Wasm adapters and semantic generation recovery.
- [Sprint C: Google Flow Bridge](03-google-flow-bridge.md) specifies the validation gate, managed browser, and delivery flow.

Core module contracts live in [plugins](../../architecture/modules/plugins.md), [providers](../../architecture/modules/providers.md), [connectors](../../architecture/modules/connectors.md), [app](../../architecture/modules/app.md), [ui](../../architecture/modules/ui.md), and [workspace](../../architecture/modules/workspace.md). Interaction requirements are in the [Google Flow proposal](google-flow-bridge-requirements.md). The decisions below govern execution across all sprints.

## Repository Owner Decisions

### Decided

1. **Package trust.** Users manually select a local `.ofplugin` archive. Grants bind to the SHA-256 digest of the package bytes. Any digest change for the same plugin ID requires re-confirmation. Package signing is deferred until remote distribution is introduced. [Sprint A · Package, Permissions, and Storage](01-plugin-kernel.md#package-permissions-and-storage)
2. **Initial scope.** Ship settings pages, node actions, and node status, and freeze the media provider ABI. Agent tools, custom node types, document extensions, and background services follow later under new WIT worlds. [Sprint A · WIT](01-plugin-kernel.md#wit-100)
3. **Media providers.** Third-party media providers use the Wasm `media-provider-plugin` world, with catalog rule forms and a host-keyring secret. Declarative templates, template preview, test runs and source switching are out of scope. [Sprint B · Wasm Adapter](02-custom-media-provider.md#wasm-adapter) [Plugin authoring · Media Provider](../../plugins/authoring.md#media-provider)

### Open Questions

| # | Decision and Latest Point | Options | Recommendation |
| --- | --- | --- | --- |
| 4 | Before Sprint C accesses live sites | A. Validate and deliver only the standard-browser manual workflow. B. After confirming applicable terms and publisher permission, evaluate an independently maintained, manually installed managed bridge. C. Cancel the bridge | B, provided scope and account-risk boundaries are explicit and acceptable; fall back to A otherwise. Stop the managed flow immediately if the live site rejects access |
| 5 | Before Sprint C freezes external asset ownership | A. Adopt captured results as externally adopted semantic node outputs with explicit provenance, participating in preview and downstream references. B. Import only as project assets and require the user to bind them manually | A. Ownership is explicit and downstream references work. Reuse semantic transactions and conflict checks; on commit failure, let the user re-select the staged asset |
| 6 | Before Sprint C freezes the browser control surface | A. Restrict to host locator, text-fill, and file-attachment primitives; handle complex pages manually. B. Expose separately granted site scripts with added process/network isolation and publisher-origin requirements | A. Arbitrary script execution widens the data surface and site side effects inside signed-in sessions. Locators can be maintained independently in the plugin |
