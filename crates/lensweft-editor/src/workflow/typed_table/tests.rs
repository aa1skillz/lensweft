use super::*;

fn number(decimal: &str, group: &str) -> NumberFormat {
    let sign = |tag| Separator::from_tag(tag);
    NumberFormat::new(sign(decimal).unwrap(), sign(group)).unwrap()
}

#[test]
fn only_a_number_in_the_named_form_fits() {
    let forms = [
        number(".", ""),
        number(".", ","),
        number(",", "."),
        number(",", ""),
    ];
    // Whether each of these forms reads the text.
    for (text, fits) in [
        ("0", [true; 4]),
        ("-007", [true; 4]),
        ("1.5", [true, true, false, false]),
        ("1,5", [false, false, true, true]),
        ("1,234", [false, true, true, true]),
        ("1,234.5", [false, true, false, false]),
        ("1.234.567,25", [false, false, true, false]),
        ("12,34", [false, false, true, true]),
        ("1,2345.0", [false; 4]),
        ("1234,567.0", [false; 4]),
        ("0,123.0", [false; 4]),
        ("1,,234.0", [false; 4]),
        ("1.234,567", [false, false, true, false]),
        ("1.2,345", [false; 4]),
    ] {
        assert_eq!(
            forms.map(|form| ExactNumber::parse(form, text).is_some()),
            fits,
            "{text}"
        );
    }
    for text in [
        "",
        "-",
        "+1",
        "--1",
        "- 1",
        " 1",
        "1 ",
        "1\u{a0}234",
        "1\u{202f}234",
        "1e3",
        "1E3",
        ".5",
        "5.",
        ",5",
        "5,",
        ".",
        ",",
        "$5",
        "5%",
        "(5)",
        "5-",
        "٥",
        "５",
        "\u{2212}5",
        "NaN",
        "inf",
        "0x10",
        "1_000",
        "1'000",
        "5\0",
    ] {
        for form in forms {
            assert!(
                ExactNumber::parse(form, text).is_none(),
                "{text:?} {form:?}"
            );
        }
    }
}

#[test]
fn numbers_of_any_length_are_in_exact_order() {
    let long = "9".repeat(10_000);
    let longer = format!("1{}", "0".repeat(10_000));
    let negative = format!("-{long}");
    let below = format!("{negative}.1");
    let sorted = [
        below.as_str(),
        &negative,
        "-1.5",
        "-1.05",
        "0",
        "0.00000000000000000001",
        "0.1",
        "0.10000000000000000001",
        "9",
        "25",
        "100",
        "9007199254740992",
        "9007199254740993",
        &long,
        &longer,
    ]
    .map(|text| ExactNumber::parse(NumberFormat::PLAIN, text).unwrap());
    for (a, left) in sorted.iter().enumerate() {
        for (b, right) in sorted.iter().enumerate() {
            assert_eq!(left.cmp(right), a.cmp(&b), "{a} {b}");
            assert!(a > b || left.rank() <= right.rank(), "{a} {b}");
        }
    }
    let grouped = number(",", ".");
    for (plain, text) in [
        ("0", "-0,00"),
        ("1234567.5", "1.234.567,50"),
        ("1234567", "001234567"),
    ] {
        let plain = ExactNumber::parse(NumberFormat::PLAIN, plain).unwrap();
        let same = ExactNumber::parse(grouped, text).unwrap();
        assert_eq!((plain, plain.rank()), (same, same.rank()), "{text}");
    }
    assert!(NumberFormat::new(Separator::Dot, Some(Separator::Dot)).is_none());
}

fn column(name: &str) -> ColumnRef {
    let table = Id::new("rows").unwrap();
    ColumnRef::new(table, "p".into(), "s".into(), "r".into(), name.into()).unwrap()
}

fn every_rule() -> Vec<TypedRule> {
    let compares = [
        (CellCompare::Text { ignore_case: true }, "a"),
        (CellCompare::Number(number(",", ".")), "-1.5"),
        (
            CellCompare::Date(DatePattern::new("MM/dd/yyyy").unwrap()),
            "2026-01-31",
        ),
    ];
    let mut rules = Vec::new();
    for (compare, value) in compares {
        for operator in RuleOperator::ALL {
            if operator.searches() && !matches!(compare, CellCompare::Text { .. }) {
                continue;
            }
            let count = *operator.values().start();
            rules.push(TypedRule {
                column: column("amount"),
                compare,
                operator,
                values: vec![RuleValue::Literal(value.into()); count],
            });
        }
    }
    rules
}

fn filter(rules: Vec<TypedRule>) -> TypedTableConfig {
    TypedTableConfig::Filter(TypedCondition {
        rule_match: RuleMatch::Any,
        rows: MatchingRows::Remove,
        rules,
    })
}

#[test]
fn every_rule_and_key_is_read_back_as_it_was_written() {
    let mut configs: Vec<_> = every_rule()
        .into_iter()
        .map(|rule| filter(vec![rule]))
        .collect();
    configs.push(TypedTableConfig::Sort(
        every_rule()
            .into_iter()
            .step_by(5)
            .enumerate()
            .map(|(n, rule)| TypedSortKey {
                column: column(&format!("c{n}")),
                direction: [SortDirection::Asc, SortDirection::Desc][n % 2],
                compare: rule.compare,
            })
            .collect(),
    ));
    for config in configs {
        config.check().unwrap();
        let columns: Vec<_> = config.columns().iter().map(|(c, _)| (*c).clone()).collect();
        let literal = config.encode(&columns).unwrap();
        let again = TypedTableConfig::decode(config.action_id(), &literal).unwrap();
        assert_eq!(again, config);
    }
}

#[test]
fn a_wrong_rule_is_named_with_its_place() {
    let good = TypedRule {
        column: column("amount"),
        compare: CellCompare::Number(NumberFormat::PLAIN),
        operator: RuleOperator::Between,
        values: ["1", "2"]
            .map(|text| RuleValue::Literal(text.into()))
            .into(),
    };
    let bad = |issue, change: &dyn Fn(&mut TypedRule)| {
        let mut rule = good.clone();
        change(&mut rule);
        let error = filter(vec![good.clone(), rule]).check().unwrap_err();
        assert_eq!(error, TypedTableError { issue, at: Some(1) });
    };
    use TypedTableIssue as E;
    let literal = |text: &str| RuleValue::Literal(text.into());
    let text = CellCompare::Text { ignore_case: false };
    bad(E::Range, &|rule| rule.values.reverse());
    bad(E::Value, &|rule| rule.values[0] = literal("1,5"));
    bad(E::ValueCount, &|rule| rule.values.truncate(1));
    bad(E::Operator, &|rule| rule.operator = RuleOperator::Contains);
    bad(E::Value, &|rule| {
        rule.compare = text;
        rule.operator = RuleOperator::StartsWith;
        rule.values = vec![literal("")];
    });
    bad(E::ValueCount, &|rule| {
        rule.operator = RuleOperator::OneOf;
        rule.values = vec![literal("1"); MAX_RULE_VALUES + 1];
    });
    bad(E::MixedSnapshot, &|rule| {
        let table = Id::new("other").unwrap();
        rule.column =
            ColumnRef::new(table, "p".into(), "s".into(), "r".into(), "amount".into()).unwrap();
    });
    // One column with two names.
    let named = |name| column(&format!("column_p_0000000000000007:{name}"));
    let rules = ["a", "b"].map(|name| TypedRule {
        column: named(name),
        ..good.clone()
    });
    assert_eq!(filter(rules.into()).check().unwrap_err().at, Some(1));
    for count in [0, MAX_TYPED_RULES + 1] {
        let error = filter(vec![good.clone(); count]).check().unwrap_err();
        assert_eq!(error, E::Count.into());
    }
}
