---
name: protocol/manifest
description: 'Openflow V3 project manifest schema in openflow.toml: schema_version, metadata, creative_defaults, and model_defaults.'
metadata:
  version: "3.0.0"
  displayName: Project manifest protocol
  author: Openflow
---

# Project Manifest Protocol (`openflow.toml`)

Only `schema_version = 3` is accepted; other versions are rejected without migration in place. The manifest is the single project metadata file at the project root. It holds no credentials, endpoints, or user settings.

## Schema

Required keys:

- `schema_version` (app-owned): integer `3`.
- `id` (app-owned): lowercase hyphenated UUID v7.
- `name`: non-empty display name.
- `created_at` (app-owned): RFC 3339 timestamp.
- `created_with` (app-owned): application version at creation.
- `[creative_defaults]`: `aspect_ratio` (for example `"16:9"`), `resolution` (for example `"1080p"`), `fps` (positive integer), and `language` (BCP 47 language tag). All four are required.

Optional keys:

- `aliases`: string array of alternate search names (at most 8).
- `description`: UTF-8 text.
- `cover`: project-relative image path under `media/imports/` or `media/outputs/`.
- `[model_defaults]`: paired `<task>_provider` and `<task>_model` entries for `text`, `image`, `video`, and `audio`. Write both halves of a pair or omit both.

Unknown keys, duplicate keys, wrong types, missing required keys, and incomplete model pairs are rejected with a field diagnostic. Preserve the app-owned fields (`schema_version`, `id`, `created_at`, `created_with`) when editing metadata or defaults; agents may edit only the user/agent-owned fields through the normal file tools. A write that changes an app-owned field fails manifest validation and keeps the original file.

## Minimal example

```toml
schema_version = 3
id = "01a25f49-c5c0-7012-8b56-4f90d9b941a2"
name = "Rainy Inn"
aliases = ["The Inn"]
description = "A single-night drama set inside a roadside inn."
cover = "media/imports/cover.png"
created_at = "2026-12-10T09:30:00Z"
created_with = "0.1.0"

[creative_defaults]
aspect_ratio = "16:9"
resolution = "1080p"
fps = 24
language = "en"

[model_defaults]
text_provider = "studio"
text_model = "script-preview"
image_provider = "studio"
image_model = "poster-preview"
video_provider = "studio"
video_model = "video-preview"
audio_provider = "studio"
audio_model = "voice-preview"
```
