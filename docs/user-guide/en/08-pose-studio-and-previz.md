# Pose Studio and Previz

This chapter covers staging multi-character poses with the embedded **3D Pose Studio** inside the node Inspector, exporting pose and depth control maps to image generation nodes, and understanding the current state of the **Previz** sidebar route.

## 3D Pose Studio

**3D Pose Studio** is embedded directly inside the Inspector for image generation nodes (`Arrange up to four physics mannequins, bind characters, and adopt the pose controls to this image node.`). It lets you block character staging in 3D space with real-time physics and collision resolution, then adopt rendered control maps and a compiled spatial prompt directly onto the node.

> **[Screenshot Placeholder: `pose-studio-inspector`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/pose-studio-inspector.png`
> - **Capture method:** `Live app capture`
> - **What to show:** An image generation node selected on the canvas with the Inspector open and 3D Pose Studio expanded, displaying color-coded physics mannequins with identity badges, Pose Preset selector, channel switcher (Mannequin, Depth, OpenPose), Character-to-Mannequin Mapping list, XPBD solver summary, and the Adopt to Image Node button.
> - **Replace this block with:** `![3D Pose Studio embedded in the node Inspector](../assets/screenshots/en/pose-studio-inspector.png)`

### Opening and Managing Mannequins

1. Select an image generation node on the canvas to open its Inspector.
2. Click **Open Pose Studio** (click **Close Pose Studio** to collapse the section when finished).
3. Use **Add Mannequin** and **Remove Mannequin** to stage between one and four subjects (`{count} of {limit} mannequins`).

Each mannequin receives a distinct color and numbered identity badge (`Badge #1` through `Badge #4`) so multi-character compositions remain unambiguous to both you and the image model:

| Slot | Badge | Color |
| --- | --- | --- |
| 1 | `Badge #1` | **Blue** |
| 2 | `Badge #2` | **Orange** |
| 3 | `Badge #3` | **Green** |
| 4 | `Badge #4` | **Purple** |

Toggle **Identity Badges** to show or hide the numbered badges on the mannequin render.

### Skeleton, Anatomical Limits, and Physics Solver

Each mannequin uses a **21-joint anatomical skeleton** solved with an Extended Position Based Dynamics (**XPBD**) physics engine:

- **Anatomical Limits**: Toggle **Anatomical Limits** to enforce realistic swing-twist joint rotation ranges so limbs cannot bend unnaturally.
- **3D Collision Solver**: Prevents self-intersection within a character, interpenetration between multiple characters, and clipping through the ground plane or prop box colliders. The status footer reports live solver telemetry (`XPBD {iterations} iterations, {self_collisions} self contacts, {cross_collisions} cross-character contacts, {environment_collisions} ground or prop contacts`).
- **Ground and Prop Box Colliders**: Characters automatically respect the floor plane and any placed prop box colliders for seated, leaning, or stepped poses.

### Built-In Pose Presets

Choose a starting block from the **Pose Preset** selector before fine-tuning individual joints:

| Preset | Subjects | Description |
| --- | --- | --- |
| **Single Standing** (`SingleStanding`) | 1 | Neutral upright standing posture |
| **Single Action** (`SingleAction`) | 1 | Dynamic weight-shifted action stance |
| **Single Sitting** (`SingleSitting`) | 1 | Seated posture resting against a prop or surface |
| **Dual Confrontation** (`DualConfrontation`) | 2 | Two mannequins facing each other in tension |
| **Dual Hand Hold** (`DualHandHold`) | 2 | Two mannequins linked with a partner hand contact pin |
| **Dual Shoulder Rest** (`DualShoulderRest`) | 2 | One mannequin resting a hand or arm on a partner's shoulder |
| **Dual Back to Back** (`DualBackToBack`) | 2 | Two mannequins positioned back to back |

### Camera, Joint Picking, Mirroring, and Contact Pins

- **Orbit Camera**: Drag in the 3D viewport to orbit around the scene and frame the exact camera angle for your shot.
- **Gizmo Joint Picking**: Click any of the 21 skeleton joints to select and pose it directly while the XPBD solver maintains natural limb continuity.
- **Pose Mirroring**: Mirror a mannequin's pose symmetrically across its sagittal plane to reverse handedness or flip staging.
- **Contact Pins**: Anchor a selected joint so it stays locked during posing or physics solves. Use **Pin to Ground**, **Pin to Partner**, and **Clear Pin** (the badge shows `{count} pins`). Under the hood, Pose Studio supports four contact pin target modes:

| Contact Pin Mode | Behavior |
| --- | --- |
| `WorldPoint` | Locks the joint to a fixed 3D coordinate in world space. |
| `GroundPlane` | Anchors the joint directly onto the floor plane (such as planted feet or kneeling). |
| `SubjectJoint` | Connects the joint to a specific joint on another mannequin with an optional offset (such as holding hands or resting on a shoulder). |
| `PropSurface` | Anchors the joint to a local offset on a prop box collider surface (such as sitting on a crate or leaning on a table). |

### Character-to-Mannequin Mapping and Reference Sheet

Under **Character-to-Mannequin Mapping**, click **Bind Character** on each mannequin row to link it to a semantic character entity in your project (unbound slots display `Unbound character`). After the first render, Pose Studio computes each mannequin's horizontal screen position (**on the left**, **in the center**, **on the right**) and depth band (**in the foreground**, **in the midground**, **in the background**), displaying a structured mapping row:

```text
#1 Blue mannequin, on the left, in the foreground to @CharacterName
```

Enable **Two-Slot Reference Sheet** to generate a side-by-side reference card pairing your bound character references with the staged mannequin layout.

### Renderer and Output Channels

Pose Studio renders live previews using the **`wgpu` GPU renderer** and automatically falls back to a **CPU software renderer** if a compatible GPU context is unavailable. Switch between three synchronized output channels in the preview toolbar:

| Channel | Output |
| --- | --- |
| **Mannequin** | Shaded, color-coded 3D figures with optional numbered identity badges. |
| **Depth** | Normalized grayscale depth map encoding camera distance for spatial control. |
| **OpenPose** | Color-coded 2D/3D skeleton stick-figure projection for pose-conditioned models. |

### Adopting a Pose to an Image Node

When the staging and camera angle are ready:

1. Verify your **Character-to-Mannequin Mapping** bindings and active output channels.
2. Click **Adopt to Image Node**.
3. Openflow exports the rendered channel PNGs into the project, compiles a spatial prompt describing each mannequin's badge, color, screen position, depth band, and bound entity, and binds the exported maps to the node's `ControlPose` (`control-pose`) and `ControlDepth` (`control-depth`) reference roles.
4. A confirmation banner displays `Pose adopted as {pose}`, and the node is ready to generate.

---

## Previz Route

The **Previz** entry in the main application sidebar opens the standalone scene previsualization screen.

> **[Screenshot Placeholder: `previz-view`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/en/previz-view.png`
> - **Capture method:** `ui_snapshot --routes previz --locale en --modes light --size 1280x800`
> - **What to show:** The Previz sidebar route showing the empty preview canvas (`No preview yet`), the Aspect ratio segmented control, Duration selector, Scene description text field, and the disabled Generate button with its unavailability notice.
> - **Replace this block with:** `![Previz sidebar view in Openflow](../assets/screenshots/en/previz-view.png)`

### Current Status

The Previz view displays the interface layout for upcoming scene previsualization—including the **Aspect ratio** control, **Duration** selector, **Scene description** field (`Example: A wide shot of a train arriving at dusk`), and the preview frame (`No preview yet`)—while scene generation is disabled in this build (`Scene generation is unavailable in this build.`).

For active 3D staging, character blocking, and control-map generation today, use the embedded **3D Pose Studio** inside any image generation node's Inspector.

---

**Navigation:** [Previous: Creative Studio Workflows](07-creative-studio-workflows.md) · [Index](README.md) · [Next: Assets and Media Viewer](09-assets-and-media-viewer.md)
