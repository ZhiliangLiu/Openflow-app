---
name: video-prompting
description: 'Model-specific video prompt syntax and structural constraints for Seedance and MiniMax H3 generation nodes.'
metadata:
  version: "2.0.0"
  displayName: Video prompt syntax
  author: Openflow
---

# Video Prompting

## Model Selection

- Use one prompt format per project unless the user explicitly switches models.
- **Seedance**: structured multi-block layout (`【...】` headings), detailed spatial geography, optical lens locks, per-material physics, and explicit cut markers.
- **MiniMax H3**: key-value header plus single continuous timeline (`[Shot N] At MM:SS.mmm`), native synchronized audio/lip-sync, and per-reference retention level.

## Seedance Rules

- Write blocks in order and omit unused blocks completely (no empty headings):
  1. `【场景背景】` (Scene background) — two sentences: event and delivery goal.
  2. `【激活参考】` (Active references) — list active references and each reference's exact responsibility.
  3. `【拍摄模式】` (Shooting mode) — shot count, cut timestamps, total duration.
  4. `【空间地理】` (Spatial geography) — camera position, facing, foreground/midground/background, landmarks, paths, light direction.
  5. `【开场状态】` (Opening state) — per-shot subject positions, facing, held objects, center of gravity, in-position lock.
  6. `【光学镜头】` (Optical lens) — viewing angle, distance, focal characteristics, lens lock.
  7. `【风格】` (Style) — clip-specific color/texture overrides only (omit when carried by reference images).
  8. `【运镜】` (Camera movement) — one primary camera axis per shot or fixed camera.
  9. `【动作时间轴】` (Action timeline) — per-shot timed micro-events and explicit cut lines.
- Keep dialogue, lyrics, and on-screen text in their original language. Do not embed platform-managed parameters (resolution, model ID) in the prompt body.

## MiniMax H3 Rules

- Keep English model keywords, shot markers (`[Shot N] At MM:SS.mmm`), and tag sets (`Subject`, `Picture`, `Video`, `Audio`) verbatim; do not translate or alter casing.
- Express emotions as observable physical actions (body part, sequence, degree) rather than abstract labels.
- Bind speakers explicitly and state per-reference retention degree (fully preserved, partially preserved, or action transfer only).
