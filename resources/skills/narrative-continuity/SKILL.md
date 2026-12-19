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

Use before drafting a script scene, shot table, storyboard, bridge prompt, or any shot that depends on earlier events or states. Recover only the facts that affect the current and next beat, but look beyond the immediately previous shot. Owns story and state recovery; adjacent-shot visual matching belongs to `shot-continuity`, frame sampling to `video-analysis`, and prompt syntax to `image-prompting` or `video-prompting`.

## Before drafting: read first

1. Read the relevant **script** and **storyboard** sections including neighboring shots/scenes, plus **previous events** (scene summaries, production notes, approved-change record, last appearances of each relevant character or prop even when nonadjacent) and the **current and next beats** (what this shot establishes/changes, what it ends on, what the next shot assumes). Never draft from the previous line alone.
2. Inspect **actual adopted evidence** when it exists: use `view_reference` on adopted opening stills and previous clip frames instead of assuming the script was realized. Pass `canvas` for local nodes, 1–8 unbraced addresses; use percentages before timing is known and sample adaptively as `video-analysis` describes; reuse current labelled images and request only missing/stale/ambiguous frames. Mark missing, stale, omitted or unopened material unverified. Viewing is read-only and separate from binding or generation; never claim visual inspection from text or metadata.
3. If source content changed or was compacted, re-read the current semantic file. Keep unknowns unknown and label each fact as script/storyboard fact, proposal, actual adopted footage, approved change, or unknown. A character's belief, rumor or lie is not story truth.

## State ledger

Record only states that affect the current and next shots. Separate **persistent** states that survive until a visible event changes them (identity traits, wardrobe defaults/variants, lasting injuries, soiling/damage, lost/gained fixed items, learned facts, relationships, location damage/geometry, light fixtures) from **temporary** states lasting a beat, shot or scene (current pose, hand contact, breath, expression, a held cup, passing wetness). Write each change as `original state -> trigger event -> new state -> duration or end`; do not reset persistent state because a later shot omits it, and let degradation accumulate unless an approved change restores it. Track characters (position, facing, gaze, hands/held objects, wardrobe/injury/state, knowledge/belief, objective/tactic/beat, relationship stance), props (holder/supporting contact, orientation, condition/contents, count, persistent details), and locations (time, weather, lighting state, furnishings/damage, entries/exits, landmarks, ongoing events). Keep on-screen numbers and text in the established notation; distinct notations are different facts.

## Flashbacks and approved changes

Treat flashbacks, dreams and alternate timelines as separate contexts with their own state ledger: do not leak present injuries, props, wardrobe, knowledge or relationships into them, and restore present state from its last present appearance on return; label the context in shot notes. Apply an approved change only from its effective point and scope, record `old -> new`, update affected later shots and entities within the impact scope, and do not backdate it unless the user asked for a retcon. When an approved change contradicts an already adopted clip, treat it as a new repair decision: state which earlier clips/segments are affected and confirm that scope before generating anything.

## Actual footage versus intent

Script, storyboard and plan are intent; adopted footage is what the audience saw. On conflict: state the conflict with evidence (planned fact vs actual sampled frame with source address and index/time plus sampling uncertainty; the sampled ending is the last clearly inspected sample, not proof of the true final frame). Distinguish a valid realized variation (different but valid pose, timing, contact or blocking) from a generation error such as drifted/swapped identity, an extra/missing prop or wrong plot event. For a valid variation, treat the observed adopted state as the current on-screen state unless the user chooses repair, and never narrate an unseen intended beat as having happened. Do not auto-adopt a clear identity drift or plot mistake as story truth; flag it as a defect and choose a clean handover or approved repair. Decide explicitly whether to match the actual state in the next shot and update notes, or repair the earlier clip/re-anchor the handover after separate compute authorization; record the choice. If a handover frame is earlier than the outgoing clip's end, trim there or state the intentional overlap so the next shot does not jump backward. If inspection is incomplete because frames are sparse, blurred or occluded, mark the state provisional and do not build on an uncertain frame without closer sampling or user confirmation.

## Pitfalls

Reading only the immediately previous shot/line and missing a nonadjacent appearance; treating a stale summary as current; treating script intent as footage or rewriting the plan to hide a mismatch; auto-adopting identity drift, extra prop or plot error because it appears in adopted footage; resetting a persistent injury/garment/prop condition because this beat does not mention it; leaking present state into a flashback or carrying flashback facts back without an approved change; applying a change before its trigger or outside its scope; recording a rumor/belief as truth; claiming visual evidence without `view_reference`, equating the sampled ending with the true end, or treating sparse frames as certainty.
