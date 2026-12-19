---
name: cinematography
description: 'Choose camera position, lens, framing, axis and movement.'
metadata:
  version: "1.0.0"
  displayName: Cinematography
  author: Openflow
---

# Cinematography

Use when choosing how a shot is covered: camera position and height, viewpoint, lens/field of view, shot size, framing, screen axis, movement, or when a camera plan drifts or contradicts itself. Owns camera language; frame geometry and subject placement use `spatial-composition`; staging/contacts use `character-blocking`; shot-list workflow and detailed tables remain in `workflow` reference `references/methods/shotDesign.md`.

## Method

1. **Start from the viewing task and information range.** Say what the audience must learn or feel, then choose shot size for the information it carries: extreme long/wide for geography/spatial scale; long/full for routes and whole-body action with hands, feet and target in frame; medium for body-object interaction and two-person relationships; close/medium close for reactions/dialogue; close-up/extreme close-up for a decisive face, hand or object detail. Do not crop hands in a handoff or conceal a change with an unmotivated close-up. Use the shot-size guidance in `workflow` reference `references/methods/shotDesign.md` for detailed SOP choices.

2. **Place the camera in the world.** Write where the camera stands against room landmarks and the subject's own side, its height (eye, chest, waist, floor, overhead) and distance to the subject; then state resulting frame relationships. Each still or video frame has one viewpoint: a cut changes viewpoint between shots, while a continuous camera move changes it along one reachable path within a shot. Check the position is reachable and not inside a wall, furniture or person. A location reference shows the place, not where the camera should stand; a character sheet never dictates framing.

3. **Choose a lens by purpose, then write the visible result.** Perspective comes from camera position and distance relative to subjects; lens/FOV and crop shape coverage and distortion. Use the lens purpose bands in `workflow` reference `references/methods/shotDesign.md` section 7 as starting purposes, then write visible results — field of view/diagonal degrees when used consistently, camera distance, perspective expansion/compression, depth of field/focus plane, background blur — rather than contradictory labels or equipment names. Wide-close (wide FOV close to the subject) and tele-full (long lens from far) are valid deliberate choices when position and visible result are stated; a lens does not set perspective alone. Keep one content type per shot; split macro/geography/face needs into inserts. Camera body/lens/film-stock wording is for image assets; video prompts respond better to visible light, geometry and lens result than equipment names.

4. **Frame the information.** State shot size, subject share of frame, placement (thirds/center/negative space), headroom, look room, eyeline direction, foreground/midground/background layers and what is cropped. Keep needed hands, prop and target inside frame for action/multi-person shots; crop limbs/bodies intentionally at edges. In vertical formats prefer close/medium framing and foreground-background depth over horizontal spread. State headcount when a reference could add figures. Connect layout to `spatial-composition` so camera choices do not invent room geometry.

5. **Fix the axis and screen direction.** Declare which side of the action line the camera stays on (for two people, the side of the line between them), then state screen direction: who is frame left/right and which way movement, gaze or a vehicle faces. Write axis as a camera-side constraint ("the camera stays on the south side of the line; Alice remains frame left facing frame right") and verify against the spatial map. Cross the line only with visible movement, a neutral/axis-break shot or deliberate re-establishment; a reverse shot keeps the same physical line but recalculates frame left/right and which side of faces is seen. Torso facing and gaze are separate lines.

6. **Move only with a reason and one main axis.** When fixed camera presents the change clearly, keep it fixed. If moving, state what new information is revealed or how the viewing relationship changes, plus start frame/shot size, path, speed/feel and end frame. Choose one primary motion axis — pan/tilt, truck/dolly lateral, push in/pull out, follow/retreat, crane up/down, orbit, zoom (lens only, no position change), dolly zoom or whip pan — and do not stack contradictory push-pull plus pan-tilt or unrelated moves. Do not pan through occlusion, zoom to reveal hidden space, or orbit without established volume. Use the movement purpose/pitfall table in `workflow` reference `references/methods/shotDesign.md` section 4. Follow model syntax: `video-prompting` format rules may express push/pull as a hard cut plus camera move or split the shot; write required lens-lock/movement lines.

7. **Translate to the right prompt lane and check continuity.** In an image prompt, camera vocabulary describes the still viewpoint (angle, height, lens perspective, framing, focus). In a video prompt, write visible result, one viewpoint per shot, movement or "camera fixed", and opening/closing framing; model-specific block order belongs to `video-prompting`/`image-prompting`, not this skill. Compare adjacent shots for axis side, screen direction, shot size, lens result and movement continuity; match cuts/handovers belong to `shot-continuity`.

## Short example

Illustrative `episode01` cafe scene: viewing task — show Alice and Bob sharing the cup before release. The camera is fixed at eye level on the aisle side of the pair, a medium two-shot by the cafe table with both faces and hands in view, the table beside them, the counter along the back wall and no other people. The camera stays on the aisle side of the line: Alice is frame left facing frame right, Bob is frame right facing frame left, both looking down at the cup; overcast window daylight from frame left lights the frame-left sides of both faces and the cup, with shadows toward frame right.

A later over-the-shoulder shot on that same side of the line keeps Alice's shoulder in the foreground left edge, with Bob frame right in the background facing frame left toward her; their screen sides and eyelines stay matched. Change their screen sides only by deliberately crossing the line or re-establishing with a neutral shot.

## Pitfalls

- Bare "establishing shot"/"extreme long shot"/"cinematic angle" without viewpoint, distance or visible result; unreachable/obstructed camera; letting a location/character reference choose the camera.
- Treating a lens label as sufficient or assuming lens alone sets perspective; contradictory lens/shot labels without position+result; confusing one frame's viewpoint with a continuous camera path or changing angle without a cut/path.
- Cropping hands/prop/target that carries information; unknowing 180° line crossing or copying frame left/right into a reverse angle; wrong-side over-the-shoulder foreground or mismatched eyelines.
- Decorative/multi-axis movement, orbit/zoom without spatial basis, equipment jargon/in-shot lens drift in formats that forbid it, hand-written native markers, or claiming camera instructions guarantee output.

## Checks

- [ ] Viewing task and information range justify shot size and viewpoint.
- [ ] Camera position, height, distance and facing are anchored and reachable; each frame has one viewpoint, cuts change it, moves follow one continuous path.
- [ ] Lens purpose and visible result agree; perspective follows position/distance, wide-close/tele-full are deliberate, focus/DOF serves the subject.
- [ ] Framing includes necessary faces/hands/prop/target with deliberate crops; headcount is set; layout stays consistent with the spatial map.
- [ ] Axis, screen sides, gaze and movement match the map; reverse/OTS views recalculate foreground and eyelines or cross deliberately; movement has purpose/one axis/start-end/model format rules; adjacent continuity is checked.
