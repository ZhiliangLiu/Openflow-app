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
    pub em: f32,
    pub glyph: f32,
    pub gap: f32,
    pub icon: f32,
    pub tag_height: f32,
    pub tag_em: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardContent {
    pub thumbnail: bool,
    pub image: bool,
    pub address: bool,
    pub status: bool,
    pub tag_widths: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardRowKind {
    Title,
    Thumbnail,
    Address,
    Status,
    Tags,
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
    pub tags_shown: usize,
    pub tags_more: usize,
    pub title_overlay: bool,
}

impl CardPlan {
    pub fn shows_thumbnail(&self) -> bool {
        self.rows
            .iter()
            .any(|row| row.kind == CardRowKind::Thumbnail)
    }

    pub fn required_height(&self, metrics: &CardMetrics) -> f32 {
        let content: f32 = self.rows.iter().map(|row| row.height).sum();
        let gaps = metrics.gap * self.rows.len().saturating_sub(1) as f32;
        content + gaps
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
    let (line_ratio, glyphs) = match tier {
        CardTier::Full => (FULL_MIN_LINE_RATIO, FULL_MIN_GLYPHS),
        CardTier::Compact => (COMPACT_MIN_LINE_RATIO, COMPACT_MIN_GLYPHS),
        CardTier::Minimal => (MINIMAL_MIN_LINE_RATIO, MINIMAL_MIN_GLYPHS),
        CardTier::Glyph => return true,
    };
    width >= glyphs * metrics.glyph && line >= line_ratio * metrics.reference_line
}

pub fn plan_card(
    tier: CardTier,
    title_lines: usize,
    content: &CardContent,
    width: f32,
    height_limit: Option<f32>,
    metrics: &CardMetrics,
) -> CardPlan {
    let title_lines = title_lines.clamp(1, 2);
    let title_height = title_lines as f32 * metrics.title_line;
    let thumbnail_height = width.max(0.0) / THUMBNAIL_ASPECT;
    let (tags_visible, tags_more) = match tier {
        CardTier::Full => (content.tag_widths.len(), 0),
        CardTier::Compact => {
            let visible = content.tag_widths.len().min(1);
            (visible, content.tag_widths.len().saturating_sub(visible))
        }
        CardTier::Minimal | CardTier::Glyph => (0, 0),
    };
    let tag_rows = tag_rows(&content.tag_widths, tags_visible, width, metrics);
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
            if content.address {
                rows.push(CardRow {
                    kind: CardRowKind::Address,
                    height: metrics.caption_line,
                });
            }
            if content.status {
                rows.push(CardRow {
                    kind: CardRowKind::Status,
                    height: metrics.caption_line,
                });
            }
            if tags_visible > 0 {
                rows.push(CardRow {
                    kind: CardRowKind::Tags,
                    height: tag_rows as f32 * metrics.tag_height,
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
                    kind: CardRowKind::Status,
                    height: metrics.caption_line,
                });
            }
            if tags_visible > 0 {
                rows.push(CardRow {
                    kind: CardRowKind::Tags,
                    height: tag_rows as f32 * metrics.tag_height,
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
            if content.thumbnail {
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
        tags_shown: tags_visible,
        tags_more,
        title_overlay: tier == CardTier::Minimal && content.image && content.thumbnail,
    };
    if let Some(limit) = height_limit.filter(|limit| limit.is_finite() && *limit > 0.0) {
        trim_to_height(&mut plan, limit, metrics);
    }
    plan
}

fn trim_to_height(plan: &mut CardPlan, limit: f32, metrics: &CardMetrics) {
    for kind in [
        CardRowKind::Address,
        CardRowKind::Tags,
        CardRowKind::Status,
        CardRowKind::Thumbnail,
    ] {
        if plan.required_height(metrics) <= limit {
            return;
        }
        plan.rows.retain(|row| row.kind != kind);
        if kind == CardRowKind::Tags {
            plan.tags_shown = 0;
            plan.tags_more = 0;
        }
    }
}

fn tag_rows(widths: &[f32], visible: usize, width: f32, metrics: &CardMetrics) -> usize {
    if visible == 0 {
        return 0;
    }
    let mut rows = 1;
    let mut used = 0.0;
    for tag_width in widths.iter().take(visible) {
        let needed = if used == 0.0 {
            *tag_width
        } else {
            *tag_width + metrics.gap
        };
        if used + needed > width && used > 0.0 {
            rows += 1;
            used = *tag_width;
        } else {
            used += needed;
        }
    }
    rows
}

pub fn text_width(text: &str, em: f32) -> f32 {
    text.chars()
        .map(
            |character| {
                if character.is_ascii() { em * 0.55 } else { em }
            },
        )
        .sum()
}

#[cfg(test)]
mod tests {
    use super::{
        CardContent, CardMetrics, CardRowKind, CardTier, plan_card, select_tier, text_width,
    };

    fn metrics(scale: f32) -> CardMetrics {
        CardMetrics {
            title_line: 20.0 * scale,
            caption_line: 17.0 * scale,
            reference_line: 17.0,
            em: 13.0 * scale,
            glyph: 13.0 * scale * 0.55,
            gap: 4.0 * scale,
            icon: 14.0 * scale,
            tag_height: 14.0 * scale,
            tag_em: 8.75 * scale,
        }
    }

    fn card(tag_count: usize) -> CardContent {
        CardContent {
            thumbnail: true,
            image: true,
            address: true,
            status: true,
            tag_widths: (0..tag_count).map(|_| 44.0).collect(),
        }
    }

    #[test]
    fn tiers_follow_on_screen_size_and_text_legibility() {
        for (zoom, expected) in [
            (0.25, CardTier::Glyph),
            (0.5, CardTier::Compact),
            (1.0, CardTier::Full),
            (2.0, CardTier::Full),
        ] {
            let metrics = metrics(zoom);
            let width = 224.0 * zoom;
            assert_eq!(select_tier(width, &metrics, None), expected, "zoom {zoom}");
        }
    }

    #[test]
    fn tier_changes_need_a_few_pixels_of_hysteresis() {
        let full = metrics(1.0);
        let threshold = 18.0 * full.glyph;
        assert_eq!(select_tier(threshold + 8.0, &full, None), CardTier::Full);
        assert_eq!(
            select_tier(threshold - 2.0, &full, Some(CardTier::Full)),
            CardTier::Full
        );
        assert_eq!(
            select_tier(threshold - 12.0, &full, Some(CardTier::Full)),
            CardTier::Compact
        );
        assert_eq!(
            select_tier(threshold + 2.0, &full, Some(CardTier::Compact)),
            CardTier::Compact
        );
        assert_eq!(
            select_tier(threshold + 12.0, &full, Some(CardTier::Compact)),
            CardTier::Full
        );
    }

    #[test]
    fn rows_stack_without_overlap_in_every_tier() {
        let metrics = metrics(1.0);
        let content = card(3);
        for (tier, zoom) in [
            (CardTier::Full, 1.0),
            (CardTier::Compact, 0.5),
            (CardTier::Minimal, 0.25),
            (CardTier::Glyph, 0.2),
        ] {
            let metrics = metrics(zoom);
            let width = 224.0 * zoom;
            let plan = plan_card(tier, 2, &content, width, None, &metrics);
            let offsets = plan.row_offsets(&metrics);
            for pair in offsets.windows(2) {
                assert!(pair[0].2 <= pair[1].1, "{tier:?} rows overlap");
            }
            assert!(plan.title_lines <= 2);
        }
    }

    #[test]
    fn lower_priority_rows_drop_before_the_title() {
        let metrics = metrics(1.0);
        let content = card(3);
        let full = plan_card(CardTier::Full, 2, &content, 224.0, None, &metrics);
        let title_only = plan_card(
            CardTier::Full,
            2,
            &content,
            224.0,
            Some(metrics.title_line * 2.0),
            &metrics,
        );
        assert!(full.rows.iter().any(|row| row.kind == CardRowKind::Tags));
        assert_eq!(
            title_only
                .rows
                .iter()
                .map(|row| row.kind)
                .collect::<Vec<_>>(),
            vec![CardRowKind::Title]
        );
    }

    #[test]
    fn compact_tags_collapse_to_one_chip_and_a_remainder() {
        let metrics = metrics(1.0);
        let plan = plan_card(CardTier::Compact, 1, &card(3), 224.0, None, &metrics);
        assert_eq!(plan.tags_shown, 1);
        assert_eq!(plan.tags_more, 2);
    }

    #[test]
    fn cjk_glyphs_are_wider_than_latin_glyphs() {
        let latin = text_width("Portrait", 10.0);
        let cjk = text_width("角色面部", 10.0);
        assert!(cjk > latin);
    }
}
