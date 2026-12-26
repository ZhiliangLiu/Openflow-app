---
name: continuity
description: 'Track cross-scene story events, persistent and temporary character/prop states, adjacent-shot handover matching, reverse-angle reprojection, and actual-footage-versus-intent reconciliation. Use for "check continuity", "match the previous shot", "track wardrobe or injury state across scenes", or "reconcile adopted footage with the script".'
metadata:
  version: "1.0.0"
  displayName: Shot & narrative continuity
  author: Openflow
---

# Shot & narrative continuity

Track cross-scene story events, persistent and temporary character and prop states, adjacent-shot handover matching, reverse-angle reprojection, and actual-footage-versus-intent reconciliation. It owns continuity state and reconciliation; inspect actual frames with `visual-review` and hand multi-segment wiring to `long-video-chaining`.

## Cross-scene narrative and state ledger

Read before drafting a script scene, shot table, storyboard, bridge prompt, or any shot that depends on earlier events or states. Recover prior story beats, current and next beats, neighboring shots or scenes, approved changes, and the last relevant appearance of each character or prop even when nonadjacent, using `semantic_query` for script, storyboard, entity, or node IDs, `getCanvas` for same-canvas nodes, and `read` for files.

Do not draft from the previous line alone, because a shot can depend on earlier or nonadjacent appearances; re-read a source file that changed or was compacted, because stale context drops state, and label each fact as script or storyboard fact, proposal, actual adopted footage, approved change, or unknown. A character's belief, rumor, or lie is not story truth; keep unknowns unknown.

Record only states that affect the current and next shots:

| State type | Examples | Rule |
|---|---|---|
| Persistent | Identity traits, wardrobe defaults or variants, lasting injuries, soiling or damage, lost or gained fixed items, learned facts, relationships, location damage or geometry, light fixtures | Survives until a visible event changes it; do not reset it because a later shot omits it; let degradation accumulate unless an approved change restores it |
| Temporary | Current pose, hand contact, breath, expression, a held cup, passing wetness | Lasts a beat, shot, or scene; carried in the adjacent handover |

### Use the continuity ledger

The project can hold a ledger of states by story time. Query it instead of rebuilding the past from memory, and prefer it over a neighboring prompt:

- **Read a state**: `continuity_state_at` with the shot's story time. It answers for any earlier event, so an injury from a shot twenty shots back is found the same way as one from the shot before.
- **Story time has to be recorded.** Take it from the ledger, the storyboard or the user. A shot number, a file order or a canvas position is not a story time, because flashbacks and intercut scenes break it. When it is not recorded, say the time is unknown and ask; do not query with a guess.
- **Unknown stays unknown.** A state the ledger does not hold, or that may have changed in a scene listed under `uncoveredScenes`, is reported as unknown, not as the default look.
- **Write only what the user confirmed.** Show the exact entry first, then call `continuity_ledger_append` after they agree, with status `confirmed`, or `realized` when adopted footage shows it. A frame you inspected is evidence to show the user, not their agreement.
- **After a change**, call `continuity_impact_of` and list the shots it returns. That list covers known links only, so say so. Do not edit, rerun or adopt any of them on your own.

Write each change as `original state → trigger event → new state → duration or end`. Track characters (position, facing, gaze, hands and held objects, wardrobe, injury or state, knowledge and belief, objective, tactic, beat, relationship stance), props (holder or supporting contact, orientation, condition and contents, count, persistent details), and locations (time, weather, lighting state, furnishings or damage, entries and exits, landmarks, ongoing events). Keep on-screen numbers and text in the established notation; distinct notations are different facts.

Flashbacks, dreams, and alternate timelines are separate contexts with their own state ledger: keep present injuries, props, wardrobe, knowledge, and relationships out of them, because present state would otherwise leak into them; restore present state from its last present appearance on return, and label the context in shot notes.

Apply an approved change only from its effective point and scope, record `old → new`, update affected later shots and entities within the impact scope, and do not backdate it unless the user asked for a retcon.

When an approved change contradicts an already adopted clip, treat it as a new repair decision: state which earlier clips or segments are affected and confirm that scope before generating anything.

## Adjacent-shot handover and reprojection

Before drafting a shot, settle how it joins its predecessor: continue, cut (reverse angles and inserts included) or skip, as the storyboard's join column says and `video-prompting` defines. `long-video-chaining` owns the per-clip opening-role decision tree (`first-frame` versus ordinary `reference-image`), schema-gated exceptions, handover wiring, and multi-segment topology; inspect actual frames and sample handovers with `visual-review`.

Match these visible facts across the cut:

- Screen direction and eyeline axis, with world positions and landmarks stable.
- Pose, weight, and support foot where visible or marked uncertain; on a reverse angle reproject limbs, injuries, held props, and light sides from world positions rather than mirroring frame left/right, and keep anatomical handedness and injuries unmirrored, because a reverse angle changes the view, not which hand holds what or which side is injured.
- Hand grip, hand side, object support, and transfer state; when cutting on action, carry its direction and approximate velocity so movement continues rather than restarting. For a prop passed between people, the receiving hand contacts and accepts weight before the giver releases, and the next pose opens after release rather than re-staging an earlier grip.
- Light direction: keep the world source on the same side and recalculate frame-left/right lit sides for the reverse angle from landmarks.
- Carried performance, gaze target, blink or reaction state, breathing, and hand task from the ending into the start, so a character does not reset to neutral after an emotional beat.
- Camera state: position, height, framing, shot size, lens result, axis, screen direction, and one primary move axis; a hard cut states a new setup rather than implying a continuous move, and the 180-degree line holds unless a visible move or re-establishing shot explains a crossing.
- Wardrobe, prop condition, object counts, and relative scale.

**Looks come from the Library, not from the neighbor.** Take a returning person's, prop's or place's look from the image of the variant this shot references, or from that variant's English anchor when it has no image. Copying the wording of a neighboring prompt carries that shot's outfit, damage or mistake along. When the variant has neither, name the gap; do not fall back to another variant.

**Do not hand a conflict on.** Before the next shot takes a state from an adopted clip, compare pose, the hand that holds each item, light direction and screen sides with the plan. When they differ, report it and settle it first (next section).

Keep planned joins and states in the storyboard's columns, and record the sampled ending and planned next opening pose explicitly: position, facing, gaze, torso orientation, hands and contact, held objects, action progress, support foot when visible or marked uncertain, persistent state changes, camera state, and continuing sound. The next shot starts from the actual sampled ending, not an assumed intermediate pose or true final frame.

For same-camera continuations, verify the node's actual opening input matches the inspected outgoing action time, contacts, positions, and velocity; flag a missing or mismatched input and propose the specific correction without silently overriding an approved input, and mark the handover unverified when the predecessor is pending. For multi-shot clips, list every cut at absolute seconds and write the opening state for each shot; `workflow` reference `references/methods/segmentationAndAssembly.md` owns duration, clip count, cut-point discipline, and constants.

## Actual footage versus script intent

Script, storyboard, and plan are intent; adopted footage verified through `visual-review` is what the audience saw. When they conflict, state the conflict with evidence: the planned fact against the actual sampled frame with its source address and index/time, plus sampling uncertainty. The sampled ending is the last clearly inspected state, not proof of the true final frame; mark a state provisional when frames are sparse, blurred, or occluded, and sample closer or confirm with the user before building on it.

| Observation | Meaning | Action |
|---|---|---|
| Valid realized variation (different but valid pose, timing, contact, or blocking) | The model added a valid detail | Adapt forward cleanly: treat the observed adopted state as current on-screen state, update notes, and have dependent shots match it; do not narrate an unseen intended beat as having happened, because the audience saw only the adopted state |
| Generation error (drifted or swapped face, missing or extra key prop, wrong plot event) | Defective footage, not story canon | Never adopt as canon; flag the actual-versus-intent conflict and confirm with the user whether to repair with compute authorization or adapt around it, plus which earlier clips or segments are affected |

For an approved repair, confirm the scope of compute authorization, anchor dependent shots to the repaired footage after re-inspection, and record the choice so later shots match the adopted state.
