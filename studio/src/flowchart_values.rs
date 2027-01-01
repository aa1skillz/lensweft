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
}

pub(super) struct Face {
    lines: Vec<Line>,
    output: bool,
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
        let mut add = |label: &str, value: String, chip| {
            lines.push(Line {
                label: label.into(),
                value,
                chip,
            });
        };
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let mut rules = false;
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
                        // Spell this out, even on a system font missing the glyph.
                        other => table_form::operator_words(other, rule.compare, locale),
                    };
                    let value = match &rule.values[0] {
                        RuleValue::Literal(v) => table_form::value_words(rule.compare, v),
                        RuleValue::Variable(id) => draft.variable_name(id).unwrap_or("…").into(),
                    };
                    add(
                        rule.column.saved_name().unwrap(),
                        format!("{op} {value}"),
                        None,
                    );
                }
                rules = true;
            } else if let Some(Input::FilePath(path)) = inputs.get("path") {
                if let Some(file) = flowchart_node_output::file_name(path) {
                    add(say("File", "Tệp"), file.into(), None);
                } else {
                    add(
                        say("File", "Tệp"),
                        say("Choose a file", "Chọn tệp").into(),
                        Some(Family::File),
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
                );
                rules = true;
            }
        }
        if let Some(named) = named {
            if !rules {
                if let Some(source) = &named.sources {
                    add(say("From", "Từ"), source.clone(), None);
                }
                if let Some(what) = &named.what {
                    add("", what.clone(), None);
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
            add(say("Gives", "Tạo ra"), names.join(" · "), family);
        } else if !rules {
            let (label, chip) = match node {
                Node::If { .. } | Node::IfV2 { .. } => (say("When", "Khi"), Some(Family::Logic)),
                Node::ForEach { .. } => (say("In", "Trong"), Some(Family::Table)),
                _ => ("", None),
            };
            add(label, detail.to_owned(), chip);
        }
        Self {
            lines,
            output: named.is_some(),
        }
    }

    pub(super) fn view(self, step: &str, zoom: f32, theme: Theme) -> Div {
        let prefix = if self.output {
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
                    .child(value)
            }))
    }
}
