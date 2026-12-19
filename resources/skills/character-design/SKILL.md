---
name: character-design
description: 'Describe recognizable faces, body proportions, wardrobe and changing character states.'
metadata:
  version: "1.0.0"
  displayName: Character design
  author: Openflow
---

# Character design

Use when defining or revising a character entity, variant, character sheet, or the identity/state anchors a shot prompt needs. Write observable, reusable design facts, not a biography. Inspect supplied visual references before treating them as facts; viewing is separate from binding or generation.

## Method

1. **Split identity from state.** Identity is what must stay recognizable across expressions, actions, angles, and shot sizes: face structure, age presentation, skin/fur, hair base, build, proportions, silhouette, stable marks, species anatomy. State is what changes with story time: current outfit, hair styling, wetness, dirt, wounds, fatigue, age progression, carried items, active effects. Keep identity in `default`; put state deltas in named variants (for example `alice/winter`, `alice/rain`). A state change must be caused by a plot event, not a new rendering of the character.

2. **Build a small face vocabulary.** Replace vague praise ("beautiful", "handsome", "ordinary", "cute") with visible structure. Use only the categories this face needs: face shape and jaw/cheekbones; forehead; eyebrows (shape, thickness, spacing); eyes (shape, size, spacing, lids, iris/pupil color, resting gaze, lashes); nose (bridge, tip, nostril width); mouth (lip thickness/shape, corners, visible teeth); ears; skin (tone, texture, wrinkles, freckles, scars, moles); hair (color, texture, length, part, hairline, styling); facial hair; neck/shoulder/hand build. Choose 3–5 recognition anchors a viewer can spot at normal shot size; do not pile on jewelry, scars and accessories to manufacture identity. Keep stable asymmetry (a mole, crooked brow, chipped tooth) fixed across variants and mirrors, and never mirror it in reverse shots. Compare "soft-featured woman" with "oval face, slightly angular jaw, straight dark brows, narrow dark-brown eyes with down-turned outer corners, small mole under her left eye, black hair in a low bun".

3. **Fix relative body scale and proportions.** State height, build, head-to-body ratio, shoulder/hip width, limb proportions and posture relative to the project's medium and to other recurring characters. Keep the head-to-body ratio consistent with the style (a realistic adult is about 1/7.5 head tall; a stylized style may use another fixed value), and keep every view/shot of the character at that same build. When two recurring people share scenes, give their relative heights and masses ("Bob is 12 cm taller; Alice's shoulder reaches Bob's chin") and distinguish silhouettes. Use the `workflow` reference `references/methods/shotDesign.md#8-scale` for the shot scale trio, same-depth comparisons and real-size anchors instead of copying an absolute table here; a character reference never carries the shot's size by itself.

4. **Design wardrobe as layered, usable clothing.** Describe layers from base to outerwear, silhouette, fit, fabric, main color blocks, closures, shoes and recurring accessories. Match era, region, occupation, class, climate and the actions the script requires: running, climbing, sitting, bending, fine hand work and pockets/carry positions must work with hems, cuffs and shoes. Give each recurring character a readable color/silhouette identity that survives low light and 2D flat color; do not let accessories alone carry identity. Separate what is fixed per outfit from what may change; clothing damage or soiling is state, not identity.

5. **Define variants as deltas from the previous state.** Record "original state → trigger → new state → duration", and write the variant relative to the most recent state it comes from, not from the master. Carry forward still-valid changes (for example a sleeve tear or a healing cut remains unless the plot resolves it). Create a variant only for persistent changes that affect later recognition; momentary expression and pose belong to shots. Keep one state per image, give a new state a new name/file, and merge adjacent identical states. If a character has a public identity and a hidden revealed identity, keep the normal sheet on the public look with at most one subtle hint; make the revealed look a separate variant. Keep glow, aura and trigger effects out of normal-state sheets. In sheet and retouch work keep the same face across every view; the face is a no-touch zone in retouching.

6. **Check recognition across the project.** Name the one thing that tells the character apart in the current scene, in a close-up, and in a crowd or paired shot. For two similar-looking people, write a "who is who" difference (mass, clothing, posture, color, facial feature) so assets and prompts cannot swap them. Adapt 2D cues (silhouette, color blocks, line), 3D cues (volume, material) and realism cues (tailoring, wear) to the medium. Animals follow the established species anatomy and natural posture; do not add organs for a template. Main serial characters should be readable within about three seconds of first appearance through silhouette, class/occupation traces or one signature detail.

## Short example

Illustrative `episode01` entity:

```xml
<entity id="alice" kind="character" name="Alice">
  <variant id="default" name="Default">
    <desc>Woman in her late 20s, oval face with a slightly angular jaw, straight dark brows, narrow dark-brown eyes, small mole under the left eye, black hair in a low bun, 168 cm, lean build. Cream blouse, dark straight trousers, brown ankle boots.</desc>
  </variant>
  <variant id="winter" name="Winter">
    <desc>Changed from default: charcoal knee-length wool coat over a cream turtleneck, red scarf, dark trousers, brown ankle boots; hair in a low bun, dry. Same face, hairline, mole and 168 cm build as default.</desc>
  </variant>
  <variant id="rain" name="Rain">
    <desc>Changed from winter: coat shoulders darkened by rain, damp strands at both temples, boots wet. The red scarf stays.</desc>
  </variant>
</entity>
```

For a shot, the prompt needs only this frame's 2–4 anchors and the state the reference does not show; the reference image remains the primary face source.

## Pitfalls

- Writing a personality biography or beauty adjectives instead of visible face/body facts.
- Mixing wardrobe or injury into identity, so the face drifts when clothes change.
- Designing a new backstory or ability not present in the source.
- Stacking many scars, jewelry and accessories to create recognition.
- Inconsistent height, head size or build between views, variants or paired characters.
- Rebuilding a variant from the master and losing carried-forward damage or state.
- Drawing sheet props, held items, rim light, effects or multiple states into a normal character sheet.
- Claiming a result guarantees likeness; actual images still need inspection against the reference.

## Checks

- [ ] Identity and state are separate; variants are named deltas from the previous state.
- [ ] Face/body anchors are concrete, observable and limited to what matters at shot size.
- [ ] Height, proportions and relative scale agree with other characters and the medium.
- [ ] Wardrobe supports the scripted actions, era and environment; color/silhouette identities are distinct.
- [ ] Persistent injuries/damage are carried forward; momentary expressions are not variants.
- [ ] Look-alike characters have a visible who-is-who rule; animals keep established anatomy.
- [ ] Sheet/retouch boundaries and face no-touch rules are respected.
