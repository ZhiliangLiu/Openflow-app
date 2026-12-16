use std::rc::Rc;

use gpui_kit::component::{Disableable, Icon, Selectable, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, RenderOnce, SharedString, Styled as _,
    TestSupportExt as _, TextAlign, Window, div,
};
use theme::{AppTheme, TypographyRole};

use super::empty_state::{EmptyState, EmptyStateVariant};
use super::icons::{Concept, concept};
use super::row::{Row, styled_text, table_profile};

pub(crate) const SIMPLE_TABLE_ROW_LIMIT: usize = 200;

const MISSING_CELL: &str = "\u{2014}";

type TableRowClick = dyn Fn(&ClickEvent, &mut Window, &mut App);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColumnWidth {
    Fixed(Pixels),
    Flex(f32),
}

impl ColumnWidth {
    fn normalized(self) -> Self {
        match self {
            Self::Fixed(width) => Self::Fixed(width.max(Pixels::ZERO)),
            Self::Flex(flex) => Self::Flex(if flex.is_finite() && flex > 0. {
                flex
            } else {
                1.
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColumnAlign {
    #[default]
    Start,
    Center,
    End,
}

pub struct TableColumn {
    key: ElementId,
    title: SharedString,
    width: ColumnWidth,
    align: ColumnAlign,
    mono: bool,
}

impl TableColumn {
    pub fn new(key: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            width: ColumnWidth::Flex(1.),
            align: ColumnAlign::Start,
            mono: false,
        }
    }

    pub fn width(mut self, width: ColumnWidth) -> Self {
        self.width = width;
        self
    }

    pub fn align(mut self, align: ColumnAlign) -> Self {
        self.align = align;
        self
    }

    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }
}

pub struct TableRow {
    id: ElementId,
    cells: Vec<Option<AnyElement>>,
    expanded: Option<AnyElement>,
    expandable: bool,
    selected: bool,
    disabled: bool,
    on_click: Option<Rc<TableRowClick>>,
}

impl TableRow {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            cells: Vec::new(),
            expanded: None,
            expandable: false,
            selected: false,
            disabled: false,
            on_click: None,
        }
    }

    pub fn cell(mut self, cell: impl IntoElement) -> Self {
        self.cells.push(Some(cell.into_any_element()));
        self
    }

    pub fn empty_cell(mut self) -> Self {
        self.cells.push(None);
        self
    }

    pub fn expanded(mut self, detail: Option<AnyElement>) -> Self {
        if detail.is_some() {
            self.expandable = true;
        }
        self.expanded = detail;
        self
    }

    pub fn expandable(mut self, expandable: bool) -> Self {
        self.expandable = expandable;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl Selectable for TableRow {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl Disableable for TableRow {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

#[derive(IntoElement)]
pub struct SimpleTable {
    id: ElementId,
    columns: Vec<TableColumn>,
    rows: Vec<TableRow>,
    empty: Option<EmptyState>,
    region_focused: bool,
    size: Option<Size>,
    flush: bool,
}

impl SimpleTable {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            columns: Vec::new(),
            rows: Vec::new(),
            empty: None,
            region_focused: false,
            size: None,
            flush: false,
        }
    }

    pub fn column(mut self, column: TableColumn) -> Self {
        self.columns.push(column);
        self
    }

    pub fn row(mut self, row: TableRow) -> Self {
        self.rows.push(row);
        self
    }

    pub fn empty(mut self, empty: EmptyState) -> Self {
        self.empty = Some(empty);
        self
    }

    pub fn region_focused(mut self, focused: bool) -> Self {
        self.region_focused = focused;
        self
    }

    pub fn flush(mut self, flush: bool) -> Self {
        self.flush = flush;
        self
    }
}

impl Sizable for SimpleTable {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

pub(crate) fn exceeds_simple_table_limit(rows: usize) -> bool {
    rows > SIMPLE_TABLE_ROW_LIMIT
}

fn reserves_chevron_gutter(rows: &[TableRow]) -> bool {
    rows.iter()
        .any(|row| row.expandable || row.expanded.is_some())
}

fn column_align_text(align: ColumnAlign) -> TextAlign {
    match align {
        ColumnAlign::Start => TextAlign::Left,
        ColumnAlign::Center => TextAlign::Center,
        ColumnAlign::End => TextAlign::Right,
    }
}

fn cell_box(
    width: ColumnWidth,
    align: ColumnAlign,
    inset_left: Pixels,
    inset_right: Pixels,
    content: impl IntoElement,
) -> Div {
    let width = width.normalized();
    let mut cell = div()
        .flex()
        .items_center()
        .pl(inset_left)
        .pr(inset_right)
        .text_align(column_align_text(align));
    cell = match width {
        ColumnWidth::Fixed(width) => cell.w(width).flex_shrink_0(),
        ColumnWidth::Flex(flex) => cell.flex_basis(Pixels::ZERO).flex_grow(flex).min_w_0(),
    };
    cell = match align {
        ColumnAlign::Start => cell.justify_start(),
        ColumnAlign::Center => cell.justify_center(),
        ColumnAlign::End => cell.justify_end(),
    };
    cell.child(content)
}

fn header_divider_edges(flush: bool, theme: &AppTheme) -> (Pixels, Pixels) {
    let width = theme.style.border.width;
    (if flush { width } else { Pixels::ZERO }, width)
}

fn column_insets(
    index: usize,
    count: usize,
    chevron_gutter: bool,
    inset: Pixels,
) -> (Pixels, Pixels) {
    let left = if index == 0 && !chevron_gutter {
        inset
    } else {
        Pixels::ZERO
    };
    let right = if index + 1 == count {
        inset
    } else {
        Pixels::ZERO
    };
    (left, right)
}

fn chevron_gutter(metrics: theme::SizeMetrics, expanded: Option<bool>) -> Div {
    let Some(expanded) = expanded else {
        return div().w(metrics.icon).flex_shrink_0();
    };
    let icon = if expanded {
        Icon::new(concept(Concept::Collapse))
    } else {
        Icon::new(concept(Concept::Expand))
    };
    div()
        .flex()
        .items_center()
        .justify_center()
        .w(metrics.icon)
        .flex_shrink_0()
        .child(icon.with_size(Size::Small))
}

impl RenderOnce for SimpleTable {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        debug_assert!(
            !exceeds_simple_table_limit(self.rows.len()),
            "SimpleTable keeps every row; route more than {SIMPLE_TABLE_ROW_LIMIT} rows to Kit DataTable at the call site"
        );
        let theme = cx.global::<AppTheme>().clone();
        let size = self.size.unwrap_or(theme.style.default_size);
        let metrics = theme.style.size_metrics(size);
        let flush = self.flush;
        let row_count = self.rows.len();
        let inset = if flush {
            theme.style.space.panel_padding
        } else {
            metrics.gap
        };
        let columns = self.columns;
        let column_count = columns.len();
        let any_expandable = reserves_chevron_gutter(&self.rows);
        let is_empty = self.rows.is_empty();
        let empty = self.empty;
        let mut focus_targets: Vec<(FocusHandle, bool)> = Vec::new();
        let mut rendered_rows = Vec::new();
        let (header_top, header_bottom) = header_divider_edges(flush, &theme);

        let header = h_flex()
            .h(metrics.table_row_height)
            .gap(metrics.gap)
            .bg(theme.colors.surface.sunken)
            .border_t(header_top)
            .border_b(header_bottom)
            .border_color(theme.border_hairline())
            .when(any_expandable, |header| {
                header.child(
                    div()
                        .id(ElementId::Name(
                            format!("{}-header-chevron", self.id).into(),
                        ))
                        .w(metrics.icon)
                        .flex_shrink_0()
                        .ml(inset)
                        .test_support(),
                )
            })
            .children(columns.iter().enumerate().map(|(index, column)| {
                let (left, right) = column_insets(index, column_count, any_expandable, inset);
                cell_box(
                    column.width,
                    column.align,
                    left,
                    right,
                    styled_text(div(), TypographyRole::Caption, size, cx)
                        .id(ElementId::from((column.key.clone(), "label")))
                        .text_color(theme.colors.text.secondary)
                        .truncate()
                        .child(column.title.clone())
                        .test_support(),
                )
                .id(column.key.clone())
                .test_support()
            }));

        for (row_index, row) in self.rows.into_iter().enumerate() {
            let last_row = row_index + 1 == row_count;
            let row_id = row.id.clone();
            let handle = window
                .use_keyed_state(
                    ElementId::Name(format!("{}-table-focus-{}", self.id, row.id).into()),
                    cx,
                    |_, cx| cx.focus_handle(),
                )
                .read(cx)
                .clone();
            if !row.disabled && row.on_click.is_some() {
                focus_targets.push((handle.clone(), true));
            }

            let mut cell_elements = Vec::new();
            let mut cells = row.cells.into_iter();
            for (index, column) in columns.iter().enumerate() {
                let width = column.width;
                let align = column.align;
                let mono_family = column
                    .mono
                    .then(|| theme.style.typography(TypographyRole::Code, size).family);
                let content = match cells.next().flatten() {
                    Some(cell) => styled_text(div(), TypographyRole::Body, size, cx)
                        .when_some(mono_family, |cell, family| cell.font_family(family))
                        .when(index == 0, |cell| cell.font_weight(FontWeight::MEDIUM))
                        .text_color(theme.colors.text.primary)
                        .truncate()
                        .child(cell),
                    None => styled_text(div(), TypographyRole::Body, size, cx)
                        .when_some(mono_family, |cell, family| cell.font_family(family))
                        .text_color(theme.colors.text.muted)
                        .truncate()
                        .child(MISSING_CELL),
                };
                let (left, right) = column_insets(index, column_count, any_expandable, inset);
                cell_elements.push(cell_box(width, align, left, right, content));
            }

            let detail = row.expanded;
            let expandable = row.expandable;
            let row_element = Row::new(row_id.clone())
                .selected(row.selected)
                .disabled(row.disabled)
                .region_focused(self.region_focused)
                .focus_handle(&handle)
                .when_some(row.on_click, |row, handler| {
                    row.on_click(move |event, window, cx| (handler.as_ref())(event, window, cx))
                })
                .when(any_expandable, |row| {
                    row.leading(
                        chevron_gutter(metrics, expandable.then_some(detail.is_some()))
                            .id(ElementId::Name(
                                format!("{}-chevron-{}", self.id, row_id).into(),
                            ))
                            .ml(inset)
                            .test_support(),
                    )
                })
                .children(cell_elements);

            let rendered = v_flex()
                .when(!(flush && last_row), |rendered| {
                    rendered
                        .border_b(theme.style.border.width)
                        .border_color(theme.border_hairline())
                })
                .child(row_element.render_profile(table_profile(&theme, size), window, cx))
                .when_some(detail, |rendered, detail| {
                    rendered.child(
                        div()
                            .w_full()
                            .bg(theme.colors.surface.sunken)
                            .border_l(theme.style.border.width)
                            .border_color(theme.border_hairline())
                            .p(theme.style.space.panel_padding)
                            .child(detail),
                    )
                });
            rendered_rows.push(rendered);
        }

        let keyboard = focus_targets;
        v_flex()
            .id(self.id.clone())
            .w_full()
            .when(!flush, |table| {
                table
                    .bg(theme.colors.surface.panel)
                    .rounded(theme.style.radius.md)
                    .border(theme.style.border.width)
                    .border_color(theme.colors.border.default)
                    .overflow_hidden()
            })
            .on_key_down(move |event, window, cx| {
                if event.keystroke.modifiers.modified()
                    || !matches!(event.keystroke.key.as_str(), "up" | "down")
                {
                    return;
                }
                let current = keyboard
                    .iter()
                    .position(|(handle, _)| handle.is_focused(window));
                let Some(current) = current else {
                    return;
                };
                let step: isize = if event.keystroke.key == "up" { -1 } else { 1 };
                let count = keyboard.len();
                let next = (1..=count)
                    .map(|offset| {
                        let index =
                            (current as isize + step * offset as isize).rem_euclid(count as isize);
                        index as usize
                    })
                    .find(|index| keyboard[*index].1);
                if let Some(next) = next {
                    keyboard[next].0.focus(window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            })
            .child(header)
            .when(is_empty, move |table| {
                table.when_some(empty, |table, empty| {
                    table.child(
                        div()
                            .p(theme.style.space.panel_padding)
                            .child(empty.variant(EmptyStateVariant::Compact)),
                    )
                })
            })
            .children(rendered_rows)
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use super::ColumnWidth;
    use super::reserves_chevron_gutter;
    use super::{
        ColumnAlign, SIMPLE_TABLE_ROW_LIMIT, SimpleTable, TableColumn, TableRow, column_insets,
        exceeds_simple_table_limit, header_divider_edges,
    };
    use gpui_kit::component::v_flex;
    use gpui_kit::px;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, Context, ElementId, IntoElement, ParentElement as _, Pixels, Render, Styled as _,
        TestAppContext, Window,
    };
    use std::cell::Cell;
    use std::rc::Rc;
    use theme::{AppTheme, ThemePreference, ThemeRegistry};

    fn theme() -> AppTheme {
        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)
    }

    fn install_theme(cx: &mut App) {
        gpui_kit::init(cx);
        theme::install(theme(), cx);
    }

    struct TableGeometryHost {
        flush: bool,
        expandable: bool,
    }

    impl Render for TableGeometryHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mut row = TableRow::new("row").cell("Alpha").cell("one");
            if self.expandable {
                row = row.expandable(true);
            }
            v_flex().w(px(600.)).child(
                SimpleTable::new("geometry")
                    .flush(self.flush)
                    .column(TableColumn::new("name", "Name"))
                    .column(TableColumn::new("kind", "Kind").align(ColumnAlign::End))
                    .row(row),
            )
        }
    }

    struct TableHost {
        clicks: Rc<Cell<usize>>,
    }

    impl Render for TableHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let clicks = self.clicks.clone();
            let later = clicks.clone();
            v_flex().size_full().child(
                SimpleTable::new("table")
                    .column(TableColumn::new("name", "Name"))
                    .column(TableColumn::new("kind", "Kind").align(ColumnAlign::End))
                    .row(
                        TableRow::new("alpha")
                            .cell("Alpha")
                            .cell("one")
                            .on_click(move |_, _, _| clicks.set(clicks.get() + 1)),
                    )
                    .row(TableRow::new("middle").cell("Middle").empty_cell())
                    .row(
                        TableRow::new("beta")
                            .cell("Beta")
                            .cell("two")
                            .on_click(move |_, _, _| later.set(later.get() + 1)),
                    ),
            )
        }
    }

    #[test]
    fn column_widths_normalize_invalid_flex() {
        for flex in [0., -1., f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(ColumnWidth::Flex(flex).normalized(), ColumnWidth::Flex(1.));
        }
        assert_eq!(ColumnWidth::Flex(2.5).normalized(), ColumnWidth::Flex(2.5));
        assert_eq!(
            ColumnWidth::Fixed(px(-8.)).normalized(),
            ColumnWidth::Fixed(px(0.))
        );
        assert_eq!(
            ColumnWidth::Fixed(px(120.)).normalized(),
            ColumnWidth::Fixed(px(120.))
        );
    }

    #[test]
    fn missing_cells_align_with_headers() {
        let row = TableRow::new("row")
            .cell("name")
            .empty_cell()
            .cell("surplus");
        assert_eq!(row.cells.len(), 3);
        assert!(row.cells[0].is_some());
        assert!(row.cells[1].is_none());
        assert!(row.cells.get(3).is_none());
        assert_eq!(
            row.cells
                .iter()
                .take(4)
                .filter(|cell| cell.is_none())
                .count(),
            1
        );
    }

    #[test]
    fn expandable_row_keeps_uniform_gutter() {
        assert!(!reserves_chevron_gutter(&[TableRow::new("plain")]));
        assert!(reserves_chevron_gutter(&[
            TableRow::new("plain").expandable(true)
        ]));
        assert!(reserves_chevron_gutter(&[
            TableRow::new("plain"),
            TableRow::new("open").expandable(true),
        ]));
    }

    #[test]
    fn large_collections_select_virtual_table_at_call_site() {
        assert!(!exceeds_simple_table_limit(SIMPLE_TABLE_ROW_LIMIT));
        assert!(exceeds_simple_table_limit(SIMPLE_TABLE_ROW_LIMIT + 1));
    }

    #[test]
    fn flush_table_header_adds_a_top_divider() {
        let theme = theme();
        let width = theme.style.border.width;
        assert_eq!(header_divider_edges(true, &theme), (width, width));
        assert_eq!(header_divider_edges(false, &theme), (Pixels::ZERO, width));
    }

    #[test]
    fn only_outer_columns_receive_the_alignment_inset() {
        let inset = px(12.);
        assert_eq!(column_insets(0, 3, false, inset), (inset, Pixels::ZERO));
        assert_eq!(
            column_insets(1, 3, false, inset),
            (Pixels::ZERO, Pixels::ZERO)
        );
        assert_eq!(column_insets(2, 3, false, inset), (Pixels::ZERO, inset));
        assert_eq!(
            column_insets(0, 3, true, inset),
            (Pixels::ZERO, Pixels::ZERO)
        );
        assert_eq!(column_insets(0, 1, false, inset), (inset, inset));
    }

    #[gpui_kit::test]
    fn flush_table_pads_the_header_from_the_card_edge(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let theme = theme();
        let (_, window) = cx.add_window_view(|_, _| TableGeometryHost {
            flush: true,
            expandable: false,
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            let table = window.find("geometry").bounds();
            let first_label = window
                .find(ElementId::from((ElementId::from("name"), "label")))
                .bounds();
            let last_label = window
                .find(ElementId::from((ElementId::from("kind"), "label")))
                .bounds();
            assert_eq!(
                first_label.origin.x - table.origin.x,
                theme.style.space.panel_padding
            );
            assert_eq!(
                table.origin.x + table.size.width - last_label.origin.x - last_label.size.width,
                theme.style.space.panel_padding
            );
        });
    }

    #[gpui_kit::test]
    fn expandable_rows_share_the_header_chevron_inset(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let theme = theme();
        let (_, window) = cx.add_window_view(|_, _| TableGeometryHost {
            flush: true,
            expandable: true,
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            let table = window.find("geometry").bounds();
            let header_chevron = window.find("geometry-header-chevron").bounds();
            let row_chevron = window.find("geometry-chevron-row").bounds();
            assert_eq!(
                header_chevron.origin.x - table.origin.x,
                theme.style.space.panel_padding
            );
            assert_eq!(header_chevron.origin.x, row_chevron.origin.x);
            assert_eq!(header_chevron.size.width, row_chevron.size.width);
        });
    }

    #[gpui_kit::test]
    fn table_arrows_skip_passive_rows(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let clicks = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|_, _| TableHost {
            clicks: clicks.clone(),
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.focus_next(cx);
            window.render_frame(cx);
            assert_eq!(window.find("alpha").focused(), Some(true));
            window.press("down", cx);
            window.render_frame(cx);
            assert_eq!(window.find("beta").focused(), Some(true));
            assert_ne!(window.find("middle").focused(), Some(true));
            window.press("up", cx);
            window.render_frame(cx);
            assert_eq!(window.find("alpha").focused(), Some(true));
            window.press("enter", cx);
        });
        assert_eq!(clicks.get(), 1);
    }
}
