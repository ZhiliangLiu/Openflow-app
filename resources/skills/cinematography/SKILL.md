---
name: cinematography
description: 'Choose camera position, lens, framing, axis and movement.'
metadata:
  version: "1.0.0"
  displayName: Cinematography
  author: Openflow
---

# Cinematography

Use when choosing how a shot is covered — camera position and height, viewpoint, lens/field of view, shot size, framing, screen axis or movement — or when a camera plan drifts or contradicts itself. Frame geometry and subject placement belong to `spatial-composition`; staging and contacts to `character-blocking`; adjacent-shot matching to `shot-continuity`; model prompt formats to `video-prompting`.

## Principles

- **Start from the viewing task.** Decide what the audience must learn or feel, then choose shot size by the information it carries rather than by label. Keep hands, props and targets that carry information inside frame; do not use an unmotivated close-up to hide a change. Vertical formats favour closer framing and foreground-background depth over horizontal spread.
- **Place the camera in the world.** Anchor position to room landmarks and the subject's own side, with height and distance; state the resulting frame relationships. Each still or video frame has one viewpoint: a cut changes viewpoint between shots, a continuous camera move changes it along one reachable path within a shot. The camera must stand somewhere possible, not inside a wall, furniture or person. A location reference shows a place, not camera position; a character sheet never dictates framing.
- **Choose a lens by purpose, then write the visible result.** Perspective comes from camera position and distance relative to subjects; lens/FOV and crop shape coverage and distortion. Write visible field of view/diagonal degrees when used consistently, distance, perspective expansion/compression, depth of field and focus plane rather than contradictory labels or equipment names. Wide-close and tele-full are valid when position and visible result are stated. One content type per shot; split conflicting needs into inserts. Camera body or lens wording belongs in image assets; video prompts respond better to visible light, geometry and lens result.
- **Frame the information.** State shot size, subject share of frame, placement, headroom, look room, eyeline direction, depth layers and deliberate crops. Keep needed hands, prop and target in frame for action and multi-person shots; state headcount when a reference could add figures.
- **Fix axis and screen direction.** Declare which side of the action line the camera stays on, then state who is frame left/right and which way movement, gaze or a vehicle faces; write axis as a camera-side constraint and verify against the spatial map. Cross the line only with visible movement, an axis-break shot or deliberate re-establishment; a reverse shot keeps the physical line but recalculates frame left/right, foreground and visible face sides. Torso facing and gaze stay separate lines.
- **Move only with a reason and one main axis.** When fixed framing presents the change clearly, keep it fixed. If moving, state the new information or changed viewing relationship, start framing, path, speed/feel and end framing; use one primary motion axis and do not stack contradictory moves. Do not pan through occlusion, zoom to reveal hidden space or orbit without established volume. Follow the active format's movement and lens-lock rules.
- **Translate to the right prompt lane.** Image prompts describe the still viewpoint and framing; video prompts state visible result, one viewpoint per shot, movement or fixed camera, and opening/closing framing. Put model block order and syntax with `video-prompting`/`image-prompting`, not here.

## Pitfalls

Bare cinematic labels without viewpoint, distance or visible result; unreachable or obstructed camera; letting a location or character reference choose the camera; treating a lens label as sufficient or changing camera angle without a cut/path; cropping hands, props or targets that carry information; crossing the 180° line unknowingly or copying frame left/right into a reverse angle; combined torso/gaze twisting; decorative multi-axis movement, orbit or zoom without spatial basis; equipment jargon or in-shot lens drift in formats that forbid it.
