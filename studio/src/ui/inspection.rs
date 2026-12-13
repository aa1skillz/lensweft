//! Read-only, bounded inspection of a single authorized sample. No result handles.
use crate::{
    catalog::Locale,
    style::{Theme, metrics},
};
use gpui::{
    App, ClipboardItem, Context, Div, Entity, Focusable, KeyDownEvent, Modifiers, SharedString,
    Stateful, Window, canvas, div, prelude::*, px, rgb,
};
use gpui_component::{
    Sizable, Theme as KitTheme, ThemeMode,
    table::{Column, DataTable, TableDelegate, TableState},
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
    cells: Vec<Option<Value<String>>>,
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
                literal(header)
            };
            sample.headers.push((label, grant));
        }
        for &(id, values) in rows.iter().take(ROWS) {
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
            sample.rows.push(Row { id, cells });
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
}

fn bit(row: usize, col: usize) -> u32 {
    1 << (row * COLS + col)
}

impl Grid {
    fn label(&self, row: usize, col: usize) -> String {
        match &self.sample.rows[row].cells[col] {
            None => "•••".into(),
            Some(Value::Text(s)) => s.clone(),
            Some(Value::Integer(n)) => n.to_string(),
            Some(Value::Boolean(true)) => self.locale.label(["True", "Đúng"]).into(),
            Some(Value::Boolean(false)) => self.locale.label(["False", "Sai"]).into(),
            Some(Value::Null) => "NULL".into(),
        }
    }

    fn tsv(&self, row: usize) -> Option<String> {
        self.sample.rows.get(row)?;
        let fields: Vec<_> = self
            .sample
            .headers
            .iter()
            .enumerate()
            .filter(|(col, (_, grant))| {
                *grant == Access::Copy && self.visible.get() & bit(row, *col) != 0
            })
            .map(|(col, _)| self.label(row, col))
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
    if !matches!(
        grid.sample.headers.get(col),
        Some((_, Access::Copy | Access::Display))
    ) {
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

impl TableDelegate for Grid {
    fn columns_count(&self, _: &App) -> usize {
        self.sample.headers.len()
    }
    fn rows_count(&self, _: &App) -> usize {
        self.sample.rows.len()
    }

    fn column(&self, col: usize, _: &App) -> Column {
        let mut name = self.sample.headers[col].0.clone();
        if let Some((index, reverse)) = self.sort
            && index == col
        {
            name.push_str(if reverse { " ↓" } else { " ↑" });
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
        div()
            .id(("heading", col))
            .w_full()
            .truncate()
            .child(self.column(col, cx).name)
            .when(self.sample.headers[col].1 != Access::Hidden, |el| {
                el.cursor_pointer()
                    .on_click(cx.listener(move |state, _, _, cx| sort(state, col, cx)))
            })
    }

    fn render_tr(&mut self, row: usize, _: &mut Window, _: &mut Context<State>) -> Stateful<Div> {
        div()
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
        div().child(self.locale.label(["No rows", "Không có dòng"]))
    }
}

pub struct Inspection(Entity<State>);

impl Inspection {
    pub fn new(sample: Sample, locale: Locale, window: &mut Window, cx: &mut App) -> Self {
        let grid = Grid {
            sample,
            locale,
            visible: Rc::default(),
            sort: None,
        };
        let state = cx.new(|cx| {
            TableState::new(grid, window, cx)
                .col_movable(false)
                .col_selectable(false)
                .sortable(false)
                .loop_selection(false)
        });
        Self(state)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.0.focus_handle(cx), cx);
    }

    /// Same originating scope only. Drop the whole Inspection on a scope change.
    pub fn refresh(&self, sample: Option<Sample>, locale: Locale, cx: &mut App) {
        self.0.update(cx, |state, cx| {
            let id = selected(state);
            let grid = state.delegate_mut();
            grid.locale = locale;
            grid.sort = None;
            if let Some(sample) = sample {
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
        div()
            .size_full()
            .text_size(px(metrics::BODY))
            .child(
                DataTable::new(&state)
                    .with_size(px(height))
                    .accessibility_label(locale.label(["Read-only sample", "Mẫu chỉ đọc"])),
            )
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if !state.focus_handle(cx).is_focused(window)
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
mod tests {
    use super::*;
    use crate::{Fixture, fixture};
    use Value::*;
    use gpui::{TestAppContext, VisualTestContext};

    #[test]
    fn projection_is_bounded_and_permission_is_positional() {
        let text = "ộ".repeat(65);
        let cells = [
            Text(&text[..]),
            Text("secret"),
            Text("007"),
            Null,
            Text("tail"),
        ];
        let rows: Vec<_> = (0..12).map(|id| (id, cells.as_slice())).collect();
        let sample = Sample::new(
            &["id", "id", "id", "hidden", "extra"],
            &[Access::Copy, Access::Hidden, Access::Display],
            &rows,
        )
        .unwrap();
        assert_eq!(sample.rows.len(), ROWS);
        assert_eq!(sample.headers.len(), COLS);
        assert_eq!(sample.headers[1].0, "•••");
        assert_eq!(sample.headers[3].0, "•••");
        assert!(sample.rows.iter().all(|row| row.cells.len() == COLS
            && row.cells[1].is_none()
            && row.cells[3].is_none()));
        assert!(
            matches!(&sample.rows[0].cells[0], Some(Text(s)) if *s == format!("\"{}\"…", "ộ".repeat(64)))
        );
        assert!(Sample::new(&["x"], &[], &rows).is_none());
        assert!(Sample::new(&["x"; 5], &[], &[rows[0], rows[0]]).is_none());
        assert_eq!(literal("=1\t2\n\r"), r#""=1\t2\n\r""#);
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    #[test]
    fn keyboard_sort_refresh_copy_and_revoke() {
        let mut app = TestAppContext::single();
        app.update(|cx| {
            gpui_component::init(cx);
            project_theme(false, cx);
        });
        let (host, cx) = app.add_window_view(Fixture::new);
        let table = host.read_with(cx, |host, _| host.table.0.clone());
        draw(cx);
        #[cfg(debug_assertions)]
        let height =
            |cx: &mut VisualTestContext| cx.debug_bounds("inspection-41").unwrap().size.height;
        #[cfg(debug_assertions)]
        assert_eq!(height(cx), px(36.));
        table.update(cx, |state, cx| state.set_selected_row(0, cx));
        cx.simulate_keystrokes("ctrl-2");
        draw(cx);
        table.read_with(cx, |state, _| {
            assert_eq!(selected(state), Some(41));
            assert_eq!(state.selected_row(), Some(2));
            assert_eq!(state.delegate().label(0, 1), "-2");
        });
        cx.simulate_keystrokes("ctrl-c");
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            "\"007\"\t12"
        );
        cx.simulate_keystrokes("ctrl-2");
        assert_eq!(
            table.read_with(cx, |state, _| state.selected_row()),
            Some(0)
        );
        cx.simulate_keystrokes("f5 f6 f7 f8");
        draw(cx);
        #[cfg(debug_assertions)]
        assert_eq!(height(cx), px(30.));
        table.read_with(cx, |state, cx| {
            assert_eq!(selected(state), Some(41));
            assert_eq!(state.selected_row(), Some(2));
            assert_eq!(state.delegate().column(0, cx).name.as_ref(), "\"Tên\"");
            assert_eq!(state.delegate().label(2, 2), "Đúng");
            assert_eq!(state.delegate().label(1, 2), "NULL");
            assert_eq!(state.delegate().label(0, 0), "\"\"");
            assert_eq!(
                KitTheme::global(cx).colors.table_active,
                rgb(Theme::DARK.selection).into()
            );
        });
        cx.simulate_keystrokes("up ctrl-c");
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            "\"Đỗ, An\"\t3"
        );
        host.update(cx, |host, cx| host.table.refresh(None, Locale::Vi, cx));
        draw(cx);
        assert_eq!(table.read_with(cx, |state, _| selected(state)), None);
        cx.write_to_clipboard(ClipboardItem::new_string("keep".into()));
        cx.simulate_keystrokes("ctrl-c");
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "keep");
        host.update(cx, |host, cx| {
            host.table
                .refresh(Some(fixture(Locale::Vi, false)), Locale::Vi, cx)
        });
        assert_eq!(table.read_with(cx, |state, _| selected(state)), None);
    }

    #[test]
    fn copy_excludes_offscreen_and_newly_denied_cells() {
        let mut app = TestAppContext::single();
        app.update(gpui_component::init);
        let (host, cx) = app.add_window_view(Fixture::new);
        let table = host.read_with(cx, |host, _| host.table.0.clone());
        table.update(cx, |state, cx| state.set_selected_row(0, cx));
        draw(cx);
        let window = cx.windows()[0];
        cx.simulate_window_resize(window, gpui::size(px(225.), px(640.)));
        cx.run_until_parked();
        draw(cx);
        cx.simulate_keystrokes("ctrl-c");
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "\"007\"");
        let masked = Sample::new(&["secret"], &[], &[(41, &[Text("masked")])]);
        host.update(cx, |host, cx| host.table.refresh(masked, Locale::En, cx));
        table.read_with(cx, |state, _| {
            assert_eq!(selected(state), Some(41));
            assert_eq!(state.delegate().tsv(0), None);
        });
        draw(cx);
        cx.write_to_clipboard(ClipboardItem::new_string("keep".into()));
        cx.simulate_keystrokes("ctrl-c");
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "keep");
        let new = Sample::new(&["id"], &[Access::Copy], &[(55, &[Text("changed")])]);
        host.update(cx, |host, cx| host.table.refresh(new, Locale::En, cx));
        assert_eq!(table.read_with(cx, |state, _| selected(state)), None);
    }
}
