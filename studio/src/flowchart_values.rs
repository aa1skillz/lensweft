//! What is known about an authored step, before any run. Never open a file,
//! resolve a binding or stringify an arbitrary input to fill an empty row.
use super::*;
use crate::style::Family;
use lensweft_editor::{
    Input,
    workflow::typed_table::{
        MatchingRows, RuleMatch, RuleOperator, RuleValue, TypedTableConfig, saved_typed_table,
    },
};

struct Line {
    label: String,
    value: String,
    chip: Option<Family>,
    unequal: bool,
}

pub(super) struct Face {
    lines: Vec<Line>,
    output: bool,
    call: bool,
}

// A loop continues on its parent's baseline. Each fork starts separate rows.
pub(super) fn heights(draft: &Draft, nodes: &[Node], locale: Locale) -> HashMap<Id, f32> {
    fn row<'a>(nodes: &'a [Node], rows: &mut Vec<Vec<&'a Node>>, at: usize) {
        for node in nodes {
            rows[at].push(node);
            for (_, body) in node.arms() {
                let lane = if matches!(node, Node::ForEach { .. }) {
                    at
                } else {
                    rows.push(Vec::new());
                    rows.len() - 1
                };
                row(body, rows, lane);
            }
        }
    }
    let mut rows = vec![Vec::new()];
    row(nodes, &mut rows, 0);
    let mut heights = HashMap::new();
    for row in rows {
        let mut tallest = 0_f32;
        for node in &row {
            let named = flowchart_node_output::known(draft, node, locale);
            let face = Face::new(draft, node, named.as_deref(), "", locale);
            let h = 44. + 20. * face.lines.len().max(1) as f32;
            heights.insert(node.id().clone(), h);
            tallest = tallest.max(h);
        }
        if draft.direction() == Orientation::Horizontal {
            for node in row {
                heights.insert(node.id().clone(), tallest);
            }
        }
    }
    heights
}

impl Face {
    pub(super) fn new(
        draft: &Draft,
        node: &Node,
        named: Option<&flowchart_node_output::Named>,
        detail: &str,
        locale: Locale,
    ) -> Self {
        let mut lines = Vec::with_capacity(3);
        let mut add = |label: &str, value: String, chip, unequal| {
            lines.push(Line {
                label: label.into(),
                value,
                chip,
                unequal,
            });
        };
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let mut rules = false;
        if let Node::Call {
            inputs, outputs, ..
        } = node
        {
            let names = |id: &Id| draft.variable_name(id).unwrap_or("…").to_owned();
            let from = inputs
                .values()
                .map(|input| match input {
                    Input::Variable(id) => names(id),
                    _ => say("Fixed value", "Giá trị cố định").to_owned(),
                })
                .collect::<Vec<_>>();
            if !from.is_empty() {
                add(
                    say("In", "Vào"),
                    from.join(" · "),
                    Some(Family::Logic),
                    false,
                );
            }
            if !outputs.is_empty() {
                add(
                    say("Out", "Ra"),
                    outputs.values().map(names).collect::<Vec<_>>().join(" · "),
                    Some(Family::Logic),
                    false,
                );
            }
            rules = !inputs.is_empty() || !outputs.is_empty();
        }
        if let Node::Action {
            action: Action::Catalog(step),
            ..
        } = node
        {
            let inputs = &step.bindings().inputs;
            if let Some(TypedTableConfig::Filter(condition)) = saved_typed_table(step)
                && condition.rows == MatchingRows::Keep
                && condition.rule_match == RuleMatch::All
                && condition.rules.len() <= 2
                && condition
                    .rules
                    .iter()
                    .all(|r| r.column.saved_name().is_some() && r.values.len() == 1)
            {
                for rule in condition.rules {
                    let op = match rule.operator {
                        RuleOperator::Greater => ">",
                        RuleOperator::Less => "<",
                        RuleOperator::Is => "=",
                        RuleOperator::IsNot => "",
                        other => table_form::operator_words(other, rule.compare, locale),
                    };
                    let value = match &rule.values[0] {
                        RuleValue::Literal(v) => table_form::value_words(rule.compare, v),
                        RuleValue::Variable(id) => draft.variable_name(id).unwrap_or("…").into(),
                    };
                    add(
                        rule.column.saved_name().unwrap(),
                        if op.is_empty() {
                            value
                        } else {
                            format!("{op} {value}")
                        },
                        None,
                        rule.operator == RuleOperator::IsNot,
                    );
                }
                rules = true;
            } else if let Some(TypedTableConfig::Sort(keys)) = saved_typed_table(step)
                && (1..=2).contains(&keys.len())
                && keys.iter().all(|key| key.column.saved_name().is_some())
            {
                for key in keys {
                    add(
                        key.column.saved_name().unwrap(),
                        table_form::way_words(key.compare, key.direction, locale).into(),
                        None,
                        false,
                    );
                }
                rules = true;
            } else if let Some(Input::FilePath(path)) = inputs.get("path") {
                if let Some(file) = flowchart_node_output::file_name(path) {
                    add(say("File", "Tệp"), file.into(), None, false);
                } else {
                    add(
                        say("File", "Tệp"),
                        say("Choose a file", "Chọn tệp").into(),
                        Some(Family::File),
                        false,
                    );
                }
                rules = true;
            } else if let Some(Input::Duration(d)) = inputs.get("duration")
                && let Some(millis) = d.milliseconds()
            {
                add(
                    say("Wait", "Chờ"),
                    format!("{} s", f64::from(millis.millis()) / 1000.),
                    None,
                    false,
                );
                rules = true;
            }
        }
        if let Some(named) = named {
            if !rules {
                if let Some(source) = &named.sources {
                    add(say("From", "Từ"), source.clone(), None, false);
                }
                if let Some(what) = &named.what {
                    add("", what.clone(), None, false);
                }
            }
            let names = named
                .results
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>();
            let family = match named.results.as_slice() {
                [(_, ty)] => Some(variables::type_tile(*ty).family),
                _ => None,
            };
            add(say("Gives", "Tạo ra"), names.join(" · "), family, false);
        } else if let Node::ForEach {
            items, item, cells, ..
        } = node
        {
            let name = |id: &Id| draft.variable_name(id).unwrap_or("…").to_owned();
            let each = std::iter::once(name(item))
                .chain(cells.iter().map(|cell| name(&cell.item)))
                .collect::<Vec<_>>();
            add(say("Each", "Mỗi"), each.join(", "), None, false);
            add(say("In", "Trong"), name(items), Some(Family::Table), false);
        } else if !rules {
            let (label, chip) = match node {
                Node::If { .. } | Node::IfV2 { .. } => (say("When", "Khi"), Some(Family::Logic)),
                Node::Action {
                    action: Action::Log { .. },
                    ..
                } => (say("Text", "Văn bản"), None),
                Node::Action {
                    action: Action::Catalog(step),
                    ..
                } if step.bindings().inputs.contains_key("message")
                    || step.message_parts().is_some() =>
                {
                    (say("Text", "Văn bản"), Some(Family::Text))
                }
                _ => ("", None),
            };
            add(label, detail.to_owned(), chip, false);
        }
        Self {
            lines,
            output: named.is_some(),
            call: matches!(node, Node::Call { .. }),
        }
    }

    pub(super) fn observed(mut self, row: Option<&(String, String)>, counts: bool) -> Self {
        if !counts && let Some((label, value)) = row {
            self.lines.pop();
            self.lines.push(Line {
                label: label.clone(),
                value: value.clone(),
                chip: None,
                unequal: false,
            });
        }
        self
    }

    pub(super) fn view(
        mut self,
        step: &str,
        zoom: f32,
        theme: Theme,
        counts: Option<(usize, usize)>,
        locale: Locale,
    ) -> Div {
        let counts = counts.filter(|_| self.output);
        if counts.is_some() {
            self.lines.pop();
        }
        let prefix = if self.call {
            "flowchart-inside"
        } else if self.output {
            "flowchart-node-output"
        } else {
            "flowchart-detail"
        };
        let selector = format!("{prefix}-{step}");
        div()
            .debug_selector(move || selector)
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(3. * zoom))
            .text_size(px(flowchart_paint::caption_size(13., zoom)))
            .line_height(px(17. * zoom))
            .children(self.lines.into_iter().map(|line| {
                let value = div()
                    .min_w_0()
                    .truncate()
                    .text_ellipsis_middle()
                    .when_some(line.chip, |v, family| {
                        let tone = theme.tone(family);
                        v.rounded(px(5. * zoom))
                            .px(px(6. * zoom))
                            .bg(rgb(tone.fill))
                            .text_color(rgb(tone.ink))
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .child(line.value);
                div()
                    .flex()
                    .items_center()
                    .w_full()
                    .gap(px(5. * zoom))
                    .when(!line.label.is_empty(), |row| {
                        row.justify_between().child(
                            div()
                                .max_w(gpui::relative(0.46))
                                .truncate()
                                .text_color(rgb(theme.muted))
                                .child(line.label),
                        )
                    })
                    .child(if line.unequal {
                        div()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(4. * zoom))
                            .child(not_equal(zoom, theme.ink))
                            .child(value)
                    } else {
                        value
                    })
            }))
            .when_some(counts, |face, (kept, removed)| {
                let share = kept as f32 / (kept + removed).max(1) as f32;
                let selector = format!("filter-counts-{step}");
                face.child(
                    div()
                        .debug_selector(move || selector)
                        .flex()
                        .items_center()
                        .gap(px(5. * zoom))
                        .child(format!(
                            "{} {kept}",
                            locale.label(Msg::Source("Kept", "Giữ"))
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h(px(4.))
                                .rounded_full()
                                .overflow_hidden()
                                .bg(rgb(theme.control_outline))
                                .child(
                                    div()
                                        .h_full()
                                        .w(gpui::relative(share))
                                        .bg(rgb(theme.success)),
                                ),
                        )
                        .child(format!(
                            "{} {removed}",
                            locale.label(Msg::Source("Removed", "Bỏ"))
                        )),
                )
            })
    }
}

// The accessible step description still spells out the comparison. Draw its
// three strokes here so a text face without the mathematical sign works too.
fn not_equal(zoom: f32, ink: u32) -> impl IntoElement {
    let scale = flowchart_paint::letters(zoom);
    gpui::canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let at = |x: f32, y: f32| bounds.origin + point(px(x * scale), px(y * scale));
            let mut path = gpui::PathBuilder::stroke(px(1.4 * scale));
            for y in [4., 8.] {
                path.move_to(at(1., y));
                path.line_to(at(11., y));
            }
            path.move_to(at(3., 11.));
            path.line_to(at(9., 1.));
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(ink));
            }
        },
    )
    .size(px(12. * scale))
    .flex_none()
}
