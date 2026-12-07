use crate::ContrastFailure;
use crate::ResolvedMode;
use thiserror::Error;

#[derive(Clone, Copy, Debug)]
pub enum PaletteFormat {
    Json,
    Toml,
}

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum PaletteError {
    #[error("palette source is too large")]
    TooLarge,
    #[error("palette source cannot be parsed")]
    Parse,
    #[error("missing token {mode}:{token}")]
    MissingToken {
        mode: ResolvedMode,
        token: &'static str,
    },
    #[error("invalid color {mode}:{token}")]
    InvalidColor {
        mode: ResolvedMode,
        token: &'static str,
    },
    #[error("palette id is reserved")]
    ReservedId,
    #[error("palette fails contrast checks")]
    Contrast { failures: Vec<ContrastFailure> },
}

#[cfg(test)]
mod tests {
    #[test]
    fn toml_dependency_is_linked() {
        let parsed: Result<toml::Value, toml::de::Error> = toml::from_str("format_version = 2");
        assert!(parsed.is_ok());
    }
}
