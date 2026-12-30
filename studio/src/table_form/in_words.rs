//! What a saved step does with its tables, in a few words for its card.
use super::*;
use lensweft_editor::workflow::typed_join::{CompareRows, saved_compare};
use lensweft_editor::workflow::typed_table::{
    CellCompare, MatchingRows, RuleMatch, RuleValue, TypedCondition, TypedRule, TypedTableConfig,
    saved_typed_table,
};

/// Longer than any card, and short enough to read as a tip.
const VALUES: usize = 3;

fn name(column: &ColumnRef) -> Option<&str> {
    column.saved_name()
}

fn joined(names: Vec<&str>, locale: Locale) -> String {
    names.join(locale.label(Msg::Source(", then ", ", rồi ")))
}

/// A number with its thousands apart, the way its column writes a number.
fn value_words(compare: CellCompare, text: &str) -> String {
    let RuleValue::Literal(shown) =
        rules::shown_value(compare, RuleValue::Literal(text.to_owned()))
    else {
        return text.to_owned();
    };
    let CellCompare::Number(format) = compare else {
        return shown;
    };
    let sign = |sign| match sign {
        lensweft_editor::workflow::typed_table::Separator::Dot => '.',
        lensweft_editor::workflow::typed_table::Separator::Comma => ',',
    };
    let Some(group) = format.group().map(sign) else {
        return shown;
    };
    let whole = shown.split(sign(format.decimal())).next().unwrap_or("");
    let digits = whole.trim_start_matches(['-', '+']);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return shown;
    }
    let mut words = whole[..whole.len() - digits.len()].to_owned();
    for (at, digit) in digits.char_indices() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            words.push(group);
        }
        words.push(digit);
    }
    words + &shown[whole.len()..]
}

fn rule_words(
    rule: &TypedRule,
    variable: &impl Fn(&Id) -> Option<String>,
    locale: Locale,
) -> Option<String> {
    let mut words = format!(
        "{} {}",
        name(&rule.column)?,
        operator_words(rule.operator, rule.compare, locale)
    );
    let values = rule.values.iter().take(VALUES).map(|value| match value {
        RuleValue::Literal(text) => Some(value_words(rule.compare, text)),
        RuleValue::Variable(id) => variable(id),
    });
    let mut values = values.collect::<Option<Vec<_>>>()?;
    if rule.values.len() > VALUES {
        values.push("…".into());
    }
    if !values.is_empty() {
        let between = match rule.operator {
            lensweft_editor::workflow::typed_table::RuleOperator::Between => {
                locale.label(Msg::Source(" and ", " và "))
            }
            _ => ", ",
        };
        words = format!("{words} {}", values.join(between));
    }
    Some(words)
}

fn condition_words(
    condition: &TypedCondition,
    variable: &impl Fn(&Id) -> Option<String>,
    locale: Locale,
) -> Option<String> {
    let rules = condition.rules.iter();
    let rules = rules.map(|rule| rule_words(rule, variable, locale));
    let rules = rules.collect::<Option<Vec<_>>>()?;
    let words = rules.join(locale.label(match condition.rule_match {
        RuleMatch::All => Msg::Source(" and ", " và "),
        RuleMatch::Any => Msg::Source(" or ", " hoặc "),
    }));
    Some(match condition.rows {
        MatchingRows::Keep => words,
        MatchingRows::Remove => {
            format!("{} {words}", locale.label(Msg::Source("Remove:", "Bỏ:")))
        }
    })
}

/// None where a step says nothing yet, or names a column that is not known by
/// its name: the card then says which table goes in.
pub(in crate::studio) fn in_words(
    node: &CatalogAction,
    variable: impl Fn(&Id) -> Option<String>,
    locale: Locale,
) -> Option<String> {
    if let Some(compare) = saved_compare(node) {
        let mode = match compare.rows {
            CompareRows::Different => Msg::Source("Differences", "Chênh lệch"),
            CompareRows::All => Msg::Source("All rows", "Mọi hàng"),
        };
        let keys: Vec<_> = compare
            .pairs
            .iter()
            .filter_map(|pair| name(&pair.left))
            .collect();
        let mode = locale.label(mode);
        let by = locale.label(Msg::Source("by", "theo"));
        return Some(if keys.is_empty() {
            mode.to_owned()
        } else {
            format!("{mode} {by} {}", joined(keys, locale))
        });
    }
    if let Some((join, _)) = join::saved_join(node) {
        let pairs = join.pairs.iter();
        let pairs =
            pairs.map(|pair| Some(format!("{} = {}", name(&pair.left)?, name(&pair.right)?)));
        let pairs = pairs.collect::<Option<Vec<_>>>()?;
        return (!pairs.is_empty()).then(|| pairs.join(", "));
    }
    let config = saved_typed_table(node);
    match config {
        Some(TypedTableConfig::Filter(condition)) => condition_words(&condition, &variable, locale),
        Some(TypedTableConfig::Sort(keys)) => {
            let keys = keys.iter().map(|key| {
                let way = sort::way_words(key.compare, key.direction, locale);
                Some(format!("{}: {way}", name(&key.column)?))
            });
            let keys = keys.collect::<Option<Vec<_>>>()?;
            Some(joined(keys.iter().map(String::as_str).collect(), locale))
        }
        Some(TypedTableConfig::Group(group)) => {
            let keys = group.keys.iter().map(|key| name(&key.column));
            let keys = keys.collect::<Option<Vec<_>>>()?;
            let by = locale.label(Msg::Source("By", "Theo"));
            (!keys.is_empty()).then(|| format!("{by} {}", joined(keys, locale)))
        }
        Some(TypedTableConfig::Columns(list)) => {
            let names = list
                .columns
                .iter()
                .filter_map(|column| column.name.as_deref());
            let names: Vec<_> = names.collect();
            (!names.is_empty()).then(|| names.join(", "))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_editor::workflow::typed_join::{CompareRows, saved_compare};

    #[test]
    fn a_number_is_written_like_its_column() {
        let number = |group, decimal| {
            let formats = rules::readings(Scalar::Text);
            formats
                .into_iter()
                .find(|way| {
                    matches!(way, CellCompare::Number(f)
                        if f.group() == group && f.decimal() == decimal)
                })
                .expect("a way to read numbers")
        };
        use lensweft_editor::workflow::typed_table::Separator::{Comma, Dot};
        let vi = number(Some(Dot), Comma);
        let en = number(Some(Comma), Dot);
        assert_eq!(value_words(vi, "1000000"), "1.000.000");
        assert_eq!(value_words(vi, "-1234.5"), "-1.234,5");
        assert_eq!(value_words(en, "1234.5"), "1,234.5");
        assert_eq!(value_words(en, "999"), "999");
        assert_eq!(value_words(en, "many"), "many");
    }
}
