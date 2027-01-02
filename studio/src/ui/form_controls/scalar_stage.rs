//! Display only. Use the same typed numeric parser and checked operations
//! as authoring. Unresolved references and unset choices have no value.
use super::instrument::*;
use super::*;
use lensweft_editor::scalar_ops::{ScalarLiteralRefusal as Refusal, ScalarOperation as Op};

/// Freeze the scale for the gesture. Dropping outside the strip leaves the
/// draft untouched, and a new form cannot receive a drag from an old editor.
struct BoundDrag {
    input: Entity<TextInput>,
    low: i64,
    high: i64,
    next: Rc<std::cell::Cell<i64>>,
}
struct BoundLabel(Rc<std::cell::Cell<i64>>, Theme);
impl gpui::Render for BoundLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded_md()
            .p_1()
            .bg(rgb(self.1.panel))
            .text_color(rgb(self.1.ink))
            .child(self.0.get().to_string())
    }
}
fn at_position(left: i64, right: i64, fraction: f32) -> i64 {
    // Interpolate in i128, including the entire signed range.
    let part = (fraction.clamp(0., 1.) * 1_000_000.).round() as i128;
    (left as i128 + ((right as i128 - left as i128) * part + 500_000) / 1_000_000) as i64
}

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
    let (form, locale, t) = (ui.form, ui.locale, ui.t);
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
            grouped(n, locale)
        }
        Answer::Boolean(b) => boolean(b).to_owned(),
        Answer::Unknown => String::new(),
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

    let keys = op.input_keys();
    let unary = keys.len() == 1;
    let numeric = op.output_integer();
    let width = |key| 58. + 10. * ui.text(key).map_or(1, |s| s.chars().count().max(1)) as f32;
    let compact = numeric
        && !ledger
        && keys.iter().map(|k| width(*k)).sum::<f32>()
            + if unary { 30. } else { 62. }
            + if error {
                0.
            } else {
                15. * (label.chars().count() as f32)
            }
            < 300.;
    let mut layout = column().debug_selector(|| "scalar-stage".into());
    let mut equation = line();
    let mut inline = false;
    if op == Op::Clamp {
        let mut scale = None;
        if let [
            Some(Input::Integer(v)),
            Some(Input::Integer(lo)),
            Some(Input::Integer(hi)),
        ] = values.as_slice()
            && lo <= hi
        {
            let start = *lo.min(v) as i128;
            let span = (*hi.max(v) as i128 - start).max(1) as f32;
            let pos = |n: i64| 0.03 + 0.94 * (n as i128 - start) as f32 / span;
            let left = *lo.min(v);
            let right = *hi.max(v);
            let handle = |key: &'static str, n: i64, low: i64, high: i64| -> Option<_> {
                let input = ui.row(key)?.1.literal()?.clone();
                let drag = BoundDrag {
                    input,
                    low,
                    high,
                    next: Rc::new(std::cell::Cell::new(n)),
                };
                Some(
                    div()
                        .id(key)
                        .cursor_pointer()
                        .on_drag(drag, move |drag, _, _, c| {
                            c.new(|_| BoundLabel(drag.next.clone(), t))
                        })
                        .absolute()
                        .left(gpui::relative(pos(n)))
                        .ml(px(-6.))
                        .top(px(-5.))
                        .size(px(13.))
                        .rounded_full()
                        .border_2()
                        .border_color(rgb(t.accent))
                        .bg(rgb(t.panel)),
                )
            };
            // The last painted handle gets the drag when the two overlap.
            let min = handle("min", *lo, left, *hi)?;
            let max = handle("max", *hi, *lo, right)?;
            let handles = if lo == hi && v < lo {
                [max, min]
            } else {
                [min, max]
            };
            let strip = div()
                .id("limit-strip")
                .debug_selector(|| "limit-strip".into())
                .relative()
                .h(px(28.))
                .on_drag_move(move |e: &gpui::DragMoveEvent<BoundDrag>, _, c| {
                    let drag = e.drag(c);
                    let x = (e.event.position.x - e.bounds.left()) / e.bounds.size.width;
                    let n = at_position(left, right, (x - 0.03) / 0.94);
                    drag.next.set(n.clamp(drag.low, drag.high));
                })
                .on_drop(ui.cx.listener(|s, drag: &BoundDrag, w, c| {
                    use gpui::EntityInputHandler;
                    let Some(Phase::Bindings(f)) = s.picker.as_ref().map(|p| &p.phase) else {
                        return;
                    };
                    if !w.is_window_active()
                        || s.file_busy
                        || f.composing(c)
                        || !f
                            .rows
                            .iter()
                            .any(|r| r.literal() == Some(&drag.input) && r.selected().is_none())
                    {
                        return;
                    }
                    w.focus(&drag.input.focus_handle(c), c);
                    drag.input.update(c, |input, c| {
                        let value = drag.next.get().to_string();
                        if value != input.value() {
                            input.replace_text_in_range(Some(0..input.value().len()), &value, w, c);
                        }
                    });
                    c.notify();
                }));
            let compact_limits = keys
                .iter()
                .all(|key| ui.text(key).is_some_and(|s| s.len() <= 4));
            if compact_limits {
                scale = Some((pos(*lo), pos(*hi)));
                let mark = pos(*v).clamp(0.16, 0.84);
                layout = layout.gap(px(5.)).child(
                    div().relative().h(px(61.)).child(
                        column()
                            .gap_1()
                            .child(ui.field("value")?)
                            .child(
                                div()
                                    .text_center()
                                    .text_color(rgb(t.muted))
                                    .child(say("Value", "Giá trị")),
                            )
                            .absolute()
                            .w(px(88.))
                            .left(gpui::relative(mark))
                            .ml(px(-44.)),
                    ),
                );
            } else {
                layout = layout.child(
                    line()
                        .child(say("Value", "Giá trị"))
                        .child(ui.field("value")?.flex_1()),
                );
            }
            layout = layout.child(
                strip.child(
                    div()
                        .mt(px(12.))
                        .relative()
                        .h(px(4.))
                        .rounded_full()
                        .bg(rgb(t.border))
                        .child(
                            div()
                                .absolute()
                                .left(gpui::relative(pos(*lo)))
                                .w(gpui::relative(pos(*hi) - pos(*lo)))
                                .h_full()
                                .bg(rgb(t.accent)),
                        )
                        .children(handles)
                        .child(
                            div()
                                .absolute()
                                .left(gpui::relative(pos(*v)))
                                .top(px(-13.))
                                .ml(px(-1.))
                                .w(px(2.))
                                .h(px(24.))
                                .bg(rgb(t.ink)),
                        ),
                ),
            );
        }
        if let Some((left, right)) = scale {
            let a = left.clamp(0.16, 0.48);
            let b = right.clamp(0.52, 0.84).max(a + 0.34);
            let mut bounds = div().relative().h(px(63.));
            for (key, caption, x) in [
                ("min", say("Minimum", "Nhỏ nhất"), a),
                ("max", say("Maximum", "Lớn nhất"), b),
            ] {
                bounds = bounds.child(
                    div()
                        .absolute()
                        .left(gpui::relative(x))
                        .ml(px(-44.))
                        .w(px(88.))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(ui.field(key)?)
                        .child(div().text_center().text_color(rgb(t.muted)).child(caption)),
                );
            }
            layout = layout.child(bounds);
            if let Some(Input::Integer(n)) = &values[0] {
                return Some(
                    layout
                        .child(
                            line()
                                .mt(px(12.))
                                .child(say("Keep", "Giữ"))
                                .child(grouped(*n, locale))
                                .child("→")
                                .child(instrument::answer().child(label)),
                        )
                        .into_any_element(),
                );
            }
        } else {
            if !matches!(values.as_slice(),[Some(Input::Integer(_)),Some(Input::Integer(lo)),Some(Input::Integer(hi))] if lo<=hi)
            {
                layout = layout.child(
                    line()
                        .child(say("Value", "Giá trị"))
                        .child(ui.field("value")?.flex_1()),
                );
            }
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
            layout = layout.child(bounds);
        }
    } else if compact {
        inline = true;
        for (i, &key) in keys.iter().enumerate() {
            if i > 0 {
                equation = equation.child(sign);
            }
            equation = equation.child(ui.field(key)?.w(px(width(key))));
        }
    } else if ledger || unary {
        for (i, &key) in keys.iter().enumerate() {
            layout = layout.child(
                line()
                    .when(i > 0, |d| d.child(sign))
                    .child(ui.field(key)?.flex_1()),
            );
        }
    } else {
        layout = layout.child(
            line()
                .child(ui.field("left")?.flex_1())
                .child(sign)
                .child(ui.field("right")?.flex_1()),
        );
    }
    if inline && (error || label.is_empty()) {
        layout = layout.child(equation);
        equation = line();
    }
    if error {
        layout = layout
            .gap(px(7.))
            .child(div().text_color(rgb(t.danger)).child(label));
    } else if !label.is_empty() {
        let result = instrument::answer()
            .when(label.chars().count() > 14, |d| d.text_size(px(15.)))
            .child(label);
        equation = equation
            .when(!inline, |d| {
                d.border_t_1().border_color(rgb(t.border)).pt(px(9.))
            })
            .child(if unary { "→" } else { "=" })
            .child(result);
        layout = layout.child(equation);
        if let Some(n) = remainder {
            layout = layout
                .gap(px(7.))
                .child(div().text_color(rgb(t.muted)).child(match locale {
                    Locale::En => format!("{n} left over"),
                    Locale::Vi => format!("Dư {n}"),
                }));
        }
    }
    Some(layout.into_any_element())
}

#[test]
fn scalar_stage_checked_and_unknown() {
    assert_eq!(at_position(i64::MIN, i64::MAX, 0.), i64::MIN);
    assert_eq!(at_position(i64::MIN, i64::MAX, 1.), i64::MAX);
    assert_eq!(at_position(-40, 80, 0.5), 20);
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
