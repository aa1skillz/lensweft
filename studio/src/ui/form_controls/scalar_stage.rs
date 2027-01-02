//! Display only. Use the same typed numeric parser and checked operations
//! as authoring. Unresolved references and unset choices have no value.
use super::instrument::*;
use super::*;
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

pub(super) fn render(ui: &Instrument<'_, '_>) -> Option<AnyElement> {
    let (form, locale, t, cx) = (ui.form, ui.locale, ui.t, ui.cx);
    let op = Op::from_identity(form.entry.id, form.entry.version)?;
    let say = |en, vi| locale.label(Msg::Source(en, vi));
    let sign = match op {
        Op::Add => "+",
        Op::Subtract => "−",
        Op::Multiply => "×",
        Op::Divide => "÷",
        Op::Remainder => "mod",
        Op::Min | Op::Max | Op::Or => say("or", "hoặc"),
        Op::And => say("and", "và"),
        Op::Abs | Op::Negate | Op::Not | Op::Clamp => "",
        Op::Compare => return None,
    };
    let boolean = |b| {
        if b {
            say("Yes", "Có")
        } else {
            say("No", "Không")
        }
    };
    let mut ledger = false;
    let mut values = Vec::new();
    for &key in op.input_keys() {
        let (_, row) = ui.row(key)?;
        let raw = ui.text(key);
        ledger |= row.selected().is_some() || raw.is_some_and(|s| s.chars().count() > 6);
        values.push(raw.and_then(|word| {
            if op.boolean_input(key) {
                word.parse().ok().map(Input::Boolean)
            } else {
                pure::integer(row.field, word).ok()
            }
        }));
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

    let mut layout = column()
        .gap(px(10.))
        .debug_selector(|| "scalar-stage".into());
    if op == Op::Clamp {
        let mut bounds = line().items_start();
        for (key, name) in [
            ("min", say("Minimum", "Nhỏ nhất")),
            ("max", say("Maximum", "Lớn nhất")),
        ] {
            bounds = bounds.child(
                column()
                    .flex_1()
                    .gap_1()
                    .child(div().text_color(rgb(t.muted)).child(name))
                    .child(ui.field(key)?),
            );
        }
        layout = layout.child(ui.field("value")?).child(bounds);
        if let [
            Some(Input::Integer(v)),
            Some(Input::Integer(lo)),
            Some(Input::Integer(hi)),
        ] = values.as_slice()
            && lo < hi
        {
            let fraction = (*v.clamp(lo, hi) as i128 - *lo as i128) as f32
                / (*hi as i128 - *lo as i128) as f32;
            layout = layout.child(
                div()
                    .mx(px(6.))
                    .relative()
                    .h(px(3.))
                    .bg(rgb(t.border))
                    .child(
                        div()
                            .absolute()
                            .left(gpui::relative(fraction))
                            .ml(px(-5.))
                            .top(px(-4.))
                            .size(px(11.))
                            .rounded_full()
                            .bg(rgb(t.ink)),
                    ),
            );
        }
    } else if ledger || op.input_keys().len() == 1 {
        for (i, &key) in op.input_keys().iter().enumerate() {
            layout = layout.child(
                line()
                    .child(div().w(px(32.)).child(if i == 0 { "" } else { sign }))
                    .child(ui.field(key)?.flex_1()),
            );
        }
    } else {
        layout = layout.child(
            line()
                .items_start()
                .child(ui.field("left")?.flex_1())
                .child(div().pt(px(9.)).child(sign))
                .child(ui.field("right")?.flex_1()),
        );
    }
    let mut result = line()
        .border_t_1()
        .border_color(rgb(t.border))
        .pt(px(10.))
        .child(div().w(px(32.)).child(if error { "" } else { "=" }))
        .child(
            instrument::answer()
                .pl_0()
                .when(error || label.len() > 14, |d| d.text_size(px(15.)))
                .when(error, |d| d.text_color(rgb(t.danger)))
                .child(label),
        );
    if let Some(n) = remainder {
        result = result.child(div().text_color(rgb(t.muted)).child(match locale {
            Locale::En => format!("{n} left over"),
            Locale::Vi => format!("Dư {n}"),
        }));
    }
    Some(layout.child(result).into_any_element())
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
