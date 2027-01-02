//! Read-only spreadsheet view. Row indices and geometry belong to this view.
use crate::{
    catalog::{Locale, Msg},
    style::{Icon, Theme, metrics},
    ui::parts::{Button, Density, Parts},
};
use gpui::{prelude::*, *};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::Relaxed},
};

#[path = "table_view/grid.rs"]
mod grid;
#[path = "table_view/model.rs"]
mod model;
pub(crate) use model::{
    Cell as Index, Selection as RangeSelection, Sort as Order, copy as copy_selection,
    sorted_rows as ordered_indices,
};
#[cfg(test)]
#[path = "table_view/tests.rs"]
mod tests;
use grid::{Geometry, Pointer, Viewport};
use model::{Cell, Columns, Motion, Selection, Sort};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ColumnKind {
    Text,
    Number,
}

/// Cells may be backed by a shared report, a preview, or another immutable
/// table. Return exactly the text this reader is allowed to see.
pub(crate) trait Source: Send + Sync + 'static {
    fn column_count(&self) -> usize;
    fn column_name(&self, column: usize) -> &str;
    fn row_count(&self) -> usize;
    fn cell(&self, row: usize, column: usize) -> &str;

    fn column_cut(&self, _column: usize) -> bool {
        false
    }

    fn cell_cut(&self, _row: usize, _column: usize) -> bool {
        false
    }

    fn allows_copy(&self) -> bool {
        true
    }

    fn column_kind(&self, _column: usize) -> Option<ColumnKind> {
        None
    }
}

#[derive(Default)]
struct Work {
    stop: Arc<AtomicBool>,
    task: Option<Task<()>>,
}

impl Work {
    fn restart(&mut self) -> Arc<AtomicBool> {
        self.stop.store(true, Relaxed);
        self.task = None;
        self.stop = Arc::new(AtomicBool::new(false));
        self.stop.clone()
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

pub(crate) struct TableView {
    source: Arc<dyn Source>,
    locale: Locale,
    theme: Theme,
    focus: FocusHandle,
    tools: [FocusHandle; 4],
    columns: Columns,
    /// The columns of numbers, which are read from their end.
    right: Vec<bool>,
    geometry: std::cell::Cell<Geometry>,
    offset: Point<Pixels>,
    pinned: usize,
    pin_limit: Option<usize>,
    pointer: Option<Pointer>,
    selection: Option<Selection>,
    sum: Option<String>,
    sum_work: Work,
    sort: Option<Sort>,
    pending_sort: Option<Sort>,
    order: Arc<[usize]>,
    sort_work: Work,
    value: Entity<TextareaState>,
    search: Entity<InputState>,
    finding: bool,
    query: String,
    hits: Vec<Cell>,
    hit: Option<usize>,
    search_work: Work,
    searching: bool,
    notice: Option<Msg>,
}

impl TableView {
    pub(crate) fn new(
        source: Arc<dyn Source>,
        pinned: usize,
        locale: Locale,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let columns = Columns::new(model::initial_widths(source.as_ref()));
        let right = model::right_columns(source.as_ref());
        let selection = (source.row_count() > 0 && source.column_count() > 0)
            .then(|| Selection::single(Cell::default()));
        let first = selection.map_or_else(String::new, |_| displayed(source.as_ref(), 0, 0));
        let value = cx.new(|cx| TextareaState::new(window, cx).default_value(first));
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(locale.label(Msg::TableViewFind)));
        cx.subscribe_in(&search, window, |this, input, event, w, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value().to_string();
                if this.query != query {
                    this.query = query;
                    this.find(w, cx);
                }
            }
        })
        .detach();
        let sum = selection.and_then(|selection| {
            model::sum(source.as_ref(), &[], selection, &AtomicBool::new(false))
        });
        Self {
            pinned: pinned.min(source.column_count()),
            pin_limit: None,
            source,
            locale,
            theme,
            focus: cx.focus_handle().tab_stop(true),
            tools: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            columns,
            right,
            geometry: std::cell::Cell::new(Geometry::default()),
            offset: point(px(0.), px(0.)),
            pointer: None,
            selection,
            sum,
            sum_work: Work::default(),
            sort: None,
            pending_sort: None,
            order: Arc::from([]),
            sort_work: Work::default(),
            value,
            search,
            finding: false,
            query: String::new(),
            hits: Vec::new(),
            hit: None,
            search_work: Work::default(),
            searching: false,
            notice: None,
        }
    }

    pub(crate) fn set_appearance(&mut self, locale: Locale, theme: Theme, cx: &mut Context<Self>) {
        if self.locale != locale
            || self.theme.workspace != theme.workspace
            || self.theme.ink != theme.ink
        {
            self.locale = locale;
            self.theme = theme;
            cx.notify();
        }
    }

    pub(crate) fn change_locale(&mut self, locale: Locale, w: &mut Window, cx: &mut Context<Self>) {
        self.locale = locale;
        self.search.update(cx, |search, cx| {
            search.set_placeholder(locale.label(Msg::TableViewFind), w, cx)
        });
        cx.notify();
    }

    /// Escape belongs to Find before its containing screen.
    pub(crate) fn close_find(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.finding {
            return false;
        }
        self.finding = false;
        self.find(w, cx);
        w.focus(&self.focus, cx);
        true
    }

    pub(crate) fn dimensions(&self) -> String {
        dimensions(
            self.locale,
            self.source.row_count(),
            self.source.column_count(),
        )
    }

    fn last(&self) -> Option<Cell> {
        Some(Cell {
            row: self.source.row_count().checked_sub(1)?,
            col: self.source.column_count().checked_sub(1)?,
        })
    }

    fn cell(&self, at: Cell) -> &str {
        self.source
            .cell(model::source_row(&self.order, at.row), at.col)
    }

    fn select(
        &mut self,
        selection: Selection,
        reveal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if reveal {
            self.offset = self.geometry.get().reveal(&self.columns, selection.active);
        }
        if self.selection != Some(selection) {
            let old_active = self.selection.map(|it| it.active);
            self.selection = Some(selection);
            self.notice = None;
            self.sum = None;
            if old_active != Some(selection.active) {
                self.update_value(window, cx);
            }
            let stop = self.sum_work.restart();
            if selection.count() <= model::SAMPLE {
                self.sum = model::sum(self.source.as_ref(), &self.order, selection, &stop);
            } else {
                let source = self.source.clone();
                let order = self.order.clone();
                let work = cx.background_spawn(async move {
                    model::sum(source.as_ref(), &order, selection, &stop)
                });
                self.sum_work.task = Some(cx.spawn(async move |this, cx| {
                    let sum = work.await;
                    let _ = this.update(cx, |this, cx| {
                        this.sum = sum;
                        cx.notify();
                    });
                }));
            }
        }
        cx.notify();
    }

    fn update_value(&mut self, window: &mut Window, cx: &mut App) {
        let text = self.selection.map_or_else(String::new, |s| {
            displayed(
                self.source.as_ref(),
                model::source_row(&self.order, s.active.row),
                s.active.col,
            )
        });
        self.value
            .update(cx, |value, cx| value.set_value(text, window, cx));
    }

    fn move_selection(
        &mut self,
        motion: Motion,
        extend: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let (Some(selection), Some(last)) = (self.selection, self.last()) {
            let at = motion.destination(selection.active, last, self.geometry.get().page());
            self.select(extend_to(selection, at, extend), true, w, cx);
        }
    }

    /// A full view owns its sort, independent of the dock below it.
    pub(crate) fn snapshot(
        &self,
    ) -> (
        Vec<String>,
        impl ExactSizeIterator<Item = Vec<String>> + Send + use<>,
    ) {
        let source = self.source.clone();
        let order = self.order.clone();
        let columns = 0..source.column_count();
        let names = columns
            .clone()
            .map(|c| source.column_name(c).to_owned())
            .collect();
        let rows = (0..source.row_count()).map(move |row| {
            let at = model::source_row(&order, row);
            columns
                .clone()
                .map(|c| source.cell(at, c).to_owned())
                .collect()
        });
        (names, rows)
    }

    fn sort_by(&mut self, col: usize, w: &mut Window, cx: &mut Context<Self>) {
        let current = self
            .pending_sort
            .or(self.sort)
            .filter(|sort| sort.col == col);
        let sort = match current {
            Some(Sort {
                descending: true, ..
            }) => None,
            Some(_) => Some(Sort {
                col,
                descending: true,
            }),
            None => Some(Sort {
                col,
                descending: false,
            }),
        };
        let stop = self.sort_work.restart();
        self.pending_sort = sort;
        let Some(sort) = sort else {
            self.apply_sort(None, Arc::from([]), w, cx);
            return;
        };
        let source = self.source.clone();
        let work =
            cx.background_spawn(async move { model::sorted_rows(source.as_ref(), sort, &stop) });
        self.sort_work.task = Some(cx.spawn_in(w, async move |this, cx| {
            let order = work.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.apply_sort(Some(sort), order.into(), w, cx)
            });
        }));
        cx.notify();
    }

    fn apply_sort(
        &mut self,
        sort: Option<Sort>,
        order: Arc<[usize]>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sort = sort;
        self.pending_sort = None;
        self.order = order;
        // Selections are rectangles in the view. After reordering, keep only
        // the active coordinate and read its value from the new order.
        if let Some(selection) = self.selection.take() {
            self.select(Selection::single(selection.active), false, w, cx);
        }
        self.find(w, cx);
    }

    fn find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.hits.clear();
        self.hit = None;
        let stop = self.search_work.restart();
        self.searching = !self.query.is_empty() && self.finding;
        if self.searching {
            let source = self.source.clone();
            let order = self.order.clone();
            let query = self.query.clone();
            let timer = cx
                .background_executor()
                .timer(std::time::Duration::from_millis(120));
            self.search_work.task = Some(cx.spawn_in(w, async move |this, cx| {
                timer.await;
                let found = cx
                    .background_spawn(async move {
                        model::matches(source.as_ref(), &order, &query, &stop)
                    })
                    .await;
                let _ = this.update_in(cx, |this, w, cx| {
                    this.searching = false;
                    this.hits = found;
                    this.step_match(false, w, cx);
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }

    fn step_match(&mut self, reverse: bool, w: &mut Window, cx: &mut Context<Self>) {
        let len = self.hits.len();
        if len == 0 {
            return;
        }
        let next = match self.hit {
            Some(hit) if reverse => (hit + len - 1) % len,
            Some(hit) => (hit + 1) % len,
            None => {
                let active = self.selection.map_or(Cell::default(), |s| s.active);
                self.hits.partition_point(|&at| at < active) % len
            }
        };
        self.hit = Some(next);
        self.select(Selection::single(self.hits[next]), true, w, cx);
    }

    fn pin(&mut self, cx: &mut Context<Self>) {
        self.pinned = if self.pinned == 0 {
            self.selection.map_or(1, |s| s.active.col + 1)
        } else {
            0
        };
        let geometry = self.geometry.get().repin(self);
        let limited = geometry.pinned() < self.pinned;
        self.pinned = geometry.pinned();
        self.offset = self
            .selection
            .map_or(self.offset, |s| geometry.reveal(&self.columns, s.active));
        self.geometry.set(geometry);
        self.pin_limit = limited.then_some(self.pinned);
        cx.notify();
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub(crate) fn tab_stops(&self, cx: &App) -> Vec<FocusHandle> {
        let mut stops = Vec::new();
        if self.source.allows_copy() {
            stops.push(self.value.focus_handle(cx));
        }
        stops.extend([self.tools[0].clone(), self.tools[1].clone()]);
        if self.finding {
            stops.push(self.search.focus_handle(cx));
            if !self.hits.is_empty() {
                stops.extend(self.tools[2..].iter().cloned());
            }
        }
        stops.push(self.focus.clone());
        stops
    }

    pub(crate) fn open_find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.finding = true;
        w.focus(&self.search.focus_handle(cx), cx);
        self.find(w, cx);
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if !self.source.allows_copy() {
            self.notice = Some(Msg::TableViewCopyUnavailable);
            cx.notify();
            return;
        }
        if let Some(selection) = self.selection {
            self.notice = Some(
                match model::copy(self.source.as_ref(), &self.order, selection) {
                    Ok((text, formulas)) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        if formulas == 0 {
                            Msg::TableViewCopied
                        } else {
                            Msg::TableViewCopiedFormulas
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::FileTooLarge => {
                        Msg::TableViewCopyLimit
                    }
                    Err(_) => Msg::TableViewCopyInvalid,
                },
            );
            cx.notify();
        }
    }

    fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let Modifiers {
            control,
            shift,
            alt,
            platform,
            ..
        } = key.modifiers;
        if event.prefer_character_input || platform || (alt && control) {
            return;
        }
        match (key.key.as_str(), control, alt) {
            ("escape", false, false) if !shift && self.finding => {
                self.close_find(w, cx);
            }
            ("f", true, false) if !shift => {
                self.open_find(w, cx);
            }
            ("enter", false, false)
                if self.finding && self.search.focus_handle(cx).is_focused(w) =>
            {
                self.step_match(shift, w, cx);
            }
            ("f3", false, false) if self.finding => self.step_match(shift, w, cx),
            _ if !self.focus.is_focused(w) => return,
            ("c", true, false) if !shift => self.copy(cx),
            ("a", true, false) if !shift => {
                if let Some(last) = self.last() {
                    self.select(
                        Selection {
                            anchor: Cell::default(),
                            active: last,
                        },
                        false,
                        w,
                        cx,
                    );
                }
            }
            ("space", true, false) if !shift => {
                if let Some(selection) = self.selection {
                    self.select_column(selection.active.col, w, cx);
                }
            }
            ("space", false, false) if shift => {
                if let Some(selection) = self.selection {
                    self.select_row(selection.active.row, w, cx);
                }
            }
            ("s", false, true) if !shift => {
                if let Some(selection) = self.selection {
                    self.sort_by(selection.active.col, w, cx);
                }
            }
            ("left" | "right" | "enter", false, true) if !shift => {
                if let Some(selection) = self.selection {
                    let col = selection.active.col;
                    let width = self.columns.width(col);
                    match key.key.as_str() {
                        "left" => self.columns.resize(col, width - metrics::SPACE_12),
                        "right" => self.columns.resize(col, width + metrics::SPACE_12),
                        _ => self.fit(col, cx),
                    }
                    cx.notify();
                }
            }
            (key, control, false) => {
                let motion = match (key, control) {
                    ("left", false) => Motion::Left,
                    ("right", false) => Motion::Right,
                    ("up", false) => Motion::Up,
                    ("down", false) => Motion::Down,
                    ("home", false) => Motion::Home,
                    ("end", false) => Motion::End,
                    ("home", true) => Motion::First,
                    ("end", true) => Motion::Last,
                    ("pageup", false) => Motion::PageUp,
                    ("pagedown", false) => Motion::PageDown,
                    _ => return,
                };
                self.move_selection(motion, shift, w, cx);
            }
            _ => return,
        }
        w.prevent_default();
        cx.stop_propagation();
    }

    fn select_row(&mut self, row: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(last) = self.last() {
            self.select(
                Selection {
                    anchor: Cell { row, col: last.col },
                    active: Cell { row, col: 0 },
                },
                false,
                w,
                cx,
            );
        }
    }

    fn select_column(&mut self, col: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(last) = self.last() {
            self.select(
                Selection {
                    anchor: Cell { row: last.row, col },
                    active: Cell { row: 0, col },
                },
                false,
                w,
                cx,
            );
        }
    }
}

fn displayed(source: &dyn Source, row: usize, col: usize) -> String {
    let text = source.cell(row, col);
    if source.cell_cut(row, col) {
        format!("{text}…")
    } else {
        text.to_owned()
    }
}

fn extend_to(selection: Selection, at: Cell, extend: bool) -> Selection {
    Selection {
        anchor: if extend { selection.anchor } else { at },
        active: at,
    }
}

pub(crate) fn dimensions(locale: Locale, rows: usize, columns: usize) -> String {
    let rows_label = locale.label(if rows == 1 {
        Msg::TableViewRow
    } else {
        Msg::TableViewRows
    });
    let columns_label = locale.label(if columns == 1 {
        Msg::TableViewColumn
    } else {
        Msg::TableViewColumns
    });
    format!(
        "{} {rows_label} · {} {columns_label}",
        locale.quantity(rows),
        locale.quantity(columns)
    )
}

impl Render for TableView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let field_edge = |focus: FocusHandle| {
            rgb(if focus.is_focused(window) {
                theme.focus
            } else {
                theme.field_edge
            })
        };
        let locale = self.locale;
        let label = |msg| locale.label(msg);
        let parts = Parts::new(theme, Density::Compact);
        let position = self.selection.map_or("—".into(), |s| {
            format!("{}{}", grid::column_letters(s.active.col), s.active.row + 1)
        });
        let selected = self.selection.map_or(0, Selection::count);
        let count = format!(
            "{} {}",
            locale.quantity(selected),
            label(if selected == 1 {
                Msg::TableViewSelectedOne
            } else {
                Msg::TableViewSelectedMany
            })
        );
        let matches = if self.searching {
            label(Msg::TableViewSearching).into()
        } else {
            let count = self.hits.len();
            let noun = label(if count == 1 {
                Msg::TableViewMatch
            } else {
                Msg::TableViewMatches
            });
            self.hit.map_or_else(
                || format!("{} {noun}", locale.quantity(count)),
                |at| {
                    format!(
                        "{} / {} {noun}",
                        locale.quantity(at + 1),
                        locale.quantity(count)
                    )
                },
            )
        };
        let pin = if self.pinned == 0 {
            Msg::TableViewPin
        } else {
            Msg::TableViewUnpin
        };
        div()
            .id("table-view")
            .key_context(crate::ui::studio_kit_local_table_escape_context())
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(rgb(theme.workspace))
            .capture_key_down(cx.listener(Self::key))
            .capture_any_mouse_up(cx.listener(|this, _, _, _| this.pointer = None))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .child(
                        div()
                            .id("table-view-position")
                            .role(Role::Label)
                            .aria_label(format!("{} {position}", label(Msg::TableViewActiveCell)))
                            .min_w(px(52.))
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(position),
                    )
                    .child(
                        div().min_w_0().flex_1().when_else(self.source.allows_copy(), |field| field.child(
                            Textarea::new(&self.value)
                                .h(px(metrics::FIELD))
                                .appearance(false)
                                .border_1()
                                .border_color(field_edge(self.value.focus_handle(cx)))
                                .rounded(px(metrics::CONTROL_RADIUS))
                                .readonly(true)
                                .aria_label(label(Msg::TableViewCellValue))
                                .accessibility_id("table-view-value"),
                        ), |field| field.child(
                            div().id("table-view-value-readonly")
                                .role(Role::Label)
                                .aria_label(format!("{} · {} · {}", label(Msg::TableViewCellValue), self.value.read(cx).value(), label(Msg::TableViewCopyUnavailable)))
                                .h(px(metrics::FIELD)).overflow_hidden()
                                .child(self.value.read(cx).value().to_string()),
                        )),
                    )
                    .child(
                        toolbar_button(
                            parts,
                            "table-view-find",
                            label(Msg::TableViewFind),
                            Icon::Search,
                            Some("Ctrl+F"),
                            theme,
                        )
                        .track_focus(&self.tools[0])
                        .aria_expanded(self.finding)
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.finding = !this.finding;
                            let focus = if this.finding {
                                this.search.focus_handle(cx)
                            } else {
                                this.focus.clone()
                            };
                            w.focus(&focus, cx);
                            this.find(w, cx);
                        })),
                    )
                    .child(
                        toolbar_button(parts, "table-view-pin", label(pin), Icon::Pin, None, theme)
                            .aria_description(label(Msg::Source(
                                "Freeze through the active column. The number of frozen columns is limited to leave room for scrolling.",
                                "Cố định đến cột đang chọn. Giới hạn số cột cố định để còn chỗ cuộn.",
                            )))
                            .track_focus(&self.tools[1])
                            .aria_toggled(if self.pinned == 0 {
                                Toggled::False
                            } else {
                                Toggled::True
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.pin(cx))),
                    ),
            )
            .when(self.finding, |view| {
                view.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_1()
                        .border_b_1()
                        .border_color(rgb(theme.border))
                        .child(
                            div().min_w_0().flex_1().max_w(px(320.)).child(
                                Input::new(&self.search)
                                    .appearance(false)
                                    .border_1()
                                    .border_color(field_edge(self.search.focus_handle(cx)))
                                    .rounded(px(metrics::CONTROL_RADIUS))
                                    .aria_label(label(Msg::TableViewFind))
                                    .accessibility_id("table-view-query"),
                            ),
                        )
                        .child(status(parts, "table-view-matches", matches))
                        .children([true, false].map(|reverse| {
                            let (id, word, icon, shortcut) = if reverse {
                                (
                                    "table-view-prev",
                                    Msg::TableViewPrevious,
                                    Icon::Back,
                                    "Shift+F3",
                                )
                            } else {
                                ("table-view-next", Msg::TableViewNext, Icon::Right, "F3")
                            };
                            let button = if self.hits.is_empty() {
                                parts.state(crate::ui::parts::State::Disabled(label(
                                    Msg::TableViewNoMatches,
                                )))
                            } else {
                                parts
                            };
                            toolbar_button(button, id, label(word), icon, Some(shortcut), theme)
                                .when(!self.hits.is_empty(), |button| {
                                    button
                                        .track_focus(&self.tools[if reverse { 2 } else { 3 }])
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.step_match(reverse, w, cx)
                                        }))
                                })
                        })),
                )
            })
            .child(div().min_h_0().flex_1().child(Viewport::new(cx.entity())))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .h(px(metrics::BUTTON))
                    .border_t_1()
                    .border_color(rgb(theme.border))
                    .child(status(parts, "table-view-selection", count))
                    .children(self.sum.as_ref().map(|sum| {
                        status(
                            parts,
                            "table-view-sum",
                            format!("{} {sum}", label(Msg::TableViewSum)),
                        )
                    }))
                    .children(self.pin_limit.map(|count| {
                        let count = locale.quantity(count);
                        let words = match locale {
                            Locale::En => format!("Freeze limited to {count} columns to leave room for scrolling."),
                            Locale::Vi => format!("Giới hạn cố định {count} cột để còn chỗ cuộn."),
                        };
                        status(parts, "table-view-pin-limit", words)
                    }))
                    .children(
                        self.notice
                            .map(|note| status(parts, "table-view-notice", label(note).to_owned())),
                    ),
            )
    }
}

fn status(parts: Parts<'_>, id: &'static str, words: String) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Status)
        .aria_label(words.clone())
        .child(parts.caption(words))
}

pub(crate) fn toolbar_button(
    parts: Parts<'_>,
    id: &'static str,
    word: &'static str,
    icon: Icon,
    shortcut: Option<&'static str>,
    theme: Theme,
) -> Stateful<Div> {
    let tip = shortcut.map_or_else(|| word.to_owned(), |key| format!("{word} · {key}"));
    parts
        .button(id, Button::Icon, word, Some(icon))
        .debug_selector(move || id.into())
        .when_some(shortcut, |button, key| button.aria_keyshortcuts(key))
        .when(parts.state.available(), |button| {
            button.tooltip(move |_, cx| {
                cx.new(|_| TableTip {
                    text: tip.clone(),
                    theme,
                })
                .into()
            })
        })
}

struct TableTip {
    text: String,
    theme: Theme,
}

impl Render for TableTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(rgb(self.theme.panel))
            .border_1()
            .border_color(rgb(self.theme.border))
            .rounded(px(metrics::CONTROL_RADIUS))
            .px_2()
            .py_1()
            .text_color(rgb(self.theme.ink))
            .text_size(px(metrics::CAPTION))
            .child(self.text.clone())
    }
}
