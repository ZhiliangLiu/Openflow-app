use std::sync::Arc;

use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, Image, IntoElement, Render, Window,
    div,
};

use crate::contracts::{EditError, EditorCommand, EditorEvent, SearchSummary};

pub struct RichTextEditor {
    focus_handle: FocusHandle,
}

impl RichTextEditor {
    pub fn open(
        _source: &str,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Result<Entity<Self>, EditError> {
        Err(EditError::UnsupportedStructure)
    }

    pub fn edited_source(&self) -> Option<&str> {
        None
    }

    pub fn set_read_only(&mut self, _read_only: bool, _cx: &mut Context<Self>) {}

    pub fn has_opaque_blocks(&self) -> bool {
        false
    }

    pub fn execute(
        &mut self,
        _command: EditorCommand,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        Err(EditError::InvalidEdit)
    }

    pub fn find(
        &mut self,
        _query: &str,
        _case_sensitive: bool,
        _forward: bool,
        _cx: &mut Context<Self>,
    ) -> SearchSummary {
        SearchSummary {
            matches: 0,
            current: None,
        }
    }

    pub fn replace_current(
        &mut self,
        _query: &str,
        _replacement: &str,
        _case_sensitive: bool,
        _cx: &mut Context<Self>,
    ) -> Result<SearchSummary, EditError> {
        Ok(SearchSummary {
            matches: 0,
            current: None,
        })
    }

    pub fn replace_all(
        &mut self,
        _query: &str,
        _replacement: &str,
        _case_sensitive: bool,
        _cx: &mut Context<Self>,
    ) -> Result<usize, EditError> {
        Ok(0)
    }

    pub fn provide_image(&mut self, _source: &str, _image: Arc<Image>, _cx: &mut Context<Self>) {}
}

impl EventEmitter<EditorEvent> for RichTextEditor {}

impl Focusable for RichTextEditor {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for RichTextEditor {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
