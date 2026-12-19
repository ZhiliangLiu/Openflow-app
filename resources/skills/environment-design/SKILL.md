---
name: environment-design
description: 'Establish locations, landmarks and reusable scene geometry.'
metadata:
  version: "1.0.0"
  displayName: Environment design
  author: Openflow
---

# Environment design

Use when defining or revising a location entity, scene master view, sub-area or location state, or when a shot needs explicit room geometry and landmarks. Describe reusable space, not a one-off backdrop. Inspect actual reference pictures before relying on them; reuse a visible correctly mapped image first, and keep viewing separate from binding or generation.

## Method

1. **Start from the spatial master.** Fix one complete, traversable location before framing: outer boundary, interior/exterior, orientation, entries/exits, fixed structures, terrain, height changes and their relationships. The master is source of truth for every shot and reverse angle. One asset image contains one location; if too large for one readable image, declare which part appears and treat the rest as separate sub-areas/locations rather than pretending the frame is the whole place.

2. **Name landmarks and state their relations.** Choose stable, distinguishable anchors findable in a shot: named entrance, street window, counter, staircase, pillar, chimney, lamp post, large table or tree. Give distinct names to multiple doors/windows. Write relations from anchors, not free-floating left/right: "the entrance faces the counter; the long table sits under the street window; the aisle between table and counter is wide enough for two people to pass." Add at least one grabbable blocking anchor (pillar, lamp, chair, counter/table edge) with its place and height relative to landmarks. Explain orientation to the street/room when it matters.

3. **Make paths and action usable.** List what must happen — enter, cross, wait, sit, work, hand something over, leave — and test the route: door swings, furniture clearance, stairs, counter reach, room for two people to pass or face each other, and where a camera can stand without entering a wall. Do not add doors, windows or furniture just for a camera angle. Record needed dimension anchors as known facts or proposed design targets (door height about 200 cm, counter height about 90 cm, table length and gap size) or as body-scale relations; never present measurements guessed from an uncalibrated still as observed facts. Keep proposed values fixed in the entity so shots do not resize the room.

4. **Model sub-areas and real states.** A sub-area takes a bounded part of the master (for example "counter side" or "window table") and inherits parent structure, orientations and fixed furnishings; describe only local additions, occlusions and access. A new camera position, shot size or sub-area does not create a new master. Create a separate state when the plot changes the place: damage, moved furniture, weather entering, time-of-day lighting state, renovation or season. Name states clearly, record trigger/duration and keep what did not change. Objects outside frame continue to exist; day/night and rain states keep the same geometry.

5. **Define materials, era and light sources without owning shot light.** Specify architecture/surface materials (floor, wall, ceiling), wear/use marks, colour range and era/region cues so the place reads as lived-in. Record where windows, doors, lamps, fireplaces and practical sources sit (and whether switchable), plus one coherent source direction for the master view. A location reference owns architecture, materials, geography, landmarks and source positions — not shot camera angle, framing, cropping, action or final grade; shot light/exposure belong to `lighting-and-color`. Separate inherent base colours from time-of-day casts: a blue night state does not repaint a cream wall blue.

6. **Prompt a reusable main view.** For a scene master use one wide 3/4 view with foreground, midground and background layers, clear architectural read, one light logic and real surface wear. Exclude people, human shadows, story animals, actions and plot props that are not fixed parts of the location; no labels, dimension lines or watermarks. Keep the prompt concise and derive one entity sentence: "A narrow cafe with a street entrance at one end and a walnut counter along the back wall; one long table sits under the street window with room for two people to pass to the counter." If a previous usable location image exists, preserve its layout/materials rather than re-imagining the room.

## Short example

Illustrative `episode01` location:

```xml
<entity id="cafe" kind="location" name="Cafe">
  <variant id="default" name="Default">
    <desc>A narrow street-front cafe. The glass entrance is at the street end; a walnut counter runs along the back wall, and one long wooden table sits under the street window, with room for two people to pass between table and counter. A brass pendant hangs over the table; the window is the main daylight source. Worn floorboards, cream plaster walls, a small service door behind the counter.</desc>
  </variant>
  <variant id="night" name="Night">
    <desc>Same layout and materials as default. Dark street beyond the window; the brass pendant over the table is on and the counter lights are off.</desc>
  </variant>
</entity>
```

Camera and shot lighting belong in the shot prompt, not inherited from the location image. For a cut to the counter side, state the new camera against these landmarks rather than relocating the table or inventing a second counter.

## Pitfalls

- Treating an unrelated multi-space building as one asset, splitting one room into masters for camera moves, or creating a new master for weather/time instead of a state.
- Unpositioned names, several doors called "the door", free-floating left/right, or furniture/new doors blocking or opening for camera convenience.
- Changing table/counter/window between shots/sub-areas; putting people, actions, story animals, annotations or watermarks in an empty location sheet.
- Treating measurements guessed from an uncalibrated still as observed facts, mixing base colour with time-of-day cast, or letting the location reference dictate shot framing/exposure.

## Checks

- [ ] One location per image; boundaries, entries/exits, orientation and grabbable landmarks are explicit and related to anchors.
- [ ] Paths, clearances, doors and furniture are passable; dimension anchors are known/proposed, labeled and fixed.
- [ ] Sub-areas inherit the master; states record only real changes and keep geometry; materials/era/wear/practical sources are specified with base colour separate from shot light.
- [ ] Main view is wide 3/4 with layers and no people or annotations; repeated shots can place camera and actors against the same landmarks.
