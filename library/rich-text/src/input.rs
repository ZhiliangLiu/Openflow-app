use std::ops::Range;

use gpui_kit::{
    Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window, px, size,
};

use crate::document::{LeafProjection, Position, Selection, leaf_key};
use crate::editing::EditOperation;
use crate::editor::RichTextEditor;

fn utf8_offset(text: &str, offset_utf16: usize) -> usize {
    let mut units = 0;
    for (index, character) in text.char_indices() {
        if units >= offset_utf16 {
            return index;
        }
        units += character.len_utf16();
    }
    text.len()
}

fn utf16_offset(text: &str, byte_offset: usize) -> usize {
    let mut offset = byte_offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset += 1;
    }
    text[..offset].encode_utf16().count()
}

fn utf16_to_utf8(text: &str, range: &Range<usize>) -> Range<usize> {
    let end = range.end.max(range.start);
    let start = utf8_offset(text, range.start);
    let end = utf8_offset(text, end);
    let adjusted = utf16_offset(text, start)..utf16_offset(text, end);
    if adjusted.start != range.start || adjusted.end != range.end {
        tracing::trace!(reason = "clamped", "rich text input range adjusted");
    }
    start..end
}

fn utf8_to_utf16(text: &str, range: &Range<usize>) -> Range<usize> {
    utf16_offset(text, range.start)..utf16_offset(text, range.end)
}

fn adjust_range_after_cancel(
    range: Range<usize>,
    marked: Range<usize>,
    replaced_utf16_len: usize,
) -> Range<usize> {
    let marked_len = marked.end.saturating_sub(marked.start);
    let map_point = |point: usize, clamp_to_end: bool| {
        if point <= marked.start {
            point
        } else if point >= marked.end {
            point
                .saturating_sub(marked_len)
                .saturating_add(replaced_utf16_len)
        } else if clamp_to_end {
            marked.start.saturating_add(replaced_utf16_len)
        } else {
            marked.start
        }
    };
    let start = map_point(range.start, false);
    let end = map_point(range.end, true).max(start);
    start..end
}

impl RichTextEditor {
    fn input_text(&self) -> Option<String> {
        let head = self.session().selection().head;
        self.session().coordinate_text(head.block, head.leaf)
    }

    fn input_projection(&self) -> Option<std::sync::Arc<LeafProjection>> {
        let head = self.session().selection().head;
        self.session().projection(head.block, head.leaf)
    }

    fn composition_coordinate_start(
        &self,
        text: &str,
        projection: &LeafProjection,
    ) -> Option<usize> {
        let composition = self.session().composition()?;
        let source = projection.coordinate_offset_for_source(composition.replaced.start);
        Some(utf16_offset(text, source))
    }

    fn composition_range(&self, text: &str) -> Option<Range<usize>> {
        let projection = self.input_projection()?;
        let start = self.composition_coordinate_start(text, &projection)?;
        Some(start..start + self.session().composition()?.text.encode_utf16().count())
    }

    fn source_range_from_display(&self, range: &Range<usize>) -> Option<Range<usize>> {
        let text = self.input_text()?;
        let projection = self.input_projection()?;
        let range = utf16_to_utf8(&text, range);
        Some(projection.source_range_for_coordinate(&range))
    }

    fn cancel_composition_and_adjust_range(
        &mut self,
        range: Option<Range<usize>>,
        marked: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let replaced_source = self
            .session()
            .composition()
            .map(|composition| composition.replaced.clone());
        let change = self.session_mut().cancel_composition();
        self.after_change(change, window, cx);
        let replaced_utf16_len = replaced_source
            .and_then(|source| {
                let text = self.input_text()?;
                let projection = self.input_projection()?;
                let start = projection.coordinate_offset_for_source(source.start);
                let end = projection.coordinate_offset_for_source(source.end);
                Some(utf16_offset(&text, end).saturating_sub(utf16_offset(&text, start)))
            })
            .unwrap_or(0);
        range.map(|range| match marked {
            Some(marked) => adjust_range_after_cancel(range, marked, replaced_utf16_len),
            None => range,
        })
    }

    fn apply_input(
        &mut self,
        operation: EditOperation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.session_mut().edit(operation) {
            Ok(change) => self.after_change(change, window, cx),
            Err(error) => tracing::debug!(error = %error, "rich text edit failed"),
        }
    }
}

impl EntityInputHandler for RichTextEditor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.input_text()?;
        let range = utf16_to_utf8(&text, &range);
        adjusted_range.replace(utf8_to_utf16(&text, &range));
        text.get(range).map(ToOwned::to_owned)
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let text = self.input_text()?;
        let projection = self.input_projection()?;
        if let Some(composition) = self.session().composition() {
            let base = self.composition_coordinate_start(&text, &projection)?;
            let (start, end) = match &composition.selected {
                Some(selected) => (
                    base + utf16_offset(&composition.text, selected.start),
                    base + utf16_offset(&composition.text, selected.end),
                ),
                None => {
                    let end = base + composition.text.encode_utf16().count();
                    (end, end)
                }
            };
            return Some(UTF16Selection {
                range: start..end,
                reversed: false,
            });
        }
        let selection = self.session().selection();
        if selection.anchor.block == selection.head.block
            && selection.anchor.leaf == selection.head.leaf
        {
            let start = projection
                .coordinate_offset_for_source(selection.anchor.offset.min(selection.head.offset));
            let end = projection
                .coordinate_offset_for_source(selection.anchor.offset.max(selection.head.offset));
            Some(UTF16Selection {
                range: utf16_offset(&text, start)..utf16_offset(&text, end),
                reversed: selection.head.offset < selection.anchor.offset,
            })
        } else {
            let offset = projection.coordinate_offset_for_source(selection.head.offset);
            let offset = utf16_offset(&text, offset);
            Some(UTF16Selection {
                range: offset..offset,
                reversed: false,
            })
        }
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let text = self.input_text()?;
        self.composition_range(&text)
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.session_mut().commit_composition(None) {
            Ok(change) => self.after_change(change, window, cx),
            Err(error) => tracing::debug!(error = %error, "rich text edit failed"),
        }
    }

    fn replace_text_in_range(
        &mut self,
        mut range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session().composition().is_some() {
            let marked = self
                .input_text()
                .and_then(|display| self.composition_range(&display));
            if range
                .as_ref()
                .is_none_or(|range| Some(range) == marked.as_ref())
            {
                match self.session_mut().commit_composition(Some(text)) {
                    Ok(change) => self.after_change(change, window, cx),
                    Err(error) => tracing::debug!(error = %error, "rich text edit failed"),
                }
                return;
            }
            range = self.cancel_composition_and_adjust_range(range, marked, window, cx);
        }
        let head = self.session().selection().head;
        let range = range
            .as_ref()
            .and_then(|range| self.source_range_from_display(range));
        let operation = if text == "\n" {
            if let Some(range) = range {
                let selection = Selection {
                    anchor: Position {
                        offset: range.start,
                        ..head
                    },
                    head: Position {
                        offset: range.end,
                        ..head
                    },
                };
                let change = self.session_mut().set_selection(selection);
                self.after_change(change, window, cx);
            }
            EditOperation::SplitBlock
        } else if let Some(range) = range {
            EditOperation::ReplaceRange {
                block: head.block,
                leaf: head.leaf,
                range,
                text: text.to_string(),
            }
        } else {
            EditOperation::InsertText(text.to_string())
        };
        self.apply_input(operation, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        mut range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session().composition().is_some() {
            let marked = self
                .input_text()
                .and_then(|display| self.composition_range(&display));
            if range
                .as_ref()
                .is_some_and(|range| Some(range) != marked.as_ref())
            {
                range = self.cancel_composition_and_adjust_range(range, marked, window, cx);
            }
        }
        if self.session().composition().is_none() && range.is_some() {
            let source_range = range
                .as_ref()
                .and_then(|range| self.source_range_from_display(range));
            let head = self.session().selection().head;
            if let Some(range) = source_range {
                let selection = Selection {
                    anchor: Position {
                        offset: range.start,
                        ..head
                    },
                    head: Position {
                        offset: range.end,
                        ..head
                    },
                };
                let change = self.session_mut().set_selection(selection);
                self.after_change(change, window, cx);
            }
        }
        let selected = new_selected_range.map(|range| utf16_to_utf8(new_text, &range));
        match self.session_mut().compose(new_text, selected) {
            Ok(change) => self.after_change(change, window, cx),
            Err(error) => tracing::debug!(error = %error, "rich text edit failed"),
        }
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let head = self.session().selection().head;
        let geometry = self.leaf_geometry(leaf_key(head.block, head.leaf))?;
        let text = self.input_text()?;
        let range = utf16_to_utf8(&text, &range_utf16);
        let start = geometry.position_for_index(range.start);
        let end = geometry.position_for_index(range.end);
        let width = if end.y == start.y {
            (end.x - start.x).max(px(1.))
        } else {
            px(1.)
        };
        Some(Bounds::new(start, size(width, geometry.line_height())))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let head = self.session().selection().head;
        let geometry = self.leaf_geometry(leaf_key(head.block, head.leaf))?;
        let text = self.input_text()?;
        let offset = geometry.index_for_position(point).min(text.len());
        Some(utf16_offset(&text, offset))
    }

    fn accepts_text_input(&self, _window: &mut Window, _cx: &mut Context<Self>) -> bool {
        !self.session().read_only()
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(
            self.input_text()
                .map(|text| text.encode_utf16().count())
                .unwrap_or_default(),
        )
    }
}
