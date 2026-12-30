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
    /// A variable or a table is a chip, what is typed is plain text.
    pub(super) icon: Option<Icon>,
    /// More than the row has room for.
    pub(super) tip: Option<SharedString>,
}

pub(super) fn rows(rows: Vec<Row>, locale: Locale, theme: Theme) -> Div {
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
            .min_h(px(34.))
            .py_1()
            .gap_2()
            .border_b_1()
            .border_color(rgb(theme.border))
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
                    .when(row.icon.is_some(), |chip| {
                        chip.px_2()
                            .py(px(2.))
                            .rounded(px(metrics::CONTROL_RADIUS))
                            .bg(rgb(theme.canvas))
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .children(row.icon.map(|icon| icon.glyph(theme.muted).flex_none()))
                    .child(div().min_w_0().truncate().child(value)),
            )
            .when_some(row.tip, |row, tip| row.tooltip(commands::tip(theme, &tip)))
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
        let also = Msg::Source("or double-click the step", "hoặc nhấp đúp vào bước");
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(button)
            .child(
                div()
                    .min_w_0()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(self.locale.label(also)),
            )
    }
}
