use super::*;
use crate::ui::rows::{cell_text, cell_words};
use std::ops::Range;

const ROW: f32 = metrics::ROW_COMPACT;
const HEAD: f32 = metrics::BUTTON;
const NUMBER: f32 = 64.;
const TRACK: f32 = 12.;
const THUMB: f32 = 5.;
const GRIP: f32 = metrics::SPACE_8;

#[derive(Clone, Copy, Default)]
pub(super) struct Geometry {
    bounds: Bounds<Pixels>,
    width: f32,
    height: f32,
    rows: usize,
    pinned: usize,
    fixed: f32,
    x: f32,
    y: f32,
    max_x: f32,
    max_y: f32,
}

#[derive(Clone, Copy)]
enum Axis {
    X,
    Y,
}

#[derive(Clone, Copy)]
pub(super) enum Pointer {
    Selection,
    Resize {
        col: usize,
        start: Pixels,
        width: f32,
    },
    Scroll {
        horizontal: bool,
        start: f32,
        offset: f32,
    },
}

impl Geometry {
    fn new(view: &TableView, bounds: Bounds<Pixels>) -> Self {
        let width = (f32::from(bounds.size.width) - TRACK).max(0.);
        let height = (f32::from(bounds.size.height) - TRACK - HEAD).max(0.);
        let mut pinned = view.pinned;
        while pinned > 0 && view.columns.left(pinned) + NUMBER + 100. > width {
            pinned -= 1;
        }
        let fixed = view.columns.left(pinned);
        let rows = view.source.row_count();
        let max_x = (view.columns.total() + NUMBER - width).max(0.);
        let max_y = (rows as f32 * ROW - height).max(0.);
        Self {
            bounds,
            width,
            height,
            rows,
            pinned,
            fixed,
            max_x,
            max_y,
            x: f32::from(view.offset.x).clamp(0., max_x),
            y: f32::from(view.offset.y).clamp(0., max_y),
        }
    }

    pub(super) fn repin(self, view: &TableView) -> Self {
        Self::new(view, self.bounds)
    }

    pub(super) fn pinned(self) -> usize {
        self.pinned
    }

    fn offset(self) -> Point<Pixels> {
        point(px(self.x), px(self.y))
    }

    pub(super) fn page(self) -> usize {
        (self.height / ROW).floor().max(1.) as usize
    }

    fn visible_rows(self) -> Range<usize> {
        (self.y / ROW).floor() as usize
            ..(((self.y + self.height) / ROW).ceil() as usize).min(self.rows)
    }

    fn visible_columns(self, columns: &Columns) -> Range<usize> {
        let room = self.scroll_width();
        if room == 0. {
            return self.pinned..self.pinned;
        }
        let left = self.fixed + self.x;
        columns.visible(left, left + room)
    }

    fn scroll_width(self) -> f32 {
        (self.width - self.fixed - NUMBER).max(0.)
    }

    fn local(self, position: Point<Pixels>) -> Point<f32> {
        let at = position - self.bounds.origin;
        point(at.x.into(), at.y.into())
    }

    fn cell(self, at: Point<f32>, columns: &Columns) -> Option<Cell> {
        if at.x < NUMBER || at.x >= self.width || at.y < HEAD || at.y >= HEAD + self.height {
            return None;
        }
        let x = at.x - NUMBER;
        let x = if x < self.fixed { x } else { x + self.x };
        if x >= columns.total() {
            return None;
        }
        let row = ((at.y - HEAD + self.y) / ROW) as usize;
        (row < self.rows).then(|| Cell {
            row,
            col: columns.at(x),
        })
    }

    pub(super) fn reveal(self, columns: &Columns, cell: Cell) -> Point<Pixels> {
        fn reveal_axis(from: f32, left: f32, width: f32, room: f32) -> f32 {
            if left < from || width > room {
                left
            } else {
                from.max(left + width - room)
            }
        }
        let y = reveal_axis(self.y, cell.row as f32 * ROW, ROW, self.height);
        let x = if cell.col < self.pinned {
            self.x
        } else {
            reveal_axis(
                self.x,
                columns.left(cell.col) - self.fixed,
                columns.width(cell.col),
                self.scroll_width(),
            )
        };
        point(px(x.clamp(0., self.max_x)), px(y.clamp(0., self.max_y)))
    }

    fn track(self, axis: Axis) -> (f32, f32, f32) {
        match axis {
            Axis::X => (self.scroll_width(), self.max_x, self.x),
            Axis::Y => (self.height, self.max_y, self.y),
        }
    }

    fn thumb(self, axis: Axis) -> Option<(f32, f32)> {
        let (room, max, offset) = self.track(axis);
        if room <= 0. || max <= 0. {
            return None;
        }
        let size = (room * room / (room + max)).clamp(24_f32.min(room), room);
        Some(((room - size) * offset / max, size))
    }

    fn track_point(self, at: Point<f32>, axis: Axis) -> f32 {
        match axis {
            Axis::X => at.x - NUMBER - self.fixed,
            Axis::Y => at.y - HEAD,
        }
    }
}

pub(super) fn column_letters(mut col: usize) -> String {
    let mut letters = Vec::new();
    loop {
        letters.push((b'A' + (col % 26) as u8) as char);
        if col < 26 {
            return letters.into_iter().rev().collect();
        }
        col = col / 26 - 1;
    }
}

/// Layout supplies the actual viewport. Build native elements only for rows
/// and columns intersecting it, without a second layout frame or a spacer
/// element the size of the table.
pub(super) struct Viewport(Entity<TableView>);

impl Viewport {
    pub fn new(view: Entity<TableView>) -> Self {
        Self(view)
    }
}

impl Element for Viewport {
    type RequestLayoutState = ();
    type PrepaintState = AnyElement;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            size: size(relative(1.).into(), relative(1.).into()),
            ..Style::default()
        };
        (w.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let view = self.0.read(cx);
        let geometry = Geometry::new(view, bounds);
        view.geometry.set(geometry);
        let mut grid = view.grid(geometry, &self.0, w).into_any_element();
        grid.prepaint_as_root(bounds.origin, bounds.size.into(), w, cx);
        grid
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        grid: &mut AnyElement,
        w: &mut Window,
        cx: &mut App,
    ) {
        grid.paint(w, cx);
    }
}

impl TableView {
    fn grid(&self, g: Geometry, entity: &Entity<Self>, w: &Window) -> Stateful<Div> {
        let theme = self.theme;
        let locale = self.locale;
        let label = |message| locale.label(message);
        let selected = self.selection;
        let moving = g.visible_columns(&self.columns);
        let fixed = 0..g.pinned;
        let rows = g.visible_rows();
        let header =
            row_plane(0., g, self.theme)
                .h(px(HEAD))
                .bg(rgb(theme.panel))
                .child(
                    self.number_cell("table-view-select-all", HEAD, false)
                        .role(Role::ColumnHeader)
                        .aria_label(label(Msg::TableViewSelectAll))
                        .aria_keyshortcuts("Ctrl+A")
                        .cursor_pointer()
                        .hover(move |style| style.bg(rgb(theme.hover)))
                        .on_click(w.listener_for(entity, move |this, _, w, cx| {
                            if let Some(last) = this.last() {
                                w.focus(&this.focus, cx);
                                this.select(
                                    Selection {
                                        anchor: Cell::default(),
                                        active: last,
                                    },
                                    false,
                                    w,
                                    cx,
                                );
                            }
                        }))
                        .child("▦"),
                )
                .children(
                    fixed
                        .clone()
                        .map(|col| self.header(col, NUMBER + self.columns.left(col), entity, w)),
                )
                .child(scroll_plane(g, HEAD).children(moving.clone().map(|col| {
                    self.header(col, self.columns.left(col) - g.fixed - g.x, entity, w)
                })));
        let body =
            rows.map(|row| {
                let at = row as f32 * ROW - g.y;
                let row_selected = selected.is_some_and(|s| {
                    s.rows().contains(&row) && s.cols().len() == self.source.column_count()
                });
                row_plane(at, g, theme)
                    .id(("table-view-row", row))
                    .role(Role::Row)
                    .aria_row_index(row + 1)
                    .child(
                        self.number_cell(("table-view-row-number", row), ROW, row_selected)
                            .role(Role::RowHeader)
                            .aria_row_index(row + 1)
                            .aria_selected(row_selected)
                            .aria_label(format!("{} {}", label(Msg::TableViewSelectRow), row + 1))
                            .cursor_pointer()
                            .hover(move |style| style.bg(rgb(theme.hover)))
                            .on_click(w.listener_for(entity, move |this, _, w, cx| {
                                w.focus(&this.focus, cx);
                                this.select_row(row, w, cx);
                            }))
                            .child((row + 1).to_string()),
                    )
                    .children(fixed.clone().map(|col| {
                        self.grid_cell(Cell { row, col }, NUMBER + self.columns.left(col))
                    }))
                    .child(scroll_plane(g, ROW).children(moving.clone().map(|col| {
                        self.grid_cell(Cell { row, col }, self.columns.left(col) - g.fixed - g.x)
                    })))
            });
        div()
            .id("table-view-grid")
            .debug_selector(|| "table-view-grid".into())
            .role(Role::Grid)
            .aria_label(label(Msg::TableViewGrid))
            .aria_description(self.dimensions())
            .aria_row_count(g.rows + 1)
            .aria_column_count(self.source.column_count() + 1)
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(rgb(theme.workspace))
            .on_scroll(w.listener_for(entity, |this, event: &ScrollEvent, _, cx| {
                this.scroll(event.delta, event.modifiers.shift, cx);
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, w.listener_for(entity, Self::press_cell))
            .on_mouse_move(w.listener_for(entity, Self::drag))
            .child(
                header
                    .id("table-view-headers")
                    .role(Role::Row)
                    .aria_row_index(0),
            )
            .child(
                div()
                    .absolute()
                    .top(px(HEAD))
                    .left_0()
                    .w(px(g.width))
                    .h(px(g.height))
                    .overflow_hidden()
                    .children(body)
                    .when(g.rows == 0 || self.source.column_count() == 0, |body| {
                        body.child(
                            div()
                                .id("table-view-empty")
                                .role(Role::Status)
                                .aria_label(label(Msg::TableViewEmpty))
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(theme.muted))
                                .child(label(Msg::TableViewEmpty)),
                        )
                    }),
            )
            .children(
                [Axis::X, Axis::Y]
                    .into_iter()
                    .filter_map(|axis| self.scrollbar(g, axis, entity, w)),
            )
    }

    fn number_cell(&self, id: impl Into<ElementId>, height: f32, selected: bool) -> Stateful<Div> {
        let theme = self.theme;
        grid_mark(0., NUMBER, height, theme)
            .id(id)
            .bg(rgb(if selected {
                theme.selection
            } else {
                theme.panel
            }))
            .justify_end()
            .pr_3()
            .text_size(px(metrics::CAPTION))
            .text_color(rgb(theme.muted))
    }

    fn header(&self, col: usize, left: f32, entity: &Entity<Self>, w: &Window) -> Stateful<Div> {
        let theme = self.theme;
        let label = |message| self.locale.label(message);
        let raw_name = self.source.column_name(col);
        let cut = self.source.column_cut(col);
        let name = if cut {
            format!("{raw_name}…")
        } else {
            raw_name.to_owned()
        };
        let accessible_name = if cut {
            format!(
                "{name} · {}",
                label(Msg::Source("shortened preview", "bản xem trước đã rút gọn"))
            )
        } else {
            name.clone()
        };
        let selected = self
            .selection
            .is_some_and(|s| s.cols().contains(&col) && s.rows().len() == self.source.row_count());
        let sort = self.sort.filter(|sort| sort.col == col);
        let pending = self.pending_sort.is_some_and(|sort| sort.col == col);
        let (sort_mark, sort_label) = match (sort, pending) {
            (_, true) => ("…", label(Msg::TableViewSorting)),
            (
                Some(Sort {
                    descending: false, ..
                }),
                _,
            ) => ("↑", label(Msg::TableViewAscending)),
            (Some(_), _) => ("↓", label(Msg::TableViewDescending)),
            _ => ("↕", label(Msg::TableViewSort)),
        };
        grid_mark(left, self.columns.width(col), HEAD, theme)
            .id(("table-view-header", col))
            .debug_selector(move || format!("table-view-header-{col}"))
            .role(Role::ColumnHeader)
            .aria_column_index(col + 1)
            .aria_label(accessible_name.clone())
            .aria_selected(selected)
            .when(selected, |head| head.bg(rgb(theme.selection)))
            .child(
                div()
                    .id("select-column")
                    .role(Role::Button)
                    .aria_label(format!(
                        "{} {accessible_name}",
                        label(Msg::TableViewSelectColumn)
                    ))
                    .aria_keyshortcuts("Ctrl+Space")
                    .min_w_0()
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .when(self.right[col], |name| name.justify_end())
                    .pl_2()
                    .cursor_pointer()
                    .hover(move |s| s.bg(rgb(theme.hover)))
                    .on_click(w.listener_for(entity, move |this, _, w, cx| {
                        w.focus(&this.focus, cx);
                        this.select_column(col, w, cx);
                    }))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name.to_owned()),
                    ),
            )
            .child(
                div()
                    .id("sort-column")
                    .debug_selector(move || format!("table-view-sort-{col}"))
                    .role(Role::Button)
                    .aria_label(format!("{accessible_name} · {sort_label}"))
                    .aria_keyshortcuts("Alt+S")
                    .tooltip(move |_, cx| {
                        cx.new(|_| TableTip {
                            text: format!("{sort_label} · Alt+S"),
                            theme,
                        })
                        .into()
                    })
                    .flex_none()
                    .w(px(24.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(if sort.is_some() {
                        theme.ink
                    } else {
                        theme.muted
                    }))
                    .cursor_pointer()
                    .hover(move |s| s.bg(rgb(theme.hover)))
                    .on_click(w.listener_for(entity, move |this, _, w, cx| {
                        w.focus(&this.focus, cx);
                        this.sort_by(col, w, cx);
                    }))
                    .child(sort_mark),
            )
            .child(
                div()
                    .id("resize-column")
                    .debug_selector(move || format!("table-view-grip-{col}"))
                    .role(Role::Button)
                    .aria_label(label(Msg::TableViewResize))
                    .aria_keyshortcuts("Alt+Left Alt+Right Alt+Enter")
                    .flex_none()
                    .w(px(GRIP))
                    .h_full()
                    .cursor(CursorStyle::ResizeLeftRight)
                    .hover(move |s| s.bg(rgb(theme.hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        w.listener_for(entity, move |this, e: &MouseDownEvent, w, cx| {
                            if e.click_count == 2 {
                                this.fit(col, cx);
                            } else {
                                this.pointer = Some(Pointer::Resize {
                                    col,
                                    start: e.position.x,
                                    width: this.columns.width(col),
                                });
                            }
                            w.focus(&this.focus, cx);
                            cx.stop_propagation();
                        }),
                    ),
            )
    }

    fn grid_cell(&self, at: Cell, left: f32) -> Stateful<Div> {
        let theme = self.theme;
        let from = model::source_row(&self.order, at.row);
        let cut = self.source.cell_cut(from, at.col);
        let shown = model::shown(self.source.as_ref(), from, at.col, self.locale);
        let selection = self.selection.filter(|selection| selection.contains(at));
        let active = self
            .selection
            .is_some_and(|selection| selection.active == at);
        let matched = self.finding && self.hits.binary_search(&at).is_ok();
        let number = self.right[at.col];
        // A screen reader reads the number itself, without the signs in it.
        let mut words = match cut {
            true => cell_words(&shown, self.locale),
            false => cell_words(self.cell(at), self.locale),
        };
        if cut {
            words.push_str(self.locale.label(Msg::Source(
                ", shortened preview",
                ", bản xem trước đã rút gọn",
            )));
        }
        grid_mark(left, self.columns.width(at.col), ROW, theme)
            .id(("table-view-cell", at.col))
            .debug_selector(move || format!("table-view-cell-{}-{}", at.row, at.col))
            .role(Role::Cell)
            .aria_row_index(at.row + 1)
            .aria_column_index(at.col + 1)
            .aria_label(format!(
                "{}{} · {words}",
                column_letters(at.col),
                at.row + 1
            ))
            .aria_selected(selection.is_some())
            .when(active, |cell| cell.aria_active_descendant())
            .when(selection.is_some(), |cell| cell.bg(rgb(theme.selection)))
            .when(matched && selection.is_none(), |cell| {
                cell.bg(rgb(theme.hover))
            })
            .px_2()
            .child(cell_text(&shown, number, rgb(theme.warning).into()))
            .children(selection.map(|selection| {
                let rows = selection.rows();
                let columns = selection.cols();
                div().absolute().inset_0().when_else(
                    active,
                    |edge| {
                        // All four sides stay inside the lines of the grid.
                        edge.top_0()
                            .right(px(1.))
                            .bottom(px(1.))
                            .left_0()
                            .border_2()
                            .border_color(rgb(theme.focus))
                    },
                    |edge| {
                        edge.border_color(rgb(theme.meaningful_edge))
                            .when(at.row == rows.start, |edge| edge.border_t_1())
                            .when(at.row + 1 == rows.end, |edge| edge.border_b_1())
                            .when(at.col == columns.start, |edge| edge.border_l_1())
                            .when(at.col + 1 == columns.end, |edge| edge.border_r_1())
                    },
                )
            }))
    }

    fn scrollbar(
        &self,
        g: Geometry,
        axis: Axis,
        entity: &Entity<Self>,
        w: &Window,
    ) -> Option<Stateful<Div>> {
        let (from, length) = g.thumb(axis)?;
        let (room, _, _) = g.track(axis);
        let horizontal = matches!(axis, Axis::X);
        let (at, extent, thumb_at, thumb_size) = if horizontal {
            (
                point(NUMBER + g.fixed, HEAD + g.height),
                size(room, TRACK),
                point(from, (TRACK - THUMB) / 2.),
                size(length, THUMB),
            )
        } else {
            (
                point(g.width, HEAD),
                size(TRACK, room),
                point((TRACK - THUMB) / 2., from),
                size(THUMB, length),
            )
        };
        let theme = self.theme;
        Some(
            div()
                .id(if horizontal {
                    "table-view-scroll-x"
                } else {
                    "table-view-scroll-y"
                })
                .debug_selector(move || {
                    if horizontal {
                        "table-view-scroll-x".into()
                    } else {
                        "table-view-scroll-y".into()
                    }
                })
                .absolute()
                .left(px(at.x))
                .top(px(at.y))
                .w(px(extent.width))
                .h(px(extent.height))
                .bg(rgb(theme.panel))
                .on_mouse_down(
                    MouseButton::Left,
                    w.listener_for(entity, move |this, event: &MouseDownEvent, _, cx| {
                        let current = this.geometry.get();
                        let start = current.track_point(current.local(event.position), axis);
                        let (room, max, offset) = current.track(axis);
                        let (from, length) = current.thumb(axis).unwrap_or_default();
                        let offset = if (from..=from + length).contains(&start) {
                            offset
                        } else {
                            ((start - length / 2.) * max / (room - length).max(1.)).clamp(0., max)
                        };
                        this.offset = current.offset();
                        this.scroll_to(horizontal, offset);
                        this.pointer = Some(Pointer::Scroll {
                            horizontal,
                            start,
                            offset,
                        });
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(thumb_at.x))
                        .top(px(thumb_at.y))
                        .w(px(thumb_size.width))
                        .h(px(thumb_size.height))
                        .rounded_full()
                        .bg(rgb(theme.meaningful_edge)),
                ),
        )
    }

    fn press_cell(&mut self, event: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let g = self.geometry.get();
        if let (Some(at), Some(selection)) = (
            g.cell(g.local(event.position), &self.columns),
            self.selection,
        ) {
            w.focus(&self.focus, cx);
            self.select(
                extend_to(selection, at, event.modifiers.shift),
                false,
                w,
                cx,
            );
            self.pointer = Some(Pointer::Selection);
        }
    }

    fn drag(&mut self, event: &MouseMoveEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(pointer) = self.pointer.filter(|_| event.dragging()) else {
            return;
        };
        let g = self.geometry.get();
        let pos = g.local(event.position);
        match pointer {
            Pointer::Selection => {
                let at = point(
                    pos.x.clamp(NUMBER, (g.width - 1.).max(NUMBER)),
                    pos.y.clamp(HEAD, (HEAD + g.height - 1.).max(HEAD)),
                );
                if let (Some(at), Some(selection)) = (g.cell(at, &self.columns), self.selection) {
                    self.select(extend_to(selection, at, true), false, w, cx);
                }
            }
            Pointer::Resize { col, start, width } => {
                self.columns
                    .resize(col, width + f32::from(event.position.x - start));
                cx.notify();
            }
            Pointer::Scroll {
                horizontal,
                start,
                offset,
            } => {
                let axis = if horizontal { Axis::X } else { Axis::Y };
                let (room, max, _) = g.track(axis);
                let (_, length) = g.thumb(axis).unwrap_or_default();
                let delta = g.track_point(pos, axis) - start;
                self.scroll_to(
                    horizontal,
                    (offset + delta * max / (room - length).max(1.)).clamp(0., max),
                );
                cx.notify();
            }
        }
    }

    fn scroll(&mut self, delta: ScrollDelta, shift: bool, cx: &mut Context<Self>) {
        let g = self.geometry.get();
        let mut delta = match delta {
            ScrollDelta::Pixels(p) => point(f32::from(p.x), f32::from(p.y)),
            ScrollDelta::Lines(p) => point(p.x * ROW, p.y * ROW),
        };
        if shift && delta.x == 0. {
            delta = point(delta.y, 0.);
        }
        self.offset = point(
            px((f32::from(self.offset.x).clamp(0., g.max_x) - delta.x).clamp(0., g.max_x)),
            px((f32::from(self.offset.y).clamp(0., g.max_y) - delta.y).clamp(0., g.max_y)),
        );
        cx.notify();
    }

    fn scroll_to(&mut self, horizontal: bool, offset: f32) {
        if horizontal {
            self.offset.x = px(offset);
        } else {
            self.offset.y = px(offset);
        }
    }

    pub(super) fn fit(&mut self, col: usize, cx: &mut Context<Self>) {
        self.columns.resize(
            col,
            model::fit_width(self.source.as_ref(), col, model::SAMPLE * 8, 960.),
        );
        cx.notify();
    }
}

fn row_plane(top: f32, g: Geometry, theme: Theme) -> Div {
    div()
        .absolute()
        .top(px(top))
        .left_0()
        .w(px(g.width))
        .h(px(ROW))
        .border_b_1()
        .border_color(rgb(theme.border))
}

fn scroll_plane(g: Geometry, height: f32) -> Div {
    div()
        .absolute()
        .left(px(NUMBER + g.fixed))
        .top_0()
        .w(px(g.scroll_width()))
        .h(px(height))
        .overflow_hidden()
}

fn grid_mark(left: f32, width: f32, height: f32, theme: Theme) -> Div {
    div()
        .absolute()
        .left(px(left))
        .top_0()
        .w(px(width))
        .h(px(height))
        .border_r_1()
        .border_color(rgb(theme.border))
        .overflow_hidden()
        .flex()
        .items_center()
}
