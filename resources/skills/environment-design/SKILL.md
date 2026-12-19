---
name: environment-design
description: 'Establish locations, landmarks and reusable scene geometry.'
metadata:
  version: "1.0.0"
  displayName: Environment design
  author: Openflow
---

# Environment design

Use when defining or revising a location entity, scene master view, sub-area or location state, or when a shot needs explicit room geometry and landmarks. Describe reusable space, not a one-off backdrop. Inspect actual reference pictures with `view_reference` before relying on them; reuse a visible correctly mapped image first, and keep viewing separate from binding or generation.

## Principles

- **Start from one spatial master.** Fix a complete, traversable location before framing: boundaries, orientation, entries/exits, fixed structures, terrain, height changes and their relationships. The master is the source of truth for every shot and reverse angle. One asset image contains one location; if it is too large for one readable image, declare a sub-area and treat the rest separately rather than pretending the frame is the whole place.
- **Name landmarks and relations.** Choose stable, distinguishable named anchors — distinct names for multiple doors and windows — and write relations from anchors, not free-floating left/right. Include at least one grabbable blocking anchor with place and height, and orient the space to the street or room when it matters.
- **Make paths and actions usable.** Test the routes the story needs (enter, cross, wait, sit, work, hand something over, leave): door swings, furniture clearance, stairs, counter reach, room for two people to pass or face each other, and camera standing room. Do not add architecture for a camera angle. Record needed dimension anchors as known facts or proposed design targets, or as body-scale relations; never present measurements guessed from an uncalibrated still as observed facts. Fix proposed values in the entity so shots do not resize the room.
- **Model sub-areas and states.** A sub-area takes a bounded part of the master and inherits parent structure, orientation and fixed furnishings, stating only local additions, occlusions and access; a new camera position or shot size never creates a new master. Create a separate state only when the plot changes the place (damage, moved furniture, weather entering, time-of-day lighting, renovation, season), recording trigger/duration and what stayed unchanged. Objects outside frame continue to exist; day/night and rain states keep the same geometry.
- **Materials, sources and light ownership.** Specify materials, wear/use marks, colour range and era/region cues so the place reads as lived-in; record where windows, doors, lamps, fireplaces and practical sources sit (and whether switchable), plus one coherent source direction for the master view. A location reference owns architecture, materials, geography, landmarks and source positions — not shot camera angle, framing, cropping, action or final grade; shot light and exposure belong to `lighting-and-color`. Keep inherent base colours separate from time-of-day casts: a blue night state does not repaint a cream wall blue.
- **Prompt a reusable main view.** Use one wide 3/4 view with foreground/midground/background layers, clear architectural read, one light logic and real surface wear. Exclude people, human shadows, story animals, actions, non-fixed plot props, labels, dimension lines and watermarks. If a usable location image exists, preserve its layout and materials rather than re-imagining the room.

## Pitfalls

Treating an unrelated multi-space building as one asset; splitting one room into masters for camera moves or creating a new master for weather/time instead of a state; unpositioned names, several doors called "the door", or free-floating left/right; furniture or new doors moved for camera convenience; changing landmarks between shots or sub-areas; putting people, actions, annotations or watermarks in an empty location sheet; presenting guessed measurements as facts; mixing base colour with time-of-day cast; letting a location reference dictate shot framing or exposure.
