# Local title cards (`openflow-local` / `title-card`)

The local title-card model renders a still image (or a solid color) plus optional overlay text into a video clip with FFmpeg. It is free, runs locally, needs no API key, and always appears with the other video models. Use it for intertitles and chapter titles, time/place stamps, freeze-frame captions, photo memory shots, logo/end cards, and title cards between shots in Assemble film.

Node shape: a normal `<video-gen>` node with provider `openflow-local` and model `title-card`:

- `<prompt>` is the literal on-screen text, line breaks included; an empty prompt draws no text. Do not write `@{...}` references in a title-card prompt (the compiler rejects them); entity or shot references are not rendered by this model.
- Background image: at most one `<ref role="first-frame" target="..." />`. For a freeze frame from a clip, use a frame selector on the clip target, for example `target="shot01#last"` (or `#t=...` / `#f=...`). Omit `<inputs>` to use the solid `background_color`.
- The output is one MP4 with a silent AAC track, so film concatenation keeps audio continuity.

## Parameters

All parameters are optional; omit one to use its default. Parameter keys keep schema-style underscores.

| Parameter | Values | Default |
|---|---|---|
| `duration` | seconds, 0.5–60 | `5` |
| `ratio` | `16:9`, `9:16`, `1:1`, `4:3`, `21:9` | project `creative_defaults.aspect_ratio` when unset, fallback `16:9` |
| `resolution` | `720p`, `1080p`, `4k` | `1080p` |
| `fps` | `24`, `25`, `30` | `24` |
| `layout` | `center`, `lower-third`, `top-left`, `bottom-left`, `none` | `center` |
| `font_size` | `small`, `medium`, `large`, `xlarge` | `large` |
| `text_color` | hex color | `#FFFFFF` |
| `text_style` | `plain`, `shadow`, `box` | `shadow` |
| `background_color` | hex color | `#000000` |
| `fit` | `cover`, `contain` | `cover` |
| `motion` | `static`, `push-in`, `pull-out`, `pan-left`, `pan-right` | `static` |
| `look` | `none`, `dim`, `mono`, `sepia`, `blur` | `none` |
| `fade_in` | seconds, 0–3 | `0.5` |
| `fade_out` | seconds, 0–3 | `0.5` |
| `text_fade` | `true`, `false` | `true` |
| `font` | optional font family override | auto |

## Example

```xml
<video-gen id="chapter-two" name="第二章">
  <params provider="openflow-local" model="title-card" duration="3" background_color="#1B1B1B" text_color="#F5E6C8" layout="center" />
  <prompt>第二章
雨夜来客</prompt>
</video-gen>
```

## Inspector and FFmpeg

The Inspector shows a live preview frame at the node's aspect ratio and grouped Text, Picture, Timing and Output controls. Rendering needs FFmpeg (with the `drawtext` filter and a CJK-capable font for Chinese text); preview and render errors explain which part is missing.
