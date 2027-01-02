//! The consequence of the current rule, using data from the finished preview.
use super::*;
use lensweft_runtime::csv::DataTable;

pub(super) const NEED_ROWS: Msg = Msg::Source(
    "Choose a table that has rows to see the effect",
    "Chọn bảng có hàng để xem kết quả",
);

#[derive(Default)]
pub(super) struct Effect {
    pub(super) title: Option<SharedString>,
    pub(super) detail: Option<SharedString>,
    pub(super) sorted_by: Option<String>,
    pub(super) sort_ties: Option<bool>,
    pub(super) bars: Option<Bars>,
    pub(super) empty_keys: Option<bool>,
    pub(super) join_counts: Option<[usize; 2]>,
    pub(super) column_values: Vec<(String, String)>,
    pub(super) source_values: Vec<(String, String)>,
    pub(super) empty_calculations: Vec<(String, usize)>,
}

pub(super) struct Bars {
    calculation: String,
    groups: Vec<(String, String, f32)>,
    more: usize,
}

impl Bars {
    pub(super) fn from_groups(table: &DataTable, keys: usize) -> Option<Self> {
        const SHOWN: usize = 6;
        let calculation = table.columns().nth(keys)?.name.to_owned();
        let groups: Vec<_> = table
            .rows()
            .iter()
            .take(SHOWN)
            .filter_map(|row| {
                let cells = row.cells();
                let value = cells.get(keys)?;
                let height = value
                    .parse::<f32>()
                    .ok()
                    .filter(|height| height.is_finite())?;
                Some((cells[..keys].join(" · "), value.clone(), height.abs()))
            })
            .collect();
        (!groups.is_empty()).then(|| Self {
            calculation,
            groups,
            more: table.rows().len().saturating_sub(SHOWN),
        })
    }

    fn view(&self, locale: Locale, theme: Theme) -> Div {
        let highest = self
            .groups
            .iter()
            .map(|(_, _, height)| *height)
            .fold(0., f32::max);
        let detail = |text: String| {
            div()
                .text_size(px(metrics::CAPTION))
                .text_color(rgb(theme.muted))
                .child(text)
        };
        let empty = locale.label(Msg::Source("Empty", "Trống"));
        div()
            .debug_selector(|| "group-effect-bars".into())
            .flex()
            .flex_col()
            .gap_1()
            .child(detail(run_results::readable(&self.calculation)))
            .children(self.groups.iter().map(|(name, value, height)| {
                let name = if name.is_empty() {
                    empty.to_owned()
                } else {
                    run_results::readable(name)
                };
                let fraction = if highest == 0. { 0. } else { height / highest };
                line()
                    .child(detail(name).w(px(94.)).truncate())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(px(6.))
                            .rounded(px(metrics::CHIP_RADIUS))
                            .bg(rgb(theme.panel))
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(fraction))
                                    .rounded(px(metrics::CHIP_RADIUS))
                                    .bg(rgb(theme.tone(crate::style::Family::Table).ink)),
                            ),
                    )
                    .child(detail(locale.grouped(value)).min_w(px(36.)).text_right())
            }))
            .children((self.more > 0).then(|| {
                let more = locale.quantity(self.more);
                detail(match locale {
                    Locale::En => format!("and {more} more"),
                    Locale::Vi => format!("và {more} nhóm khác"),
                })
            }))
    }
}

pub(super) fn settings(form: &TableForm, theme: Theme) -> Option<Div> {
    let effect = &form.preview.shown.as_ref()?.effect;
    let words = effect.title.as_ref()?;
    Some(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(title(words.clone(), theme))
            .children(effect.detail.as_ref().map(|detail| {
                div()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(detail.clone())
            }))
            .children(
                effect
                    .bars
                    .as_ref()
                    .map(|bars| bars.view(form.place.locale, theme)),
            ),
    )
}

pub(super) fn title(words: impl Into<SharedString>, theme: Theme) -> Stateful<Div> {
    let words = words.into();
    div()
        .id("table-form-effect")
        .debug_selector(|| "table-form-effect".into())
        .role(Role::Status)
        .aria_label(words.clone())
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(metrics::HEADING))
        .line_height(px(metrics::HEADING_LINE))
        .text_color(rgb(theme.ink))
        .child(words)
}

pub(super) fn sentence(id: String, name: String) -> Stateful<Div> {
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id)
        .role(Role::Group)
        .aria_label(name)
        .flex()
        .flex_none()
        .flex_col()
        .gap_1()
}

pub(super) fn line() -> Div {
    div().flex().items_center().min_w_0().gap_2()
}

#[derive(Clone, Copy)]
pub(super) enum Reorder {
    Earlier,
    Later,
    Before(usize),
}

#[derive(Clone)]
struct Drag {
    key: usize,
    own: Rc<()>,
    name: String,
    theme: Theme,
}

impl Render for Drag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(rgb(self.theme.panel))
            .rounded(px(metrics::CHIP_RADIUS))
            .px_2()
            .py_1()
            .child(self.name.clone())
    }
}

impl Studio {
    pub(super) fn rule_grip(
        &self,
        form: &TableForm,
        (id, name): (String, String),
        (key, position, len): (usize, usize, usize),
        focus: &FocusHandle,
        reorder: fn(&mut TableForm, usize, Reorder, &mut Window, &mut Context<Self>),
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        use crate::ui::parts::{Button, Density, Parts};

        let theme = self.theme();
        let locale = form.place.locale;
        let label = locale.label(Msg::Source("Reorder", "Đổi thứ tự"));
        let hint = locale.label(Msg::Source("Alt+Up or Alt+Down", "Alt+Lên hoặc Alt+Xuống"));
        let own = form.preview.own.clone();
        let origin = own.clone();
        let target = own.clone();
        let focus = focus.clone();
        let keyboard = focus.clone();
        let click = focus.clone();
        let tip = format!("{label} {name} · {hint}");
        Parts::new(theme, Density::Compact)
            .button(
                SharedString::from(id.clone()),
                Button::Icon,
                tip.clone(),
                None,
            )
            .debug_selector(move || id)
            .track_focus(&focus)
            .size(px(26.))
            .flex_none()
            .p_0()
            .text_color(rgb(theme.muted))
            .child("⠿")
            .tooltip(commands::tip(theme, &tip))
            .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| w.focus(&click, cx))
            .on_drag(
                Drag {
                    key,
                    own,
                    name,
                    theme,
                },
                |drag, _, _, cx| cx.new(|_| drag.clone()),
            )
            .drag_over::<Drag>(move |style, drag, _, _| {
                if Rc::ptr_eq(&target, &drag.own) && drag.key != key {
                    style.bg(rgb(theme.selection))
                } else {
                    style
                }
            })
            .on_drop(cx.listener(move |studio, drag: &Drag, w, cx| {
                if Rc::ptr_eq(&origin, &drag.own) && drag.key != key {
                    studio.change_table_form(w, cx, |form, w, cx| {
                        reorder(form, drag.key, Reorder::Before(key), w, cx);
                    });
                }
            }))
            .on_key_down(
                cx.listener(move |studio, event: &gpui::KeyDownEvent, w, cx| {
                    if !keyboard.is_focused(w)
                        || event.keystroke.modifiers != gpui::Modifiers::alt()
                    {
                        return;
                    }
                    let change = match event.keystroke.key.as_str() {
                        "up" if position > 0 => Reorder::Earlier,
                        "down" if position + 1 < len => Reorder::Later,
                        _ => return,
                    };
                    w.prevent_default();
                    cx.stop_propagation();
                    studio
                        .change_table_form(w, cx, |form, w, cx| reorder(form, key, change, w, cx));
                }),
            )
    }
}

pub(super) fn preview_kind(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Sort(_) | Kind::Group(_) | Kind::Join(_) | Kind::Shape(_)
    )
}
