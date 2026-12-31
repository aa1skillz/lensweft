//! What a saved step does, in a few rows of Properties, and the one way to
//! change it: the form that added it.
use super::*;
use crate::catalog::Msg;

const EDIT: Msg = Msg::Source("Edit step", "Sửa bước");
/// The longest label of a summary stays on one line.
const LABEL_WIDTH: f32 = 112.;

/// A press or a key on the button.
pub(super) type Open = Rc<dyn Fn(&mut Studio, &mut Window, &mut Context<Studio>)>;

pub(super) struct Row {
    pub(super) label: Msg,
    pub(super) value: SharedString,
    /// A variable or a table has its sign, what is typed is plain text.
    pub(super) icon: Option<Icon>,
    /// The ink of its thread on the canvas, when it has one.
    pub(super) ink: Option<u32>,
    /// Its name lights that thread while the pointer is on it.
    pub(super) table: Option<Id>,
    /// More than the row has room for.
    pub(super) tip: Option<SharedString>,
    /// A sentence, which can go on in a second line.
    pub(super) two_lines: bool,
}

pub(super) fn rows(rows: Vec<Row>, locale: Locale, theme: Theme, cx: &Context<Studio>) -> Div {
    let rows = rows.into_iter().map(|row| {
        let label = locale.label(row.label);
        let value = row.value;
        let spoken = row.tip.clone().unwrap_or_else(|| value.clone());
        div()
            .id(SharedString::from(format!(
                "step-summary-{}",
                Locale::En.label(row.label)
            )))
            .debug_selector({
                let label = Locale::En.label(row.label);
                move || format!("step-summary-{label}")
            })
            .role(Role::Note)
            .aria_label(format!("{label}: {spoken}"))
            .flex()
            .items_center()
            .min_w_0()
            .min_h(px(30.))
            .when(row.two_lines, |row| row.py(px(6.)))
            .gap_2()
            .child(
                div()
                    .flex_none()
                    .w(px(LABEL_WIDTH))
                    .text_color(rgb(theme.muted))
                    .child(label),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap(px(6.))
                    .when(row.icon.is_some(), |name| {
                        name.font_weight(FontWeight::MEDIUM)
                    })
                    .children(row.icon.map(|icon| {
                        let ink = row.ink.unwrap_or(theme.muted);
                        icon.glyph(ink).flex_none()
                    }))
                    .child(div().min_w_0().map(|text| match row.two_lines {
                        true => text.line_clamp(2).child(value),
                        false => text.truncate().child(value),
                    })),
            )
            .when_some(row.tip, |row, tip| row.tooltip(commands::tip(theme, &tip)))
            .when_some(row.table, |row, table| {
                row.on_hover(cx.listener(move |s, on: &bool, _, cx| {
                    s.light_table(&table, *on, cx);
                }))
            })
    });
    div().flex().flex_col().min_w_0().children(rows)
}

impl Studio {
    /// One name for it at every step. The card itself opens the form as well.
    pub(super) fn edit_step_button(
        &self,
        selector: &'static str,
        open: Open,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let label = self.locale.label(EDIT);
        let bounds = self.edit_all_bounds.clone();
        let key = open.clone();
        let button = button(theme, selector)
            .debug_selector(move || selector.into())
            .track_focus(&self.edit_all_focus)
            .key_context("ActivateChoice")
            .relative()
            .child(
                canvas(
                    move |current, _, _| bounds.set(Some(current.dilate(px(1.)))),
                    |_, (), _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .aria_label(label)
            .flex_none()
            .gap(px(6.))
            .px_3()
            .justify_center()
            .bg(rgb(theme.workspace))
            .border_color(rgb(theme.button_edge))
            .child(Icon::Edit.glyph(theme.ink))
            .child(label)
            .on_click(cx.listener(move |studio, _, window, cx| open(studio, window, cx)))
            .on_action(cx.listener(move |studio, _: &ActivateChoice, window, cx| {
                key(studio, window, cx);
            }));
        div().flex().child(button)
    }
}
