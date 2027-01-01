//! Stage content reads only the current draft. The form retains its controls,
//! validation, saved binding checks and command transaction.
use super::*;
#[path = "scalar_stage.rs"]
mod scalar_stage;
#[path = "text_change.rs"]
mod text_change;
use crate::ui::form_controls::{Stage, stage_for};

pub(super) fn render(
    form: &BindingForm,
    locale: Locale,
    theme: Theme,
    cx: &Context<Studio>,
) -> Option<AnyElement> {
    match stage_for(form.entry.id, form.entry.version) {
        Stage::TextChange => text_change::render(form, locale, theme, cx),
        Stage::Scalar => scalar_stage::render(form, locale, theme, cx),
        Stage::Date if form.entry.id == "date.add" => {
            let literal = |key: &str| {
                form.rows
                    .iter()
                    .find(|row| row.field.key == key && row.field.role == FieldRole::Input)?
                    .literal()
                    .map(|input| input.read(cx).value())
            };
            let day = lensweft_editor::Date::from_wire(literal("value")?)?;
            let amount = literal("amount")?.parse().ok()?;
            if literal("unit")? != "day" {
                return None;
            }
            let result = day.checked_add_days(amount)?;
            Some(
                div()
                    .flex_none()
                    .text_size(px(22.))
                    .text_color(rgb(theme.ink))
                    .child(format!("{day} → {result}"))
                    .into_any_element(),
            )
        }
        _ => None,
    }
}
