//! Filter: the rules, whether all or any of them count, and what happens to the
//! rows they are true for.
use super::*;
#[path = "filter_distribution.rs"]
mod distribution;
use crate::ui::parts::{Button, Density, Parts};
use lensweft_editor::workflow::{
    column_identity::authoring_provider::TypedTableApplyIssue,
    predicate::PredicateOperator,
    typed_table::{
        CellCompare, MAX_TYPED_RULES, MatchingRows, RuleMatch, RuleOperator, RuleValue,
        TypedCondition, TypedRule, TypedTableConfig, TypedTableError, TypedTableIssue,
        saved_typed_table,
    },
};
use lensweft_runtime::csv::DataTable;
use one_table::{ItemField, OneTable};
use rules::{RuleRow, readings};
use std::sync::Arc;
use view::{Choices, Named, Pick, item_card, problem_line};

pub(super) const GIVES: [Gives; 1] = [Gives {
    label: Msg::Source("Name for the result", "Tên của kết quả"),
    name: Msg::Source("Filtered rows", "Hàng đã lọc"),
}];

pub(super) struct Filter {
    pub(super) table: OneTable,
    pub(super) rule_match: RuleMatch,
    pub(super) rows: MatchingRows,
    pub(super) rules: Vec<RuleRow>,
    next_key: usize,
    pub(super) graph_source: Option<(u64, Arc<DataTable>)>,
    pub(super) threshold_focus: FocusHandle,
    /// All, Any, Add a rule, Keep, Remove.
    pub(super) focus: [FocusHandle; 5],
}

impl Filter {
    fn new(table: OneTable, cx: &mut Context<Studio>) -> Self {
        Self {
            table,
            rule_match: RuleMatch::All,
            rows: MatchingRows::Keep,
            rules: Vec::new(),
            next_key: 0,
            graph_source: None,
            threshold_focus: cx.focus_handle().tab_stop(true),
            focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
        }
    }

    pub(super) fn take_table(&mut self, table: OneTable, locale: Locale, cx: &mut Context<Studio>) {
        self.graph_source = None;
        let before = std::mem::replace(&mut self.table, table);
        for rule in &mut self.rules {
            let kind = rule.chosen.follow(&before, &self.table, locale);
            let ways = kind.map(readings).unwrap_or_default();
            if let Some(way) = ways.first().filter(|_| !ways.contains(&rule.compare)) {
                rule.read(*way, locale, cx);
            }
        }
    }

    pub(super) fn is_composing(&self, cx: &App) -> bool {
        let mut values = self.rules.iter().flat_map(|rule| &rule.values);
        values.any(|value| value.input.read(cx).is_composing())
    }

    /// The source, All or Any, each rule, Add a rule, the matching rows.
    pub(super) fn blocks(&self, cx: &App) -> Vec<Vec<FocusHandle>> {
        let [all, any, add, keep, remove] = self.focus.clone();
        let rules = self.rules.iter().map(|rule| rule.stops(cx));
        [vec![self.threshold_focus.clone()]]
            .into_iter()
            .chain((self.rules.len() > 1).then_some(vec![all, any]))
            .chain(rules)
            .chain([vec![add], vec![keep, remove]])
            .collect()
    }

    pub(super) fn part_focus(&self, key: usize, part: Part) -> Option<FocusHandle> {
        let rule = self.rules.iter().find(|rule| rule.key == key)?;
        rule.part_focus(part)
    }

    /// The column first; with a column it is the value that is wrong.
    pub(super) fn wrong_part(&self, at: usize, cx: &App) -> Option<FocusHandle> {
        let rule = self.rules.get(at)?;
        match (&rule.chosen.column, &rule.chosen.missing) {
            (Some(_), None) => rule.wrong_value(cx).or(Some(rule.focus[2].clone())),
            _ => Some(rule.focus[0].clone()),
        }
    }

    pub(super) fn rule_mut(&mut self, key: usize) -> Option<&mut RuleRow> {
        self.rules.iter_mut().find(|rule| rule.key == key)
    }

    /// Take the rule out, and say where the keyboard goes.
    pub(super) fn remove_rule(&mut self, key: usize) -> Option<FocusHandle> {
        let at = self.rules.iter().position(|rule| rule.key == key)?;
        self.rules.remove(at);
        // To the rule that took its place, or the one before.
        let next = self.rules.get(at).or(self.rules.last());
        Some(next.map_or(&self.focus[2], |rule| &rule.focus[3]).clone())
    }

    fn add_rule(&mut self, locale: Locale, cx: &mut Context<Studio>) -> FocusHandle {
        let mut rule = RuleRow::new(self.next_key, locale, cx);
        rule.quiet_values(cx);
        let first = rule.focus[0].clone();
        self.next_key += 1;
        self.rules.push(rule);
        first
    }

    pub(super) fn config(&self, locale: Locale, cx: &App) -> Result<TypedTableConfig, Problem> {
        let mut rules = Vec::with_capacity(self.rules.len());
        for (at, row) in self.rules.iter().enumerate() {
            let wrong = || Problem {
                at: Spot::Item(at),
                words: locale.label(CHOOSE_COLUMN),
            };
            let rule = row.rule(cx).ok_or_else(wrong)?;
            if Column::find(&self.table.columns, Some(&rule.column)).is_none() {
                return Err(wrong());
            }
            if let Some(words) = row.point_problem(cx) {
                return Err(Problem {
                    at: Spot::Item(at),
                    words: locale.label(words),
                });
            }
            rules.push(rule);
        }
        Ok(TypedTableConfig::Filter(TypedCondition {
            rule_match: self.rule_match,
            rows: self.rows,
            rules,
        }))
    }

    pub(super) fn refused(&self, issue: TypedTableApplyIssue, locale: Locale) -> Problem {
        match issue {
            TypedTableApplyIssue::Config(error) => {
                let rule = error.at.and_then(|at| self.rules.get(at));
                config_problem(error, rule.map(|rule| rule.compare), locale)
            }
            _ => Problem::form(STALE, locale),
        }
    }

    /// The same rules for the rows that go.
    pub(super) fn turned_around(config: &TypedTableConfig) -> Option<TypedTableConfig> {
        let TypedTableConfig::Filter(now) = config else {
            return None;
        };
        let rows = match now.rows {
            MatchingRows::Keep => MatchingRows::Remove,
            MatchingRows::Remove => MatchingRows::Keep,
        };
        let turned = TypedCondition {
            rows,
            ..now.clone()
        };
        Some(TypedTableConfig::Filter(turned))
    }

    /// The name of the column of each rule and how its cells are read, once for
    /// each, where a cell can fail to be read: a text is always one, and whether
    /// a cell is empty can be said of every cell.
    pub(super) fn readings(&self) -> Vec<(String, CellCompare)> {
        let mut read = Vec::new();
        for rule in &self.rules {
            let asks = !matches!(
                rule.operator,
                RuleOperator::IsEmpty | RuleOperator::IsNotEmpty
            );
            let is_text = matches!(rule.compare, CellCompare::Text { .. });
            let Some(at) = Column::find(&self.table.columns, rule.chosen.column.as_ref()) else {
                continue;
            };
            let one = (self.table.columns[at].caption.clone(), rule.compare);
            if asks && !is_text && !read.contains(&one) {
                read.push(one);
            }
        }
        read
    }

    /// The variables that the values of the rules come from.
    pub(super) fn variables(&self) -> impl Iterator<Item = &Id> {
        let values = self.rules.iter().flat_map(|rule| &rule.values);
        values.filter_map(|value| value.variable.as_ref())
    }
}

/// Every value of a rule of version 1 is a text that is compared as it is.
fn first_version(rules: Vec<(ColumnRef, PredicateOperator, String)>) -> TypedCondition {
    let rules = rules.into_iter().map(|(column, operator, text)| TypedRule {
        column,
        compare: CellCompare::Text { ignore_case: false },
        operator: match operator {
            PredicateOperator::Eq => RuleOperator::Is,
            PredicateOperator::Ne => RuleOperator::IsNot,
            PredicateOperator::StartsWith => RuleOperator::StartsWith,
            PredicateOperator::Contains => RuleOperator::Contains,
        },
        values: vec![RuleValue::Literal(text)],
    });
    TypedCondition {
        rule_match: RuleMatch::All,
        rows: MatchingRows::Keep,
        rules: rules.collect(),
    }
}

fn saved_condition(node: &CatalogAction, table: &Id) -> Option<TypedCondition> {
    if let Some(TypedTableConfig::Filter(condition)) = saved_typed_table(node) {
        return Some(condition);
    }
    let Some(lensweft_editor::Input::Json(literal)) = node.bindings().inputs.get("condition")
    else {
        return None;
    };
    lensweft_editor::workflow::predicate::saved_predicate_rules(literal, table).map(first_version)
}

/// What the program found, in words that say what to do.
/// `compare` is how the rule that is wrong reads.
pub(super) fn config_problem(
    error: TypedTableError,
    compare: Option<CellCompare>,
    locale: Locale,
) -> Problem {
    use TypedTableIssue as E;

    let words = match error.issue {
        E::Value => match compare {
            Some(CellCompare::Number(_)) => Msg::Source(
                "Type a number, like 1234.5 or as the column writes it.",
                "Nhập một số, như 1234.5 hoặc như cột viết.",
            ),
            Some(CellCompare::Date(_)) => Msg::Source(
                "Type a day, like 2026-12-31 or as the column writes it.",
                "Nhập một ngày, như 2026-12-31 hoặc như cột viết.",
            ),
            _ => Msg::Source("Type the text to look for.", "Nhập văn bản cần tìm."),
        },
        E::ValueCount => Msg::Source("Type at least one value.", "Nhập ít nhất một giá trị."),
        E::Range => Msg::Source(
            "The first value is larger than the last one.",
            "Giá trị đầu lớn hơn giá trị cuối.",
        ),
        E::Variable => Msg::Source(
            "This data item is unavailable or holds another type. Choose another one.",
            "Mục dữ liệu này không còn hoặc chứa kiểu khác. Hãy chọn mục khác.",
        ),
        E::Column(_) | E::MixedSnapshot | E::Operator => Msg::Source(
            "This column cannot be read like that. Choose the column again.",
            "Không đọc được cột theo cách này. Hãy chọn lại cột.",
        ),
        E::Count => Msg::Source("Add at least one rule.", "Thêm ít nhất một quy tắc."),
        E::TooLarge => Msg::Source(
            "These rules are too long to save. Take out some values.",
            "Các quy tắc quá dài để lưu. Hãy bớt giá trị.",
        ),
        E::Destination => RESULT_GONE,
        _ => STALE,
    };
    let at = match error.at {
        _ if error.issue == E::Destination => Spot::Result(0),
        Some(at) => Spot::Item(at),
        None => Spot::Form,
    };
    Problem {
        at,
        words: locale.label(words),
    }
}

/// What a rule card shows around the question itself.
pub(super) struct RuleCard {
    /// The field with what the rule is about.
    pub(super) subject: Div,
    /// The ways to read it, when there is a choice.
    pub(super) readings: Option<Vec<CellCompare>>,
    /// Whether there is something to compare.
    pub(super) compares: bool,
    pub(super) removes: bool,
}

impl Studio {
    /// Open the form for a step at the place of the popup, or for the saved
    /// step that the popup was opened for.
    pub(in crate::studio) fn open_filter_form(
        &mut self,
        offer: &Rc<Offer>,
        saved: Option<&CatalogAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let locale = offer.locale;
        let condition = saved.and_then(|node| saved_condition(node, &offer.table));
        if saved.is_some() && condition.is_none() {
            return;
        }
        let Some(table) = self.offered_table(offer) else {
            self.table_form_refused(locale, cx);
            return;
        };
        let mut filter = Filter::new(table, cx);
        if let Some(condition) = condition {
            filter.rule_match = condition.rule_match;
            filter.rows = condition.rows;
            self.show_saved_rules(&mut filter, condition.rules, locale, cx);
        } else {
            filter.add_rule(locale, cx);
        }
        self.show_table_form(
            Place::of(offer),
            Kind::Filter(Box::new(filter)),
            saved,
            window,
            cx,
        );
    }

    /// The rules as they were saved. A column that is not there any more keeps
    /// its old name, and nothing else is put in its place.
    fn show_saved_rules(
        &self,
        filter: &mut Filter,
        rules: Vec<TypedRule>,
        locale: Locale,
        cx: &mut Context<Self>,
    ) {
        let columns = rules.iter().map(|rule| rule.column.clone()).collect();
        let columns = self.saved_choices(&filter.table, columns, locale);
        for (rule, chosen) in rules.into_iter().zip(columns) {
            let mut row = RuleRow::saved(filter.next_key, rule, locale, cx);
            row.quiet_values(cx);
            row.chosen = chosen;
            filter.next_key += 1;
            filter.rules.push(row);
        }
    }

    /// The variables of one type, for a value that comes from the run.
    pub(super) fn variables_of(&self, kind: Scalar) -> Vec<(Id, String)> {
        let Some(draft) = self.document.editable() else {
            return Vec::new();
        };
        let variables = draft.document().variables();
        let names = file_form::name_counts(variables);
        variables
            .iter()
            .filter(|variable| variable.ty == kind)
            .map(|variable| {
                (
                    variable.id.clone(),
                    file_form::variable_label(variable, &names),
                )
            })
            .collect()
    }

    /// The blocks of the settings, one for each of `Filter::blocks`.
    pub(super) fn filter_settings(
        &self,
        form: &TableForm,
        filter: &Filter,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let locale = form.place.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let [all, any, add, keep, remove] = &filter.focus;
        let every = filter.rule_match == RuleMatch::All;
        let kept = filter.rows == MatchingRows::Keep;
        let full = filter.rules.len() >= MAX_TYPED_RULES;
        let full_words = say(
            "One step has at most 32 rules.",
            "Một bước có tối đa 32 quy tắc.",
        );
        let matching = |rule_match| {
            move |form: &mut TableForm| {
                if let Some(filter) = form.filter_mut() {
                    filter.rule_match = rule_match;
                }
            }
        };
        let rows = |rows| {
            move |form: &mut TableForm| {
                if let Some(filter) = form.filter_mut() {
                    filter.rows = rows;
                }
            }
        };
        let source = self.source_block(form, &filter.table.source, parts, cx);
        let head = self.two_choices(
            say("Rules", "Quy tắc"),
            [
                self.choice_segment(
                    "filter-all",
                    say("All", "Tất cả"),
                    every,
                    all,
                    matching(RuleMatch::All),
                    cx,
                ),
                self.choice_segment(
                    "filter-any",
                    say("Any", "Bất kỳ"),
                    !every,
                    any,
                    matching(RuleMatch::Any),
                    cx,
                ),
            ],
            parts.theme,
        );
        let cards = filter.rules.iter().enumerate().map(|(at, rule)| {
            self.filter_rule(form, filter, at, rule, parts, cx)
                .into_any_element()
        });
        let more = self.add_button(
            "filter-add-rule",
            say("Add a rule", "Thêm quy tắc"),
            full.then_some(full_words),
            add,
            move |form, window, cx| {
                let Some(filter) = form.filter_mut() else {
                    return;
                };
                let first = filter.add_rule(locale, cx);
                let last = filter.rules.len() - 1;
                window.focus(&first, cx);
                form.scroll.scroll_to_item(1 + usize::from(last > 0) + last);
            },
            cx,
        );
        let matched = self.two_choices(
            say("Matching rows", "Hàng khớp"),
            [
                self.choice_segment(
                    "filter-keep",
                    say("Keep", "Giữ"),
                    kept,
                    keep,
                    rows(MatchingRows::Keep),
                    cx,
                ),
                self.choice_segment(
                    "filter-remove",
                    say("Remove", "Bỏ"),
                    !kept,
                    remove,
                    rows(MatchingRows::Remove),
                    cx,
                ),
            ],
            parts.theme,
        );
        let graph = distribution::graph(form, filter, parts, cx);
        let mut blocks = vec![
            div()
                .flex()
                .flex_col()
                .child(source)
                .children(graph)
                .into_any_element(),
        ];
        if filter.rules.len() > 1 {
            blocks.push(head.into_any_element());
        }
        blocks.extend(cards);
        blocks.extend([more.into_any_element(), matched.into_any_element()]);
        blocks
    }

    fn filter_rule(
        &self,
        form: &TableForm,
        filter: &Filter,
        at: usize,
        rule: &RuleRow,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = form.place.locale;
        let key = rule.key;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let name = format!("{} {}", say("Rule", "Quy tắc"), at + 1);
        let choose_column: Pick = Rc::new(move |form, at, _, cx| {
            let locale = form.place.locale;
            let Some(Filter { table, rules, .. }) = form.filter_mut() else {
                return;
            };
            let rule = rules.iter_mut().find(|rule| rule.key == key);
            if let Some((rule, column)) = rule.zip(table.columns.get(at)) {
                rule.choose_column(column, locale, cx);
            }
        });
        let column = self.column_field(
            form,
            (&filter.table, &rule.chosen, |_| true),
            ItemField {
                place: Open::Rule(key, Part::Column),
                id: format!("rule-{key}-column").into(),
                label: format!("{name}, {}", say("column", "cột")).into(),
                focus: &rule.focus[0],
            },
            parts,
            choose_column,
            cx,
        );
        let chosen = Column::find(&filter.table.columns, rule.chosen.column.as_ref());
        let kind = chosen.map_or(Scalar::Text, |at| filter.table.columns[at].kind);
        let card = RuleCard {
            subject: column,
            readings: (!matches!(kind, Scalar::Integer)).then(|| readings(kind)),
            compares: true,
            removes: true,
        };
        self.rule_card(form, at, rule, card, parts, cx)
    }

    /// One rule, of a filter or of an If.
    pub(super) fn rule_card(
        &self,
        form: &TableForm,
        at: usize,
        rule: &RuleRow,
        card: RuleCard,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = form.place.locale;
        let theme = parts.theme;
        let key = rule.key;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let name = format!("{} {}", say("Rule", "Quy tắc"), at + 1);
        let problem = form.problem.as_ref().filter(|p| p.at == Spot::Item(at));
        let named = |part: &str| SharedString::from(format!("{name}, {part}"));
        let id = |part: &str| SharedString::from(format!("rule-{key}-{part}"));

        let [_, reading_focus, operator_focus, remove_focus, more_focus] = &rule.focus;
        let reading = card.readings.map(|ways| {
            self.reading_field(
                form,
                (ways, rule.compare),
                ItemField {
                    place: Open::Rule(key, Part::Reading),
                    id: id("reading"),
                    label: named(say("how to read the cells", "cách đọc ô")),
                    focus: reading_focus,
                },
                parts,
                move |form, way, cx| {
                    let locale = form.place.locale;
                    if let Some(rule) = form.rule_mut(key) {
                        rule.read(way, locale, cx);
                    }
                },
                cx,
            )
        });

        let questions = rules::operators(rule.compare, rule.operator);
        let compare = rule.compare;
        let is_filter = matches!(&form.kind, Kind::Filter(_));
        let words = |operator| {
            SharedString::from(match (is_filter, locale, compare, operator) {
                (true, Locale::En, CellCompare::Number(_), RuleOperator::Less) => "less than",
                (true, Locale::En, CellCompare::Number(_), RuleOperator::AtMost) => "at most",
                (true, Locale::En, CellCompare::Number(_), RuleOperator::Greater) => "more than",
                (true, Locale::En, CellCompare::Number(_), RuleOperator::AtLeast) => "at least",
                (true, Locale::En, _, RuleOperator::Between) => "between",
                (true, Locale::En, _, RuleOperator::OneOf) => "is one of",
                _ => operator_words(operator, compare, locale),
            })
        };
        let operator = Choices {
            place: Open::Rule(key, Part::Operator),
            id: id("operator"),
            label: named(say("comparison", "phép so sánh")),
            words: words(rule.operator),
            chosen: questions.iter().position(|one| *one == rule.operator),
            items: questions.iter().map(|one| words(*one)).collect(),
        };
        let choose_operator: Pick = Rc::new(move |form, at, _, cx| {
            let locale = form.place.locale;
            if let Some((rule, operator)) = form.rule_mut(key).zip(questions.get(at)) {
                rule.ask(*operator, locale, cx);
            }
        });

        let list = |choices, focus, pick| self.choice(form, choices, focus, parts, pick, cx);
        let remove = card.removes.then(|| {
            self.item_button(
                format!("rule-{key}-remove"),
                format!("{} {name}", say("Remove", "Bỏ")),
                Icon::Close.glyph(theme.ink),
                remove_focus,
                move |form, window, cx| {
                    if let Some(next) = form.remove_rule(key) {
                        window.focus(&next, cx);
                    }
                },
                cx,
            )
        });
        let compares = card.compares;
        let mut values = rule
            .values
            .iter()
            .enumerate()
            .filter(|_| compares)
            .map(|(value, _)| self.value_field(form, at, rule, value, parts, cx));
        let several = rule.values.len() > 1;
        let beside = (!several).then(|| values.next()).flatten();
        let below: Vec<_> = values.collect();
        let fields = if is_filter {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().w(px(100.)).flex_none().child(card.subject))
                        .child(div().flex_1().min_w_0().child(list(
                            operator,
                            operator_focus,
                            choose_operator,
                        )))
                        .children(beside.map(|value| div().w(px(64.)).flex_none().child(value)))
                        .children(remove),
                )
                .children(reading)
        } else {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(card.subject)
                        .children(reading)
                        .children(remove),
                )
                .children(compares.then(|| {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .map(|field| match beside {
                                    Some(_) => field.w(px(150.)).flex_none(),
                                    None => field.flex_1().min_w_0(),
                                })
                                .child(list(operator, operator_focus, choose_operator)),
                        )
                        .children(beside.map(|value| div().flex_1().min_w_0().child(value)))
                }))
        };
        item_card(
            format!("rule-{key}"),
            name.clone(),
            problem.is_some(),
            theme,
        )
        .when(is_filter, |card| card.border_0().p_0())
        .child(fields)
        .children(below)
        .when(compares && rule.takes_more_values(), |card| {
            let words = say("Add a value", "Thêm giá trị");
            card.child(
                div().flex().child(
                    Parts::new(theme, Density::Compact)
                        .button(id("add-value"), Button::Quiet, words, Some(Icon::Plus))
                        .debug_selector(move || format!("rule-{key}-add-value"))
                        .track_focus(more_focus)
                        .on_click(cx.listener(move |studio, _, window, cx| {
                            studio.change_table_form(window, cx, |form, window, cx| {
                                let locale = form.place.locale;
                                let Some(rule) = form.rule_mut(key) else {
                                    return;
                                };
                                if rule.add_value(locale, cx)
                                    && let Some(value) = rule.values.last()
                                {
                                    let focus = value.input.focus_handle(cx);
                                    window.focus(&focus, cx);
                                }
                            });
                        })),
                ),
            )
        })
        .children(problem.map(|problem| problem_line("rule-problem", problem.words, theme)))
    }

    /// A text field with a small button that puts a variable in its place.
    fn value_field(
        &self,
        form: &TableForm,
        at: usize,
        rule: &RuleRow,
        value: usize,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let locale = form.place.locale;
        let key = rule.key;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let field = &rule.values[value];
        let name = match rule.operator {
            RuleOperator::Between if value == 0 => say("first value", "giá trị đầu"),
            RuleOperator::Between => say("last value", "giá trị cuối"),
            _ => say("value", "giá trị"),
        };
        let mut label = format!("{} {}, {name}", say("Rule", "Quy tắc"), at + 1);
        if rule.operator == RuleOperator::OneOf {
            label += &format!(" {}", value + 1);
        }
        self.typed_or_chosen(
            form,
            field,
            Named {
                place: Open::Rule(key, Part::Value(value)),
                id: format!("rule-{key}-value-{value}").into(),
                label: label.into(),
                button: say("Use a data item", "Dùng mục dữ liệu"),
                gone: say("Data item not found", "Không tìm thấy mục dữ liệu"),
                icon: Icon::Variable,
                type_again: Some(say("Type a value", "Nhập giá trị")),
                kind: rule.compare.variable_type(),
                items: match &form.kind {
                    Kind::If(condition) => condition.values_of(rule.compare.variable_type()),
                    _ => self.variables_of(rule.compare.variable_type()),
                },
            },
            move |form| form.rule_mut(key)?.values.get_mut(value),
            parts,
            cx,
        )
    }
}
