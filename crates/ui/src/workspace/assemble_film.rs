use project_model::{FilmTimeline, SemanticSnapshot, SymbolId};

#[derive(Clone, Debug, Default)]
pub struct AssembleFilmState {
    pub open: bool,
    pub timeline: Option<FilmTimeline>,
    pub rendering: bool,
    pub last_output: Option<String>,
}

impl AssembleFilmState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn refresh_timeline(&mut self, snapshot: &SemanticSnapshot, ordered_shots: &[SymbolId]) {
        self.timeline = Some(FilmTimeline::project(snapshot, ordered_shots));
    }
}
