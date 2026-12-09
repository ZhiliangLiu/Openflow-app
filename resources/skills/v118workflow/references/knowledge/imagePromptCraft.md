# Storyboard image prompts and first-frame knowledge

For production units on the first-frame route, or where the user has confirmed that storyboard images are needed. The inputs are the confirmed storyboard and the already adopted asset images; this turns the same picture into a description a model can execute, not a second round of plot creation. Read this file first; where style is involved, read only the confirmed entries in [Visual style](visualStyles.md); for missing character/scene asset design, go back to [Asset design](assetDesign.md) and the asset stage.

## Inputs and model boundaries

v1.1.8 general prompt techniques provide two reference-image templates, Seedream Chinese paragraphs and Nanobanana/Gemini English JSON, on the premise that real reference images already exist. They are older writing templates and do not guarantee that a model of the same name today supports the same inputs, negative-prompt fields or parameters.

Choose according to the current node model and full schema: Seedream can use the Chinese template below; Nanobanana/Gemini can use the structured template; other confirmed image models keep the same picture and consistency constraints, adapted to the prompt expression they support. When no model is specified, check the available choices first; do not carry over the old text's "Seedream by default"; do not silently turn reference-consistency production into text-to-image just because images are missing.

Reference images must actually be passed in through asset nodes and edges as described in [Canvas execution](../canvasOperations.md). The old @图N (image N), reference_images and ControlNet are only adaptation notes from the old text; do not manually add these parameters to a current canvas request. The examples below use the host's common {{ref N}}; formal numbering must come from the current real connections and ordering, and when the actual adaptation uses other syntax, verify the mapping first.

## From storyboard to single frame

Keep in full the subject, key objects, spatial layers, relationships and emotion in the picture; take from the timeline only the state this one frame can express, and leave later action in the video description. When the word budget is tight, cut modifiers first; never delete narrative information such as a letter, a pointing object or a contact relationship.

| Input type | Single-frame treatment | What the video description keeps |
|---|---|---|
| Static moment: stopping to look up, standing and staring, a cold laugh, writing at a desk | Keep that state directly; do not change it to "about to" | Write the action progression only when something changes afterwards |
| Continuous process: walking down a corridor, a sword swinging down, turning to leave | Take the real starting frozen state of the confirmed action; do not draw the result state or an abstract preparatory pose | The full path, speed, end state and timing |
| Shot-size change: wide → medium, close → extreme close-up | Take exactly the starting shot size on the left; a wide shot must not be upgraded to an extreme wide on your own | The entire camera path and final framing |
| Fade from black, dissolve | Distinguish a transition from the first usable content image; when the model needs an identifiable reference, do not use an all-black image as a stable identity reference | Where the confirmed transition occurs; ask how to handle it when capabilities conflict |
| Fixed end frame | Use the confirmed end state of that unit and keep identity/space consistent with the first frame | What actually changes between first and last frame |

Only when the storyboard really describes "the sword is already raised above the head and then comes down" may the first frame take the raised-sword state; do not invent a wrong grip, blade direction or attack target from the phrase "swings the sword". Conversion is not about pushing every verb back to before it starts.

### Field mapping

| Storyboard information | Where it lands in the image prompt |
|---|---|
| Scene, subject, objects and picture description | Main picture paragraph / scene_and_framing + subject_and_action, kept item by item |
| Shot size, angle | State composition, crop range and viewing direction explicitly; for vocabulary see [Shot craft](shotCraft.md) |
| Action, pose, facing, space | Keep the state of that moment according to the first frame, and write who is on the left/right, who they look at and what they hold |
| Emotion | The confirmed expression, eye line, muscles or posture; do not substitute another emotion |
| Adopted scene lighting and style | Inherit from the real references; do not invent a conflicting text description |
| Camera movement, dialogue, sound effects | Stay in this episode's video description; do not write them as on-image subtitles, motion collage or sound words |
| Asset sources | Real media inputs correspond to their uses; canvas text records the source node/version and the node referencing it in this episode |

The old general techniques demanded three sections, "picture → light and shadow → style", while the final panel document excludes separate light-and-shadow design. Here the picture-first approach and short style constraints are kept, and light and shadow are by default carried by the adopted scene image; add them only when the user or the confirmed storyboard explicitly needs text constraints that agree with the references, and never fill in the old template's light-and-shadow field from nothing.

## Position and identity

Read this scene's baseline and change points from the confirmed storyboard, and inherit left/right, front/back, facing and prop ownership. When direction is unclear, you may propose a plan relative to the interaction partner, but never decide independently and randomly in each image; first confirm with the storyboard any missing item that affects continuity.

For a dialogue between two characters you can write "{{ref 1}} is front left, three-quarter front facing right toward {{ref 2}}; {{ref 2}} is back right, facing left"; you cannot write only "two people talking" and let the model swap identities. An over-the-shoulder shot must state whose shoulder and back are in the foreground and who is at the focus point. A character may turn only at a change point the storyboard already has, and the new state carries on afterwards.

Keep a separate source and stable identifying features for each character; avoid identical clones, but do not delete similar characters the plot clearly needs. A figure in a mirror or on water still belongs to the original character; follow [Space and continuity](shotCraft.md#space-and-continuity), do not add a real person because of "mirror image", and do not mechanically flip every reflection.

## Seedream Chinese reference template

Fill in one version for the current shot only; every number, subject and content item must be replaced with verified input. What follows is the prompt body template, not API parameters:

~~~text
{{ref 1}} 为角色A参考，{{ref 2}} 为角色B参考，{{ref 3}} 为本场景参考。

【画面】在 {{ref 3}} 的已确认空间内，[起始景别及角度]。
{{ref 1}} 位于[明确位置]，面朝[方向/对象]，[该瞬间动作与表情]；
{{ref 2}} 位于[明确位置]，[状态与互动关系]。
[分镜中其他关键物件、空间层次和可见信息，不删不添]。

【风格与一致性】[当前确认风格的必要短锚点]。
保持各参考角色的面部、发型、服饰与既定状态；沿用场景参考的空间和既定光照。
主体清晰，[符合当前画风的线条/材质质量要求]；无额外画外字幕、水印或界面覆盖文字。
~~~

Subjects in the body correspond explicitly to the real reference markers and names; you cannot list the references at the start and then write a vague "he/she" in the body. Do not append an English paraphrase that would produce a different picture. The old template has no separate negative section; if the current node exposes only a single prompt string, put the necessary exclusions in the body and do not invent a negativePrompt parameter.

## Nanobanana/Gemini structured reference template

This is structured text passed to the prompt; the JSON fields are a way to organise the writing and do not mean the current model API actually has these parameters. Reference images still need real connections; you cannot just write a URL into the JSON.

~~~json
{
  "role": "Create the confirmed storyboard frame while preserving the identities and spatial continuity of the supplied references.",
  "character_reference": [
    {
      "image": 1,
      "ref": "{{ref 1}}",
      "description": "Two or three verified identity and wardrobe features of character A."
    }
  ],
  "continuity_rules": [
    "Preserve the confirmed face, hairstyle, wardrobe and prop ownership.",
    "Keep the adopted environment and its established lighting.",
    "Change only the framing, pose and expression specified by this shot.",
    "Do not introduce additional characters."
  ],
  "shot": {
    "scene_and_framing": "Verified scene reference, starting shot size, camera angle and visible spatial layers.",
    "subject_and_action": "Every confirmed visible subject and object; exact starting or static state, screen position, facing direction, eye line and expression.",
    "style": "Only the approved style anchors and appropriate image quality description."
  },
  "negative": "Unrequested subtitles, watermark, UI overlays, identity drift, extra characters, incorrect prop ownership."
}
~~~

There can be several character references, and the numbering keeps the real full input sequence; you cannot renumber the third global input as "character 1". Scene/prop references point explicitly to the real number in shot and do not pose as characters. When a confirmed text constraint on lighting is genuinely needed you may add a lighting field; without that need, do not design one just to fill the old template. negative is only an exclusion item within the prompt text; whether the node supports a separate negative parameter still follows the node schema.

## Single-frame conversion example

The confirmed storyboard reads: "Station hall exit, sign on the right; character A, carrying a bag, stops and looks up, clutching a ticket, front left, three-quarter front facing right; fixed wide shot; nervous but already decided." The real inputs are four references: the character, the bag, the ticket and the station hall.

You may write:

~~~text
{{ref 1}} 为角色A，{{ref 2}} 为背包，{{ref 3}} 为车票，{{ref 4}} 为站厅。
【画面】{{ref 4}} 出口的全景构图，右侧保留确认的指示牌。{{ref 1}} 在左前位置停步，身体3/4正面朝右，仰望右侧指示牌，背着 {{ref 2}}，手中攥着 {{ref 3}}；眼神紧张但稳定。保留站厅前后空间关系。
【风格与一致性】沿用已确认风格及参考形象、场景状态；主体清晰，无额外字幕、水印和界面覆盖。
~~~

Do not change "stops and looks up" into "is about to raise his head", do not omit the ticket, do not add flower petals to make the picture prettier, and do not state unconfirmed crowds or lamp colours as fact. Dialogue and station ambience belong in the video description and do not appear in the single-frame prompt.

## Quality and fidelity checks

- Trace back to the storyboard item by item: are the subject/key objects complete, is the scene the same location, is the starting shot size/angle correct, do the action semantics and emotion match, does facing follow the baseline.
- Style and image-quality words are auxiliary; avoid piling up words that cover the subject. The old techniques list film grain, soft focus and out-of-focus as quality risks; when the user has confirmed film grain, aerial perspective or stylistic softening, keep the intent and state that the subject/key details must stay clear; do not judge the style itself as an error.
- Depth of field can be written as background bokeh, subject in sharp focus; do not let background blur spread into whole-image defocus; fog, smoke and distorted reflections appear only when the storyboard genuinely needs them.
- By default exclude off-frame subtitles, watermarks and UI; if a plaque, letter, message screen or prop text inside the story world is confirmed information, keep its original text and the way it exists, and do not remove it together with "no text". When text generation is unreliable, record what the user must check.
- Process shots one by one in batches within the same scene, without skipping or merging; keep identity/scene anchors consistent while expression, action and composition vary per shot; when the model/mode changes, check whether the original confirmation still covers it.

## Writing to this episode's canvas

For every unit that actually needs an image, keep: storyboard source and version, the reason for the first/last frame choice, starting shot size and state, current template/model, the complete execution prompt, and the real reference mapping. Write prompts through node functions and structured notes into existing text nodes of this episode; node fields follow the schema.

Record item-by-item results and unresolved items in the "image conversion check" (图像转换检查), and read back the generation node's prompt and references. After successful generation, actually look at the image and confirm identity, hands, contact relationships, position and facing, and key text; prompt checks cannot replace image acceptance. Without image-viewing capability, keep the state as pending the user's preview.

Based on production_skills/storyboard_prompt_techniques.md and production_execution_storyboard_panel.md from v1.1.8 (cd3e7c4). Correct shot-size terms and reflection relationships against the actual composition; migrate old model templates, old reference tokens and light-and-shadow field conflicts within the boundaries above.
