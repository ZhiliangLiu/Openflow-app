# Vertical short drama

A vertical serial with 60–90 seconds per episode and dozens of episodes in a row, relying on hooks every episode to make people want the next one. Test: can two adjacent episodes be swapped? If they can, it is a unit drama → `episodicSitcom.md`; if not, every episode ends with a question a character brought upon themselves and must answer.

## Applies / does not apply

- Applies: live-action or AI-simulated live-action short dramas that are vertical, 60–90 seconds per episode and serialized (40–80 episodes); a novel, script or "satisfying setup" being split into an episode-by-episode serial.
- Does not apply: horizontal serials over 5 minutes per episode → `landscapeDrama.md`; non-realistic styles such as anime, Chinese animation or Japanese anime → `aiComicDrama.md` (look at the style, not whether it is AI-generated); still frames plus displacement → `motionComic.md`; one piece whose purpose is awareness or sales → `../promotionalVideos/companyPromo.md`, `../ecommerceAds/feedAds.md`.

## Must ask before starting

1. How long is one episode, and how many episodes in total? — decides clip count and production volume.
2. What is the protagonist's current situation, and what are they most afraid of losing? — decides whether the opening hook holds.
3. What is the opponent using to pressure them, and should episode one end feeling satisfying or suspended? — decides the first episode's conflict direction.
4. How is the voice produced: native model audio, or external TTS or a real person? — decides how lip-sync shots are written.

If after two asks it is still "whatever", use 90 seconds, 60 episodes and native audio; if the protagonist's situation and conflict direction cannot be drawn out, offer two concrete versions. State that defaults can be overridden.

## What makes it work

- 90-second beats: Opening → Triple hook → Escalation → Peak → Cut-off. The opening pushes the character into conflict with one line or one action, with no background exposition or title card; the triple hook flips identity, motive and relationship; escalation raises stakes while the protagonist's first wrong approach pays a visible cost; the peak pushes to the edge and forces a choice that changes the situation; the cut-off cuts at the impact point, not the afterglow, leaving a question that must be answered. The 60-second version compresses the same beats.
- Series layer: the first 30 seconds of episode 1 establish situation, rules and cost; every few episodes deliver a mid-settlement (win a round or lose something); the final episode answers the main question and opens no new mystery. Rotate hook types—identity reversal, dead end, hidden identity, countdown, exposure. Place the settlement near the end and leave only the question in the last part; a mid-settlement every 5–10 episodes prevents drop-off from constant pressure.
- Hard constraints: keep the cast to the people the viewer must remember (usually two or three; merge characters with the same function or demote to "mentioned only") because a fourth person costs memory; provide one fresh information change regularly (identity, motive, relationship, leverage) or viewers lose the thread; the end question comes from the character's own choice, not a phone call, coma or coincidence, because a question the character did not cause has no payoff. One episode resolves one thing—one goal, one obstacle, one twist—because 90 seconds cannot fit a complete scene. Keep the opening line short and prefer action before dialogue because the hook must land in seconds.
- Pitfalls: a twist relies on coincidence or a phone call → plant the opponent's leverage and the protagonist's approach earlier because coincidence gives the character no agency; every episode's hook looks the same → rotate hook types because viewers predict the pattern and leave; episode ends on a "satisfying close" → cut at the impact point even if you lose seconds because afterglow releases tension; protagonist is bullied throughout with no counterattack → give the protagonist one approach under limited resources every episode, even if it fails, because viewers want to see agency.
- Shared writing, reference-sheet, segment, shot, performance and sound rules follow [story and screenwriting](../../methods/storyDevelopment.md), [script and voice-over](../../methods/scriptsAndNarration.md), [asset design](../../methods/assetDesign.md), [segmentation and assembly](../../methods/segmentationAndAssembly.md), [shot design](../../methods/shotDesign.md), [performance and action](../../methods/actingAndMovement.md) and [sound](../../methods/sound.md).

## AI-generation specifics and pitfalls

- All images are generated; when factual images (certificates, notices, test readings) appear, make them in a realistic style and do not fabricate information that could be taken as true because viewers may believe it.
- Vertical framing defaults to medium close-ups and close-ups with foreground-background staging rather than horizontal extreme long shots because a vertical frame turns wide shots into empty space. Subtitles avoid faces and the bottom and right edges so platform UI does not cover them.
- Lip sync: keep one line per shot so each line can be changed without reshooting the scene; generate voice before lip sync so mouth shapes match the recorded line; the end-of-episode shot is its own clip so it can be rerun. Check clothing, injuries, prop states and light direction across episodes because cross-episode drift breaks recognition.
- Costume and injury variants derive from the previous state and are named as new states rather than rebuilt from the master, which changes the look; characters appearing in only one episode do not enter the asset library, while those appearing across more than two segments get one episode reference image.

## Assets and reference sheets

Reference sheets are needed for the protagonist (four views + blank-expression close-up + smiling close-up), the opponent (compare side by side with the protagonist for silhouette, volume and value separation) and main scene masters (record different time states instead of rebuilding); recurring supporting characters reuse old images and characters appearing only in dialogue get no sheet. Key props get a sheet only when they carry information or trigger events.
