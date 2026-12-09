# Event opening film

An opening film to be played on site: annual meetings, product launches, forums, award ceremonies, trade shows, placed between "the lights go down" and "the host speaks". It is a **stage device** that works for only one evening, one screen, one moment in time. There is only one test: during the gap from the lights going down to the host speaking, does the audience look up at the screen?

## 1. When it applies / when it does not

- Applies: a 3–6 minute main film plus a separate 90–120 second short version, played on the venue's large screen.
- Does not apply: post-event communication → `annualEventRecap.md`; external brand storytelling → `promotionalVideos/companyPromo.md`; online launch → `promotionalVideos/productPromo.md`.
- **One-sentence test: if you take away that screen and that moment, does this film still need to exist?** If not, it is an event opening.

## 2. Must-ask questions before starting

One at a time. Get question 1 wrong and everything after it is wasted.

1. **What are the physical ratio and pixel dimensions of that screen?** Ask for specific numbers, not "high definition". — The aspect ratio is set by the screen and overrides the project's default ratio.
2. How many seconds are there from the lights going down to the host's first sentence? — This sets the film's length.
3. Who plays it on site, on what equipment, and is there a rehearsal?
4. Is a version with the corner logo needed? Is there a second screen or a simultaneous livestream?
5. Should the film "announce the results" (numbers, awards, names) in the film? Who signs off on the sources?

Screen parameters have no conservative value; do not start without them. For the rest, fall back to conservative values: a 4-minute main film + a 105-second short version, the four-version set + a music-free audio track, and state that these can be overruled.

## 3. Specifications

| Version | Corner logo | Duration | Use |
|---|---|---|---|
| Long · with corner logo | Yes | 3–6 min | Main screen playback |
| Long · no corner logo | No | 3–6 min | Rebroadcast, replay, secondary use |
| Short · with corner logo | Yes | 90–120 s | Stand-in when the schedule is compressed |
| Short · no corner logo | No | 90–120 s | Post-event material |
| Music-free audio track | — | Same as long version | Live mixing, swapping tracks |

| Item | Starting value | Note |
|---|---|---|
| Aspect ratio | Set by the screen: commonly 16:9, 32:9, 6:1 | Check against the video file's actual display ratio; do not measure the player window |
| End card | Last frame held for 2–3 seconds | |
| Safe area | Laid out separately for the screen's actual ratio | Do not apply a 16:9 template |

## 4. Structure

Baseline: a 4-minute main film; for 3 or 6 minutes, keep the end card fixed at the last 2–3 seconds, take the difference out of the lift section, and scale the rest proportionally:

| Section | Duration | Share | What this section must accomplish |
|---|---|---|---|
| Open | 0–5 s | 0–2% | One heavy accent + one image; let people know "it has started" |
| Set the tone | 5–36 s | 2–15% | The theme lettering or symbol appears and sets tonight's tone (not a company profile) |
| Story one | 36–108 s | 15–45% | Live action + numbers: what was accomplished this year, told through people and scenes |
| Story two | 108–168 s | 45–70% | A second set of facts: scale, a breakthrough, or one person's day |
| Lift | 168–238 s | 70–99% | Group shots, fast cuts, music pushed to its loudest |
| End card | 238–240 s | 99–100% | Theme lettering + logo, held; do not add "thank you for watching" |

The short version runs 105 seconds and takes its content from the long version without reshooting: open 0–3, set the tone 3–10, story (one number + one person) 10–45, lift 45–102, end card 102–105 s.

Two rules: live-action sections tell the story and graphic sections set the tone, alternating — all live action looks flat on an ultra-wide screen, and all graphics feel empty; cut density follows screen width — on an ultra-wide screen the eye travels horizontally, so cut more slowly than for 16:9 (about one cut every 20 seconds).

## 5. Asset list

- Screen parameter sheet: physical size, pixels, display ratio, brightness, player model — one sheet, signed by the client
- Live-action footage of the venue and people: factory floors, stores, workstations, frontline staff
- Annual numbers: every number has a source and a signatory
- Brand corner logo: two sets, with and without, positioned separately for the screen's ratio
- Music: a main music track + one music-free audio track
- Generated images: only graphic sections and atmosphere shots that live action cannot cover

## 6. Method references

The following files are all in `references/methods/`.

| Stage | Read | How it is used for this category |
|---|---|---|
| S1 | [Script and narration](../../methods/scriptsAndNarration.md) 2, 5, 7 | No storyboard table; write an on-site timeline: lights down at T+0, lettering out at T+3 s, into the end card, finish, host on stage |
| S2–S3 | [Asset design](../../methods/assetDesign.md) 1 | Only the corner logo and theme lettering (vector, safe area laid out for the screen ratio); no character boards |
| S4 | [Shot design](../../methods/shotDesign.md) 3; [Segmentation and assembly](../../methods/segmentationAndAssembly.md) 2; [Prompt writing](../../methods/promptWriting.md) 2 | Generation models usually cap the aspect ratio at 21:9: for 32:9 and 6:1 screens, generate at 21:9 and then extend left and right, or handle the whole segment in live action and graphics; do not compose for 16:9 centre and then crop and stretch; write logo position and type size as constants; do not hand numbers or slogans to the model |
| S5 | [Canvas and delivery](../../methods/canvasAndDelivery.md) 3, 5 | Make live action and graphics separately and alternate them in post; deliver the four-version set + audio track together |
| S6 | [Sound](../../methods/sound.md) 9 | Set levels against the venue's PA, not against headphones |

Not used for this category: story and screenwriting, performance and movement.

## 7. Production flow

| Stage | What this category does | Output |
|---|---|---|
| S0 | The first thing is the screen parameters and the run-of-show; do not start without parameters | Screen parameter sheet + specifications |
| S1 | On-site timeline | Timeline |
| S2 | Inventory live-action footage, annual numbers, corner logo and music; playback list | Asset table + playback list |
| S3 | Corner logo and theme lettering | Graphic assets |
| S4 | Prompts for graphic sections and atmosphere pickups | Pickup list |
| S5 | Frame for the screen ratio and splice live action with graphics alternately | Long version + short version |
| S6 | Music, sound effects, levels set against the venue PA | Mix + music-free audio track |
| S7 | All five items present; rehearse one full playback on site; keep a copy on two media | Delivery package |

Rehearsal is not optional: the file will not play, the sound comes only from the laptop, the host's microphone is not switched back after the film — these three accidents happen every year.

## 8. Acceptance checklist

- [ ] The file's display ratio matches the screen's ratio
- [ ] Key text and the logo are inside the safe area, and the ultra-wide frame has its own layout
- [ ] The main image is legible in the first 3 seconds while the lights are fully down
- [ ] Main film 3–6 minutes, short version 90–120 seconds, and both are understandable on their own
- [ ] The end card holds for 2–3 seconds with no early blackout
- [ ] All five items present: long and short × with and without corner logo + the music-free audio track
- [ ] The ultra-wide frame is not hard-stretched, and the seams of extended areas are invisible
- [ ] Every number has a source and a signatory
- [ ] Rehearsed live once: fills the screen, levels right, clean exit after playback

## 9. Common failures and fixes

| Symptom | Cause | Fix |
|---|---|---|
| People and text stretched out of shape | Stretched 16:9 to fill the screen | Lay it out again at the screen's real ratio |
| Text hugging the edge | Applied a 16:9 safe area | Redefine the safe area for the ultra-wide frame and place the end card separately |
| The first 30 seconds are only a logo animation | The logo is in the wrong place | Put a "thing" in the first 15 seconds and the logo on the end card |
| The film is longer than the run-of-show | The length was not derived backwards from the schedule | Cut sections, not the end card |
| Only one version delivered | No version matrix | Deliver the four-version set at once, plus the music-free audio track |
| The sound is quieter at the real opening than in rehearsal | The venue was empty at rehearsal | A full house absorbs sound; allow level headroom for a full house and listen again before the opening |
| The host does not pick up after the end card | The timeline gave the host nothing | Write "the host speaks N seconds after the end" in the timeline and give it to the host and the director |

## 10. Example

The example demonstrates usage only and is not a template; project content is written as it actually is; screen parameters are illustrative.

- Request: "an opening film for the company's annual meeting; the stage is a very wide screen."
- Settled values: screen ratio 6:1 (client-signed parameter sheet); 4 minutes from lights down to the host speaking; a director on site and a rehearsal the day before.

Screen parameter sheet (S0 output):

| Item | Value |
|---|---|
| Physical size | 18 m × 3 m |
| Pixels | 5760 × 960 |
| Display ratio | 6:1 |
| Player | Model provided by the venue; tested the day before |

On-site timeline (S1 output):

| Time | What happens |
|---|---|
| T+0 | Lights fully down |
| T+0.3 s | A drum hit, the picture comes up: a frontline worker pushes the factory gate open |
| T+5 s | Theme lettering appears |
| T+36 s | Story one: the first fully automated line went into production this year |
| T+108 s | Story two: a day in the life of a quality inspector |
| T+168 s | Lift: fast cuts of the whole staff group photo, music to its loudest |
| T+238 s | End card: theme lettering + logo, held |
| T+240 s | Black, the host's microphone opens |

The graphic background of the tone-setting section is generated: generate at 21:9 first, then extend left and right to 6:1, and composite the logo and theme lettering in post.

The most common mistake: stretching 16:9 material straight to fill 6:1. People get flattened; you must reframe or extend for 6:1.
