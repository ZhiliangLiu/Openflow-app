---
name: narrative-continuity
description: 'Recover relevant story events, character and prop states across scenes before drafting shots.'
metadata:
  version: "1.0.0"
  displayName: Narrative continuity
  author: Openflow
---

# Narrative Continuity

## Scope

Use before drafting a script scene, shot table, storyboard, bridge prompt, or any shot that depends on earlier events or states. Recover only the facts that affect the current and next beat, but look beyond the immediately previous shot. This module owns story and state recovery; adjacent-shot visual matching belongs to shot-continuity, frame sampling to video-analysis, and prompt syntax to image-prompting or video-prompting.

## Before drafting: read first

1. Read the relevant **script** and **storyboard** sections, including the neighboring shots and scenes.
2. Read **previous events**: scene summaries, production notes, the approved-change record, and the last shot or scene where each relevant character or prop appeared, even when that appearance is nonadjacent.
3. Read the **current and next beats**: what this shot must establish or change, what it ends on, and what the next shot assumes. Do not draft from the previous line alone.
4. Inspect **actual adopted evidence** when it exists: use `view_reference` on adopted opening stills and previous clip frames instead of assuming the script was realized. Pass `canvas` for local nodes and 1–8 unbraced addresses; use percentages before timing is known and sample adaptively as described in the `video-analysis` skill. Reuse labelled images already current in context and request only missing, stale, or ambiguous frames. If a file is missing, stale, omitted from the result, or unopened, mark it unverified. Viewing is read-only and separate from binding media to generation; never claim visual inspection from text or metadata.
5. If source content changed or was compacted, re-read the current semantic file. Keep unknowns unknown; record each fact as script/storyboard fact, proposal, actual adopted footage, approved change, or unknown. A character believing something does not make it true; rumors and lies stay beliefs.

## State ledger

Record only states that affect the current and next shots.

- **Persistent versus temporary.** Persistent states survive until a visible event changes them: identity traits, wardrobe defaults and variants, lasting injuries, soiling or damage, lost or gained fixed items, learned facts, relationships, location damage or geometry, and light fixtures. Temporary states last for a beat, shot, or scene: current pose, hand contact, breath, expression, a held cup, a passing wetness. Write each change as `original state -> trigger event -> new state -> duration or end`. Do not reset a persistent state just because a later shot omits it; degradation accumulates unless an approved change restores it.
- **Characters:** position, facing, gaze, hands and held objects, wardrobe/injury/state, knowledge and belief, objective/tactic/beat, relationship stance.
- **Props:** holder or supporting contact, orientation, condition and contents, count, and persistent details.
- **Locations:** time, weather, lighting state, furnishings and damage, entries and exits, landmarks, and ongoing events.
- Keep on-screen numbers and text in the established notation. Distinct notations are different facts.

## Flashbacks and approved changes

- Treat flashbacks, dreams, and alternate timelines as separate contexts with their own state ledger. Do not leak present injuries, props, wardrobe, knowledge, or relationships into them; on returning to the present, restore the present state from its last present appearance. Label the context in the shot notes or shot table.
- Apply an approved change only from its effective point and scope. Record `old -> new`, update affected later shots and entities within the impact scope, and do not backdate it into earlier scenes unless the user asked for a retcon.
- When an approved change contradicts an already adopted clip, treat it as a new repair decision: state which earlier clips or segments are affected and confirm that scope before generating anything.

## Actual footage versus intent

Script, storyboard, and plan are intent; adopted footage is what the audience actually saw. When they conflict:

1. State the conflict with evidence: the planned fact versus the actual sampled frame, including source address and frame index/time when returned, plus any sampling uncertainty. Remember the sampled ending is the last clearly inspected sample, not proof of the true final frame.
2. Distinguish an ordinary realized variation (a different but valid pose, timing, contact, or blocking) from a clear generation error such as drifted or swapped identity, an extra or missing prop, or a wrong plot event. For a valid variation, treat the observed adopted state as the current on-screen state unless the user chooses a repair, and never narrate an intended but unseen beat as having happened. Do not auto-adopt a clear identity drift or plot mistake as story truth; flag it as a defect and choose a clean handover or approved repair.
3. Decide explicitly: either match the actual valid state in the next shot and update the storyboard or shot notes, or repair the earlier clip or re-anchor the handover after separate compute approval. Record which path was chosen; an extra repair or retry never inherits authorization. If a handover frame is taken earlier than the outgoing clip's end, trim the outgoing clip at that handover or state the intentional overlap so the next shot does not jump backward.
4. If inspection is incomplete because frames are sparse, blurred, or occluded, mark the state provisional. Do not build a new shot on an uncertain frame without closer sampling or user confirmation.

## Example

Fictional canvas `episode01`, cafe cup handover. Earlier state: Alice (`alice/winter`, screen left) holds the single upright cup by its handle with her right hand; Bob (screen right) supports the base with his left palm. The opening is shared contact in a fixed medium two-shot with both hands by the cafe table, both gaze at the cup, and overcast daylight from frame left; they share weight before release. The storyboard planned `shot08` to open with both hands still supporting.

Inspecting adopted `shot07` with `view_reference({"canvas":"episode01","references":["shot07#at=70%","shot07#at=90%","shot07#last"]})`, then closer samples at the release boundary, illustrates the conflict: the 70% sample shows both hands supporting; the 90% sample shows Alice's right fingers already opened and starting to withdraw back toward herself on screen left while Bob's left palm carries the upright cup; `shot07#last` was requested and returned motion-blurred, so the exact final frame remains unverified. Ledger entry: actual sampled ending (last clearly inspected state, not proven true end) leaves Bob screen right as sole support with Alice's right hand withdrawn at her side on screen left, and both still gaze at the cup; planned "both hands support in `shot08`" conflicts with the footage.

Next pose for `shot08`: open the same fixed medium two-shot, same sides and axis, with Bob screen right's left palm supporting the upright cup on the cafe table, Alice screen left's right hand withdrawn at her side, both gazes still on the cup, and overcast daylight from frame left. If the shared-support beat is required, flag the conflict and repair `shot07` only after compute authorization; do not silently write the intended state into `shot08`. If an earlier clean frame than the outgoing clip end is used for the cut, trim `shot07` at that handover or state the intentional overlap so `shot08` does not jump backward.

## Pitfalls

- Reading only the immediately previous shot or line and missing an earlier, nonadjacent appearance.
- Treating a stale summary as current after the script or footage changed.
- Treating script intent as actual footage, or quietly rewriting the plan to hide a mismatch.
- Auto-adopting a clear identity drift, extra prop, or plot mistake as story truth because it appears in adopted footage.
- Resetting a persistent injury, garment state, or prop condition because the current beat does not mention it.
- Leaking present injuries, props, or knowledge into a flashback, or carrying flashback facts back without an approved change.
- Applying an approved change before its trigger or outside its impact scope.
- Recording a rumor or a character's belief as story truth.
- Claiming visual evidence without `view_reference`, equating the sampled ending with the true end, or treating sparse frames as certainty.

## Checks

- [ ] Relevant script, storyboard, previous events, current and next beats were read; last relevant appearances were checked even when nonadjacent.
- [ ] Persistent and temporary states are distinguished, each with a trigger, new state, and duration or end.
- [ ] Source labels separate fact, proposal, viewed footage, approved change, and unknown.
- [ ] Flashbacks and dreams keep their own state; present state is restored on return.
- [ ] Approved changes start at their effective point and list affected downstream shots.
- [ ] Actual adopted opening or ending frames were inspected where available, reusing current labelled images and requesting only missing, stale, or ambiguous frames; conflicts with intent are recorded; valid actual state is matched or a clear identity/plot mistake is flagged; the next shot does not rewind unless trimmed or explicitly overlapped.
