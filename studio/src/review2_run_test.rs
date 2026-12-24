// Independent review: running an opened workflow that repeats steps over a list,
// and telling the typed inputs of one run apart.
fn review2_action(key: &str, action: &str, inputs: &[(&str, Input)], output: (&str, &str)) -> Node {
    Node::Action {
        id: Id::new(key).unwrap(),
        action: Action::catalog(
            action,
            1,
            Bindings {
                inputs: inputs
                    .iter()
                    .map(|(key, value)| ((*key).into(), value.clone()))
                    .collect(),
                outputs: [(output.0.into(), Id::new(output.1).unwrap())].into(),
            },
        )
        .unwrap(),
    }
}

fn review2_loop(body: Vec<Node>) -> WorkflowDocument {
    let id = |s: &str| Id::new(s).unwrap();
    let vars = [
        ("prefix", Scalar::Text, Scope::Input),
        ("parts", Scalar::List, Scope::Local),
        ("part", Scalar::Text, Scope::Local),
        ("clean", Scalar::Text, Scope::Local),
    ]
    .into_iter()
    .map(|(key, ty, scope)| Variable {
        id: id(key),
        name: key.into(),
        ty,
        scope,
    })
    .collect();
    let split = review2_action(
        "split",
        "text.split",
        &[
            ("text", Input::Text("a,b".into())),
            ("delimiter", Input::Text(",".into())),
        ],
        ("parts", "parts"),
    );
    let each = Node::ForEach {
        id: id("each"),
        items: id("parts"),
        item: id("part"),
        cells: vec![],
        body,
    };
    WorkflowDocument::with_variables(id("loop"), 0, vec![split, each], vars).unwrap()
}

/// Save, reopen from disk like a user, then open Run setup.
fn review2_setup(
    app: &mut TestAppContext,
    doc: WorkflowDocument,
) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("review.lwflow");
    Draft::new(WorkflowDraft::new("Review", EditorSession::new(doc)))
        .save_as(&path)
        .unwrap();
    let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    test.simulate_resize(size(px(1024.), px(768.)));
    test.simulate_accessibility_activation();
    studio.update_in(test, |s, w, c| {
        s.locale = Locale::En;
        w.activate_window();
        s.load_file(path, w, c);
        assert!(s.document.editable().is_some(), "opens for editing");
    });
    test.run_until_parked();
    test.simulate_keystrokes("ctrl-f5");
    test.run_until_parked();
    (studio, test)
}

fn review2_run(test: &mut VisualTestContext) {
    // Without an input, Run has already started.
    if let Some(submit) = test.debug_bounds("runtime-v1-submit") {
        test.simulate_click(submit.center(), Default::default());
    }
    test.run_until_parked();
    for _ in 0..16 {
        test.executor().advance_clock(Duration::from_millis(20));
        test.run_until_parked();
        if test.debug_bounds("run-results-reading").is_some() {
            break;
        }
    }
}

#[gpui::test]
fn review2_run_setup_asks_for_an_input_used_only_inside_a_loop(app: &mut TestAppContext) {
    let prefix = Input::Variable(Id::new("prefix").unwrap());
    let doc = review2_loop(vec![review2_action(
        "trim",
        "text.trim",
        &[("text", prefix)],
        ("text", "clean"),
    )]);
    let (studio, test) = review2_setup(app, doc);
    let asked: Vec<_> = studio.read_with(test, |s, _| {
        let panel = s.in_memory.as_ref().unwrap();
        panel.inputs.iter().map(|i| i.name.clone()).collect()
    });
    test.simulate_input("Q4");
    review2_run(test);
    studio.read_with(test, |s, _| {
        let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
        let report = active.report.as_ref().unwrap();
        assert_eq!(
            (asked, report.terminal),
            (vec!["prefix".to_owned()], runtime_v1::Terminal::Succeeded),
            "LOOP_INPUT_NOT_ASKED"
        );
    });
}

#[gpui::test]
fn review2_run_refused_inside_a_loop_offers_that_step(app: &mut TestAppContext) {
    let refused = Id::new("refused").unwrap();
    let doc = review2_loop(vec![Node::Action {
        id: refused.clone(),
        action: unlisted_notification(),
    }]);
    let (studio, test) = review2_setup(app, doc);
    review2_run(test);
    studio.read_with(test, |s, _| {
        let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
        let report = active.report.as_ref().unwrap();
        assert_eq!(report.rejected_node.as_ref(), Some(&refused));
        let steps: Vec<_> = active
            .summary
            .as_ref()
            .unwrap()
            .steps
            .iter()
            .map(|step| step.id.as_str().to_owned())
            .collect();
        assert!(
            steps.iter().any(|step| step == "refused"),
            "REFUSED_LOOP_STEP_NOT_OFFERED: {steps:?}"
        );
    });
}

/// The rules of an If ask for their input, are told in words, and name the
/// value that does not fit.
#[gpui::test]
fn an_if_with_rules_is_told_in_words_and_names_a_value_that_does_not_fit(
    app: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{
        if_rules::{IfRule, IfRules},
        typed_table::{CellCompare, NumberFormat, RuleMatch, RuleOperator, RuleValue},
    };
    let id = |s: &str| Id::new(s).unwrap();
    let doc = review2_loop(vec![Node::IfV2 {
        id: id("choose"),
        condition: lensweft_editor::IfV2Condition::Rules(IfRules {
            rule_match: RuleMatch::All,
            rules: vec![IfRule {
                source: id("prefix"),
                compare: CellCompare::Number(NumberFormat::PLAIN),
                operator: RuleOperator::Greater,
                values: vec![RuleValue::Literal("5".into())],
            }],
        }),
        then_body: vec![],
        else_body: vec![],
    }]);
    let (studio, test) = review2_setup(app, doc);
    test.simulate_input("Q4");
    review2_run(test);
    studio.update(test, |s, cx| {
        let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
        let report = active.report.as_ref().unwrap();
        let failed = runtime_v1::Terminal::Failed(runtime_v1::Failure::UnfitValue);
        assert_eq!(report.terminal, failed);
        assert_eq!(report.refused_variable, Some(id("prefix")));
        s.document.editable_mut().unwrap().selected = Some(id("choose"));
        let draft = s.document.editable().unwrap();
        let Some(Node::IfV2 { condition, .. }) = draft.selected_node() else {
            panic!("the If")
        };
        let words = typed_condition_editor::caption(draft, condition, Locale::En);
        assert!(words.starts_with(
            "When all rules are true\n1. prefix is greater than \"5\" (number, decimal sign \".\")\n"
        ));
        cx.notify();
    });
    test.run_until_parked();
    assert!(test.debug_bounds("run-results-refused-variable").is_some());
}

/// `Split` makes `items`, then the loop runs `body` for each.
fn review2_loop_over(items: String, body: Vec<Node>) -> WorkflowDocument {
    let doc = review2_loop(body);
    let mut nodes = doc.body().to_vec();
    nodes[0] = review2_action(
        "split",
        "text.split",
        &[
            ("text", Input::Text(items)),
            ("delimiter", Input::Text(",".into())),
        ],
        ("parts", "parts"),
    );
    let id = Id::new("loop").unwrap();
    WorkflowDocument::with_variables(id, 0, nodes, doc.variables().to_vec()).unwrap()
}

#[gpui::test]
fn review2_run_failed_on_the_second_item_is_not_shown_as_completed(app: &mut TestAppContext) {
    // The items are "x" and "": Replace refuses the second, an empty Find value.
    let id = |s: &str| Id::new(s).unwrap();
    let replace = review2_action(
        "replace",
        "text.replace",
        &[
            ("text", Input::Text("b".into())),
            ("from", Input::Variable(id("part"))),
            ("to", Input::Text("c".into())),
        ],
        ("text", "clean"),
    );
    let around = Node::IfV2 {
        id: id("around"),
        condition: lensweft_editor::IfV2Condition::Literal(true),
        then_body: vec![replace],
        else_body: vec![],
    };
    let (studio, test) = review2_setup(app, review2_loop_over("x,".into(), vec![around]));
    review2_run(test);
    studio.read_with(test, |s, _| {
        let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
        assert_eq!(
            active.report.as_ref().unwrap().terminal,
            runtime_v1::Terminal::Failed(runtime_v1::Failure::EmptyPattern)
        );
        let summary = active.summary.as_ref().unwrap();
        assert_eq!(summary.failed_step(), Some(&id("replace")));
        assert_eq!(
            summary.terminal_mark(&id("around")),
            None,
            "the If around the failed step did not finish its last round"
        );
    });
}

#[gpui::test]
fn review2_run_loop_stopped_by_the_size_limit_is_failed_not_refused(app: &mut TestAppContext) {
    let id = |s: &str| Id::new(s).unwrap();
    let trim = review2_action(
        "trim",
        "text.trim",
        &[("text", Input::Text("x".repeat(300)))],
        ("text", "clean"),
    );
    let (studio, test) = review2_setup(app, review2_loop_over(["a"; 256].join(","), vec![trim]));
    review2_run(test);
    studio.read_with(test, |s, _| {
        let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
        let report = active.report.as_ref().unwrap();
        assert_eq!(
            (report.terminal, report.rejected_node.as_ref()),
            (
                runtime_v1::Terminal::Failed(runtime_v1::Failure::Limit),
                Some(&id("each"))
            )
        );
        assert_eq!(
            active.summary.as_ref().unwrap().terminal_mark(&id("each")),
            Some(run_summary::TerminalMark::Failed)
        );
    });
}

#[gpui::test]
fn review2_run_setup_checks_fields_inside_a_loop(app: &mut TestAppContext) {
    let replace = review2_action(
        "replace",
        "text.replace",
        &[
            ("text", Input::Text("b".into())),
            ("from", Input::Text(String::new())),
            ("to", Input::Text("c".into())),
        ],
        ("text", "clean"),
    );
    let (_studio, test) = review2_setup(app, review2_loop(vec![replace]));
    assert!(
        test.debug_bounds("runtime-v1-authored-check-detail")
            .is_some(),
        "the empty Find value is found before the run"
    );
}

#[gpui::test]
fn review2_run_inputs_of_one_type_have_their_own_names(app: &mut TestAppContext) {
    let id = |s: &str| Id::new(s).unwrap();
    let vars = [
        ("price", Scope::Input),
        ("fee", Scope::Input),
        ("total", Scope::Output),
    ]
    .into_iter()
    .map(|(key, scope)| Variable {
        id: id(key),
        name: "Amount".into(),
        ty: Scalar::Integer,
        scope,
    })
    .collect();
    let body = vec![review2_action(
        "add",
        "number.add",
        &[
            ("left", Input::Variable(id("price"))),
            ("right", Input::Variable(id("fee"))),
        ],
        ("result", "total"),
    )];
    let doc = WorkflowDocument::with_variables(id("sum"), 0, body, vars).unwrap();
    let (_studio, test) = review2_setup(app, doc);
    let tree: serde_json::Value =
        test.update(|w, _| serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap());
    let names: Vec<_> = tree["nodes"]
        .as_object()
        .unwrap()
        .values()
        .filter(|n| n["aria"]["role"] == "TextInput")
        .filter_map(|n| n["aria"]["label"].as_str())
        .filter(|label| label.contains("Amount"))
        .collect();
    assert_eq!(names.len(), 2, "{names:?}");
    assert_ne!(names[0], names[1], "SAME_ACCESSIBLE_NAME");
}

/// Which branches of the present Steps list say that they did not run.
fn review2_not_run(studio: &Entity<Studio>, test: &mut VisualTestContext) -> Vec<String> {
    studio.update(test, |s, c| {
        s.document.editable_mut().unwrap().view = View::Steps;
        c.notify();
    });
    test.run_until_parked();
    test.update(|w, c| {
        w.refresh();
        w.draw(c).clear(c);
    });
    let keys: Vec<_> = studio.read_with(test, |s, _| {
        let controls = s.canvas_controls.borrow();
        let heading = |key: &&String| key.starts_with("steps-heading-");
        controls.keys().filter(heading).cloned().collect()
    });
    let mut said: Vec<_> = keys
        .into_iter()
        .filter(|key| {
            let word = format!("{key}-summary");
            test.debug_bounds(word.leak()).is_some()
        })
        .map(|key| key.replace("steps-heading-insert/", ""))
        .collect();
    said.sort();
    said
}

fn review2_if(key: &str, answer: bool, yes: Vec<Node>, no: Vec<Node>) -> Node {
    Node::IfV2 {
        id: Id::new(key).unwrap(),
        condition: lensweft_editor::IfV2Condition::Literal(answer),
        then_body: yes,
        else_body: no,
    }
}

fn review2_text(key: &str, find: &str) -> Node {
    review2_action(
        key,
        "text.replace",
        &[
            ("text", Input::Text("aaaa".into())),
            ("from", Input::Text(find.into())),
            // Over the limit for one text when "a" is found.
            ("to", Input::Text("x".repeat(4096))),
        ],
        ("text", "clean"),
    )
}

#[gpui::test]
fn steps_say_which_branches_the_run_did_not_take(app: &mut TestAppContext) {
    let step = |key: &str| review2_text(key, "b");
    // Empty and filled branches, one condition inside another.
    let body = vec![
        review2_if("one", true, vec![step("a")], vec![]),
        review2_if(
            "two",
            false,
            vec![review2_if("inner", true, vec![step("b")], vec![])],
            vec![review2_if("three", true, vec![], vec![step("c")])],
        ),
        step("last"),
    ];
    let vars = review2_loop(vec![]).variables().to_vec();
    let id = Id::new("branches").unwrap();
    let doc = WorkflowDocument::with_variables(id, 0, body, vars.clone()).unwrap();
    let (studio, test) = review2_setup(app, doc);
    review2_run(test);
    assert_eq!(
        review2_not_run(&studio, test),
        [
            "one/else/~",
            "two/else/three/else/~",
            "two/then/inner/else/~",
            "two/then/inner/then/~",
            "two/then/~",
        ]
    );
    // The words of a place to add a step go during a visit, their room stays.
    let last = |test: &mut VisualTestContext| test.debug_bounds("steps-row-node-last").unwrap();
    let (key, during) = ("insert/one/then/a", last(test));
    let height = |test: &mut VisualTestContext| {
        let row = test.debug_bounds(format!("steps-row-{key}").leak());
        row.unwrap().size.height
    };
    let held = height(test);
    studio.update_in(test, |s, w, c| s.close_in_memory(w, c));
    assert_eq!(review2_not_run(&studio, test), Vec::<String>::new());
    assert_eq!(height(test), held);
    assert_eq!(last(test).top(), during.top());
}

#[gpui::test]
fn steps_claim_nothing_about_a_branch_the_run_did_not_reach(app: &mut TestAppContext) {
    // The step in the first condition fails, so the second is never asked.
    let body = vec![
        review2_if("one", true, vec![review2_text("fails", "a")], vec![]),
        review2_if("two", true, vec![review2_text("b", "b")], vec![]),
    ];
    let vars = review2_loop(vec![]).variables().to_vec();
    let id = Id::new("failed").unwrap();
    let doc = WorkflowDocument::with_variables(id, 0, body, vars).unwrap();
    let (studio, test) = review2_setup(app, doc);
    review2_run(test);
    assert_eq!(review2_not_run(&studio, test), ["one/else/~"]);
}

#[gpui::test]
fn steps_do_not_judge_an_empty_branch_by_the_last_item_of_a_loop(app: &mut TestAppContext) {
    let around = review2_if("around", true, vec![review2_text("b", "b")], vec![]);
    let (studio, test) = review2_setup(app, review2_loop_over("x,y".into(), vec![around]));
    review2_run(test);
    assert_eq!(review2_not_run(&studio, test), Vec::<String>::new());
}
