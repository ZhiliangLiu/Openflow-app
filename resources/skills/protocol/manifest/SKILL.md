---
name: protocol/manifest
description: 'Openflow V2 project manifest schema in openflow.toml: schema_version, metadata, creative_defaults, and model_defaults.'
metadata:
  version: "2.0.0"
  displayName: Project manifest protocol
  author: Openflow
---

# Project Manifest Protocol (`openflow.toml`)

## Schema

- `schema_version`: must be `2`.
- Top-level fields: `id` (UUID), `name`, optional `aliases` (string array), optional `description`, optional `cover` (`media/imports/...` or `media/outputs/...`), `created_at` (RFC 3339), `created_with`.
- `[creative_defaults]`: `aspect_ratio`, `resolution`, `fps` (integer), `language`.
- `[model_defaults]`: paired `<task>_provider` and `<task>_model` for `text`, `image`, `video`, and `audio`.
- Preserve `schema_version`, `id`, `created_at`, and `created_with` when updating metadata or defaults.

## Minimal Valid Example

```toml
schema_version = 2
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
