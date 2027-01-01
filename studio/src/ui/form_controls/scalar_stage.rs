//! Display only. Use the same typed numeric parser and checked operations
//! as authoring. Unresolved references and unset choices have no value.
use super::*;
use gpui::{App, FontWeight};
use lensweft_editor::scalar_ops::{ScalarLiteralRefusal as Refusal, ScalarOperation as Op};

#[derive(Debug, PartialEq)]
enum Answer {
    Number(i64, Option<i64>),
    Boolean(bool),
    Error(Refusal),
    Unknown,
}

fn evaluate(op: Op, values: &[Option<Input>]) -> Answer {
    let keys = op.input_keys();
    if values.len() != keys.len() {
        return Answer::Unknown;
    }
    if let Some(reason) =
        op.literal_refusal_for(|key| values[keys.iter().position(|&k| k == key)?].as_ref())
    {
        return Answer::Error(reason);
    }
    if op.output_integer() {
        let Some(numbers) = values
            .iter()
            .map(|v| match v {
                Some(Input::Integer(n)) => Some(*n),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
        else {
            return Answer::Unknown;
        };
        let Some(n) = op.checked_integer_operands(&numbers) else {
            return Answer::Unknown;
        };
        let rest = if op == Op::Divide {
            Op::Remainder
                .checked_integer_operands(&numbers)
                .filter(|v| *v != 0)
        } else {
            None
        };
        return Answer::Number(n, rest);
    }
    let result = match values {
        [Some(Input::Boolean(a)), Some(Input::Boolean(b))] => op.boolean(*a, Some(*b)),
        [Some(Input::Boolean(a))] => op.boolean(*a, None),
        _ => None,
    };
    result.map_or(Answer::Unknown, Answer::Boolean)
}

pub(super) fn render(form: &BindingForm, locale: Locale, t: Theme, cx: &App) -> Option<AnyElement> {
    let op = Op::from_identity(form.entry.id, form.entry.version)?;
    let sign = match op {
        Op::Add => "+",
        Op::Subtract => "−",
        Op::Multiply => "×",
        Op::Divide => "÷",
        Op::Remainder => "mod",
        Op::And => locale.label(Msg::Source("and", "và")),
        Op::Or => locale.label(Msg::Source("or", "hoặc")),
        Op::Not => "",
        _ => return None,
    };
    let boolean = |v| {
        locale.label(if v {
            Msg::Source("Yes", "Có")
        } else {
            Msg::Source("No", "Không")
        })
    };
    let mut operands = Vec::new();
    let mut values = Vec::new();
    let mut ledger = false;
    for key in op.input_keys() {
        let row = form
            .rows
            .iter()
            .find(|r| r.field.role == FieldRole::Input && r.field.key == *key)?;
        let (word, value) = if let Some((_, name)) = row.selected() {
            (field_anatomy::bare(name).to_owned(), None)
        } else if op.boolean_input(key) {
            match row.option() {
                Some(s @ ("true" | "false")) => (
                    boolean(s == "true").to_owned(),
                    Some(Input::Boolean(s == "true")),
                ),
                _ => (locale.label(Msg::Source("Choose", "Chọn")).to_owned(), None),
            }
        } else {
            let input = row.literal()?.read(cx);
            if input.is_composing() {
                return None;
            }
            let raw = input.value();
            if raw.is_empty() {
                return None;
            }
            (raw.to_owned(), Some(pure::integer(row.field, raw).ok()?))
        };
        ledger |= word.chars().count() > 6;
        let tone = t.tone(if op.output_integer() {
            crate::style::Family::Number
        } else {
            crate::style::Family::Logic
        });
        let bound = row.selected().is_some();
        operands.push(
            div()
                .min_w_0()
                .truncate()
                .rounded(px(8.))
                .px(px(10.))
                .py(px(7.))
                .bg(rgb(if bound { tone.fill } else { t.panel }))
                .text_color(rgb(if bound { tone.ink } else { t.ink }))
                .child(word),
        );
        values.push(value);
    }
    let answer = evaluate(op, &values);
    let error = matches!(answer, Answer::Error(_));
    let mut remainder = None;
    let label = match answer {
        Answer::Number(n, rest) => {
            remainder = rest;
            n.to_string()
        }
        Answer::Boolean(b) => boolean(b).to_owned(),
        Answer::Unknown => form
            .made_words(cx)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| locale.label(Msg::Source("Result", "Kết quả")).to_owned()),
        Answer::Error(reason) => locale
            .label(match reason {
                Refusal::ZeroDivisor => {
                    Msg::Source("Choose a divisor other than zero.", "Chọn số chia khác 0.")
                }
                Refusal::ResultOverflow => {
                    Msg::Source("Result out of range.", "Kết quả nằm ngoài phạm vi.")
                }
                Refusal::InvertedBounds => Msg::Source("Check the limits.", "Kiểm tra giới hạn."),
            })
            .to_owned(),
    };
    ledger |= error || label.chars().count() > 6;
    let mut layout = div()
        .flex()
        .min_w_0()
        .flex_none()
        .gap(px(9.))
        .when(ledger, |d| d.flex_col().items_start())
        .when(!ledger, |d| d.items_center());
    for (i, operand) in operands.into_iter().enumerate() {
        layout = layout.child(
            div()
                .flex()
                .min_w_0()
                .max_w_full()
                .items_center()
                .gap(px(9.))
                .when(i > 0, |d| d.child(sign))
                .child(operand),
        );
    }
    layout = layout.child(
        div()
            .flex()
            .min_w_0()
            .max_w_full()
            .gap(px(9.))
            .items_center()
            .when(!error, |d| d.child(if op == Op::Not { "→" } else { "=" }))
            .child(
                div()
                    .min_w_0()
                    .when(!error, |d| {
                        d.truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(if label.len() > 14 { 17. } else { 24. }))
                    })
                    .when(error, |d| d.text_color(rgb(t.danger)))
                    .child(label),
            ),
    );
    if let Some(n) = remainder {
        let note = match locale {
            Locale::En => format!("{n} left over"),
            Locale::Vi => format!("Dư {n}"),
        };
        return Some(
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(5.))
                .child(layout)
                .child(div().text_color(rgb(t.muted)).child(note))
                .into_any_element(),
        );
    }
    Some(layout.into_any_element())
}

#[test]
fn scalar_stage_checked_and_unknown() {
    let n = |x| Some(Input::Integer(x));
    let b = |x| Some(Input::Boolean(x));
    assert_eq!(
        evaluate(Op::Divide, &[n(85), n(2)]),
        Answer::Number(42, Some(1))
    );
    assert_eq!(
        evaluate(Op::Divide, &[None, n(0)]),
        Answer::Error(Refusal::ZeroDivisor)
    );
    assert_eq!(
        evaluate(Op::Add, &[n(i64::MAX), n(1)]),
        Answer::Error(Refusal::ResultOverflow)
    );
    assert_eq!(evaluate(Op::Multiply, &[None, n(42)]), Answer::Unknown);
    assert_eq!(evaluate(Op::And, &[b(false), None]), Answer::Unknown);
    assert_eq!(
        evaluate(Op::Or, &[b(true), b(false)]),
        Answer::Boolean(true)
    );
    assert_eq!(evaluate(Op::Not, &[b(false)]), Answer::Boolean(true));
}
