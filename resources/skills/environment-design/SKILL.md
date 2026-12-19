---
name: environment-design
description: 'Establish locations, landmarks and reusable scene geometry.'
metadata:
  version: "1.0.0"
  displayName: Environment design
  author: Openflow
---

# Environment design

Use when defining or revising a location entity, scene master view, sub-area or location state, or when a shot needs explicit room geometry and landmarks. Describes reusable space, not a one-off backdrop. Inspect actual reference pictures before relying on them; viewing is separate from binding or generation.

## Method

1. **Start from the spatial master.** Fix one complete, traversable location before thinking about framing: outer boundary, interior/exterior, orientation, entries and exits, fixed structures, terrain, height changes and the relationships between them. The master is the source of truth for every shot and reverse angle. One asset image contains one location; if a space is too large for one readable image, declare which part appears in this asset and treat the rest as separate sub-areas or locations rather than pretending the frame is the whole place.

2. **Name the landmarks and state their relations.** Choose stable, distinguishable anchors that a person can find in a shot: a named entrance, street window, counter, staircase, pillar, chimney, lamp post, large table or tree. Give separate names to multiple doors/windows if they can be confused. Write relations from anchors, not free-floating left/right: "the entrance faces the counter; the long table sits under the street window; there is a clear 2.4 m passage between table and counter." Add at least one grabbable blocking anchor (pillar, lamp, chair, counter edge) and its distance/height so staging can attach to it. Explain orientation to the street/room when it matters.

3. **Make paths and action usable.** List what must happen in the space — enter, cross, wait, sit, work, hand something over, leave — and test the route: door swings, furniture clearance, stairs, counter reach, room for two people to pass or face each other, and where a camera can stand without entering a wall. Do not add doors, windows or furniture just to make a camera angle convenient. Record necessary dimension anchors in centimeters (door height about 200 cm, counter height about 90 cm, table length and gap size); use body-scale relations when helpful. Keep exact quantities fixed in the entity so shots do not resize the room.

4. **Model sub-areas and real states.** A sub-area takes a bounded part of the master (for example "counter side" or "window table") and inherits the parent structure, orientations and fixed furnishings; describe only local additions, occlusions and access. A change of camera position, shot size or sub-area does not create a new master. Create a separate state when the plot changes the place itself: damage, moved furniture, weather entering the space, time-of-day lighting state, renovation or seasonal change. Name states clearly, write their trigger and duration, and keep what did not change. Objects outside the frame continue to exist; day/night and rain states still use the same geometry.

5. **Define materials, era and light sources without owning shot light.** Specify architecture and surface materials, floor/wall/ceiling, wear and use marks, colour range and era/region cues so the place reads as lived-in. Record where the windows, doors, lamps, fireplaces and other practical light sources sit (and whether they can be switched), plus one coherent source direction for the master view. The location reference owns architecture, materials, geography, landmarks and source positions — not shot camera angle, framing, cropping, character action, or the film's final grade; the shot's light and exposure are set by the lighting plan (`lighting-and-color`). Distinguish inherent base colours from time-of-day casts: a blue night state does not repaint a cream wall blue.

6. **Prompt a reusable main view.** For a scene master use one wide 3/4 view with foreground, midground and background layers, a clear architectural read, one light logic and real surface wear. No people, human shadows, story animals, actions or plot props that are not fixed parts of the location; no labels, dimension lines or watermarks. Keep the prompt concise and derive one sentence for the entity: "A narrow cafe with a street entrance at one end and a walnut counter along the back wall; one long table sits under the window with a 1.4 m aisle to the counter." If the location has a previous usable image, preserve its layout and materials rather than re-imagining the room.

## Short example

Illustrative `episode01` location:

```xml
<entity id="cafe" kind="location" name="Cafe">
  <variant id="default" name="Default">
    <desc>A narrow street-front cafe. The glass entrance is at the street end; a walnut counter runs along the back wall, and one long wooden table sits under the left window with a 2.4 m aisle between table and counter. A brass pendant hangs over the table; the window is the main daylight source. Worn floorboards, cream plaster walls, a small service door behind the counter.</desc>
  </variant>
  <variant id="night" name="Night">
    <desc>Same layout and materials as default. Dark street beyond the window; the brass pendant over the table is on and the counter lights are off.</desc>
  </variant>
</entity>
```

Camera and shot lighting are written in the shot prompt, not inherited from the location image. For a cut to the counter side, state the new camera against these landmarks rather than relocating the table or inventing a second counter.

## Pitfalls

- Treating one building as one asset when it contains unrelated spaces, or splitting one room into many masters just because the camera moves.
- Names without positions; several doors/windows called "the door".
- Furniture blocking the required route or a new door appearing for camera convenience.
- Free-floating "left/right" that changes meaning when the camera turns.
- Changing the long table, counter or window between shots or sub-areas.
- Putting people, actions, story animals, annotations or a watermark in an empty location sheet.
- Letting the location reference dictate shot framing or exposure, or copying its time-of-day cast into base colours.
- Creating a new master for weather/time when only a state changed.

## Checks

- [ ] One location per image; boundaries, entries/exits and orientation are explicit.
- [ ] Landmarks are named and related; at least one usable blocking anchor is located.
- [ ] Action paths, clearances, doors and furniture are passable and consistent with the script.
- [ ] Sub-areas inherit the master; states record only real changes and keep unchanged geometry.
- [ ] Materials, era, wear and practical light source positions are specified; base colour is separated from shot light.
- [ ] Main view is a wide 3/4 read with layers and no people or annotations.
- [ ] Repeated shots can place camera and actors against the same landmarks without inventing geometry.
