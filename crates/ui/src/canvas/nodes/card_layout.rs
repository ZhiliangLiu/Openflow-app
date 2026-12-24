use node_graph::DetailLevel;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CardTier {
    #[default]
    Glyph,
    Minimal,
    Compact,
    Full,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CardMetrics {
    pub title_line: f32,
    pub caption_line: f32,
    pub reference_line: f32,
    pub caption_em: f32,
    pub em: f32,
    pub glyph: f32,
    pub gap: f32,
    pub scale: f32,
}

impl CardMetrics {
    pub fn scaled(self, scale: f32) -> Self {
        CardMetrics {
            title_line: self.title_line * scale,
            caption_line: self.caption_line * scale,
            reference_line: self.reference_line,
            caption_em: self.caption_em * scale,
            em: self.em * scale,
            glyph: self.glyph * scale,
            gap: self.gap * scale,
            scale,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardContent {
    pub thumbnail: bool,
    pub image: bool,
    pub meta: bool,
    pub status: bool,
    pub thumbnail_aspect: Option<f32>,
    pub compact_strip: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardRowKind {
    Title,
    Thumbnail,
    Meta,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardRow {
    pub kind: CardRowKind,
    pub height: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardPlan {
    pub tier: CardTier,
    pub title_lines: usize,
    pub rows: Vec<CardRow>,
    pub title_overlay: bool,
    pub thumbnail_aspect: f32,
    pub simplified: bool,
    pub reserved_height: Option<f32>,
}

impl CardPlan {
    pub fn shows_thumbnail(&self) -> bool {
        self.rows
            .iter()
            .any(|row| row.kind == CardRowKind::Thumbnail)
    }

    pub fn required_height(&self, metrics: &CardMetrics) -> f32 {
        let content: f32 = self
            .rows
            .iter()
            .map(|row| row.height)
            .chain(self.reserved_height)
            .sum();
        let stacked = self.rows.len() + usize::from(self.reserved_height.is_some());
        content + metrics.gap * stacked.saturating_sub(1) as f32
    }

    #[cfg(test)]
    pub fn row_offsets(&self, metrics: &CardMetrics) -> Vec<(CardRowKind, f32, f32)> {
        let mut offsets = Vec::with_capacity(self.rows.len());
        let mut top = 0.0;
        for (index, row) in self.rows.iter().enumerate() {
            if index > 0 {
                top += metrics.gap;
            }
            offsets.push((row.kind, top, top + row.height));
            top += row.height;
        }
        offsets
    }
}

const FULL_MIN_LINE_RATIO: f32 = 0.72;
const COMPACT_MIN_LINE_RATIO: f32 = 0.45;
const MINIMAL_MIN_LINE_RATIO: f32 = 0.30;
const FULL_MIN_GLYPHS: f32 = 18.0;
const COMPACT_MIN_GLYPHS: f32 = 9.0;
const MINIMAL_MIN_GLYPHS: f32 = 4.0;
const TIER_HYSTERESIS_PX: f32 = 4.0;
const TIER_HYSTERESIS_LINE_PX: f32 = 1.5;
const THUMBNAIL_ASPECT: f32 = 16. / 9.;
const MIN_THUMBNAIL_ASPECT: f32 = 3. / 4.;
const MAX_THUMBNAIL_ASPECT: f32 = 16. / 9.;
const MAX_COMPACT_STRIP_ASPECT: f32 = 4.0;
pub const AUDIO_MEDIA_ASPECT: f32 = 3.2;
const TITLE_MAX_LINES: usize = 2;

pub fn detail_level(zoom: f32, text_scale: f32) -> DetailLevel {
    if zoom * text_scale < FULL_MIN_LINE_RATIO {
        DetailLevel::Simplified
    } else {
        DetailLevel::Full
    }
}

pub fn select_tier(width: f32, metrics: &CardMetrics, previous: Option<CardTier>) -> CardTier {
    let strict = strict_tier(width, metrics);
    let Some(previous) = previous else {
        return strict;
    };
    if previous == strict {
        return strict;
    }
    if previous > strict {
        if qualifies(
            previous,
            width + TIER_HYSTERESIS_PX,
            metrics.caption_line + TIER_HYSTERESIS_LINE_PX,
            metrics,
        ) {
            previous
        } else {
            strict
        }
    } else if qualifies(
        strict,
        width - TIER_HYSTERESIS_PX,
        metrics.caption_line - TIER_HYSTERESIS_LINE_PX,
        metrics,
    ) {
        strict
    } else {
        previous
    }
}

pub fn select_tier_for_motion(
    width: f32,
    metrics: &CardMetrics,
    previous: Option<CardTier>,
    in_motion: bool,
) -> CardTier {
    match previous {
        Some(previous) if in_motion && width.is_finite() && width > 0.0 => previous,
        previous => select_tier(width, metrics, previous),
    }
}

fn strict_tier(width: f32, metrics: &CardMetrics) -> CardTier {
    if !width.is_finite() || width <= 0.0 {
        return CardTier::Glyph;
    }
    for tier in [CardTier::Full, CardTier::Compact, CardTier::Minimal] {
        if qualifies(tier, width, metrics.caption_line, metrics) {
            return tier;
        }
    }
    CardTier::Glyph
}

fn qualifies(tier: CardTier, width: f32, line: f32, metrics: &CardMetrics) -> bool {
    let (minimum_ratio, minimum_glyphs) = match tier {
        CardTier::Full => (FULL_MIN_LINE_RATIO, FULL_MIN_GLYPHS),
        CardTier::Compact => (COMPACT_MIN_LINE_RATIO, COMPACT_MIN_GLYPHS),
        CardTier::Minimal => (MINIMAL_MIN_LINE_RATIO, MINIMAL_MIN_GLYPHS),
        CardTier::Glyph => return true,
    };
    line >= minimum_ratio * metrics.reference_line && width >= minimum_glyphs * metrics.glyph
}

pub fn plan_card(
    tier: CardTier,
    title_lines: usize,
    content: &CardContent,
    width: f32,
    height_limit: Option<f32>,
    metrics: &CardMetrics,
) -> CardPlan {
    let title_lines = title_lines.clamp(1, TITLE_MAX_LINES);
    let title_height = title_lines as f32 * metrics.title_line;
    let (max_aspect, default_aspect) = if content.compact_strip {
        (MAX_COMPACT_STRIP_ASPECT, AUDIO_MEDIA_ASPECT)
    } else {
        (MAX_THUMBNAIL_ASPECT, THUMBNAIL_ASPECT)
    };
    let thumbnail_aspect = content
        .thumbnail_aspect
        .filter(|aspect| aspect.is_finite() && *aspect > 0.0)
        .map(|aspect| aspect.clamp(MIN_THUMBNAIL_ASPECT, max_aspect))
        .unwrap_or(default_aspect);
    let thumbnail_height = width.max(0.0) / thumbnail_aspect;
    let mut rows = Vec::new();
    match tier {
        CardTier::Full => {
            rows.push(CardRow {
                kind: CardRowKind::Title,
                height: title_height,
            });
            if content.thumbnail {
                rows.push(CardRow {
                    kind: CardRowKind::Thumbnail,
                    height: thumbnail_height,
                });
            }
            if content.meta || content.status {
                rows.push(CardRow {
                    kind: CardRowKind::Meta,
                    height: metrics.caption_line,
                });
            }
        }
        CardTier::Compact => {
            rows.push(CardRow {
                kind: CardRowKind::Title,
                height: title_height,
            });
            if content.thumbnail {
                rows.push(CardRow {
                    kind: CardRowKind::Thumbnail,
                    height: thumbnail_height,
                });
            }
            if content.status {
                rows.push(CardRow {
                    kind: CardRowKind::Meta,
                    height: metrics.caption_line,
                });
            }
        }
        CardTier::Minimal => {
            if content.image && content.thumbnail {
                rows.push(CardRow {
                    kind: CardRowKind::Thumbnail,
                    height: thumbnail_height,
                });
            } else {
                rows.push(CardRow {
                    kind: CardRowKind::Title,
                    height: title_height,
                });
            }
        }
        CardTier::Glyph => {
            if content.image && content.thumbnail {
                rows.push(CardRow {
                    kind: CardRowKind::Thumbnail,
                    height: thumbnail_height,
                });
            }
        }
    }
    let mut plan = CardPlan {
        tier,
        title_lines,
        rows,
        title_overlay: tier == CardTier::Minimal && content.image && content.thumbnail,
        thumbnail_aspect,
        simplified: false,
        reserved_height: None,
    };
    if let Some(limit) = height_limit.filter(|limit| limit.is_finite() && *limit > 0.0) {
        trim_to_height(&mut plan, limit, metrics);
    }
    plan
}

pub fn plan_card_for_motion(
    tier: CardTier,
    title_lines: usize,
    content: &CardContent,
    width: f32,
    height_limit: Option<f32>,
    metrics: &CardMetrics,
    in_motion: bool,
) -> CardPlan {
    let mut plan = plan_card(tier, title_lines, content, width, height_limit, metrics);
    if in_motion && tier == CardTier::Compact {
        plan.simplified = true;
        plan.reserved_height = plan
            .rows
            .iter()
            .find(|row| row.kind == CardRowKind::Meta)
            .map(|row| row.height);
        plan.rows.retain(|row| row.kind != CardRowKind::Meta);
    }
    plan
}

fn trim_to_height(plan: &mut CardPlan, limit: f32, metrics: &CardMetrics) {
    for kind in [CardRowKind::Meta, CardRowKind::Thumbnail] {
        if plan.required_height(metrics) <= limit {
            return;
        }
        let before = plan.rows.len();
        plan.rows.retain(|row| row.kind != kind);
        let removed = plan.rows.len() != before;
        if kind == CardRowKind::Thumbnail {
            plan.title_overlay = false;
            if removed
                && plan.tier == CardTier::Minimal
                && !plan.rows.iter().any(|row| row.kind == CardRowKind::Title)
            {
                plan.rows.push(CardRow {
                    kind: CardRowKind::Title,
                    height: plan.title_lines as f32 * metrics.title_line,
                });
            }
        }
    }
    if plan.required_height(metrics) > limit && plan.title_lines > 1 {
        plan.title_lines = 1;
        if let Some(title) = plan
            .rows
            .iter_mut()
            .find(|row| row.kind == CardRowKind::Title)
        {
            title.height = metrics.title_line;
        }
    }
}

#[cfg(test)]
mod tests {
    use node_graph::DetailLevel;

    use super::{
        CardContent, CardMetrics, CardRowKind, CardTier, detail_level, plan_card,
        plan_card_for_motion, select_tier, select_tier_for_motion,
    };

    fn metrics() -> CardMetrics {
        CardMetrics {
            title_line: 20.0,
            caption_line: 17.0,
            reference_line: 17.0,
            caption_em: 11.0,
            em: 13.0,
            glyph: 13.0 * 0.55,
            gap: 4.0,
            scale: 1.0,
        }
    }

    fn card() -> CardContent {
        CardContent {
            thumbnail: true,
            image: true,
            meta: true,
            status: true,
            thumbnail_aspect: None,
            compact_strip: false,
        }
    }

    fn tier_at(width: f32, zoom: f32) -> CardTier {
        select_tier(width * zoom, &metrics().scaled(zoom), None)
    }

    #[test]
    fn tiers_follow_on_screen_size_and_text_legibility() {
        for (zoom, expected) in [
            (0.25, CardTier::Glyph),
            (0.4, CardTier::Minimal),
            (0.5, CardTier::Compact),
            (1.0, CardTier::Full),
            (2.0, CardTier::Full),
        ] {
            assert_eq!(tier_at(224.0, zoom), expected, "zoom {zoom}");
        }
    }

    #[test]
    fn semantic_detail_follows_the_full_tier_threshold() {
        assert_eq!(detail_level(0.71, 1.0), DetailLevel::Simplified);
        assert_eq!(detail_level(0.73, 1.0), DetailLevel::Full);
        assert_eq!(detail_level(0.58, 1.25), DetailLevel::Full);
        assert_eq!(detail_level(0.56, 1.25), DetailLevel::Simplified);
    }

    #[test]
    fn narrow_cards_drop_tiers_before_the_font_becomes_unreadable() {
        assert_eq!(tier_at(48.0, 1.0), CardTier::Minimal);
        assert_eq!(tier_at(20.0, 1.0), CardTier::Glyph);
        assert_eq!(tier_at(900.0, 0.25), CardTier::Glyph);
    }

    #[test]
    fn tier_changes_need_a_few_pixels_of_hysteresis() {
        let metrics = metrics();
        let threshold = super::FULL_MIN_GLYPHS * metrics.glyph;
        assert_eq!(select_tier(threshold + 8.0, &metrics, None), CardTier::Full);
        assert_eq!(
            select_tier(threshold - 2.0, &metrics, Some(CardTier::Full)),
            CardTier::Full
        );
        assert_eq!(
            select_tier(threshold - 12.0, &metrics, Some(CardTier::Full)),
            CardTier::Compact
        );
        assert_eq!(
            select_tier(threshold + 2.0, &metrics, Some(CardTier::Compact)),
            CardTier::Compact
        );
        assert_eq!(
            select_tier(threshold + 12.0, &metrics, Some(CardTier::Compact)),
            CardTier::Full
        );
    }

    #[test]
    fn line_height_thresholds_hold_with_enough_width() {
        let metrics = metrics();
        let wide = 4_000.0;
        assert_eq!(
            select_tier(wide, &metrics.scaled(0.29), None),
            CardTier::Glyph
        );
        assert_eq!(
            select_tier(wide, &metrics.scaled(0.31), None),
            CardTier::Minimal
        );
        assert_eq!(
            select_tier(wide, &metrics.scaled(0.46), None),
            CardTier::Compact
        );
        assert_eq!(
            select_tier(wide, &metrics.scaled(0.73), None),
            CardTier::Full
        );
    }

    #[test]
    fn plain_media_thumbnail_aspect_clamps_between_portrait_and_landscape() {
        let metrics = metrics();
        let width = 200.0;
        let mut content = card();
        content.thumbnail = true;
        content.image = true;
        let height_for = |aspect: Option<f32>| {
            let content = CardContent {
                thumbnail_aspect: aspect,
                ..content.clone()
            };
            let plan = plan_card(CardTier::Full, 1, &content, width, None, &metrics);
            plan.rows
                .iter()
                .find(|row| row.kind == CardRowKind::Thumbnail)
                .expect("thumbnail row")
                .height
        };
        assert!((height_for(Some(1.0)) - width).abs() < 0.001);
        assert!((height_for(Some(0.25)) - width / 0.75).abs() < 0.001);
        assert!((height_for(Some(4.0)) - width * 9.0 / 16.0).abs() < 0.001);
        assert!((height_for(None) - width * 9.0 / 16.0).abs() < 0.001);
        assert!((height_for(Some(f32::NAN)) - width * 9.0 / 16.0).abs() < 0.001);
    }

    #[test]
    fn audio_compact_strip_is_shorter_than_landscape_media() {
        let metrics = metrics();
        let width = 200.0;
        let height_for = |aspect: Option<f32>, compact_strip: bool| {
            let mut content = card();
            content.thumbnail = true;
            content.image = true;
            content.thumbnail_aspect = aspect;
            content.compact_strip = compact_strip;
            let plan = plan_card(CardTier::Full, 1, &content, width, None, &metrics);
            (
                plan.thumbnail_aspect,
                plan.rows
                    .iter()
                    .find(|row| row.kind == CardRowKind::Thumbnail)
                    .expect("thumbnail row")
                    .height,
            )
        };
        let (video_aspect, video_height) = height_for(None, false);
        let (audio_aspect, audio_height) =
            height_for(Some(super::AUDIO_MEDIA_ASPECT), true);
        let (audio_default_aspect, audio_default_height) = height_for(None, true);
        assert!((video_aspect - 16.0 / 9.0).abs() < 0.001);
        assert!((audio_aspect - super::AUDIO_MEDIA_ASPECT).abs() < 0.001);
        assert!((audio_default_aspect - super::AUDIO_MEDIA_ASPECT).abs() < 0.001);
        assert!((video_height - width * 9.0 / 16.0).abs() < 0.001);
        assert!((audio_height - width / super::AUDIO_MEDIA_ASPECT).abs() < 0.001);
        assert!((audio_default_height - width / super::AUDIO_MEDIA_ASPECT).abs() < 0.001);
        assert!(audio_height < video_height);
        let (clamped_image, _) = height_for(Some(4.0), false);
        assert!((clamped_image - 16.0 / 9.0).abs() < 0.001);
    }

    #[test]
    fn rows_stack_without_overlap_at_every_zoom() {
        let content = card();
        for zoom in [0.25, 0.4, 0.5, 1.0, 2.0] {
            let metrics = metrics().scaled(zoom);
            let width = 224.0 * zoom;
            let tier = select_tier(width, &metrics, None);
            let plan = plan_card(tier, 2, &content, width, None, &metrics);
            let offsets = plan.row_offsets(&metrics);
            for pair in offsets.windows(2) {
                assert!(
                    pair[0].2 <= pair[1].1,
                    "{tier:?} rows overlap at {zoom}: {offsets:?}"
                );
            }
        }
    }

    #[test]
    fn content_priority_drops_rows_before_the_title() {
        let metrics = metrics();
        let content = card();
        let full = plan_card(CardTier::Full, 2, &content, 224.0, None, &metrics);
        assert_eq!(
            full.rows.iter().map(|row| row.kind).collect::<Vec<_>>(),
            vec![
                CardRowKind::Title,
                CardRowKind::Thumbnail,
                CardRowKind::Meta,
            ]
        );
        let meta_trimmed = plan_card(
            CardTier::Full,
            2,
            &content,
            224.0,
            Some(metrics.title_line * 2.0 + metrics.gap + 224.0 * 9.0 / 16.0),
            &metrics,
        );
        assert!(
            !meta_trimmed
                .rows
                .iter()
                .any(|row| row.kind == CardRowKind::Meta)
        );
        assert!(
            meta_trimmed
                .rows
                .iter()
                .any(|row| row.kind == CardRowKind::Thumbnail)
        );
        let title_only = plan_card(
            CardTier::Full,
            2,
            &content,
            224.0,
            Some(metrics.title_line * 2.0),
            &metrics,
        );
        assert_eq!(
            title_only
                .rows
                .iter()
                .map(|row| row.kind)
                .collect::<Vec<_>>(),
            vec![CardRowKind::Title]
        );
        let one_line = plan_card(
            CardTier::Full,
            2,
            &content,
            224.0,
            Some(metrics.title_line),
            &metrics,
        );
        assert_eq!(one_line.title_lines, 1);
        assert_eq!(one_line.rows[0].height, metrics.title_line);
    }

    #[test]
    fn compact_keeps_the_thumbnail_and_status_without_the_id_row() {
        let metrics = metrics();
        let compact = plan_card(CardTier::Compact, 2, &card(), 224.0, None, &metrics);
        assert_eq!(
            compact.rows.iter().map(|row| row.kind).collect::<Vec<_>>(),
            vec![
                CardRowKind::Title,
                CardRowKind::Thumbnail,
                CardRowKind::Meta,
            ]
        );
        let mut quiet = card();
        quiet.status = false;
        let quiet_compact = plan_card(CardTier::Compact, 2, &quiet, 224.0, None, &metrics);
        assert_eq!(
            quiet_compact
                .rows
                .iter()
                .map(|row| row.kind)
                .collect::<Vec<_>>(),
            vec![CardRowKind::Title, CardRowKind::Thumbnail]
        );
        let quiet_full = plan_card(CardTier::Full, 2, &quiet, 224.0, None, &metrics);
        assert_eq!(
            quiet_full
                .rows
                .iter()
                .map(|row| row.kind)
                .collect::<Vec<_>>(),
            vec![
                CardRowKind::Title,
                CardRowKind::Thumbnail,
                CardRowKind::Meta,
            ]
        );
    }

    #[test]
    fn motion_freezes_the_previous_tier_until_the_viewport_settles() {
        let compact = metrics().scaled(0.5);
        let width = 224.0 * 0.5;
        assert_eq!(
            select_tier_for_motion(width, &compact, Some(CardTier::Full), true),
            CardTier::Full
        );
        assert_eq!(
            select_tier_for_motion(width, &compact, Some(CardTier::Full), false),
            CardTier::Compact
        );
        assert_eq!(
            select_tier_for_motion(width, &compact, None, true),
            CardTier::Compact
        );
        for invalid in [0.0, f32::NAN] {
            assert_eq!(
                select_tier_for_motion(invalid, &compact, Some(CardTier::Full), true),
                CardTier::Glyph
            );
        }
    }

    #[test]
    fn compact_motion_drops_the_status_row_without_changing_the_card_height() {
        let metrics = metrics();
        let plan = |tier, content: &CardContent, in_motion| {
            plan_card_for_motion(tier, 2, content, 224.0, None, &metrics, in_motion)
        };
        let settled = plan(CardTier::Compact, &card(), false);
        let moving = plan(CardTier::Compact, &card(), true);
        assert_eq!(
            settled,
            plan_card(CardTier::Compact, 2, &card(), 224.0, None, &metrics)
        );
        assert!(moving.simplified);
        assert_eq!(
            moving.rows.iter().map(|row| row.kind).collect::<Vec<_>>(),
            vec![CardRowKind::Title, CardRowKind::Thumbnail]
        );
        assert_eq!(
            moving.required_height(&metrics),
            settled.required_height(&metrics)
        );
        let mut quiet = card();
        quiet.status = false;
        assert_eq!(plan(CardTier::Compact, &quiet, true).reserved_height, None);
        for tier in [CardTier::Glyph, CardTier::Minimal, CardTier::Full] {
            assert_eq!(plan(tier, &card(), true), plan(tier, &card(), false));
        }
    }

    #[test]
    fn full_combines_type_and_state_in_one_metadata_row() {
        let metrics = metrics();
        let mut content = card();
        content.thumbnail = false;
        content.image = false;
        let full = plan_card(CardTier::Full, 1, &content, 224.0, None, &metrics);
        assert_eq!(
            full.rows.iter().map(|row| row.kind).collect::<Vec<_>>(),
            vec![CardRowKind::Title, CardRowKind::Meta]
        );
        let mut status_only = content;
        status_only.meta = false;
        let compact = plan_card(CardTier::Compact, 1, &status_only, 224.0, None, &metrics);
        assert_eq!(
            compact.rows.iter().map(|row| row.kind).collect::<Vec<_>>(),
            vec![CardRowKind::Title, CardRowKind::Meta]
        );
        status_only.status = false;
        let compact = plan_card(CardTier::Compact, 1, &status_only, 224.0, None, &metrics);
        assert_eq!(
            compact.rows.iter().map(|row| row.kind).collect::<Vec<_>>(),
            vec![CardRowKind::Title]
        );
    }

    #[test]
    fn minimal_paints_an_image_with_a_title_overlay_and_a_plain_title_otherwise() {
        let metrics = metrics();
        let image = plan_card(CardTier::Minimal, 2, &card(), 112.0, None, &metrics);
        assert!(image.title_overlay);
        assert_eq!(
            image.rows.iter().map(|row| row.kind).collect::<Vec<_>>(),
            vec![CardRowKind::Thumbnail]
        );
        let mut plain = card();
        plain.thumbnail = false;
        plain.image = false;
        let text = plan_card(CardTier::Minimal, 2, &plain, 112.0, None, &metrics);
        assert!(!text.title_overlay);
        assert_eq!(
            text.rows.iter().map(|row| row.kind).collect::<Vec<_>>(),
            vec![CardRowKind::Title]
        );
        let short = plan_card(
            CardTier::Minimal,
            2,
            &card(),
            112.0,
            Some(metrics.title_line),
            &metrics,
        );
        assert!(!short.title_overlay);
        assert_eq!(short.title_lines, 1);
        assert_eq!(
            short.rows.iter().map(|row| row.kind).collect::<Vec<_>>(),
            vec![CardRowKind::Title]
        );
    }

    #[test]
    fn glyph_paints_no_text_rows() {
        let metrics = metrics().scaled(0.25);
        let plan = plan_card(CardTier::Glyph, 2, &card(), 56.0, None, &metrics);
        assert!(
            plan.rows
                .iter()
                .all(|row| row.kind == CardRowKind::Thumbnail)
        );
        let mut plain = card();
        plain.thumbnail = false;
        let plan = plan_card(CardTier::Glyph, 2, &plain, 56.0, None, &metrics);
        assert!(plan.rows.is_empty());
    }

    #[test]
    fn minimal_without_thumbnail_does_not_duplicate_title_row_when_trimmed() {
        let metrics = metrics().scaled(0.5);
        let mut plain = card();
        plain.thumbnail = false;
        plain.image = false;
        let plan = plan_card(
            CardTier::Minimal,
            2,
            &plain,
            112.0,
            Some(metrics.title_line),
            &metrics,
        );
        assert_eq!(plan.title_lines, 1);
        assert_eq!(
            plan.rows.iter().map(|row| row.kind).collect::<Vec<_>>(),
            vec![CardRowKind::Title]
        );
        assert!(plan.required_height(&metrics) <= metrics.title_line + 0.01);
    }
}
