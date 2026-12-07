use crate::ResolvedMode;

#[derive(Clone, Debug, PartialEq)]
pub struct ContrastFailure {
    pub mode: ResolvedMode,
    pub foreground: &'static str,
    pub background: &'static str,
    pub ratio: f32,
    pub minimum: f32,
}

pub(crate) struct ContrastRule {
    pub(crate) foregrounds: &'static [&'static str],
    pub(crate) backgrounds: &'static [&'static str],
    pub(crate) minimum: f32,
}

const PANEL: &str = "surface/panel";
const CANVAS: &str = "surface/canvas";
const NODE: &str = "surface/node";
const RAISED: &str = "surface/raised";
const SUNKEN: &str = "surface/sunken";

pub(crate) const CONTRAST_RULES: [ContrastRule; 5] = [
    ContrastRule {
        foregrounds: &[
            "text/primary",
            "text/secondary",
            "text/muted",
            "accent/text",
            "status/success",
            "status/warning",
            "status/danger",
            "status/info",
        ],
        backgrounds: &[PANEL, CANVAS, NODE, RAISED, SUNKEN],
        minimum: 4.5,
    },
    ContrastRule {
        foregrounds: &["text/on_accent"],
        backgrounds: &["accent/default", "accent/hover"],
        minimum: 4.5,
    },
    ContrastRule {
        foregrounds: &["canvas/edge", "canvas/edge_active"],
        backgrounds: &[CANVAS],
        minimum: 3.,
    },
    ContrastRule {
        foregrounds: &["canvas/port"],
        backgrounds: &[NODE],
        minimum: 3.,
    },
    ContrastRule {
        foregrounds: &["border/focus"],
        backgrounds: &[PANEL, SUNKEN],
        minimum: 3.,
    },
];

pub(crate) fn contrast_failures(
    tokens: &crate::ColorTokens,
    mode: ResolvedMode,
) -> Vec<ContrastFailure> {
    let mut failures = Vec::new();
    for rule in &CONTRAST_RULES {
        for foreground in rule.foregrounds.iter().copied() {
            for background in rule.backgrounds.iter().copied() {
                let (Some(foreground_color), Some(background_color)) =
                    (tokens.token(foreground), tokens.token(background))
                else {
                    continue;
                };
                let ratio = crate::color::contrast_ratio(foreground_color, background_color);
                if ratio < rule.minimum {
                    failures.push(ContrastFailure {
                        mode,
                        foreground,
                        background,
                        ratio,
                        minimum: rule.minimum,
                    });
                }
            }
        }
    }
    failures
}

#[cfg(test)]
mod tests {
    use super::CONTRAST_RULES;
    use super::contrast_failures;
    use crate::ColorTokens;
    use crate::ResolvedMode;
    use crate::color::contrast_ratio;
    use crate::palette::COLOR_TOKEN_NAMES;
    use crate::palette::builtin_palettes;

    fn ratio(tokens: &ColorTokens, foreground: &str, background: &str) -> f32 {
        contrast_ratio(
            tokens.token(foreground).unwrap(),
            tokens.token(background).unwrap(),
        )
    }

    fn rounded(value: f32) -> f32 {
        (value * 100.).round() / 100.
    }

    #[test]
    fn rule_names_exist_in_token_table() {
        for rule in &CONTRAST_RULES {
            for name in rule.foregrounds.iter().chain(rule.backgrounds) {
                assert!(COLOR_TOKEN_NAMES.contains(name), "{name}");
            }
        }
    }

    #[test]
    fn builtin_palettes_pass_contrast_rules() {
        for palette in builtin_palettes() {
            for (mode, tokens) in [
                (ResolvedMode::Light, &palette.light),
                (ResolvedMode::Dark, &palette.dark),
            ] {
                assert_eq!(contrast_failures(tokens, mode), Vec::new());
            }
        }
    }

    #[test]
    fn builtin_key_ratios_match_spec() {
        let surfaces = [
            "surface/panel",
            "surface/canvas",
            "surface/node",
            "surface/raised",
            "surface/sunken",
        ];
        let expected = [
            [17.40, 4.80, 5.17, 3.11],
            [14.24, 4.68, 4.57, 3.55],
            [14.27, 4.70, 4.99, 3.28],
            [12.71, 4.60, 6.57, 3.31],
            [17.06, 4.62, 5.77, 3.01],
            [14.40, 5.05, 5.28, 3.04],
        ];
        let mut index = 0;
        for palette in builtin_palettes() {
            for tokens in [&palette.light, &palette.dark] {
                let muted = surfaces
                    .iter()
                    .map(|surface| ratio(tokens, "text/muted", surface))
                    .fold(f32::INFINITY, f32::min);
                let actual = [
                    ratio(tokens, "text/primary", "surface/panel"),
                    muted,
                    ratio(tokens, "text/on_accent", "accent/default"),
                    ratio(tokens, "canvas/edge", "surface/canvas"),
                ];
                let expected = expected[index];
                for (actual, expected) in actual.iter().zip(expected) {
                    assert_eq!(rounded(*actual), expected);
                }
                index += 1;
            }
        }
    }

    #[test]
    fn failures_list_every_failing_pair() {
        let palette = builtin_palettes()
            .into_iter()
            .find(|palette| palette.id.0 == "graphite")
            .unwrap();
        let mut tokens = palette.light.clone();
        tokens.text.muted = crate::color::parse_hex_color("#ffffff").unwrap().into();
        let failures = contrast_failures(&tokens, ResolvedMode::Light);
        assert_eq!(failures.len(), 5);
        for (failure, background) in failures.iter().zip([
            "surface/panel",
            "surface/canvas",
            "surface/node",
            "surface/raised",
            "surface/sunken",
        ]) {
            assert_eq!(failure.foreground, "text/muted");
            assert_eq!(failure.background, background);
            assert_eq!(failure.minimum, 4.5);
            assert_eq!(failure.mode, ResolvedMode::Light);
        }

        let mut tokens = palette.light.clone();
        tokens.text.primary = crate::color::parse_hex_color("#1a1a1a40").unwrap().into();
        let failures = contrast_failures(&tokens, ResolvedMode::Light);
        assert!(
            failures
                .iter()
                .any(|failure| failure.foreground == "text/primary")
        );
    }
}
