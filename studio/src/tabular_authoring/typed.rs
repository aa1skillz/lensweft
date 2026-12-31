//! What a saved Sort, Filter, Group, Join, Map columns or Lookup of version 2 does, in words.
//! Filter has a form (`table_form`); the others are shown and not changed yet.
use super::saved;
use crate::studio::*;
use lensweft_editor::workflow::{
    column_identity::{ColumnRef, SortDirection},
    if_rules::IfRules,
    typed_join::{
        CompareRows, JoinCompare, RowsAlone, SeveralPartners, TypedJoin, saved_compare,
        saved_typed_join,
    },
    typed_table::{
        Calculation, CellCompare, ColumnList, ColumnValue, EmptyKeys, MatchingRows, NoRow, Operand,
        Operator, OtherColumns, RuleMatch, RuleOperator, RuleValue, Separator, SeveralRows,
        TextPart, TypedGroup, TypedTableConfig, UnfitCells, UnfitResult, Work, saved_typed_table,
    },
};
use lensweft_editor::{Input, Variable};

const READ_ONLY: Msg = Msg::Source(
    "This step runs as shown. This version of Studio cannot change it yet.",
    "Bước này chạy đúng như hiển thị. Phiên bản Studio này chưa sửa được bước.",
);
const WRONG_CELLS_SORT: Msg = Msg::Source(
    "Cells that do not fit the comparison come last, in their old order.",
    "Ô không khớp kiểu so sánh nằm ở cuối, giữ thứ tự cũ.",
);
const WRONG_CELLS_FILTER: Msg = Msg::Source(
    "A rule is not true for a cell that does not fit its comparison.",
    "Quy tắc không đúng với ô không khớp kiểu so sánh.",
);

const WRONG_VALUES_IF: Msg = Msg::Source(
    "The rules are read in this order until the answer is clear. A value that does not fit its comparison ends the run here.",
    "Các quy tắc được xét theo thứ tự này cho đến khi rõ kết quả. Giá trị không khớp kiểu so sánh sẽ dừng lượt chạy tại đây.",
);

const EXTRA_SPACES: Msg = Msg::Source(", ignoring extra spaces", ", bỏ qua khoảng trắng thừa");
const WRONG_CELLS_JOIN: Msg = Msg::Source(
    "A cell that is empty or does not fit its comparison matches nothing.",
    "Ô trống hoặc không khớp kiểu so sánh thì không có dòng tương ứng.",
);

fn compare_label(compare: CellCompare, locale: Locale) -> String {
    let say = |en, vi| locale.label(Msg::Source(en, vi));
    let sign = |sign: Separator| match sign {
        Separator::Dot => ".",
        Separator::Comma => ",",
    };
    match compare {
        CellCompare::Text { ignore_case: false } => say("text", "văn bản").into(),
        CellCompare::Text { ignore_case: true } => say(
            "text, ignoring upper and lower case",
            "văn bản, không phân biệt chữ hoa và chữ thường",
        )
        .into(),
        CellCompare::Number(format) => {
            let decimal = sign(format.decimal());
            let mut label = format!(
                "{} \"{decimal}\"",
                say("number, decimal sign", "số, dấu thập phân")
            );
            if let Some(group) = format.group() {
                let group = sign(group);
                label += &format!(", {} \"{group}\"", say("group sign", "dấu phân nhóm"));
            }
            label
        }
        CellCompare::Date(pattern) => {
            format!("{} {}", say("date", "ngày"), pattern.as_str())
        }
    }
}

/// Longer lists of values end with a count, so that one rule stays readable.
const SHOWN_VALUES: usize = 5;

fn column_name(column: &ColumnRef, locale: Locale) -> String {
    match column.saved_name() {
        Some(name) => name.to_owned(),
        None => locale.label(saved::MISSING).to_owned(),
    }
}

fn group_lines(group: &TypedGroup, locale: Locale) -> Vec<String> {
    let say = |en, vi| locale.label(Msg::Source(en, vi));
    let mut lines = Vec::new();
    if group.keys.is_empty() {
        lines.push(say("One row for all rows", "Một dòng cho mọi dòng").to_owned());
    } else {
        lines.push(say("One row for each", "Mỗi dòng ứng với một").to_owned());
    }
    for (n, key) in group.keys.iter().enumerate() {
        let ignore_case = key.ignore_case;
        let mut compare = compare_label(CellCompare::Text { ignore_case }, locale);
        if key.ignore_spaces {
            compare += locale.label(EXTRA_SPACES);
        }
        lines.push(format!(
            "{}. {} ({compare})",
            n + 1,
            column_name(&key.column, locale)
        ));
    }
    if !group.keys.is_empty() {
        lines.push(
            match group.empty {
                EmptyKeys::Share => say(
                    "Rows with an empty cell there share one row.",
                    "Các dòng có ô trống ở đó dùng chung một dòng.",
                ),
                EmptyKeys::LeaveOut => say(
                    "Rows with an empty cell there are left out.",
                    "Bỏ các dòng có ô trống ở đó.",
                ),
            }
            .into(),
        );
    }
    lines.push(say("Work out", "Tính").to_owned());
    for one in &group.calculations {
        let line = match &one.calculation {
            Calculation::CountRows => say("number of rows", "số dòng").to_owned(),
            Calculation::Of {
                column,
                work,
                compare,
            } => {
                let label = match work {
                    Work::CountFilled => say("filled cells of", "số ô có dữ liệu của"),
                    Work::Total => say("total of", "tổng của"),
                    Work::Average { .. } => say("average of", "trung bình của"),
                    Work::Smallest => say("smallest of", "nhỏ nhất của"),
                    Work::Largest => say("largest of", "lớn nhất của"),
                };
                let mut line = format!("{label} {}", column_name(column, locale));
                if let Work::Average { decimals } = work {
                    let places = say("decimal places:", "số chữ số thập phân:");
                    line += &format!(", {places} {decimals}");
                }
                if *work != Work::CountFilled {
                    line += &format!(" ({})", compare_label(*compare, locale));
                }
                line
            }
        };
        lines.push(format!("{}: {line}", one.name));
    }
    lines.push(
        match group.unfit {
            UnfitCells::Refuse => say(
                "A cell that does not fit stops the run. Empty cells are passed over.",
                "Ô không khớp kiểu làm lần chạy dừng. Ô trống được bỏ qua.",
            ),
            UnfitCells::PassOver => say(
                "Empty cells and cells that do not fit are passed over.",
                "Ô trống và ô không khớp kiểu được bỏ qua.",
            ),
        }
        .into(),
    );
    lines
}

fn column_lines(list: &ColumnList, variables: &[Variable], locale: Locale) -> Vec<String> {
    let say = |en, vi| locale.label(Msg::Source(en, vi));
    let given = |value: &RuleValue| match value {
        RuleValue::Literal(text) => format!("\"{text}\""),
        RuleValue::Variable(id) => format!("{} {}", say("variable", "biến"), name(id, variables)),
    };
    let head = match list.others {
        OtherColumns::LeaveOut => say(
            "The result has only these columns",
            "Kết quả chỉ có các cột này",
        ),
        OtherColumns::Keep => say(
            "All columns stay, with these changes and new columns",
            "Giữ mọi cột, với các thay đổi và cột mới sau",
        ),
    };
    let mut lines = vec![head.to_owned()];
    let mut calculates = false;
    for (n, column) in list.columns.iter().enumerate() {
        let value = match &column.value {
            ColumnValue::Cell(cell) => column_name(cell, locale),
            ColumnValue::Text(parts) => {
                let parts = parts.iter().map(|part| match part {
                    TextPart::Cell(cell) => column_name(cell, locale),
                    TextPart::Given(value) => given(value),
                });
                parts.collect::<Vec<_>>().join(" & ")
            }
            ColumnValue::Calculation(one) => {
                calculates = true;
                let side = |side: &Operand| match side {
                    Operand::Cell { column, format } => format!(
                        "{} ({})",
                        column_name(column, locale),
                        compare_label(CellCompare::Number(*format), locale)
                    ),
                    Operand::Given(value) => given(value),
                };
                let sign = match one.operator {
                    Operator::Add => "+",
                    Operator::Subtract => "−",
                    Operator::Multiply => "×",
                    Operator::Divide => "÷",
                };
                let mut line = format!("{} {sign} {}", side(&one.left), side(&one.right));
                if let Some(decimals) = one.decimals {
                    let places = say("decimal places:", "số chữ số thập phân:");
                    line += &format!(", {places} {decimals}");
                }
                line
            }
        };
        lines.push(match &column.name {
            Some(name) => format!("{}. {name}: {value}", n + 1),
            None => format!("{}. {value}", n + 1),
        });
    }
    if calculates {
        lines.push(
            match list.unfit {
                UnfitResult::Refuse => say(
                    "A cell that is no such number, or dividing by zero, stops the run. An empty cell gives an empty result.",
                    "Ô không phải số theo kiểu đã chọn, hoặc phép chia cho 0, làm lần chạy dừng. Ô trống cho kết quả trống.",
                ),
                UnfitResult::Empty => say(
                    "An empty cell, one that is no such number, or dividing by zero gives an empty result.",
                    "Ô trống, ô không phải số theo kiểu đã chọn, hoặc phép chia cho 0 cho kết quả trống.",
                ),
            }
            .into(),
        );
    }
    lines
}

fn join_lines(join: &TypedJoin, locale: Locale) -> Vec<String> {
    let say = |en, vi| locale.label(Msg::Source(en, vi));
    let mut lines = vec![say("Rows belong together when", "Hai dòng khớp nhau khi").to_owned()];
    for (n, pair) in join.pairs.iter().enumerate() {
        let [left, right] = pair.compare.sides().map(|side| compare_label(side, locale));
        let mut compare = if left == right {
            left
        } else {
            format!("{left} / {right}")
        };
        if let JoinCompare::Text {
            ignore_spaces: true,
            ..
        } = pair.compare
        {
            compare += locale.label(EXTRA_SPACES);
        }
        lines.push(format!(
            "{}. {} {} {} ({compare})",
            n + 1,
            column_name(&pair.left, locale),
            say("is", "là"),
            column_name(&pair.right, locale)
        ));
    }
    lines.push(
        match join.alone {
            RowsAlone::Keep => say(
                "Rows with no match stay, with empty cells.",
                "Giữ dòng không có dòng tương ứng, ô thêm vào để trống.",
            ),
            RowsAlone::LeaveOut => say(
                "Rows with no match are left out.",
                "Bỏ dòng không có dòng tương ứng.",
            ),
        }
        .into(),
    );
    lines.push(
        match join.several {
            SeveralPartners::Refuse => say(
                "A row with several matches stops the run.",
                "Dòng có nhiều dòng tương ứng làm lần chạy dừng.",
            ),
            SeveralPartners::First => say(
                "Of several matches the first one is used.",
                "Nếu có nhiều dòng tương ứng thì dùng dòng đầu tiên.",
            ),
            SeveralPartners::Every => say(
                "A row is repeated for each of its matches.",
                "Dòng được lặp lại cho từng dòng tương ứng.",
            ),
        }
        .into(),
    );
    lines.push(match &join.columns {
        None => say(
            "Adds all other columns of the second table.",
            "Thêm mọi cột còn lại của bảng thứ hai.",
        )
        .into(),
        Some(columns) if columns.is_empty() => say("Adds no column.", "Không thêm cột nào.").into(),
        Some(columns) => {
            let names = columns.iter().take(SHOWN_VALUES);
            let names: Vec<_> = names.map(|column| column_name(column, locale)).collect();
            let mut line = format!("{} {}", say("Adds:", "Thêm:"), names.join(", "));
            let more = columns.len() - names.len();
            if more > 0 {
                line += &format!(" {} {more}", say("and more:", "và thêm:"));
            }
            line
        }
    });
    lines.push(locale.label(WRONG_CELLS_JOIN).into());
    lines
}

/// "Amount is greater than "5" (number, …)".
fn rule_line(
    subject: &str,
    (operator, values, compare): (RuleOperator, &[RuleValue], CellCompare),
    variables: &[Variable],
    locale: Locale,
) -> String {
    let say = |en, vi| locale.label(Msg::Source(en, vi));
    let value = |value: &RuleValue| match value {
        RuleValue::Literal(text) => format!("\"{text}\""),
        RuleValue::Variable(id) => {
            format!("{} {}", say("variable", "biến"), name(id, variables))
        }
    };
    let asked = table_form::operator_words(operator, compare, locale);
    let mut line = format!("{subject} {asked}");
    let shown: Vec<_> = values.iter().take(SHOWN_VALUES).map(value).collect();
    if !shown.is_empty() {
        let and = if operator == RuleOperator::Between {
            say(" and ", " đến ")
        } else {
            ", "
        };
        line += &format!(" {}", shown.join(and));
    }
    let more = values.len() - shown.len();
    if more > 0 {
        line += &format!(" {} {more}", say("and more:", "và thêm:"));
    }
    line + &format!(" ({})", compare_label(compare, locale))
}

fn name<'a>(id: &'a Id, variables: &'a [Variable]) -> &'a str {
    let variable = variables.iter().find(|variable| &variable.id == id);
    variable.map_or(id.as_str(), |variable| &variable.name)
}

/// The rules of an If in words.
pub(in crate::studio) fn if_rules_lines(
    rules: &IfRules,
    variables: &[Variable],
    locale: Locale,
) -> Vec<String> {
    let say = |en, vi| locale.label(Msg::Source(en, vi));
    let head = match rules.rule_match {
        RuleMatch::All => say("When all rules are true", "Khi mọi quy tắc đều đúng"),
        RuleMatch::Any => say("When any rule is true", "Khi có ít nhất một quy tắc đúng"),
    };
    let mut lines = vec![head.to_owned()];
    lines.extend(rules.rules.iter().enumerate().map(|(n, rule)| {
        let subject = name(&rule.source, variables);
        let shown = (rule.operator, &rule.values[..], rule.compare);
        format!(
            "{}. {}",
            n + 1,
            rule_line(subject, shown, variables, locale)
        )
    }));
    lines.push(locale.label(WRONG_VALUES_IF).into());
    lines
}

fn lines(config: &TypedTableConfig, variables: &[Variable], locale: Locale) -> Vec<String> {
    let say = |en, vi| locale.label(Msg::Source(en, vi));
    let column = |column: &ColumnRef| column_name(column, locale);
    match config {
        TypedTableConfig::Group(group) => group_lines(group, locale),
        TypedTableConfig::Columns(list) => column_lines(list, variables, locale),
        TypedTableConfig::Lookup(lookup) => {
            let result = column(&lookup.result);
            let head = match (locale, lookup.rule_match) {
                (Locale::En, RuleMatch::All) => {
                    format!("Give {result} of the row for which all rules are true")
                }
                (Locale::En, RuleMatch::Any) => {
                    format!("Give {result} of the row for which any rule is true")
                }
                (Locale::Vi, RuleMatch::All) => {
                    format!("Lấy {result} của dòng mà mọi quy tắc đều đúng")
                }
                (Locale::Vi, RuleMatch::Any) => {
                    format!("Lấy {result} của dòng có ít nhất một quy tắc đúng")
                }
            };
            let mut lines = vec![head];
            for (n, rule) in lookup.rules.iter().enumerate() {
                let subject = column(&rule.column);
                let rule = (rule.operator, &rule.values[..], rule.compare);
                let line = rule_line(&subject, rule, variables, locale);
                lines.push(format!("{}. {line}", n + 1));
            }
            lines.push(match &lookup.no_row {
                NoRow::Refuse => say("No such row: stop", "Không có dòng nào: dừng").into(),
                NoRow::Give(text) => {
                    let none = say("No such row: give", "Không có dòng nào: trả về");
                    format!("{none} \"{text}\"")
                }
            });
            lines.push(match lookup.several {
                SeveralRows::Refuse => say("Several rows: stop", "Nhiều dòng: dừng").into(),
                SeveralRows::First => {
                    say("Several rows: the first one", "Nhiều dòng: lấy dòng đầu").into()
                }
            });
            lines.push(locale.label(WRONG_CELLS_FILTER).into());
            lines
        }
        TypedTableConfig::Sort(keys) => {
            let mut lines: Vec<_> = keys
                .iter()
                .enumerate()
                .map(|(n, key)| {
                    let direction = match key.direction {
                        SortDirection::Asc => say("ascending", "tăng dần"),
                        SortDirection::Desc => say("descending", "giảm dần"),
                    };
                    let compare = compare_label(key.compare, locale);
                    format!("{}. {}: {direction}, {compare}", n + 1, column(&key.column))
                })
                .collect();
            lines.push(locale.label(WRONG_CELLS_SORT).into());
            lines
        }
        TypedTableConfig::Filter(condition) => {
            let head = match (condition.rows, condition.rule_match) {
                (MatchingRows::Keep, RuleMatch::All) => say(
                    "Keep rows for which all rules are true",
                    "Giữ dòng khi mọi quy tắc đều đúng",
                ),
                (MatchingRows::Keep, RuleMatch::Any) => say(
                    "Keep rows for which any rule is true",
                    "Giữ dòng khi có ít nhất một quy tắc đúng",
                ),
                (MatchingRows::Remove, RuleMatch::All) => say(
                    "Remove rows for which all rules are true",
                    "Bỏ dòng khi mọi quy tắc đều đúng",
                ),
                (MatchingRows::Remove, RuleMatch::Any) => say(
                    "Remove rows for which any rule is true",
                    "Bỏ dòng khi có ít nhất một quy tắc đúng",
                ),
            };
            let mut lines = vec![head.to_owned()];
            for (n, rule) in condition.rules.iter().enumerate() {
                let subject = column(&rule.column);
                let rule = (rule.operator, &rule.values[..], rule.compare);
                let line = rule_line(&subject, rule, variables, locale);
                lines.push(format!("{}. {line}", n + 1));
            }
            lines.push(locale.label(WRONG_CELLS_FILTER).into());
            lines
        }
    }
}

impl Studio {
    /// Which two tables a saved Compare tables reads, what makes two rows one
    /// pair, and what it gives.
    pub(super) fn compare_summary(
        &self,
        draft: &Draft,
        action: &Action,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let Action::Catalog(node) = action else {
            return None;
        };
        let compare = saved_compare(node)?;
        let locale = self.locale;
        let variables = draft.document().variables();
        let names = file_form::name_counts(variables);
        let table = |id: Option<&Id>| {
            let found = id.and_then(|id| variables.iter().find(|one| one.id == *id));
            found.map_or_else(
                || {
                    locale
                        .label(Msg::Source("Table not found", "Không tìm thấy bảng"))
                        .to_owned()
                },
                |one| file_form::variable_label(one, &names),
            )
        };
        let bindings = node.bindings();
        let source = |side| match bindings.inputs.get(side) {
            Some(Input::Variable(id)) => table(Some(id)),
            _ => table(None),
        };
        let row = |label, value: String, icon| step_summary::Row {
            two_lines: false,
            table: None,
            ink: None,
            label,
            tip: Some(value.clone().into()),
            value: value.into(),
            icon,
        };
        let columns = |list: Vec<&ColumnRef>| {
            let list = list.into_iter().map(|one| column_name(one, locale));
            list.collect::<Vec<_>>().join(", ")
        };
        let keys = columns(compare.pairs.iter().map(|pair| &pair.left).collect());
        let values = columns(compare.values.iter().map(|value| &value.left).collect());
        let kept = match compare.rows {
            CompareRows::Different => Msg::Source("Only the differences", "Chỉ chỗ khác nhau"),
            CompareRows::All => Msg::Source("All rows", "Mọi hàng"),
        };
        let chip = Some(Icon::Table);
        let mut rows = vec![
            row(Msg::Source("First table", "Bảng đầu"), source("left"), chip),
            row(
                Msg::Source("Second table", "Bảng thứ hai"),
                source("right"),
                chip,
            ),
            row(Msg::Source("Matched by", "Ghép theo"), keys, None),
        ];
        if !values.is_empty() {
            rows.push(row(Msg::Source("Compared", "Cột so sánh"), values, None));
        }
        rows.push(row(
            Msg::Source("Rows", "Hàng"),
            locale.label(kept).into(),
            None,
        ));
        let result = table(bindings.outputs.get("table"));
        rows.push(row(Msg::Source("Result", "Kết quả"), result, chip));
        let inks = theme.yarn().tables.into_iter().zip(["left", "right"]);
        for (row, (ink, side)) in rows.iter_mut().zip(inks) {
            row.ink = Some(ink);
            row.table = match bindings.inputs.get(side) {
                Some(Input::Variable(id)) => Some(id.clone()),
                _ => None,
            };
        }
        let panel = div()
            .id("compare-summary")
            .debug_selector(|| "compare-summary".into())
            .child(step_summary::rows(rows, locale, theme, cx));
        Some(panel.into_any_element())
    }

    pub(in crate::studio) fn typed_table_summary(
        &self,
        draft: &Draft,
        action: &Action,
    ) -> Option<AnyElement> {
        let Action::Catalog(node) = action else {
            return None;
        };
        let lines = if let Some(join) = saved_typed_join(node) {
            join_lines(&join, self.locale)
        } else {
            lines(
                &saved_typed_table(node)?,
                draft.document().variables(),
                self.locale,
            )
        };

        let line = |text: String| div().whitespace_normal().child(text);
        let panel = div()
            .id("typed-table-summary")
            .debug_selector(|| "typed-table-summary".into())
            .role(Role::Note)
            .flex()
            .flex_col()
            .min_w_0()
            .gap_2()
            .children(lines.into_iter().map(line))
            .when(!saved::has_typed_form(node), |panel| {
                panel.child(line(self.locale.label(READ_ONLY).into()))
            });
        Some(panel.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_editor::workflow::typed_join::JoinPair;
    use lensweft_editor::workflow::typed_table::{
        DatePattern, GroupKey, ListedColumn, NamedCalculation, NumberFormat, RowCalculation,
        TypedCondition, TypedLookup, TypedRule, TypedSortKey,
    };
    use lensweft_editor::{Scalar, Scope};

    fn column(name: &str) -> ColumnRef {
        let token = format!("column_p_0000000000000007:{name}");
        let table = Id::new("rows").unwrap();
        ColumnRef::new(table, "p".into(), "s".into(), "r".into(), token).unwrap()
    }

    #[test]
    fn a_typed_group_is_told_in_words() {
        let one = |name: &str, work| NamedCalculation {
            name: name.into(),
            calculation: Calculation::Of {
                column: column("Amount"),
                work,
                compare: CellCompare::Number(NumberFormat::PLAIN),
            },
        };
        let group = TypedTableConfig::Group(TypedGroup {
            keys: vec![GroupKey {
                column: column("Region"),
                ignore_case: false,
                ignore_spaces: true,
            }],
            empty: EmptyKeys::Share,
            unfit: UnfitCells::Refuse,
            calculations: vec![
                NamedCalculation {
                    name: "Orders".into(),
                    calculation: Calculation::CountRows,
                },
                one("Sum", Work::Total),
                one("Mean", Work::Average { decimals: 2 }),
            ],
        });
        assert_eq!(
            lines(&group, &[], Locale::En),
            [
                "One row for each",
                "1. Region (text, ignoring extra spaces)",
                "Rows with an empty cell there share one row.",
                "Work out",
                "Orders: number of rows",
                "Sum: total of Amount (number, decimal sign \".\")",
                "Mean: average of Amount, decimal places: 2 (number, decimal sign \".\")",
                "A cell that does not fit stops the run. Empty cells are passed over.",
            ]
        );
    }

    #[test]
    fn a_list_of_columns_is_told_in_words() {
        let listed = |name: Option<&str>, value| ListedColumn {
            name: name.map(str::to_owned),
            value,
        };
        let rate = Id::new("rate").unwrap();
        let mut list = ColumnList {
            others: OtherColumns::LeaveOut,
            unfit: UnfitResult::Refuse,
            columns: vec![
                listed(None, ColumnValue::Cell(column("Town"))),
                listed(Some("Name"), ColumnValue::Cell(column("Customer"))),
                listed(
                    Some("Label"),
                    ColumnValue::Text(vec![
                        TextPart::Cell(column("Town")),
                        TextPart::Given(RuleValue::Literal(", ".into())),
                        TextPart::Given(RuleValue::Variable(rate.clone())),
                    ]),
                ),
                listed(
                    Some("Share"),
                    ColumnValue::Calculation(RowCalculation {
                        left: Operand::Cell {
                            column: column("Amount"),
                            format: NumberFormat::PLAIN,
                        },
                        operator: Operator::Divide,
                        right: Operand::Given(RuleValue::Variable(rate.clone())),
                        decimals: Some(2),
                    }),
                ),
            ],
        };
        let variables = [Variable {
            id: rate,
            name: "Rate".into(),
            ty: Scalar::Integer,
            scope: Scope::Input,
        }];
        let told = |list: &ColumnList, locale| {
            lines(&TypedTableConfig::Columns(list.clone()), &variables, locale)
        };
        assert_eq!(
            told(&list, Locale::En),
            [
                "The result has only these columns",
                "1. Town",
                "2. Name: Customer",
                "3. Label: Town & \", \" & variable Rate",
                "4. Share: Amount (number, decimal sign \".\") ÷ variable Rate, decimal places: 2",
                "A cell that is no such number, or dividing by zero, stops the run. An empty cell gives an empty result.",
            ]
        );
        list.others = OtherColumns::Keep;
        list.columns.truncate(2);
        assert_eq!(
            told(&list, Locale::Vi),
            [
                "Giữ mọi cột, với các thay đổi và cột mới sau",
                "1. Town",
                "2. Name: Customer",
            ]
        );
    }

    #[test]
    fn a_typed_join_is_told_in_words() {
        let mut join = TypedJoin {
            pairs: vec![
                JoinPair {
                    left: column("Customer"),
                    right: column("Name"),
                    compare: JoinCompare::Text {
                        ignore_case: false,
                        ignore_spaces: true,
                        normalize_nfc: false,
                        ignore_leading_zeros: false,
                    },
                },
                JoinPair {
                    left: column("Day"),
                    right: column("Since"),
                    compare: JoinCompare::Date {
                        left: DatePattern::new("dd/MM/yyyy").unwrap(),
                        right: DatePattern::new("yyyy-MM-dd").unwrap(),
                    },
                },
            ],
            alone: RowsAlone::Keep,
            several: SeveralPartners::Refuse,
            columns: Some(vec![column("Phone"), column("City")]),
        };
        assert_eq!(
            join_lines(&join, Locale::En),
            [
                "Rows belong together when",
                "1. Customer is Name (text, ignoring extra spaces)",
                "2. Day is Since (date dd/MM/yyyy / date yyyy-MM-dd)",
                "Rows with no match stay, with empty cells.",
                "A row with several matches stops the run.",
                "Adds: Phone, City",
                "A cell that is empty or does not fit its comparison matches nothing.",
            ]
        );
        join.columns = None;
        assert_eq!(
            join_lines(&join, Locale::Vi)[5],
            "Thêm mọi cột còn lại của bảng thứ hai."
        );
    }

    #[test]
    fn a_lookup_is_told_in_words() {
        let mut lookup = TypedLookup {
            rule_match: RuleMatch::All,
            rules: vec![TypedRule {
                column: column("Code"),
                compare: CellCompare::Text { ignore_case: false },
                operator: RuleOperator::Is,
                values: vec![RuleValue::Literal("A1".into())],
            }],
            result: column("Price"),
            no_row: NoRow::Refuse,
            several: SeveralRows::Refuse,
        };
        let told = |lookup: &TypedLookup, locale| {
            lines(&TypedTableConfig::Lookup(lookup.clone()), &[], locale)
        };
        let en = told(&lookup, Locale::En);
        assert_eq!(en[0], "Give Price of the row for which all rules are true");
        assert!(en[1].starts_with("1. Code"));
        assert_eq!(en[2..4], ["No such row: stop", "Several rows: stop"]);
        lookup.no_row = NoRow::Give("0".into());
        lookup.several = SeveralRows::First;
        let vi = told(&lookup, Locale::Vi);
        assert_eq!(vi[0], "Lấy Price của dòng mà mọi quy tắc đều đúng");
        assert_eq!(
            vi[2..4],
            [
                "Không có dòng nào: trả về \"0\"",
                "Nhiều dòng: lấy dòng đầu"
            ]
        );
    }

    #[test]
    fn a_typed_step_is_told_in_words() {
        let number = NumberFormat::new(Separator::Comma, Some(Separator::Dot)).unwrap();
        let sort = TypedTableConfig::Sort(vec![TypedSortKey {
            column: column("Số tiền"),
            direction: SortDirection::Desc,
            compare: CellCompare::Number(number),
        }]);
        assert_eq!(
            lines(&sort, &[], Locale::En)[0],
            "1. Số tiền: descending, number, decimal sign \",\", group sign \".\""
        );
        assert_eq!(
            lines(&sort, &[], Locale::Vi)[0],
            "1. Số tiền: giảm dần, số, dấu thập phân \",\", dấu phân nhóm \".\""
        );
        let variable = Variable {
            id: Id::new("since").unwrap(),
            name: "First day".into(),
            ty: Scalar::Date,
            scope: Scope::Input,
        };
        let literal = |text: &str| RuleValue::Literal(text.into());
        let filter = TypedTableConfig::Filter(TypedCondition {
            rule_match: RuleMatch::Any,
            rows: MatchingRows::Remove,
            rules: vec![
                TypedRule {
                    column: column("Due"),
                    compare: CellCompare::Date(DatePattern::new("dd/MM/yyyy").unwrap()),
                    operator: RuleOperator::Between,
                    values: vec![
                        RuleValue::Variable(variable.id.clone()),
                        literal("2026-12-31"),
                    ],
                },
                TypedRule {
                    column: column("Town"),
                    compare: CellCompare::Text { ignore_case: true },
                    operator: RuleOperator::OneOf,
                    values: (0..7).map(|n| literal(&n.to_string())).collect(),
                },
            ],
        });
        assert_eq!(
            lines(&filter, &[variable], Locale::En)[..3],
            [
                "Remove rows for which any rule is true",
                "1. Due is between variable First day and \"2026-12-31\" (date dd/MM/yyyy)",
                "2. Town is one of \"0\", \"1\", \"2\", \"3\", \"4\" and more: 2 (text, ignoring upper and lower case)",
            ]
        );
    }
}
