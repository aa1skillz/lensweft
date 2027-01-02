//! The form of Filter as a person uses it: with the pointer, with the keyboard,
//! for a new step and for a saved one.
use super::{
    presses::{choose, write},
    *,
};
use crate::studio::predicate_test::{
    INPUT, click, define, exit, fixture, fresh_document, picker, settle, snapshot,
};
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{
    OpenedWorkflow,
    typed_table::{
        CellCompare, DatePattern, MatchingRows, NumberFormat, RuleMatch, RuleOperator, RuleValue,
        TypedCondition, TypedTableConfig, saved_typed_table,
    },
};
use serde_json::{Value, json};
use std::time::Duration;

#[path = "compose_tests.rs"]
mod compose_tests;
#[path = "condition_tests.rs"]
mod condition_tests;
#[path = "formula_tests.rs"]
mod formula_tests;
#[path = "group_tests.rs"]
mod group_tests;
#[path = "read_tests.rs"]
mod read_tests;

#[path = "join_tests.rs"]
mod join_tests;
#[path = "row_loop_tests.rs"]
mod row_loop_tests;
#[path = "script_tests.rs"]
mod script_tests;
#[path = "shape_tests.rs"]
mod shape_tests;
#[path = "sort_tests.rs"]
mod sort_tests;
#[path = "w2_gallery.rs"]
mod w2_gallery;

const APPLY: &str = "table-form-apply";
const SIZES: [(f32, f32); 3] = [(1440., 900.), (1024., 768.), (640., 430.)];

fn open(cx: &mut VisualTestContext) {
    define(cx);
    exit(cx);
    picker(cx);
    click(cx, "picker-filter-authorized");
    assert!(cx.debug_bounds("table-form").is_some());
}

fn form<R>(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    read: impl FnOnce(&TableForm, &App) -> R,
) -> R {
    studio.read_with(cx, |s, c| {
        read(s.table_form().expect("the form is open"), c)
    })
}

fn part(key: usize, part: Part) -> Open {
    Open::Rule(key, part)
}

/// The steps as they would be saved.
fn body(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Value {
    let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    serde_json::from_slice::<Value>(&bytes).unwrap()["body"].take()
}

fn problem(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
) -> Option<(Option<usize>, &'static str)> {
    form(studio, cx, |form, _| {
        let problem = form.problem.as_ref()?;
        let at = match problem.at {
            Spot::Item(at) => Some(at),
            _ => None,
        };
        Some((at, problem.words))
    })
}

fn saved_filter(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (u32, TypedCondition) {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let Node::Action {
            action: action @ Action::Catalog(node),
            ..
        } = &draft.document().body()[0]
        else {
            panic!("one Filter")
        };
        let Some(TypedTableConfig::Filter(condition)) = saved_typed_table(node) else {
            panic!("a Filter of version 2")
        };
        (action.version(), condition)
    })
}

/// Column, reading, question and value of the first rule, and the result.
fn fill(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    choose(studio, cx, part(0, Part::Column), 1);
    choose(studio, cx, part(0, Part::Reading), 2);
    choose(studio, cx, part(0, Part::Operator), 5);
    write(studio, cx, 0, 0, "1000");
    choose(studio, cx, Open::Result(0), 0);
}

#[gpui::test]
fn a_filter_with_two_rules_is_one_edit(cx: &mut TestAppContext) {
    for locale in [Locale::En, Locale::Vi] {
        let (studio, cx) = fixture(cx, locale);
        open(cx);
        let before = studio.read_with(cx, |s, _| snapshot(s));
        fill(&studio, cx);
        click(cx, "filter-add-rule");
        assert_eq!(
            form(&studio, cx, |form, _| form.filter().unwrap().rules.len()),
            2
        );
        choose(&studio, cx, part(1, Part::Column), 0);
        choose(&studio, cx, part(1, Part::Reading), 6);
        choose(&studio, cx, part(1, Part::Operator), 6);
        write(&studio, cx, 1, 0, "2026-12-01");
        write(&studio, cx, 1, 1, "2026-12-31");
        click(cx, "filter-any");
        studio.update_in(cx, |studio, window, app| {
            let form = studio.table_form().unwrap();
            window.focus(&form.filter().unwrap().focus[4], app);
            form.reveal_focus(window, app);
        });
        settle(cx);
        click(cx, "filter-remove");
        assert_eq!(
            studio.read_with(cx, |s, _| snapshot(s)),
            before,
            "nothing before Apply"
        );
        click(cx, APPLY);
        let (version, condition) = saved_filter(&studio, cx);
        assert_eq!(body(&studio, cx)[0]["outputs"]["table"], "valid");
        assert_eq!(version, 2);
        assert_eq!(
            (condition.rule_match, condition.rows),
            (RuleMatch::Any, MatchingRows::Remove)
        );
        let literal = |text: &str| RuleValue::Literal(text.into());
        let rules: Vec<_> = condition
            .rules
            .iter()
            .map(|rule| {
                (
                    rule.column.saved_name().unwrap(),
                    rule.compare,
                    rule.operator,
                    rule.values.clone(),
                )
            })
            .collect();
        let number = CellCompare::Number(NumberFormat::PLAIN);
        let date = CellCompare::Date(DatePattern::new("yyyy-MM-dd").unwrap());
        assert_eq!(
            rules,
            [
                ("Beta", number, RuleOperator::AtLeast, vec![literal("1000")]),
                (
                    "Alpha",
                    date,
                    RuleOperator::Between,
                    vec![literal("2026-12-01"), literal("2026-12-31")]
                ),
            ]
        );
        studio.read_with(cx, |s, _| {
            assert!(s.no_open_form());
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.editor().undo_depth(), before.2 + 1);
            assert_eq!(
                draft.selected.as_ref(),
                Some(draft.document().body()[0].id())
            );
        });
        cx.simulate_keystrokes("ctrl-z");
        settle(cx);
        assert_eq!(body(&studio, cx), json!([]));
    }
}

#[gpui::test]
fn apply_says_what_is_missing_and_goes_there(cx: &mut TestAppContext) {
    let (studio, cx) = fixture(cx, Locale::En);
    open(cx);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    click(cx, APPLY);
    assert_eq!(problem(&studio, cx), Some((Some(0), "Choose a column")));
    let column = form(&studio, cx, |form, _| {
        form.filter().unwrap().rules[0].focus[0].clone()
    });
    cx.update(|w, _| assert!(column.is_focused(w)));
    assert!(cx.debug_bounds("rule-problem").is_some());

    choose(&studio, cx, part(0, Part::Column), 0);
    assert_eq!(
        problem(&studio, cx),
        None,
        "a change takes the old words away"
    );
    choose(&studio, cx, part(0, Part::Reading), 2);
    write(&studio, cx, 0, 0, "1,000");
    click(cx, APPLY);
    let (rule, words) = problem(&studio, cx).unwrap();
    assert!(rule == Some(0) && words.contains("1234.5"), "{words}");
    let input = form(&studio, cx, |form, c| {
        form.filter().unwrap().rules[0].values[0]
            .input
            .focus_handle(c)
    });
    cx.update(|w, _| assert!(input.is_focused(w), "the keyboard is where the number goes"));
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);

    // Many people write 1234 like this, so it is not taken for 1.234.
    choose(&studio, cx, part(0, Part::Reading), 4);
    write(&studio, cx, 0, 0, "1.234");
    click(cx, APPLY);
    let (rule, words) = problem(&studio, cx).unwrap();
    assert!(
        rule == Some(0) && words.contains("without a point"),
        "{words}"
    );
    let input = form(&studio, cx, |form, c| {
        let rule = &form.filter().unwrap().rules[0];
        assert_eq!(rule.values[0].input.read(c).value(), "1.234", "as typed");
        rule.values[0].input.focus_handle(c)
    });
    cx.update(|w, _| assert!(input.is_focused(w)));
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);

    write(&studio, cx, 0, 0, "1234,5");
    assert_eq!(problem(&studio, cx), None);
    click(cx, APPLY);
    let rules = saved_filter(&studio, cx).1.rules;
    assert_eq!(rules[0].values, [RuleValue::Literal("1234.5".into())]);
}

/// "10,5" is right where the column writes a comma, so the keyboard goes to the
/// second number, which is missing or wrong.
#[gpui::test]
fn the_keyboard_goes_to_the_number_that_is_wrong(cx: &mut TestAppContext) {
    let (studio, cx) = fixture(cx, Locale::En);
    open(cx);
    choose(&studio, cx, part(0, Part::Column), 0);
    choose(&studio, cx, part(0, Part::Reading), 4);
    let compare = form(&studio, cx, |form, _| {
        form.filter().unwrap().rules[0].compare
    });
    let between = rules::operators(compare, RuleOperator::Is);
    let between = between.iter().position(|one| *one == RuleOperator::Between);
    choose(&studio, cx, part(0, Part::Operator), between.unwrap());
    write(&studio, cx, 0, 0, "10,5");
    for second in ["", "20.5"] {
        write(&studio, cx, 0, 1, second);
        click(cx, APPLY);
        assert_eq!(problem(&studio, cx).unwrap().0, Some(0));
        let inputs = form(&studio, cx, |form, c| {
            let values = form.filter().unwrap().rules[0].values.iter();
            let inputs = values.map(|value| value.input.focus_handle(c));
            inputs.collect::<Vec<_>>()
        });
        cx.update(|w, _| assert!(inputs[1].is_focused(w), "{second:?}"));
    }
}

#[gpui::test]
fn a_question_has_as_many_values_as_it_needs_and_keeps_what_was_typed(cx: &mut TestAppContext) {
    let (studio, cx) = fixture(cx, Locale::En);
    open(cx);
    let typed = |cx: &mut VisualTestContext| {
        form(&studio, cx, |form, c| {
            let values = form.filter().unwrap().rules[0].values.iter();
            let texts = values.map(|value| value.input.read(c).value().to_owned());
            texts.collect::<Vec<_>>()
        })
    };
    choose(&studio, cx, part(0, Part::Column), 0);
    write(&studio, cx, 0, 0, "North");
    let row = |operator| {
        let compare = CellCompare::Text { ignore_case: false };
        let all = rules::operators(compare, RuleOperator::Is);
        all.iter().position(|one| *one == operator).unwrap()
    };
    choose(
        &studio,
        cx,
        part(0, Part::Operator),
        row(RuleOperator::OneOf),
    );
    click(cx, "rule-0-add-value");
    cx.simulate_input("South");
    settle(cx);
    assert_eq!(typed(cx), ["North", "South"]);
    choose(
        &studio,
        cx,
        part(0, Part::Operator),
        row(RuleOperator::Contains),
    );
    assert_eq!(typed(cx), ["North"]);
    assert!(cx.debug_bounds("rule-0-add-value").is_none());
    choose(
        &studio,
        cx,
        part(0, Part::Operator),
        row(RuleOperator::IsEmpty),
    );
    assert!(typed(cx).is_empty() && cx.debug_bounds("rule-0-value-0").is_none());
    // A number does not contain anything, so the question changes with the reading.
    choose(
        &studio,
        cx,
        part(0, Part::Operator),
        row(RuleOperator::Contains),
    );
    choose(&studio, cx, part(0, Part::Reading), 2);
    form(&studio, cx, |form, _| {
        assert_eq!(form.filter().unwrap().rules[0].operator, RuleOperator::Is);
        assert_eq!(form.filter().unwrap().rules[0].values.len(), 1);
    });
}

#[gpui::test]
fn a_value_can_come_from_a_variable_of_the_right_type(cx: &mut TestAppContext) {
    let (studio, cx) = fixture(cx, Locale::En);
    let mut wire: Value = serde_json::from_slice(INPUT).unwrap();
    let variables = wire["variables"].as_array_mut().unwrap();
    variables.push(json!({"id":"day","name":"First day","type":"Date","scope":"input"}));
    variables.push(json!({"id":"town","name":"Town","type":"Text","scope":"input"}));
    exit(cx);
    studio.update_in(cx, |s, w, c| {
        let document = fresh_document(&serde_json::to_vec(&wire).unwrap());
        s.replace_document(document, "With data items", w, c);
        s.open_variables(w, c);
    });
    cx.simulate_keystrokes("alt-i");
    settle(cx);
    open(cx);
    choose(&studio, cx, part(0, Part::Column), 0);
    choose(&studio, cx, part(0, Part::Reading), 6);
    choose(&studio, cx, part(0, Part::Value(0)), 0);
    choose(&studio, cx, Open::Result(0), 0);
    let variable = |cx: &mut VisualTestContext| {
        form(&studio, cx, |form, _| {
            form.filter().unwrap().rules[0].values[0].variable.clone()
        })
    };
    assert_eq!(variable(cx).unwrap().as_str(), "day");
    // Another date order is still a date. A text is not.
    choose(&studio, cx, part(0, Part::Reading), 7);
    assert!(variable(cx).is_some());
    click(cx, APPLY);
    let (_, condition) = saved_filter(&studio, cx);
    assert_eq!(
        condition.rules[0].values,
        [RuleValue::Variable(Id::new("day").unwrap())]
    );
    // Data Lens counts the step for a value of a rule too.
    assert_eq!(lens_uses(&studio, cx, "day"), [(1, true, false)]);
}

/// The steps that Data Lens names for one variable: place, reads, writes.
fn lens_uses(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    variable: &str,
) -> Vec<(usize, bool, bool)> {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let id = Id::new(variable).unwrap();
        let lens = binding_lens_query::inspect_declaration(draft, &id).unwrap();
        let steps = lens.steps.iter();
        steps
            .map(|step| (step.ordinal, step.reads, step.writes))
            .collect()
    })
}

fn tables(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<String> {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let variables = draft.document().variables().iter();
        variables.map(|variable| variable.name.clone()).collect()
    })
}

fn name_result(studio: &Entity<Studio>, cx: &mut VisualTestContext, name: &str) {
    let input = form(studio, cx, |form, c| form.result[0].input.focus_handle(c));
    cx.update(|w, c| w.focus(&input, c));
    settle(cx);
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input(name);
    settle(cx);
}

/// Nobody has to make a table in Data first.
#[gpui::test]
fn the_result_gets_its_own_table_in_the_same_edit(cx: &mut TestAppContext) {
    let (studio, cx) = fixture(cx, Locale::En);
    let before = (tables(&studio, cx), body(&studio, cx));
    open(cx);
    let name = form(&studio, cx, |form, c| {
        form.result[0].input.read(c).value().to_owned()
    });
    assert_eq!(name, "Filtered rows");
    choose(&studio, cx, part(0, Part::Column), 0);
    write(&studio, cx, 0, 0, "North");
    for (name, words) in [("", NAME_RESULT), (" input ROWS ", NAME_TAKEN)] {
        name_result(&studio, cx, name);
        click(cx, APPLY);
        let problem = problem(&studio, cx).expect("it stays open");
        assert_eq!(problem, (None, Locale::En.label(words)));
        let at = form(&studio, cx, |form, _| form.problem.as_ref().map(|p| p.at));
        assert_eq!(at, Some(Spot::Result(0)));
        cx.update(|w, c| {
            let form = studio.read(c).table_form().unwrap();
            assert!(form.result[0].input.focus_handle(c).is_focused(w));
        });
    }
    name_result(&studio, cx, "Rows from the north");
    click(cx, APPLY);
    assert!(studio.read_with(cx, |s, _| s.no_open_form()));
    let after = tables(&studio, cx);
    assert_eq!(after.len(), before.0.len() + 1);
    assert_eq!(after.last().unwrap(), "Rows from the north");
    cx.simulate_keystrokes("ctrl-z");
    settle(cx);
    assert_eq!((tables(&studio, cx), body(&studio, cx)), before, "one Undo");
}

/// An older step may name a column that this program did not hand out.
fn from_a_file(wire: &[u8]) -> Document {
    use lensweft_editor::workflow::column_identity::saved::decode_for_run;

    let Ok(OpenedWorkflow::Editable(draft)) = decode_for_run(wire) else {
        panic!("the file opens for work");
    };
    Document::Editable(Box::new(Draft::new(draft)))
}

fn saved_wire(version: u32, condition: Value) -> Vec<u8> {
    let mut wire: Value = serde_json::from_slice(INPUT).unwrap();
    wire["body"] = json!([{
        "kind":"action","id":"keep","action":"data.filter","version":version,
        "inputs":{
            "table":{"kind":"variable","id":"source"},
            "condition":{"kind":"literal","value":{"type":"JSON","value":condition}},
        },
        "outputs":{"table":"valid"},
    }]);
    serde_json::to_vec(&wire).unwrap()
}

#[gpui::test]
fn a_filter_of_version_1_opens_in_the_form_and_is_saved_as_version_2(cx: &mut TestAppContext) {
    let (studio, cx) = fixture(cx, Locale::En);
    // As in a file from before: its column is one of a day long gone.
    let column = json!({"table_id":"source","provider_id":"prior","schema_id":"source",
        "schema_revision":"old","column_id":"old_column"});
    let old = saved_wire(
        1,
        json!({"all":[{"column":column,"op":"contains","text":"North"}]}),
    );
    exit(cx);
    studio.update_in(cx, |s, w, c| {
        s.replace_document(from_a_file(&old), "Saved before", w, c);
        s.document.editable_mut().unwrap().selected = Some(Id::new("keep").unwrap());
        s.open_variables(w, c);
    });
    settle(cx);
    cx.simulate_keystrokes("alt-i");
    settle(cx);
    define(cx);
    exit(cx);
    studio.update_in(cx, |s, w, c| {
        if !s.show_panel(Panel::Properties, w) {
            s.toggle_panel(Panel::Properties, w, c);
        }
    });
    settle(cx);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    let first = body(&studio, cx);
    click(cx, "saved-table-edit");
    form(&studio, cx, |form, c| {
        let [rule] = &form.filter().unwrap().rules[..] else {
            panic!("one rule")
        };
        assert_eq!(rule.operator, RuleOperator::Contains);
        assert_eq!(rule.values[0].input.read(c).value(), "North");
        assert!(
            rule.chosen.missing.is_some(),
            "it asks for the column again"
        );
        assert_eq!(
            form.result[0].variable.as_ref().map(Id::as_str),
            Some("valid")
        );
    });
    // Looking changes nothing.
    exit(cx);
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
    click(cx, "saved-table-edit");
    choose(&studio, cx, part(0, Part::Column), 0);
    click(cx, "filter-remove");
    click(cx, APPLY);
    let (version, condition) = saved_filter(&studio, cx);
    assert_eq!((version, condition.rows), (2, MatchingRows::Remove));
    cx.simulate_keystrokes("ctrl-z");
    settle(cx);
    assert_eq!(body(&studio, cx), first);
}

#[gpui::test]
fn the_form_stays_in_the_window_and_keeps_edits_until_decided(cx: &mut TestAppContext) {
    let (studio, cx) = fixture(cx, Locale::En);
    open(cx);
    for _ in 0..4 {
        click(cx, "filter-add-rule");
    }
    let before = studio.read_with(cx, |s, _| snapshot(s));
    for (width, height) in SIZES {
        cx.simulate_resize(size(px(width), px(height)));
        settle(cx);
        let sheet = cx.debug_bounds("table-form").unwrap();
        assert!(sheet.left() >= px(0.) && sheet.right() <= px(width));
        assert!(sheet.top() >= px(0.) && sheet.bottom() <= px(height));
        let settings = cx.debug_bounds("table-form-settings").unwrap();
        for button in [APPLY, "cancel-insert", "form-close"] {
            let button = cx.debug_bounds(button).unwrap();
            assert!(sheet.contains(&button.center()) && !settings.contains(&button.center()));
        }
        // The keyboard brings every control into view.
        let mut stops = form(&studio, cx, |form, c| form.stops(c));
        cx.update(|w, _| stops.retain(|stop| stop.is_rendered(w)));
        cx.update(|w, c| w.focus(&stops[0], c));
        settle(cx);
        for (at, stop) in stops.iter().enumerate().skip(1) {
            cx.simulate_keystrokes("tab");
            settle(cx);
            cx.update(|w, _| assert!(stop.is_focused(w), "stop {at} at {width}"));
        }
    }
    cx.simulate_resize(size(px(1440.), px(900.)));
    settle(cx);
    cx.simulate_click(point(px(300.), px(500.)), Modifiers::default());
    settle(cx);
    assert!(
        cx.debug_bounds("table-form").is_some(),
        "a press beside it keeps the work"
    );
    assert!(cx.debug_bounds("form-leave-question").is_some());
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(cx.debug_bounds("form-leave-question").is_none());
    click(cx, "cancel-insert");
    assert!(presses::closed(cx));
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
}

#[gpui::test]
fn removing_a_rule_moves_the_keyboard_to_the_next_one(cx: &mut TestAppContext) {
    let (studio, cx) = fixture(cx, Locale::En);
    open(cx);
    click(cx, "filter-add-rule");
    click(cx, "filter-add-rule");
    click(cx, "rule-1-remove");
    let (keys, next) = form(&studio, cx, |form, _| {
        let keys: Vec<_> = form
            .filter()
            .unwrap()
            .rules
            .iter()
            .map(|rule| rule.key)
            .collect();
        (keys, form.filter().unwrap().rules[1].focus[3].clone())
    });
    assert_eq!(keys, [0, 2]);
    cx.update(|w, _| assert!(next.is_focused(w)));
    click(cx, "rule-2-remove");
    click(cx, "rule-0-remove");
    click(cx, APPLY);
    assert_eq!(problem(&studio, cx), Some((None, "Add at least one rule.")));
}

/// A press on Apply that has begun belongs to the columns and the draft of that
/// moment. When they change under it, nothing is added.
#[gpui::test]
fn apply_does_nothing_once_the_columns_or_the_draft_are_others(cx: &mut TestAppContext) {
    for other_draft in [false, true] {
        let (studio, cx) = fixture(cx, Locale::En);
        open(cx);
        let before = studio.read_with(cx, |s, _| snapshot(s));
        fill(&studio, cx);
        let at = cx.debug_bounds(APPLY).unwrap().center();
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        studio.update_in(cx, |s, w, c| {
            if other_draft {
                s.replace_document(fresh_document(&before.0), "Same wire, new draft", w, c);
            } else {
                let attached = s.tabular_metadata.as_mut().unwrap();
                attached.attachment.invalidate_sort_visits();
                c.notify();
            }
        });
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        settle(cx);
        let after = studio.read_with(cx, |s, _| snapshot(s));
        assert_eq!((&after.0, after.2), (&before.0, before.2));
        if other_draft {
            assert!(studio.read_with(cx, |s, _| s.no_open_form()));
        } else {
            let stale = Locale::En.label(STALE);
            assert_eq!(problem(&studio, cx), Some((None, stale)));
        }
    }
}

/// The program with a step that reads this file, and its columns known because
/// the user chose the file for the step.
fn with_file<'a>(
    app: &'a mut TestAppContext,
    path: &std::path::Path,
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    with_file_and(app, path, None, None)
}

fn with_file_and<'a>(
    app: &'a mut TestAppContext,
    path: &std::path::Path,
    more: Option<Value>,
    before_read: Option<Value>,
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    app.update(crate::ui::init_studio_kit);
    let (studio, cx) = fixture(app, Locale::En);
    exit(cx);
    let path = path.to_str().unwrap().to_owned();
    let mut wire: Value = serde_json::from_slice(INPUT).unwrap();
    wire["variables"] = json!([
        {"id":"source","name":"Orders","type":"DataTable","scope":"local"},
    ]);
    wire["variables"].as_array_mut().unwrap().extend(more);
    wire["body"] = json!([{"id":"read","kind":"action","action":"csv.read","version":1,
        "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":path}}},
        "outputs":{"table":"source"}}]);
    if let Some(step) = before_read {
        wire["body"].as_array_mut().unwrap().insert(0, step);
    }
    studio.update_in(cx, |s, w, c| {
        let document = fresh_document(&serde_json::to_vec(&wire).unwrap());
        s.replace_document(document, "Orders", w, c);
        let step = Id::new("read").unwrap();
        s.document.editable_mut().unwrap().selected = Some(step.clone());
        s.learn_file_columns(&step, Some(path), c);
    });
    settle(cx);
    (studio, cx)
}

/// The rows as they are once typing has stopped and the work is done.
fn wait(cx: &mut VisualTestContext) {
    // Once more when a file had to be opened first.
    for _ in 0..2 {
        cx.executor().advance_clock(Duration::from_millis(300));
        settle(cx);
    }
}

fn count(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> [Option<usize>; 4] {
    form(studio, cx, |form, _| {
        let shown = form.preview.shown.as_ref().expect("rows are shown");
        let pile = |id| {
            let mut piles = shown.piles.iter();
            piles.find(|pile| pile.id == id).map(|pile| pile.count)
        };
        let source = shown.total.chars().filter(char::is_ascii_digit);
        let source: String = source.collect();
        [
            source.parse().ok(),
            pile("table-form-stay"),
            pile("table-form-go"),
            pile("table-form-unread"),
        ]
    })
}

fn first_row(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<String> {
    form(studio, cx, |form, c| {
        form.preview.rows().unwrap().cells(0, c)
    })
}

#[gpui::test]
fn a_workflow_stop_before_filter_settles_the_preview(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orders.csv");
    std::fs::write(&path, "Order,Amount\nA-1,1500\n").unwrap();
    let stop = json!({"id":"finish","kind":"stop","version":1});
    let (studio, cx) = with_file_and(app, &path, None, Some(stop));
    let before = studio.read_with(cx, |s, _| snapshot(s));
    picker(cx);
    click(cx, "picker-filter-authorized");
    wait(cx);
    form(&studio, cx, |form, _| {
        let preview = &form.preview;
        assert!(matches!(&preview.state, preview::State::None(words)
            if words.contains("did not come to it")));
        assert!(preview.since.is_none() && preview.shown.is_none());
    });
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
}

#[gpui::test]
fn the_rows_beside_the_form_follow_the_rules_and_the_file(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orders.csv");
    std::fs::write(
        &path,
        "Order,Amount\nA-1,1500\nA-2,20\nA-3,none\nA-4,3000\n",
    )
    .unwrap();
    let (studio, cx) = with_file(cx, &path);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    picker(cx);
    click(cx, "picker-filter-authorized");
    wait(cx);
    // Before there is a rule, every row that comes in.
    assert_eq!(count(&studio, cx), [Some(4), None, None, None]);
    assert_eq!(first_row(&studio, cx), ["A-1", "1500"]);

    choose(&studio, cx, part(0, Part::Column), 1);
    choose(&studio, cx, part(0, Part::Reading), 2);
    choose(&studio, cx, part(0, Part::Operator), 5);
    write(&studio, cx, 0, 0, "1000");
    wait(cx);
    assert_eq!(count(&studio, cx), [Some(4), Some(2), Some(2), Some(1)]);
    click(cx, "table-form-go");
    settle(cx);
    assert_eq!(first_row(&studio, cx), ["A-2", "20"]);
    click(cx, "table-form-unread");
    settle(cx);
    assert_eq!(first_row(&studio, cx), ["A-3", "none"]);
    let words = form(&studio, cx, |form, _| {
        let piles = &form.preview.shown.as_ref().unwrap().piles;
        piles
            .iter()
            .map(|p| p.words(Locale::En))
            .collect::<Vec<_>>()
    });
    assert_eq!(words, ["Stay 2", "Go 2", "Could not read 1 cell"]);
    click(cx, "filter-remove");
    wait(cx);
    assert_eq!(count(&studio, cx), [Some(4), Some(2), Some(2), Some(1)]);
    click(cx, "table-form-stay");
    settle(cx);
    assert_eq!(first_row(&studio, cx), ["A-2", "20"]);
    assert_eq!(
        studio.read_with(cx, |s, _| snapshot(s)),
        before,
        "only a look"
    );

    // The button for another file is there as long as the form is open, for the
    // pointer and for the keyboard.
    let other = dir.path().join("other.csv");
    let wrong = dir.path().join("wrong.csv");
    std::fs::write(&other, "Order,Amount\nB-1,7\n").unwrap();
    std::fs::write(&wrong, "Town\nHue\n").unwrap();
    let choose_other = |cx: &mut VisualTestContext, file: &std::path::Path| {
        let stops = form(&studio, cx, |form, c| form.stops(c));
        let button = form(&studio, cx, |form, _| {
            form.preview
                .files
                .as_ref()
                .unwrap()
                .others()
                .next()
                .unwrap()
        });
        assert!(stops.contains(&button));
        cx.update(|w, _| assert!(button.is_rendered(w)));
        click(cx, "run-file-other-0");
        assert!(cx.did_prompt_for_paths());
        let file = file.to_owned();
        cx.simulate_path_prompt_response(move |_| Some(vec![file]));
        wait(cx);
        wait(cx);
    };
    choose_other(cx, &wrong);
    form(&studio, cx, |form, _| {
        assert!(form.preview.shown.is_none(), "these columns are not there");
        assert_eq!(form.filter().unwrap().rules.len(), 1, "nothing is lost");
    });
    choose_other(cx, &other);
    assert_eq!(count(&studio, cx), [Some(1), Some(1), Some(0), None]);
    assert_eq!(first_row(&studio, cx), ["B-1", "7"]);

    // After Stop, only a file that was really chosen is read.
    studio.update(cx, |s, c| {
        let form = s.picker.as_mut().unwrap().table_form.as_mut().unwrap();
        form.preview.halt();
        c.notify();
    });
    settle(cx);
    assert!(cx.debug_bounds("table-form-stopped").is_some());
    click(cx, "run-file-other-0");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| None);
    wait(cx);
    wait(cx);
    assert!(cx.debug_bounds("table-form-stopped").is_some());
    choose_other(cx, &other);
    assert!(cx.debug_bounds("table-form-stopped").is_none());
    assert_eq!(first_row(&studio, cx), ["B-1", "7"]);

    // The whole tables go with the form.
    exit(cx);
    assert!(studio.read_with(cx, |s, _| s.no_open_form()));
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
}

/// A path that came with the workflow is only a wish. Nothing opens the file
/// until the user says so.
/// Only the settings with the rule use the value, and a run takes no other.
#[gpui::test]
fn the_rows_follow_a_rule_that_uses_a_saved_value(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orders.csv");
    std::fs::write(&path, "Order,Amount\nA-1,1500\nA-2,20\nA-3,none\n").unwrap();
    let one = json!({"id":"one","name":"One order","type":"Text","scope":"input",
        "default":{"type":"Text","value":"A-2"}});
    let (studio, cx) = with_file_and(cx, &path, Some(one), None);
    picker(cx);
    click(cx, "picker-filter-authorized");
    choose(&studio, cx, part(0, Part::Column), 0);
    choose(&studio, cx, part(0, Part::Value(0)), 0);
    wait(cx);
    assert!(form(&studio, cx, |form, _| {
        form.filter().unwrap().rules[0].values[0].variable.is_some()
    }));
    assert_eq!(count(&studio, cx), [Some(3), Some(1), Some(2), None]);
    assert_eq!(first_row(&studio, cx), ["A-2", "20"]);
}

#[gpui::test]
fn a_file_that_nobody_chose_is_asked_for(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orders.csv");
    std::fs::write(&path, "Alpha,Beta\nNorth,1\nSouth,2\n").unwrap();
    let (studio, cx) = with_file(cx, &path);
    studio.update(cx, |s, _| s.given_columns.forget_chosen_files());
    picker(cx);
    click(cx, "picker-filter-authorized");
    wait(cx);
    assert!(form(&studio, cx, |form, _| form.preview.shown.is_none()));
    // One button in the narrow form, and nothing beside the fields yet.
    assert!(cx.debug_bounds("table-form-side").is_none());
    click(cx, "table-form-see-rows");
    wait(cx);
    assert_eq!(count(&studio, cx), [Some(2), None, None, None]);
    // A small window has the rows and the settings in place of each other.
    cx.simulate_resize(size(px(640.), px(430.)));
    settle(cx);
    assert!(cx.debug_bounds("table-form-side").is_none());
    click(cx, "table-form-rows");
    settle(cx);
    assert!(cx.debug_bounds("table-form-settings").is_none());
    let sheet = cx.debug_bounds("table-form").unwrap();
    let rows = cx.debug_bounds("table-form-table").unwrap();
    assert!(rows.size.height > px(80.) && rows.bottom() <= sheet.bottom());
}

/// Escape closes the list that is open, then the form.
#[gpui::test]
fn escape_closes_the_open_list_before_the_form(cx: &mut TestAppContext) {
    let (studio, cx) = fixture(cx, Locale::En);
    open(cx);
    choose(&studio, cx, part(0, Part::Column), 1);
    let field = form(&studio, cx, |form, _| {
        form.field_focus(part(0, Part::Column)).unwrap()
    });
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(form(&studio, cx, |form, _| form.open.is_some()));
    cx.simulate_keystrokes("escape");
    settle(cx);
    form(&studio, cx, |form, _| {
        assert!(form.open.is_none());
        assert!(form.filter().unwrap().rules[0].chosen.column.is_some());
    });
    cx.update(|w, _| assert!(field.is_focused(w)));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(studio.read_with(cx, |s, _| s.no_open_form()));
}

/// The button of the file goes away with the choice. The keyboard goes on in
/// the form, and Apply in the small window shows the field that is wrong.
#[gpui::test]
fn the_keyboard_stays_in_the_form(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orders.csv");
    std::fs::write(&path, "Alpha,Beta\nNorth,1\nSouth,2\n").unwrap();
    let (studio, cx) = with_file(cx, &path);
    studio.update(cx, |s, _| s.given_columns.forget_chosen_files());
    picker(cx);
    click(cx, "picker-filter-authorized");
    wait(cx);
    click(cx, "table-form-see-rows");
    wait(cx);
    let inside = |cx: &mut VisualTestContext| {
        let stops = form(&studio, cx, |form, c| form.stops(c));
        cx.update(|w, _| {
            let held = stops.iter().find(|stop| stop.is_focused(w));
            held.is_some_and(|stop| stop.is_rendered(w))
        })
    };
    assert!(inside(cx));
    cx.simulate_resize(size(px(640.), px(430.)));
    settle(cx);
    click(cx, "table-form-rows");
    settle(cx);
    assert!(cx.debug_bounds("table-form-settings").is_none());
    click(cx, APPLY);
    settle(cx);
    assert_eq!(problem(&studio, cx), Some((Some(0), "Choose a column")));
    assert!(cx.debug_bounds("table-form-settings").is_some());
    let column = form(&studio, cx, |form, _| {
        form.filter().unwrap().rules[0].focus[0].clone()
    });
    cx.update(|w, _| assert!(column.is_focused(w) && column.is_rendered(w)));
}

/// A list of values can be written without the pointer, and a line that stays
/// empty is no value.
#[gpui::test]
fn values_of_a_list_are_added_with_the_keyboard(cx: &mut TestAppContext) {
    let (studio, cx) = fixture(cx, Locale::En);
    open(cx);
    choose(&studio, cx, part(0, Part::Column), 0);
    let all = rules::operators(CellCompare::Text { ignore_case: false }, RuleOperator::Is);
    let row = all.iter().position(|one| *one == RuleOperator::OneOf);
    choose(&studio, cx, part(0, Part::Operator), row.unwrap());
    write(&studio, cx, 0, 0, "North");
    let more = form(&studio, cx, |form, c| {
        let more = form.filter().unwrap().rules[0].focus[4].clone();
        assert!(form.stops(c).contains(&more));
        more
    });
    for _ in 0..2 {
        cx.update(|w, c| w.focus(&more, c));
        settle(cx);
        cx.simulate_keystrokes("enter");
        settle(cx);
    }
    click(cx, APPLY);
    let rule = saved_filter(&studio, cx).1.rules.remove(0);
    assert_eq!(rule.values, [RuleValue::Literal("North".into())]);
}

#[gpui::test]
fn form_switch_filter_keeps_invalid_text_until_discard(app: &mut TestAppContext) {
    let (studio, cx) = fixture(app, Locale::En);
    exit(cx);
    let column = json!({"table_id":"source","provider_id":"prior","schema_id":"source",
        "schema_revision":"old","column_id":"old_column"});
    let mut wire: Value = serde_json::from_slice(&saved_wire(
        1,
        json!({"all":[{"column":column,"op":"contains","text":"North"}]}),
    ))
    .unwrap();
    wire["body"].as_array_mut().unwrap().push(json!({
        "id":"finish","kind":"stop","version":1
    }));
    cx.simulate_resize(size(px(1440.), px(900.)));
    studio.update_in(cx, |s, w, c| {
        s.replace_document(
            from_a_file(&serde_json::to_vec(&wire).unwrap()),
            "Orders",
            w,
            c,
        );
        s.document.editable_mut().unwrap().selected = Some(Id::new("keep").unwrap());
        s.open_variables(w, c);
    });
    settle(cx);
    cx.simulate_keystrokes("alt-i");
    settle(cx);
    define(cx);
    exit(cx);
    let open = |cx: &mut VisualTestContext| {
        studio.update_in(cx, |s, w, c| {
            s.document.editable_mut().unwrap().selected = Some(Id::new("keep").unwrap());
            s.edit_step(w, c);
        });
        settle(cx);
        assert!(cx.debug_bounds("table-form").is_some());
    };
    let finish = |cx: &mut VisualTestContext| {
        let at = studio.read_with(cx, |s, _| {
            s.canvas_controls.borrow()["node-finish"]
                .bounds
                .get()
                .center()
        });
        cx.simulate_click(at, Modifiers::default());
        settle(cx);
    };
    let before = body(&studio, cx);
    open(cx);
    finish(cx);
    assert!(presses::closed(cx));
    open(cx);
    write(&studio, cx, 0, 0, "South");
    finish(cx);
    assert!(cx.debug_bounds("form-leave-question").is_some());
    click(cx, APPLY);
    let field = form(&studio, cx, |f, _| {
        f.field_focus(part(0, Part::Column)).unwrap()
    });
    assert!(cx.update(|w, _| field.is_focused(w)));
    assert!(form(&studio, cx, |f, _| f.problem.is_some()));
    click(cx, "form-discard");
    assert!(presses::closed(cx));
    assert_eq!(body(&studio, cx), before);
}

fn press_step_for_switch(studio: &Entity<Studio>, cx: &mut VisualTestContext, id: &str) {
    let point = studio.read_with(cx, |s, _| {
        let at = s.canvas_controls.borrow()[&format!("node-{id}")]
            .bounds
            .get()
            .center();
        assert!(s.scroll.bounds().contains(&at), "{id} at {at:?}");
        at
    });
    assert!(!cx.debug_bounds("table-form").unwrap().contains(&point));
    cx.simulate_click(point, Modifiers::default());
    settle(cx);
}

#[gpui::test]
fn form_switch_filter_closes_after_restoring_incomplete_defaults(app: &mut TestAppContext) {
    let (studio, cx) = fixture(app, Locale::En);
    cx.simulate_resize(size(px(1440.), px(900.)));
    settle(cx);
    open(cx);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    click(cx, "filter-add-rule");
    click(cx, "rule-1-remove");
    let blank = studio.read_with(cx, |s, _| {
        let b = s.clear_view();
        point(b.left() + px(18.), b.center().y)
    });
    cx.simulate_click(blank, Modifiers::default());
    settle(cx);
    assert!(presses::closed(cx));
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
}

#[gpui::test]
fn mounted_w2_filter(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    for &locale in crate::ui::form_controls::field::gallery::w2_locales() {
        filter_case(app, locale);
    }
}

fn filter_case(app: &mut TestAppContext, locale: Locale) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orders.csv");
    std::fs::write(
        &path,
        "Order,Amount
A-1,750
A-2,320
A-3,880
A-4,410
A-5,900
A-6,760
A-7,110
A-8,520
A-9,680
A-10,90
",
    )
    .unwrap();
    let (studio, cx) = with_file(app, &path);
    cx.simulate_resize(size(px(1366.), px(720.)));
    cx.simulate_scale_factor_change(1.);
    studio.update(cx, |s, c| {
        s.locale = locale;
        s.workbench.prefs[Side::Right as usize].open = true;
        s.workbench.prefs[Side::Right as usize].size = 340;
        c.notify();
    });
    let before = studio.read_with(cx, |s, _| snapshot(s));
    settle(cx);
    picker(cx);
    click(cx, "picker-filter-authorized");
    wait(cx);
    choose(&studio, cx, part(0, Part::Column), 1);
    choose(&studio, cx, part(0, Part::Reading), 2);
    choose(&studio, cx, part(0, Part::Operator), 5);
    write(&studio, cx, 0, 0, "500");
    wait(cx);
    cx.executor().advance_clock(Duration::from_secs(7));
    settle(cx);
    assert_eq!(count(&studio, cx), [Some(10), Some(6), Some(4), None]);
    studio.update_in(cx, |s, w, c| w.focus(&s.focus, c));
    crate::ui::form_controls::field::gallery::w2_frame(cx, ("filter-rows", locale), |dark, cx| {
        studio.update(cx, |s, c| s.apply_theme(dark, c));
        crate::ui::form_controls::field::gallery::draw(cx);
        cx.debug_bounds("table-form").unwrap()
    });
    let bounds = cx.debug_bounds("filter-threshold").unwrap();
    let press = point(bounds.left() + bounds.size.width * 0.35, bounds.center().y);
    let release = point(bounds.left() + bounds.size.width * 0.75, bounds.center().y);
    cx.simulate_mouse_down(press, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(bounds.center(), MouseButton::Left, Modifiers::default());
    settle(cx);
    cx.simulate_mouse_move(release, MouseButton::Left, Modifiers::default());
    settle(cx);
    cx.simulate_mouse_up(release, MouseButton::Left, Modifiers::default());
    wait(cx);
    let value = |cx: &mut VisualTestContext| {
        form(&studio, cx, |form, cx| {
            form.filter().unwrap().rules[0].values[0]
                .input
                .read(cx)
                .value()
                .parse::<i32>()
                .unwrap()
        })
    };
    let moved = value(cx);
    assert!(moved > 500);
    cx.simulate_keystrokes("right");
    wait(cx);
    assert_eq!(value(cx), moved + 1);
    cx.simulate_keystrokes("ctrl-z");
    wait(cx);
    assert_eq!(value(cx), moved, "undo the keyboard step");
    cx.simulate_keystrokes("ctrl-z");
    wait(cx);
    assert_eq!(value(cx), 500, "undo the whole drag");
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)).2, before.2 + 1);
}
