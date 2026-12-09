use gpui_kit::Hsla;
use gpui_kit::Rgba;

pub(crate) fn composite_over(background: Hsla, foreground: Hsla) -> Hsla {
    let background: Rgba = background.into();
    let foreground: Rgba = foreground.into();
    let background_alpha = background.a * (1. - foreground.a);
    let alpha = foreground.a + background_alpha;
    if alpha == 0. {
        return foreground.into();
    }
    Rgba {
        r: (foreground.r * foreground.a + background.r * background_alpha) / alpha,
        g: (foreground.g * foreground.a + background.g * background_alpha) / alpha,
        b: (foreground.b * foreground.a + background.b * background_alpha) / alpha,
        a: alpha,
    }
    .into()
}

pub(crate) fn parse_hex_color(text: &str) -> Option<Rgba> {
    let digits = text.strip_prefix('#')?;
    if !matches!(digits.len(), 6 | 8) || !digits.chars().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let channel = |index: usize| -> Option<f32> {
        let start = index * 2;
        let value = u8::from_str_radix(digits.get(start..start + 2)?, 16).ok()?;
        Some(f32::from(value) / 255.)
    };
    Some(Rgba {
        r: channel(0)?,
        g: channel(1)?,
        b: channel(2)?,
        a: if digits.len() == 6 { 1. } else { channel(3)? },
    })
}

pub(crate) fn format_hex_rgb(color: Rgba) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        channel_byte(color.r),
        channel_byte(color.g),
        channel_byte(color.b)
    )
}

pub(crate) fn contrast_ratio(foreground: Hsla, background: Hsla) -> f32 {
    let foreground: Rgba = foreground.into();
    let background: Rgba = background.into();
    if background.a < 1. {
        let over_white = composite(background, opaque(1., 1., 1.));
        let over_black = composite(background, opaque(0., 0., 0.));
        let foreground_white = if foreground.a < 1. {
            composite(foreground, over_white)
        } else {
            foreground
        };
        let foreground_black = if foreground.a < 1. {
            composite(foreground, over_black)
        } else {
            foreground
        };
        relative_contrast(foreground_white, over_white)
            .min(relative_contrast(foreground_black, over_black))
    } else {
        let foreground = if foreground.a < 1. {
            composite(foreground, background)
        } else {
            foreground
        };
        relative_contrast(foreground, background)
    }
}

pub(crate) fn mix_srgb(color: Rgba, other: Rgba, weight: f32) -> Rgba {
    Rgba {
        r: color.r * weight + other.r * (1. - weight),
        g: color.g * weight + other.g * (1. - weight),
        b: color.b * weight + other.b * (1. - weight),
        a: color.a * weight + other.a * (1. - weight),
    }
}

pub(crate) fn raise_contrast(
    color: Hsla,
    backgrounds: &[Hsla],
    minimum: f32,
    mode: crate::ResolvedMode,
) -> Hsla {
    if backgrounds
        .iter()
        .all(|background| contrast_ratio(color, *background) >= minimum)
    {
        return color;
    }
    let step = match mode {
        crate::ResolvedMode::Light => -0.01,
        crate::ResolvedMode::Dark => 0.01,
    };
    let mut result = color;
    for _ in 0..100 {
        result.l = (result.l + step).clamp(0., 1.);
        if backgrounds
            .iter()
            .all(|background| contrast_ratio(result, *background) >= minimum)
        {
            return result;
        }
    }
    result
}

pub(crate) mod accent_hex {
    use super::format_hex_rgb;
    use super::parse_hex_color;
    use gpui_kit::Rgba;
    use serde::Deserialize;
    use serde::Deserializer;
    use serde::Serializer;

    pub(crate) fn serialize<S: Serializer>(
        value: &Option<Rgba>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(color) => serializer.serialize_some(&format_hex_rgb(*color)),
            None => serializer.serialize_none(),
        }
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Rgba>, D::Error> {
        let value = Option::<String>::deserialize(deserializer)?;
        Ok(value.and_then(|text| {
            if text.len() == 7 {
                parse_hex_color(&text)
            } else {
                None
            }
        }))
    }
}

#[cfg(test)]
pub(crate) fn hex_string(color: Hsla) -> String {
    let color: Rgba = color.into();
    let alpha = channel_byte(color.a);
    let rgb = format!(
        "#{:02x}{:02x}{:02x}",
        channel_byte(color.r),
        channel_byte(color.g),
        channel_byte(color.b)
    );
    if alpha == 255 {
        rgb
    } else {
        format!("{rgb}{alpha:02x}")
    }
}

fn channel_byte(value: f32) -> u8 {
    (value.clamp(0., 1.) * 255.).round() as u8
}

fn opaque(r: f32, g: f32, b: f32) -> Rgba {
    Rgba { r, g, b, a: 1. }
}

fn composite(foreground: Rgba, background: Rgba) -> Rgba {
    let alpha = foreground.a;
    Rgba {
        r: foreground.r * alpha + background.r * (1. - alpha),
        g: foreground.g * alpha + background.g * (1. - alpha),
        b: foreground.b * alpha + background.b * (1. - alpha),
        a: 1.,
    }
}

fn relative_contrast(foreground: Rgba, background: Rgba) -> f32 {
    let foreground = relative_luminance(foreground);
    let background = relative_luminance(background);
    let (lighter, darker) = if foreground > background {
        (foreground, background)
    } else {
        (background, foreground)
    };
    (lighter + 0.05) / (darker + 0.05)
}

fn relative_luminance(color: Rgba) -> f32 {
    0.2126 * linearize(color.r) + 0.7152 * linearize(color.g) + 0.0722 * linearize(color.b)
}

fn linearize(channel: f32) -> f32 {
    if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::accent_hex;
    use super::contrast_ratio;
    use super::format_hex_rgb;
    use super::hex_string;
    use super::mix_srgb;
    use super::parse_hex_color;
    use super::raise_contrast;
    use crate::ResolvedMode;
    use gpui_kit::Hsla;
    use gpui_kit::Rgba;
    use serde::Deserialize;
    use serde::Serialize;

    #[test]
    fn hex_parser_accepts_only_six_or_eight_digits() {
        for text in ["#409eff", "#409EFF", "#00000080"] {
            assert!(parse_hex_color(text).is_some(), "{text}");
        }
        for text in [
            "409eff", "#fff", "#ffff", " #409eff", "#409eff ", "#40 9eff", "#gggggg", "#409eff0",
            "",
        ] {
            assert!(parse_hex_color(text).is_none(), "{text}");
        }
    }

    #[test]
    fn hex_format_rounds_channels() {
        assert_eq!(
            format_hex_rgb(parse_hex_color("#409eff").unwrap()),
            "#409eff"
        );
        for value in 0..=255 {
            let text = format!("#{value:02x}{value:02x}{value:02x}");
            let color: Hsla = parse_hex_color(&text).unwrap().into();
            assert_eq!(format_hex_rgb(color.into()), text);
        }
    }

    #[test]
    fn contrast_matches_wcag_reference() {
        let white = parse_hex_color("#ffffff").unwrap();
        let black = parse_hex_color("#000000").unwrap();
        let near_black = parse_hex_color("#1a1a1a").unwrap();
        assert!((contrast_ratio(white.into(), black.into()) - 21.).abs() <= 0.01);
        assert!((contrast_ratio(near_black.into(), white.into()) - 17.40).abs() <= 0.01);
        let translucent = parse_hex_color("#00000080").unwrap();
        let grey = parse_hex_color("#808080").unwrap();
        assert!(
            (contrast_ratio(translucent.into(), white.into())
                - contrast_ratio(grey.into(), white.into()))
            .abs()
                <= 0.06
        );
    }

    #[test]
    fn translucent_background_uses_worse_case() {
        let foreground = parse_hex_color("#000000").unwrap();
        let background = parse_hex_color("#ffffff80").unwrap();
        let over_black = super::composite(
            background,
            Rgba {
                r: 0.,
                g: 0.,
                b: 0.,
                a: 1.,
            },
        );
        assert_eq!(
            contrast_ratio(foreground.into(), background.into()),
            contrast_ratio(foreground.into(), over_black.into())
        );
    }

    #[test]
    fn translucent_foreground_and_background_use_worst_case() {
        let foreground = parse_hex_color("#00000080").unwrap();
        let background = parse_hex_color("#ffffff80").unwrap();
        let over_white = super::composite(
            background,
            Rgba {
                r: 1.,
                g: 1.,
                b: 1.,
                a: 1.,
            },
        );
        let over_black = super::composite(
            background,
            Rgba {
                r: 0.,
                g: 0.,
                b: 0.,
                a: 1.,
            },
        );
        let foreground_white = super::composite(foreground, over_white);
        let foreground_black = super::composite(foreground, over_black);
        let expected = super::relative_contrast(foreground_white, over_white)
            .min(super::relative_contrast(foreground_black, over_black));
        assert_eq!(
            contrast_ratio(foreground.into(), background.into()),
            expected
        );
    }

    #[test]
    fn srgb_mix_matches_color_mix() {
        let blue = parse_hex_color("#409eff").unwrap();
        let black = Rgba {
            r: 0.,
            g: 0.,
            b: 0.,
            a: 1.,
        };
        let white = Rgba {
            r: 1.,
            g: 1.,
            b: 1.,
            a: 1.,
        };
        assert_eq!(format_hex_rgb(mix_srgb(blue, black, 0.8)), "#337ecc");
        assert_eq!(format_hex_rgb(mix_srgb(blue, white, 0.8)), "#66b1ff");
    }

    #[test]
    fn raise_contrast_moves_lightness_until_minimum() {
        let yellow: Hsla = parse_hex_color("#ffff00").unwrap().into();
        let white = parse_hex_color("#ffffff").unwrap();
        let pale = parse_hex_color("#f3f3f3").unwrap();
        let adjusted: Hsla = raise_contrast(
            yellow,
            &[white.into(), pale.into()],
            4.5,
            ResolvedMode::Light,
        );
        assert!(contrast_ratio(adjusted, white.into()) >= 4.5);
        assert!(contrast_ratio(adjusted, pale.into()) >= 4.5);
        assert!(adjusted.l < yellow.l);

        let navy = parse_hex_color("#000080").unwrap();
        let dark = parse_hex_color("#161616").unwrap();
        let adjusted: Hsla = raise_contrast(navy.into(), &[dark.into()], 4.5, ResolvedMode::Dark);
        assert!(contrast_ratio(adjusted, dark.into()) >= 4.5);

        let ink = parse_hex_color("#1a1a1a").unwrap();
        let unchanged: Hsla = raise_contrast(ink.into(), &[white.into()], 4.5, ResolvedMode::Light);
        assert_eq!(unchanged, ink.into());
    }

    #[test]
    fn accent_hex_serde_writes_rrggbb() {
        #[derive(Debug, Deserialize, PartialEq, Serialize)]
        struct Preference {
            #[serde(with = "accent_hex", default)]
            accent: Option<Rgba>,
        }

        let blue = parse_hex_color("#409eff").unwrap();
        let text = serde_json::to_string(&Preference { accent: Some(blue) }).unwrap();
        assert_eq!(text, "{\"accent\":\"#409eff\"}");
        let text = serde_json::to_string(&Preference { accent: None }).unwrap();
        assert_eq!(text, "{\"accent\":null}");

        let read = |text: &str| -> Preference { serde_json::from_str(text).unwrap() };
        assert_eq!(read("{\"accent\":\"#409EFF\"}").accent, Some(blue));
        assert_eq!(read("{\"accent\":\"#409eff80\"}").accent, None);
        assert_eq!(read("{\"accent\":\"#fff\"}").accent, None);
        assert_eq!(read("{\"accent\":\"409eff\"}").accent, None);
        assert_eq!(read("{\"accent\":null}").accent, None);
        assert_eq!(read("{}").accent, None);
        assert_eq!(hex_string(blue.into()), "#409eff");
    }
}
