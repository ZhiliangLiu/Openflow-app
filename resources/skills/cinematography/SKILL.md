---
name: cinematography
description: 'Choose camera position, lens, framing, axis and movement.'
metadata:
  version: "1.0.0"
  displayName: Cinematography
  author: Openflow
---

# Cinematography

Use when choosing how a shot is covered: camera position and height, viewpoint, lens/field of view, shot size, framing, screen axis, movement, or when a camera plan drifts or contradicts itself. This skill owns camera language. Frame geometry and subject placement use `spatial-composition`; staging and contacts use `character-blocking`; shot-list workflow and detailed tables remain in the `workflow` reference `references/methods/shotDesign.md`.

## Method

1. **Start from the viewing task and information range.** Say what the audience must learn or feel in this shot, then choose shot size for the information it must carry, not for generic "emotion": extreme long/wide for geography and spatial scale; long/full for routes and whole-body action with hands, feet and target in frame; medium for body-object interaction and two-person relationships; close/medium close for reactions and dialogue; close-up/extreme close-up for one decisive face, hand or object detail. Do not crop out hands in a handoff or cover a character change with an unmotivated close-up. Use the shot-size guidance and focal-length purpose bands in the `workflow` reference `references/methods/shotDesign.md` when a detailed SOP choice is needed.

2. **Place the camera in the world.** Write where the camera stands against room landmarks and the subject's own side, its height (eye, chest, waist, floor, overhead) and the distance to the subject; then state the resulting frame relationships. One shot has one locked viewpoint; changes of angle happen at cuts. Check that the camera position is physically reachable and does not sit inside a wall, furniture or a person. A location reference shows the place, not where the camera should stand; a character sheet never dictates framing.

3. **Choose a lens by purpose, then write the visible result.** Use the six focal-length bands in the `workflow` `references/methods/shotDesign.md` section 7 as starting purposes: wide for geography/immersive action (camera close), standard/neutral for documentary, medium-telephoto for portraits with background separation, telephoto for compression/emotional isolation, long telephoto for distant observation with foreground occlusion. Write visible results — field of view/diagonal degrees if used consistently, camera distance, perspective expansion or compression, depth of field/focus plane, background blur — rather than contradictory jargon such as "wide-angle face close-up" or "telephoto full shot". Keep one content type per shot; split macro/geography/face needs into insert shots. If a camera body/lens or film-stock phrase is useful for an image asset, keep it in the image prompt lane; video prompts respond better to visible light, geometry and lens result than equipment names.

4. **Frame the information.** State shot size, subject share of frame, placement (thirds/center/negative space), headroom and look room, eyeline direction, foreground/midground/background layers and what is cropped. For multi-person or action shots, keep the needed hands, prop and target inside frame; crop limbs and bodies intentionally at frame edges. In vertical formats prefer close/medium framing and foreground-background depth over horizontal spread. State how many people are in frame when a reference could add figures. Connect frame layout to `spatial-composition` so camera choices do not invent new room geometry.

5. **Fix the axis and screen direction.** Declare which side of the action line the camera stays on (for a two-person scene, the side of the line between them), then state screen direction: who is frame left/right and which way movement, gaze or a vehicle faces. Write the axis as a camera-side constraint ("the camera stays on the south side of the line; Alice remains frame left facing frame right"), and verify against the spatial map. Cross the line only with a visible movement, a neutral/axis break shot or a deliberate re-establishment; a reverse shot keeps the same physical action line but recalculates frame left/right and which side of faces is seen. Torso facing and gaze are separate lines; a character can face the window while eyes stay on the other person.

6. **Move only with a reason and one main axis.** When a fixed camera presents the change clearly, keep it fixed. If moving, state what new information the move reveals or how it changes the viewing relationship, the start frame/shot size, path, speed/feel and end frame. Choose one primary motion axis — pan/tilt (pivot in place), truck/dolly lateral, push in/pull out (change distance, state start/end sizes), follow/retreat, crane up/down, orbit, zoom (change lens without moving position), dolly zoom or whip pan — and do not stack contradictory push-pull plus pan-tilt or multiple unrelated moves. Do not use a pan to pass through occlusion, a zoom to reveal a hidden space, or an orbit without established volume. Follow model syntax: video format rules (`video-prompting`) may express push/pull as a hard cut plus camera move or split the shot; write the format's lens-lock or movement lines as required.

7. **Translate to the right prompt lane and check continuity.** In an image prompt, camera vocabulary describes the still viewpoint (angle, height, lens perspective, framing, focus). In a video prompt, write the visible result, one viewpoint per shot, movement or "camera fixed", and the opening/closing framing; model-specific block order belongs to `video-prompting` or `image-prompting`, not this skill. Compare adjacent shots for axis side, screen direction, shot size, lens result and movement continuity; note that match cuts/handovers are covered by `shot-continuity`.

## Short example

Illustrative `episode01` cafe scene: viewing task — show Alice and Bob sharing the cup before release. Camera at the aisle end, eye level, 3.6 m from the pair, about 47° diagonal field of view; medium two-shot with both faces and hands in the lower middle third, table edge behind the cup, no other people. Camera fixed on the south side of the line between them: Alice frame left facing frame right, Bob frame right facing frame left. A later reverse angle keeps the camera on the same side of that line, showing Bob over Alice's shoulder; Alice's position flips to frame right in the background and the window stays in its established world position.

## Pitfalls

- Bare "establishing shot", "extreme long shot" or "cinematic angle" with no viewpoint, distance or visible result.
- Contradictory lens/shot pairs (ultra-wide on a face, telephoto full shot) or changing focal feel inside one shot.
- Camera placed in an unreachable or obstructed spot; letting a location/character reference choose the camera.
- Cropping out the hands, prop or target that carries the shot's information.
- Crossing the 180° line unknowingly, or copying frame left/right into a reverse angle.
- Decorative movement, multiple movement axes, or an orbit/zoom without a spatial basis.
- Writing equipment jargon or in-shot lens drift into a video prompt whose format forbids it.
- Hand-writing native markers or claiming camera instructions guarantee output.

## Checks

- [ ] The viewing task and information range justify shot size and viewpoint.
- [ ] Camera position, height, distance and facing are anchored; viewpoint stays locked per shot.
- [ ] Lens purpose and visible result agree; focus/depth of field serves the subject.
- [ ] Framing includes necessary faces, hands, prop and target; headroom/look room/edge crops are deliberate.
- [ ] Camera side of the axis, screen left/right and gaze/movement directions match the spatial map.
- [ ] Movement has a purpose, one main axis, start and end; model format rules are respected.
- [ ] Adjacent shots keep axis and screen direction, with reverse shots recalculated.
