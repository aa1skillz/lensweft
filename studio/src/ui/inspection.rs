// Read-only, bounded inspection of a single authorized sample. No result handles.
use crate::catalog::Msg;
use crate::value_preview::preview_text;
use crate::{
    catalog::Locale,
    style::{Theme, metrics},
};
use gpui::{
    App, ClipboardItem, Context, Div, Entity, FocusHandle, Focusable, KeyDownEvent, Modifiers,
    Role, SharedString, Stateful, Subscription, Window, canvas, div, prelude::*, px, rgb,
};
use gpui_component::{
    ActiveTheme as _,
    Sizable, Theme as KitTheme, ThemeMode,
    table::{Column, DataTable, TableDelegate, TableState},
    tooltip::Tooltip,
};
use std::{cell::Cell, rc::Rc};

const ROWS: usize = 8;
const COLS: usize = 4;
const CHARS: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Hidden,
    Display,
    Copy,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Value<T> {
    Null,
    Boolean(bool),
    Integer(i64),
    Text(T),
}

fn literal(s: &str) -> String {
    let mut chars = s.chars();
    let prefix: String = chars.by_ref().take(CHARS).collect();
    let mut out = format!("{prefix:?}");
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

struct Row {
    id: u64,
    // Stable IDs identify rows, but need not be ordered like the input.
    source_index: usize,
    cells: Vec<Option<Value<String>>>,
    // Visual encoding is separate from incumbent bounded sort/copy data.
    preview_cells: Vec<Option<String>>,
}

pub struct Sample {
    headers: Vec<(String, Access)>,
    rows: Vec<Row>,
}

impl Sample {
    /// Permission is positional. Omitted permissions deny display and copy.
    /// The caller supplies stable IDs, never inferred from a displayed index.
    pub fn new(
        headers: &[&str],
        access: &[Access],
        rows: &[(u64, &[Value<&str>])],
    ) -> Option<Self> {
        if headers.is_empty() {
            return None;
        }
        let mut sample = Self {
            headers: vec![],
            rows: vec![],
        };
        for (col, header) in headers.iter().take(COLS).enumerate() {
            let grant = access.get(col).copied().unwrap_or(Access::Hidden);
            let label = if grant == Access::Hidden {
                "•••".into()
            } else {
                preview_text(header, CHARS).visible
            };
            sample.headers.push((label, grant));
        }
        for (source_index, &(id, values)) in rows.iter().take(ROWS).enumerate() {
            if values.len() != headers.len() || sample.rows.iter().any(|row| row.id == id) {
                return None;
            }
            let cells = values
                .iter()
                .zip(&sample.headers)
                .map(|(value, (_, grant))| {
                    (*grant != Access::Hidden).then(|| match *value {
                        Value::Null => Value::Null,
                        Value::Boolean(b) => Value::Boolean(b),
                        Value::Integer(n) => Value::Integer(n),
                        Value::Text(s) => Value::Text(literal(s)),
                    })
                })
                .collect();
            let preview_cells = values
                .iter()
                .zip(&sample.headers)
                .map(|(value, (_, grant))| match (value, grant) {
                    (Value::Text(text), Access::Display | Access::Copy) => {
                        Some(preview_text(text, CHARS).visible)
                    }
                    _ => None,
                })
                .collect();
            sample.rows.push(Row {
                id,
                source_index,
                cells,
                preview_cells,
            });
        }
        Some(sample)
    }
}

struct Grid {
    sample: Sample,
    locale: Locale,
    // Kit's virtual range may include overscan. Mark only painted, unclipped cells.
    visible: Rc<Cell<u32>>,
    sort: Option<(usize, bool)>,
    authored_only: bool,
}

fn bit(row: usize, col: usize) -> u32 {
    1 << (row * COLS + col)
}

impl Grid {
    fn sort_shortcut(&self, col: usize) -> Option<&'static str> {
        const KEYS: [&str; COLS] = ["Ctrl+1", "Ctrl+2", "Ctrl+3", "Ctrl+4"];
        if self.authored_only || self.sample.headers.get(col)?.1 == Access::Hidden {
            return None;
        }
        KEYS.get(col).copied()
    }

    fn sort_indicator(&self, col: usize) -> Option<(&'static str, &'static str)> {
        let (index, reverse) = self.sort?;
        if index != col {
            return None;
        }
        Some(if reverse {
            (" ↓", self.locale.label(Msg::SortDescending))
        } else {
            (" ↑", self.locale.label(Msg::SortAscending))
        })
    }

    fn label(&self, row: usize, col: usize) -> String {
        if let Some(preview) = &self.sample.rows[row].preview_cells[col] {
            return preview.clone();
        }
        self.copy_label(row, col)
    }

    fn copy_label(&self, row: usize, col: usize) -> String {
        match &self.sample.rows[row].cells[col] {
            None => "•••".into(),
            Some(Value::Text(s)) => s.clone(),
            Some(Value::Integer(n)) => n.to_string(),
            Some(Value::Boolean(true)) => self.locale.label(Msg::True).into(),
            Some(Value::Boolean(false)) => self.locale.label(Msg::False).into(),
            Some(Value::Null) => "NULL".into(),
        }
    }

    fn authored_use_detail(&self, row: usize) -> Option<String> {
        // Only the real authored-use consumer supplies the Step/Role/Field
        // projection. Never inspect general sample data or masked columns.
        if !self.authored_only
            || ![0, 2, 3].into_iter().all(|column| {
                self.sample
                    .headers
                    .get(column)
                    .is_some_and(|(_, access)| *access == Access::Display)
            })
        {
            return None;
        }
        let [
            Some(Value::Integer(step)),
            _,
            Some(Value::Text(role)),
            Some(Value::Text(field)),
            ..,
        ] = self.sample.rows.get(row)?.cells.as_slice()
        else {
            return None;
        };
        let heading = self
            .locale
            .label(Msg::Source("Selected use", "Nơi dùng đã chọn"));
        Some(format!("{heading} #{step} · {role} · {field}"))
    }

    fn tsv(&self, row: usize) -> Option<String> {
        if self.authored_only {
            return None;
        }
        self.sample.rows.get(row)?;
        let fields: Vec<_> = self
            .sample
            .headers
            .iter()
            .enumerate()
            .filter(|(col, (_, grant))| {
                *grant == Access::Copy && self.visible.get() & bit(row, *col) != 0
            })
            .map(|(col, _)| self.copy_label(row, col))
            .collect();
        (!fields.is_empty()).then(|| fields.join("\t"))
    }
}

type State = TableState<Grid>;

fn selected(state: &State) -> Option<u64> {
    Some(state.delegate().sample.rows.get(state.selected_row()?)?.id)
}

fn restore(state: &mut State, id: Option<u64>, cx: &mut Context<State>) {
    state.delegate().visible.set(0);
    state.refresh(cx);
    if let Some(index) = state
        .delegate()
        .sample
        .rows
        .iter()
        .position(|row| Some(row.id) == id)
    {
        state.set_selected_row(index, cx);
        state.scroll_to_row(index, cx);
    } else {
        state.clear_selection(cx);
    }
    cx.notify();
}

fn sort(state: &mut State, col: usize, cx: &mut Context<State>) {
    let id = selected(state);
    let grid = state.delegate_mut();
    if grid.authored_only
        || !matches!(
            grid.sample.headers.get(col),
            Some((_, Access::Copy | Access::Display))
        )
    {
        return;
    }
    let reverse = grid.sort == Some((col, false));
    grid.sort = Some((col, reverse));
    grid.sample.rows.sort_by(|a, b| {
        let order = a.cells[col].cmp(&b.cells[col]);
        (if reverse { order.reverse() } else { order }).then(a.id.cmp(&b.id))
    });
    restore(state, id, cx);
}

fn source_order(state: &mut State, cx: &mut Context<State>) {
    let id = selected(state);
    let grid = state.delegate_mut();
    if grid.authored_only || grid.sort.take().is_none() {
        return;
    }
    grid.sample
        .rows
        .sort_unstable_by_key(|row| row.source_index);
    restore(state, id, cx);
}

impl TableDelegate for Grid {
    fn columns_count(&self, _: &App) -> usize {
        self.sample.headers.len()
    }
    fn rows_count(&self, _: &App) -> usize {
        self.sample.rows.len()
    }

    fn column(&self, col: usize, _: &App) -> Column {
        let mut name = self.sample.headers[col].0.clone();
        // Kit uses the column name as the accessible label of the heading.
        if let Some((_, hint)) = self.sort_indicator(col) {
            name.push_str(" · ");
            name.push_str(hint);
        }
        Column::new(format!("column-{col}"), name).width(px(160.))
    }

    fn render_header(&mut self, _: &mut Window, _: &mut Context<State>) -> Stateful<Div> {
        self.visible.set(0);
        div().id("inspection-header")
    }

    fn render_th(
        &mut self,
        col: usize,
        _: &mut Window,
        cx: &mut Context<State>,
    ) -> impl IntoElement {
        let name = self.sample.headers[col].0.clone();
        let indicator = self.sort_indicator(col);
        // Keep the direction and the positional shortcut visible even when
        // a long heading is ellipsized. The accessible column name stays intact.
        div()
            .id(("heading", col))
            .w_full()
            .flex()
            .items_center()
            .gap_1()
            .overflow_hidden()
            .child(div().flex_1().min_w_0().truncate().child(name))
            .when_some(self.sort_shortcut(col), |el, key| {
                let arrow = indicator.map_or("", |(arrow, _)| arrow);
                el.cursor_pointer()
                    .on_click(cx.listener(move |state, _, _, cx| sort(state, col, cx)))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(metrics::CAPTION))
                            .whitespace_nowrap()
                            .child(format!("{key}{arrow}")),
                    )
            })
            .when_some(indicator, |el, (_, hint)| {
                el.tooltip(move |window, cx| Tooltip::new(hint).build(window, cx))
            })
    }

    fn render_tr(
        &mut self,
        row: usize,
        _: &mut Window,
        cx: &mut Context<State>,
    ) -> Stateful<Div> {
        div()
            .border_color(cx.theme().table_hover)
            .debug_selector(|| format!("inspection-{}", self.sample.rows[row].id))
            .id(("inspection-row", self.sample.rows[row].id))
    }

    fn render_td(
        &mut self,
        row: usize,
        col: usize,
        _: &mut Window,
        _: &mut Context<State>,
    ) -> impl IntoElement {
        let visible = self.visible.clone();
        div()
            .relative()
            .w_full()
            .truncate()
            .child(self.label(row, col))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let mask = window.content_mask().bounds;
                        if bounds.size.width > px(0.)
                            && bounds.size.height > px(0.)
                            && bounds.intersect(&mask) == bounds
                        {
                            visible.set(visible.get() | bit(row, col));
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
    }

    fn cell_label(&self, row: usize, col: usize, _: &App) -> Option<SharedString> {
        Some(self.label(row, col).into())
    }

    fn render_empty(&mut self, _: &mut Window, _: &mut Context<State>) -> impl IntoElement {
        div().child(self.locale.label(Msg::GridEmpty))
    }
}

struct AuthoredUseDetail {
    state: Entity<State>,
    _selection_watch: Subscription,
}

impl Render for AuthoredUseDetail {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let grid = state.delegate();
        let text = state
            .selected_row()
            .and_then(|row| grid.authored_use_detail(row))
            .unwrap_or_else(|| {
                grid.locale
                    .label(Msg::Source(
                        "Select a row to read its role and field.",
                        "Chọn một hàng để xem vai trò và trường.",
                    ))
                    .into()
            });
        div()
            .id("inspection-authored-use-detail")
            .debug_selector(|| "inspection-authored-use-detail".into())
            .role(Role::Status)
            .aria_label(text.clone())
            .flex_none()
            .min_w_0()
            .w_full()
            .h(px(36.))
            .px_1()
            .overflow_hidden()
            .text_size(px(metrics::CAPTION))
            .line_height(px(18.))
            .child(div().min_w_0().line_clamp(2).child(text))
    }
}

pub struct Inspection(Entity<State>, Option<Entity<AuthoredUseDetail>>);

impl Inspection {
    pub fn new(sample: Sample, locale: Locale, window: &mut Window, cx: &mut App) -> Self {
        Self::with_policy(sample, locale, window, cx, false)
    }

    // This file is also included by the standalone inspection fixture, which
    // deliberately retains its existing copy/sort policy.
    #[allow(dead_code, reason = "normal Studio authored-declaration consumer only")]
    pub fn for_authored_uses(
        headers: &[&str],
        rows: &[(u64, &[Value<&str>])],
        locale: Locale,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Self> {
        if headers.len() > COLS || rows.is_empty() || rows.len() > ROWS {
            return None;
        }
        let sample = Sample::new(headers, &[Access::Display; COLS], rows)?;
        Some(Self::with_policy(sample, locale, window, cx, true))
    }

    fn with_policy(
        sample: Sample,
        locale: Locale,
        window: &mut Window,
        cx: &mut App,
        authored_only: bool,
    ) -> Self {
        let grid = Grid {
            sample,
            locale,
            visible: Rc::default(),
            sort: None,
            authored_only,
        };
        let state = cx.new(|cx| {
            TableState::new(grid, window, cx)
                .col_movable(false)
                .col_selectable(false)
                .sortable(false)
                .col_resizable(!authored_only)
                .loop_selection(false)
        });
        let detail = authored_only.then(|| {
            cx.new(|cx| AuthoredUseDetail {
                _selection_watch: cx.observe(&state, |_, _, cx| cx.notify()),
                state: state.clone(),
            })
        });
        Self(state, detail)
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.0.focus_handle(cx)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle(cx), cx);
    }

    /// Same originating scope only. Drop the whole Inspection on a scope change.
    pub fn refresh(&self, sample: Option<Sample>, locale: Locale, cx: &mut App) {
        self.0.update(cx, |state, cx| {
            let id = selected(state);
            let grid = state.delegate_mut();
            grid.locale = locale;
            grid.sort = None;
            if let Some(mut sample) = sample {
                if grid.authored_only {
                    for (_, access) in &mut sample.headers {
                        if *access == Access::Copy {
                            *access = Access::Display;
                        }
                    }
                }
                grid.sample = sample;
            } else {
                grid.sample.rows.clear();
                grid.sample.headers.clear();
            }
            restore(state, id, cx);
        });
    }

    pub fn view(&self, comfortable: bool, cx: &App) -> impl IntoElement + use<> {
        let state = self.0.clone();
        let locale = state.read(cx).delegate().locale;
        let height = if comfortable {
            metrics::ROW_COMFORTABLE
        } else {
            metrics::ROW_COMPACT
        };
        let table = DataTable::new(&state)
            .with_size(px(height))
            .accessibility_label(locale.label(Msg::GridReadOnly));
        let content = if let Some(detail) = &self.1 {
            div()
                .size_full()
                .flex()
                .flex_col()
                .min_h_0()
                .child(div().flex_1().min_h_0().min_w_0().child(table))
                .child(detail.clone())
                .into_any_element()
        } else {
            table.into_any_element()
        };
        div()
            .size_full()
            .text_size(px(metrics::BODY))
            .child(content)
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if state.read(cx).delegate().authored_only
                    || !state.focus_handle(cx).is_focused(window)
                    || key.modifiers != Modifiers::control()
                {
                    return;
                }
                match key.key.as_str() {
                    "c" => {
                        let table = state.read(cx);
                        if let Some(text) = table
                            .selected_row()
                            .and_then(|row| table.delegate().tsv(row))
                        {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        }
                    }
                    "0" => state.update(cx, source_order),
                    "1" | "2" | "3" | "4" => state.update(cx, |table, cx| {
                        sort(table, usize::from(key.key.as_bytes()[0] - b'1'), cx)
                    }),
                    _ => return,
                }
                cx.stop_propagation();
            })
    }
}

pub fn project_theme(dark: bool, cx: &mut App) {
    let (mode, palette) = if dark {
        (ThemeMode::Dark, Theme::DARK)
    } else {
        (ThemeMode::Light, Theme::LIGHT)
    };
    KitTheme::change(mode, None, cx);
    KitTheme::update(cx, |theme| {
        theme.font_size = px(metrics::BODY);
        theme.radius = px(metrics::CONTROL_RADIUS);
        let colors = &mut theme.colors;
        colors.background = rgb(palette.workspace).into();
        colors.foreground = rgb(palette.ink).into();
        colors.border = rgb(palette.border).into();
        colors.ring = rgb(palette.focus).into();
        colors.table = rgb(palette.canvas).into();
        colors.table_head = rgb(palette.panel).into();
        colors.table_head_foreground = rgb(palette.ink).into();
        colors.table_row_border = rgb(palette.border).into();
        colors.table_active = rgb(palette.selection).into();
        colors.table_active_border = rgb(palette.focus).into();
        colors.table_hover = rgb(palette.hover).into();
    });
}

#[cfg(test)]
mod r4_preview_tests {
    use super::*;

    #[test]
    fn r4_inspection_preview_preserves_hidden_copy_and_bounded_sort_projection() {
        let value = "  x\t\u{202e}  ";
        let cells = [
            Value::Text(value),
            Value::Text("hidden"),
            Value::Text(value),
        ];
        let sample = Sample::new(
            &["Copy", "Hidden", "Display"],
            &[Access::Copy, Access::Hidden, Access::Display],
            &[(41, &cells)],
        )
        .unwrap();
        let grid = Grid {
            sample,
            locale: Locale::En,
            visible: Rc::new(Cell::new(u32::MAX)),
            sort: None,
            authored_only: false,
        };
        assert_eq!(grid.label(0, 0), "\"··x[U+0009][U+202E]··\"");
        assert_eq!(grid.label(0, 2), grid.label(0, 0));
        assert_eq!(grid.label(0, 1), "•••");
        assert!(
            grid.sample.rows[0].cells[1].is_none()
                && grid.sample.rows[0].preview_cells[1].is_none()
        );
        assert_eq!(grid.tsv(0), Some(literal(value)));
        assert!(grid.sample.rows[0].cells[0] == Some(Value::Text(literal(value))));
        grid.visible.set(bit(0, 2));
        assert_eq!(grid.tsv(0), None, "display alone must not authorize copy");
    }
}
