# Curated Studio Art Assets

This directory holds Openflow's paired Light and Dark architectural still-life artwork embedded into the UI binary via `crates/ui/src/assets.rs`.

## Provenance and License

All artwork files in this directory are original project-generated editorial illustrations created specifically for Openflow and are distributed under the repository's root `LICENSE` (Apache-2.0).

## Asset Inventory and Layout Contract

Every scene must provide both `-light.jpg` and `-dark.jpg` variants, encoded as optimized progressive JPEGs pre-sized to 2× target display slots:

| Prefix | Variants | Resolution | Aspect | Usage |
| --- | --- | --- | --- | --- |
| `welcome` | `light`, `dark` | 1200 × 900 | 4:3 | Welcome split right panel and compact full-bleed backdrop (calm left negative space) |
| `cover-0` .. `cover-3` | `light`, `dark` | 960 × 720 | 4:3 | Project card `CoverArt` placeholders (calm bottom-left monogram and top-right status badge zones) |
| `empty-projects` | `light`, `dark` | 720 × 540 | 4:3 | Projects page `EmptyState` (240 × 180 gallery frame) and Welcome Step 3 banner |
| `empty-assets` | `light`, `dark` | 720 × 540 | 4:3 | Asset Library page `EmptyState` (240 × 180 gallery frame) |
| `empty-canvas` | `light`, `dark` | 720 × 540 | 4:3 | Canvas `EmptyState` and no-canvas state (240 × 180 gallery frame) |
| `empty-agent` | `light`, `dark` | 800 × 450 | 16:9 | AI sidebar empty conversation header banner and Welcome Step 2 banner |

## Budget Invariant

The combined size of all embedded files in `ART_ASSETS` must stay at or below 1 MiB (1,048,576 bytes), enforced by `curated_art_assets_stay_within_budget` in `crates/ui/src/assets.rs`.
