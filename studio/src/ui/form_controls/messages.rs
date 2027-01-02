//! Authoring only. The specimen has no run, timer or prompt callbacks.
use super::{instrument::*, *};

pub(super) fn render(ui: &Instrument<'_, '_>) -> Option<AnyElement> {
    let t = ui.t;
    let mut surface = column()
        .gap(px(9.))
        .p(px(12.))
        .rounded(px(12.))
        .border_1()
        .border_color(rgb(t.border))
        .bg(rgb(t.panel))
        .debug_selector(|| "message-stage".into());
    match ui.form.entry.id {
        "system.confirm" => {
            let mut choices = line();
            for word in [Msg::Source("Yes", "Có"), Msg::Source("No", "Không")] {
                choices = choices.child(
                    div()
                        .flex_1()
                        .rounded(px(7.))
                        .border_1()
                        .border_color(rgb(t.border))
                        .bg(rgb(t.workspace))
                        .py(px(7.))
                        .text_center()
                        .child(ui.locale.label(word)),
                );
            }
            surface = surface.child(ui.field("message")?).child(choices);
        }
        "system.notify" => {
            surface = surface
                .child(div().pl(px(12.)).text_color(rgb(t.muted)).child("Lensweft"))
                .child(ui.field("title")?)
                .child(ui.field("message")?);
        }
        "system.log" => surface = surface.child(ui.field("message")?),
        _ => return None,
    }
    Some(surface.into_any_element())
}
