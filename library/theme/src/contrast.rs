use crate::ResolvedMode;

#[derive(Clone, Debug, PartialEq)]
pub struct ContrastFailure {
    pub mode: ResolvedMode,
    pub foreground: &'static str,
    pub background: &'static str,
    pub ratio: f32,
    pub minimum: f32,
}
