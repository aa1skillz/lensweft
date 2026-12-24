//! Filter: the rules, whether all or any of them count, and what happens to the
//! rows they are true for.
use super::*;
use crate::ui::parts::{Button, Density, Parts, State};
use lensweft_editor::workflow::{
    column_identity::authoring_provider::{TypedTableApplyIssue, TypedTableLease, TypedTableVisit},
    predicate::PredicateOperator,
    typed_table::{
        CellCompare, MAX_TYPED_RULES, MatchingRows, RuleMatch, RuleOperator, RuleValue,
        TypedCondition, TypedRule, TypedTableConfig, TypedTableError, TypedTableIssue,
        saved_typed_table,
    },
};
use rules::{RuleRow, readings};
use tabular_authoring::AttachedTabularMetadata;
use view::{Choices, Named, Pick, problem_line};

/// The blocks of the settings above the first rule.
const BEFORE_RULES: usize = 2;

pub(super) const GIVES: [Gives; 1] = [Gives {
    label: Msg::Source("Name for the result", "Tên của kết quả"),
    name: Msg::Source("Filtered rows", "Hàng đã lọc"),
}];

/// The table that comes in, its live columns and the right to use them once.
pub(super) struct OneTable {
    pub(super) source: String,
    pub(super) columns: Vec<Column>,
    pub(super) visit: TypedTableVisit,
    pub(super) lease: TypedTableLease,
}

pub(super) struct Filter {
    pub(super) table: OneTable,
    pub(super) rule_match: RuleMatch,
    pub(super) rows: MatchingRows,
    pub(super) rules: Vec<RuleRow>,
    next_key: usize,
    /// All, Any, Add a rule, Keep, Remove.
    pub(super) focus: [FocusHandle; 5],
}

impl OneTable {
    pub(super) fn holds(
        &self,
        attached: &AttachedTabularMetadata,
        draft: &WorkflowDraft,
        session: &Rc<()>,
    ) -> bool {
        let known = &attached.attachment;
        known
            .typed_table_schema(draft, session, &self.visit, &self.lease)
            .is_ok()
    }

    pub(super) fn retire(&self, attached: &mut AttachedTabularMetadata) {
        attached.attachment.revoke_typed_table_visit(&self.visit);
    }
}

impl Filter {
    fn new(table: OneTable, cx: &mut Context<Studio>) -> Self {
        Self {
            table,
            rule_match: RuleMatch::All,
            rows: MatchingRows::Keep,
            rules: Vec::new(),
            next_key: 0,
            focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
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
        [Vec::new(), vec![all, any]]
            .into_iter()
            .chain(rules)
            .chain([vec![add], vec![keep, remove]])
            .collect()
    }

    pub(super) fn part_focus(&self, key: usize, part: Part) -> Option<FocusHandle> {
        let rule = self.rules.iter().find(|rule| rule.key == key)?;
        Some(match part {
            Part::Column => rule.focus[0].clone(),
            Part::Reading => rule.focus[1].clone(),
            Part::Operator => rule.focus[2].clone(),
            Part::Value(at) => rule.values.get(at)?.focus.clone(),
        })
    }

    /// The column first; with a column it is the value that is wrong.
    pub(super) fn wrong_part(&self, at: usize, cx: &App) -> Option<FocusHandle> {
        let rule = self.rules.get(at)?;
        match (&rule.column, &rule.missing) {
            (Some(_), None) => rule.wrong_value(cx).or(Some(rule.focus[2].clone())),
            _ => Some(rule.focus[0].clone()),
        }
    }

    fn rule_mut(&mut self, key: usize) -> Option<&mut RuleRow> {
        self.rules.iter_mut().find(|rule| rule.key == key)
    }

    fn add_rule(&mut self, locale: Locale, cx: &mut Context<Studio>) -> FocusHandle {
        let rule = RuleRow::new(self.next_key, locale, cx);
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
            TypedTableApplyIssue::Config(error) => config_problem(error, &self.rules, locale),
            _ => Problem::form(STALE, locale),
        }
    }

    /// A Filter that every row passes, to see them before there is a rule.
    pub(super) fn every_row(&self) -> Option<TypedTableConfig> {
        let column = self.table.columns.first()?;
        let rule = |operator| TypedRule {
            column: column.reference.clone(),
            compare: readings(column.kind)[0],
            operator,
            values: Vec::new(),
        };
        Some(TypedTableConfig::Filter(TypedCondition {
            rule_match: RuleMatch::Any,
            rows: MatchingRows::Keep,
            rules: vec![rule(RuleOperator::IsEmpty), rule(RuleOperator::IsNotEmpty)],
        }))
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
            let Some(at) = Column::find(&self.table.columns, rule.column.as_ref()) else {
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
fn config_problem(error: TypedTableError, rules: &[RuleRow], locale: Locale) -> Problem {
    use TypedTableIssue as E;

    let compare = error
        .at
        .and_then(|at| rules.get(at))
        .map(|rule| rule.compare);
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
            "This variable is gone or holds something else. Choose another one.",
            "Biến này không còn hoặc chứa kiểu khác. Hãy chọn biến khác.",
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
        let table = &offer.table;
        let condition = saved.and_then(|node| saved_condition(node, table));
        if saved.is_some() && condition.is_none() {
            return;
        }
        let draft = self.document.editable();
        let Some(source) = draft.and_then(|d| predicate_picker::source_caption(d, table)) else {
            return;
        };
        let Some(mut of) = self.visit_table(table) else {
            self.table_form_refused(locale, cx);
            return;
        };
        of.source = source;
        let mut filter = Filter::new(of, cx);
        if let Some(condition) = condition {
            filter.rule_match = condition.rule_match;
            filter.rows = condition.rows;
            self.show_saved_rules(&mut filter, condition.rules, locale, cx);
        } else {
            filter.add_rule(locale, cx);
        }
        self.show_table_form(offer, Kind::Filter(Box::new(filter)), saved, window, cx);
    }

    /// The live columns of the table, with the right to use them in one edit.
    fn visit_table(&mut self, table: &Id) -> Option<OneTable> {
        let draft = self.document.editable()?.workflow_draft();
        let attached = self.tabular_metadata.as_mut()?;
        let session = &self.document_session;
        let known = &mut attached.attachment;
        let visit = known.begin_typed_table_visit(draft, session, table).ok()?;
        let lease = known.typed_table_lease(draft, session, &visit).ok()?;
        let schema = known
            .typed_table_schema(draft, session, &visit, &lease)
            .ok()?;
        let columns = schema.typed_column_choices().ok()?;
        let columns = Column::all(&columns);
        Some(OneTable {
            source: String::new(),
            columns,
            visit,
            lease,
        })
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
        let (columns, ambiguous) = self.present_columns(columns);
        let offered: Vec<_> = filter
            .table
            .columns
            .iter()
            .map(|column| (column.reference.clone(), column.label.clone()))
            .collect();
        for (mut rule, column) in rules.into_iter().zip(columns) {
            let found = offered.iter().any(|(live, _)| live.same_column(&column));
            let missing = (!found).then(|| column_label(&offered, &ambiguous, &column, locale));
            rule.column = column;
            let mut row = RuleRow::saved(filter.next_key, rule, locale, cx);
            row.missing = missing;
            filter.next_key += 1;
            filter.rules.push(row);
        }
    }

    /// The variables of one type, for a value that comes from the run.
    fn variables_for(&self, compare: CellCompare) -> Vec<(Id, String)> {
        let Some(draft) = self.document.editable() else {
            return Vec::new();
        };
        let variables = draft.document().variables();
        let names = file_form::name_counts(variables);
        let kind = compare.variable_type();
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
        let locale = form.offer.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let compact = Parts::new(parts.theme, Density::Compact);
        let [all, any, add, keep, remove] = &filter.focus;
        let every = filter.rule_match == RuleMatch::All;
        let kept = filter.rows == MatchingRows::Keep;
        let full = filter.rules.len() >= MAX_TYPED_RULES;
        let full_words = say(
            "One step has at most 32 rules.",
            "Một bước có tối đa 32 quy tắc.",
        );
        let add_words = say("Add a rule", "Thêm quy tắc");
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
        let source = self.source_block(
            form,
            say("Rows from", "Hàng lấy từ"),
            &filter.table.source,
            parts,
        );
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
            self.rule_card(form, filter, at, rule, parts, cx)
                .into_any_element()
        });
        let more = div().flex().flex_none().child(
            compact
                .state(if full {
                    State::Disabled(full_words)
                } else {
                    State::Rest
                })
                .button(
                    "filter-add-rule",
                    Button::Quiet,
                    add_words,
                    Some(Icon::Plus),
                )
                .debug_selector(|| "filter-add-rule".into())
                .track_focus(add)
                .when(!full, |button| {
                    button.on_click(cx.listener(move |studio, _, window, cx| {
                        studio.change_table_form(window, cx, |form, window, cx| {
                            let Some(filter) = form.filter_mut() else {
                                return;
                            };
                            let first = filter.add_rule(locale, cx);
                            let last = filter.rules.len() - 1;
                            window.focus(&first, cx);
                            form.scroll.scroll_to_item(BEFORE_RULES + last);
                        });
                    }))
                }),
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
        let mut blocks = vec![source.into_any_element(), head.into_any_element()];
        blocks.extend(cards);
        blocks.extend([more.into_any_element(), matched.into_any_element()]);
        blocks
    }

    fn rule_card(
        &self,
        form: &TableForm,
        filter: &Filter,
        at: usize,
        rule: &RuleRow,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = form.offer.locale;
        let theme = parts.theme;
        let key = rule.key;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let name = format!("{} {}", say("Rule", "Quy tắc"), at + 1);
        let problem = form.problem.as_ref().filter(|p| p.at == Spot::Item(at));
        let named = |part: &str| SharedString::from(format!("{name}, {part}"));
        let id = |part: &str| SharedString::from(format!("rule-{key}-{part}"));

        let column = filter.table.columns.iter().position(|offered| {
            let mut chosen = rule.column.iter();
            chosen.any(|chosen| offered.reference.same_column(chosen))
        });
        let column_words = match (column, &rule.missing) {
            (Some(at), _) => filter.table.columns[at].label.clone().into(),
            (None, Some(missing)) => missing.clone().into(),
            (None, None) => SharedString::from(locale.label(CHOOSE_COLUMN)),
        };
        let columns = Choices {
            place: Open::Rule(key, Part::Column),
            id: id("column"),
            label: named(say("column", "cột")),
            words: column_words,
            chosen: column,
            items: filter
                .table
                .columns
                .iter()
                .map(|c| c.label.clone().into())
                .collect(),
        };
        let choose_column: Pick = Rc::new(move |form, at, _, cx| {
            let locale = form.offer.locale;
            let Some(Filter { table, rules, .. }) = form.filter_mut() else {
                return;
            };
            let columns = &table.columns;
            let rule = rules.iter_mut().find(|rule| rule.key == key);
            if let Some((rule, column)) = rule.zip(columns.get(at)) {
                rule.choose_column(column, locale, cx);
            }
        });

        let kind = column.map_or(Scalar::Text, |at| filter.table.columns[at].kind);
        let ways = readings(kind);
        let reading = Choices {
            place: Open::Rule(key, Part::Reading),
            id: id("reading"),
            label: named(say("how to read the cells", "cách đọc ô")),
            words: rules::reading_words(rule.compare, locale).into(),
            chosen: ways.iter().position(|way| *way == rule.compare),
            items: ways
                .iter()
                .map(|way| rules::reading_words(*way, locale).into())
                .collect(),
        };
        let choose_reading: Pick = Rc::new(move |form, at, _, cx| {
            let locale = form.offer.locale;
            if let Some((rule, way)) = form
                .filter_mut()
                .and_then(|filter| filter.rule_mut(key))
                .zip(ways.get(at))
            {
                rule.read(*way, locale, cx);
            }
        });

        let questions = rules::operators(rule.compare, rule.operator);
        let compare = rule.compare;
        let words = |operator| SharedString::from(operator_words(operator, compare, locale));
        let operator = Choices {
            place: Open::Rule(key, Part::Operator),
            id: id("operator"),
            label: named(say("comparison", "phép so sánh")),
            words: words(rule.operator),
            chosen: questions.iter().position(|one| *one == rule.operator),
            items: questions.iter().map(|one| words(*one)).collect(),
        };
        let choose_operator: Pick = Rc::new(move |form, at, _, cx| {
            let locale = form.offer.locale;
            if let Some((rule, operator)) = form
                .filter_mut()
                .and_then(|filter| filter.rule_mut(key))
                .zip(questions.get(at))
            {
                rule.ask(*operator, locale, cx);
            }
        });

        let [
            column_focus,
            reading_focus,
            operator_focus,
            remove_focus,
            more_focus,
        ] = &rule.focus;
        let list = |choices, focus, pick| self.choice(form, choices, focus, parts, pick, cx);
        let remove = format!("{} {name}", say("Remove", "Bỏ"));
        let mut values = rule
            .values
            .iter()
            .enumerate()
            .map(|(value, _)| self.value_field(form, at, rule, value, parts, cx));
        let several = rule.values.len() > 1;
        let beside = (!several).then(|| values.next()).flatten();
        let below: Vec<_> = values.collect();
        div()
            .id(id("card"))
            .debug_selector(move || format!("rule-{key}"))
            .role(Role::Group)
            .aria_label(name.clone())
            .flex()
            .flex_none()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(px(metrics::CARD_RADIUS))
            .border_1()
            .border_color(rgb(if problem.is_some() {
                theme.danger
            } else {
                theme.border
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(list(
                        columns,
                        column_focus,
                        choose_column,
                    )))
                    .child(div().w(px(164.)).flex_none().child(list(
                        reading,
                        reading_focus,
                        choose_reading,
                    )))
                    .child(
                        Parts::new(theme, Density::Compact)
                            .button(
                                id("remove"),
                                Button::Icon,
                                remove.clone(),
                                Some(Icon::Close),
                            )
                            .debug_selector(move || format!("rule-{key}-remove"))
                            .track_focus(remove_focus)
                            .size(px(REMOVE))
                            .p_0()
                            .tooltip(commands::tip(theme, &remove))
                            .on_click(cx.listener(move |studio, _, window, cx| {
                                studio.change_table_form(window, cx, |form, window, cx| {
                                    let Some(filter) = form.filter_mut() else {
                                        return;
                                    };
                                    let at = filter.rules.iter().position(|rule| rule.key == key);
                                    let Some(at) = at else { return };
                                    filter.rules.remove(at);
                                    // To the rule that took its place, or the one before.
                                    let next = filter.rules.get(at).or(filter.rules.last());
                                    let next = next.map_or(&filter.focus[2], |rule| &rule.focus[3]);
                                    window.focus(next, cx);
                                });
                            })),
                    ),
            )
            .child(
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
                    .children(beside.map(|value| div().flex_1().min_w_0().child(value))),
            )
            .children(below)
            .when(rule.takes_more_values(), |card| {
                let words = say("Add a value", "Thêm giá trị");
                card.child(
                    div().flex().child(
                        Parts::new(theme, Density::Compact)
                            .button(id("add-value"), Button::Quiet, words, Some(Icon::Plus))
                            .debug_selector(move || format!("rule-{key}-add-value"))
                            .track_focus(more_focus)
                            .on_click(cx.listener(move |studio, _, window, cx| {
                                studio.change_table_form(window, cx, |form, window, cx| {
                                    let locale = form.offer.locale;
                                    let Some(rule) =
                                        form.filter_mut().and_then(|filter| filter.rule_mut(key))
                                    else {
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
        let locale = form.offer.locale;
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
                button: say("Use a variable", "Dùng biến"),
                gone: say("Variable not found", "Không tìm thấy biến"),
                icon: Icon::Variable,
                type_again: Some(say("Type a value", "Nhập giá trị")),
                kind: rule.compare.variable_type(),
                items: self.variables_for(rule.compare),
            },
            move |form| form.filter_mut()?.rule_mut(key)?.values.get_mut(value),
            parts,
            cx,
        )
    }
}
