---
name: character-design
description: 'Describe recognizable faces, body proportions, wardrobe and changing character states.'
metadata:
  version: "1.0.0"
  displayName: Character design
  author: Openflow
---

# Character design

Use when defining or revising a character entity, variant, character sheet, or the identity/state anchors a shot prompt needs. Write observable, reusable design facts, not a biography. Inspect supplied references before treating them as facts; reuse a visible correctly mapped image first, and keep viewing separate from binding or generation.

## Method

1. **Split identity from state.** Identity stays recognizable across expressions, actions, angles and shot sizes: face structure, age presentation, skin/fur, hair base, build, proportions, silhouette, stable marks, species anatomy. State changes with story time: outfit, hair styling, wetness, dirt, wounds, fatigue, age progression, carried items, active effects. Keep identity in `default`; put state deltas in named variants (for example `alice/winter`, `alice/rain`). A state change must follow a plot event, not a new rendering of the character.

2. **Build a small face vocabulary.** Replace vague praise ("beautiful", "handsome", "ordinary", "cute") with visible structure: face shape, jaw/cheekbones, forehead, brows, eyes (shape, size, spacing, lids, iris/pupil, resting gaze, lashes), nose, mouth, ears, skin, hair (color, texture, length, part, hairline, styling), facial hair, neck/shoulder/hand build. Choose 3–5 recognition anchors visible at normal shot size; do not pile on jewelry, scars and accessories. Keep stable asymmetry fixed across variants and mirrors, never mirrored in reverse shots. Compare "soft-featured woman" with "oval face, slightly angular jaw, straight dark brows, narrow dark-brown eyes with down-turned outer corners, small mole under her left eye, black hair in a low bun".

3. **Fix relative body scale and proportions.** State height, build, head-to-body ratio, shoulder/hip width, limb proportions and posture relative to the medium and other recurring characters. Head count is an optional design guide, not a measurement read from stills: a realistic adult is roughly 7–8 heads tall, while a stylized style may set its own fixed value; keep every view and shot at the same build. For two recurring people give relative heights and masses with plausible landmarks ("Bob is a head taller; Alice's eyes are level with his chin") and distinct silhouettes. Use the `workflow` reference `references/methods/shotDesign.md#8-scale` for the scale trio, same-depth comparisons and anchors; a character reference never carries the shot's size. Label known or proposed size values as targets, not observed measurements.

4. **Design wardrobe as layered, usable clothing.** Describe layers from base to outerwear, silhouette, fit, fabric, main color blocks, closures, shoes and recurring accessories. Match era, region, occupation, class, climate and scripted actions (running, climbing, sitting, bending, fine hand work, pockets/carry positions must work with hems, cuffs and shoes). Give each recurring character a readable color/silhouette identity that survives low light and 2D flat color; accessories alone do not carry identity. Separate fixed outfit traits from changes; clothing damage/soiling is state, not identity.

5. **Define variants as deltas from the previous state.** Record "original state → trigger → new state → duration" and write relative to the most recent state, not the master. Carry forward still-valid changes (sleeve tear, healing cut) unless the plot resolves them. Create a variant only for persistent changes affecting later recognition; momentary expression/pose belongs to shots. Keep one state per image, give new states new names/files, merge adjacent identical states. Keep a public identity's normal sheet on the public look with at most one subtle hint; make a revealed look a separate variant. Keep glow, aura and trigger effects out of normal-state sheets. Keep the same face across every view; the face is a no-touch zone in retouching.

6. **Check recognition across the project.** Name what tells the character apart in the current scene, close-up, and crowd/paired shot. For look-alikes write a visible "who is who" difference (mass, clothing, posture, color, facial feature) so assets and prompts cannot swap them. Adapt 2D cues (silhouette, color blocks, line), 3D cues (volume, material) and realism cues (tailoring, wear). Animals keep established species anatomy and natural posture; do not add organs for a template. Main serial characters should read within about three seconds of first appearance via silhouette, class/occupation traces or one signature detail.

## Short example

Illustrative `episode01` entity:

```xml
<entity id="alice" kind="character" name="Alice">
  <variant id="default" name="Default">
    <desc>Woman in her late 20s, oval face with a slightly angular jaw, straight dark brows, narrow dark-brown eyes, small mole under the left eye, black hair in a low bun, lean build. Cream blouse, dark straight trousers, brown ankle boots.</desc>
  </variant>
  <variant id="winter" name="Winter">
    <desc>Changed from default: charcoal knee-length wool coat over a cream turtleneck, red scarf, dark trousers, brown ankle boots; hair in a low bun, dry. Same face, hairline, mole and build as default.</desc>
  </variant>
  <variant id="rain" name="Rain">
    <desc>Changed from winter: coat shoulders darkened by rain, damp strands at both temples, boots wet. The red scarf stays.</desc>
  </variant>
</entity>
```

For a shot, the prompt needs only this frame's 2–4 anchors and the state the reference does not show; the reference image remains the primary face source.

## Pitfalls

- Biography/beauty adjectives instead of visible face/body facts; inventing a backstory or ability not in the source.
- Mixing wardrobe or injury into identity; rebuilding a variant from the master and losing carried state; multiple states in one sheet.
- Inconsistent build/proportions across views, variants or pairs; implausible relative landmarks; treating the optional head-count guide or proposed sizes as exact observed ratios.
- Stacking scars/jewelry/accessories; mirroring stable asymmetry; sheet props/held items/rim light/effects on a normal sheet; claiming likeness guaranteed without inspecting results.

## Checks

- [ ] Identity/state separated; variants are named deltas from the previous state with persistent changes carried forward.
- [ ] Face/body anchors are concrete, observable, limited to shot needs, and stable asymmetry is unmirrored.
- [ ] Proportions, relative scale and landmarks are plausible and consistent; the optional 7–8-head guide is not treated as an observed measurement.
- [ ] Wardrobe supports scripted actions/era/environment; color/silhouette identities are distinct; look-alikes have a who-is-who rule; animals keep anatomy; sheet/retouch boundaries and face no-touch rules hold.
