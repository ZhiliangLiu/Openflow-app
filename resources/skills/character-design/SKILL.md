---
name: character-design
description: 'Describe recognizable faces, body proportions, wardrobe and changing character states.'
metadata:
  version: "1.0.0"
  displayName: Character design
  author: Openflow
---

# Character design

Use when defining or revising a character entity, variant, character sheet, or the identity/state anchors a shot prompt needs. Write observable, reusable design facts, not a biography. Inspect supplied references with `view_reference` before treating them as facts; keep viewing separate from binding or generation.

## Principles

- **Split identity from state.** Identity stays recognizable across expressions, actions, angles and shot sizes: face structure, age presentation, skin/fur, hair base, build, proportions, silhouette, stable marks and species anatomy. State changes with story time: outfit, hair styling, wetness, dirt, wounds, fatigue, carried items, active effects. Keep identity in `default`; put state deltas in named variants from the previous state, carrying forward still-valid changes. A state change follows a plot event, not a rendering change.
- **Build a small face vocabulary.** Replace vague praise with visible structure and choose a few recognition anchors that read at normal shot size; do not stack jewelry, scars and accessories. Keep stable asymmetry fixed and never mirror it in reverse shots. The reference image is the primary face source; a shot prompt needs only this frame's few anchors and state the reference does not show.
- **Fix relative body scale and proportions.** State height, build, proportions, posture and relative size against other recurring characters and the medium. Head count is an optional design guide, not a measurement read from stills: a realistic adult is roughly seven to eight heads tall, while a stylized style may set its own value; keep every view at the same build. For look-alikes give distinct silhouettes, mass and plausible relative landmarks. A character reference never carries the shot's size; use `spatial-composition` for relative scale and label proposed values as targets, not observed measurements.
- **Design wardrobe for use.** Describe layers from base to outerwear, silhouette, fit, fabric, main colour blocks, closures, shoes and recurring accessories that fit era, region, occupation, class, climate and scripted actions. Keep outfit damage and soiling as state, not identity.
- **Manage variants and recognition.** Record original state, trigger, new state and duration; write from the most recent state rather than the master and merge adjacent identical states. Create a variant only for persistent changes affecting later recognition; momentary expression or pose belongs to shots. Keep one state per image, new names/files, and a public identity's normal sheet on the public look with at most one subtle hint; make a revealed look a separate variant and keep glow, aura and trigger effects out of normal sheets. Keep the same face across every view; the face is a no-touch zone in retouching. Give look-alikes a visible who-is-who difference so assets and prompts cannot swap them; animals keep established anatomy and natural posture.

## Pitfalls

Biography or beauty adjectives instead of visible facts; invented backstory; mixing wardrobe or injury into identity; rebuilding a variant from the master and losing carried state; multiple states in one sheet; inconsistent build or pair proportions; treating optional head-count guides or proposed sizes as measurements; stacking accessories; mirroring stable asymmetry; sheet props, rim light or effects on normal sheets; claiming likeness without inspecting results.
