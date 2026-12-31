use super::*;

pub(super) fn parts(text: &str) -> Node {
    Node::Action {
        id: id("split"),
        action: Action::catalog(
            "text.split",
            1,
            Bindings {
                inputs: [
                    ("text".into(), literal(text)),
                    ("delimiter".into(), literal(",")),
                ]
                .into(),
                outputs: [("parts".into(), id("parts"))].into(),
            },
        )
        .unwrap(),
    }
}

pub(super) fn each(name: &str, item: &str, body: Vec<Node>) -> Node {
    Node::ForEach {
        id: id(name),
        items: id("parts"),
        item: id(item),
        cells: vec![],
        body,
    }
}

fn wire(producer: Node, body: Vec<Node>) -> Vec<u8> {
    draft(
        vec![producer, each("outer", "word", body)],
        vec![
            Variable {
                ty: Scalar::List,
                ..variable("parts", Scope::Local)
            },
            variable("word", Scope::Local),
            variable("inner_word", Scope::Local),
            variable("answer", Scope::Output),
        ],
    )
    .to_bytes()
    .unwrap()
}

fn trim() -> Node {
    text_step(
        "clean",
        "text.trim",
        &[("text", Input::Variable(id("word")))],
        "answer",
    )
}

#[test]
fn nested_loop_in_typed_if_reads_outer_item_and_observes_one_based_positions() {
    let bytes = wire(
        parts(" one , hai "),
        vec![Node::IfV2 {
            id: id("check"),
            condition: IfV2Condition::Literal(true),
            then_body: vec![each("inner", "inner_word", vec![trim()])],
            else_body: vec![],
        }],
    );
    let (tx, rx) = std::sync::mpsc::sync_channel(128);
    let report = run_observed(
        request(
            &bytes,
            &id("labels"),
            &StopSignal::default().control(),
            &HashMap::new(),
        ),
        &tx,
    );
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(
        matches!(&report.outputs[..],[(key,Value::Text(text))] if key==&id("answer") && text=="hai")
    );
    let mut iterations = Vec::new();
    for (ordinal, event) in report.events.iter().enumerate() {
        let update = rx.try_recv().unwrap();
        assert_eq!(
            (update.ordinal, update.generation, update.revision),
            (ordinal, 12, 7)
        );
        assert_eq!(
            (&update.event.node, update.event.phase),
            (&event.node, event.phase)
        );
        if let Phase::Iteration { number, total } = event.phase {
            assert_eq!(total, 2);
            iterations.push((event.node.as_str(), number));
        }
    }
    assert_eq!(
        iterations,
        [
            ("outer", 1),
            ("inner", 1),
            ("inner", 2),
            ("outer", 2),
            ("inner", 1),
            ("inner", 2)
        ]
    );
}

#[test]
fn empty_list_skips_body_but_still_preflights_it() {
    let empty = || Node::Action {
        id: id("none"),
        action: Action::catalog(
            "text.regex",
            1,
            Bindings {
                inputs: [
                    ("text".into(), literal("abc")),
                    ("pattern".into(), literal("z")),
                ]
                .into(),
                outputs: [("matches".into(), id("parts"))].into(),
            },
        )
        .unwrap(),
    };
    let control = StopSignal::default().control();
    let bytes = wire(empty(), vec![trim()]);
    let report = run(request(&bytes, &id("labels"), &control, &HashMap::new()));
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(report.outputs.is_empty());
    assert_eq!(report.events.len(), 4);
    assert_eq!(report.events[3].phase, Phase::Completed);
    let skipped = wire(
        empty(),
        vec![Node::Action {
            id: id("log"),
            action: Action::Log {
                message: "opaque".into(),
            },
        }],
    );
    let report = run(request(&skipped, &id("labels"), &control, &HashMap::new()));
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(report.events.len(), 4);
    assert!(report.log.entries.is_empty());

    let invalid = wire(empty(), vec![unlisted_notification()]);
    let report = run(request(&invalid, &id("labels"), &control, &HashMap::new()));
    assert_eq!(
        report.terminal,
        Terminal::Rejected(Failure::UnsupportedAction)
    );
    assert_eq!(report.rejected_node, Some(id("notify")));
    assert!(report.events.is_empty());
}

#[test]
fn stop_on_second_iteration_is_fenced_before_its_first_action() {
    let bytes = wire(parts("a,b,c"), vec![trim()]);
    let stop = StopSignal::default();
    let report = run_inner(
        request(&bytes, &id("labels"), &stop.control(), &HashMap::new()),
        Host::default(),
        Some(&|update| {
            if update.event.phase
                == (Phase::Iteration {
                    number: 2,
                    total: 3,
                })
            {
                stop.stop()
            }
        }),
        &mut Extent::Whole { waits: false },
    );
    assert_eq!(report.terminal, Terminal::Stopped);
    assert!(report.outputs.is_empty());
    assert_eq!(
        report.events.last().unwrap().phase,
        Phase::Iteration {
            number: 2,
            total: 3
        }
    );
    assert_eq!(
        report
            .events
            .iter()
            .filter(|e| e.node == id("clean"))
            .count(),
        2
    );
}

#[test]
fn nested_empty_bodies_exhaust_the_execution_budget_and_name_the_loop() {
    let bytes = wire(
        parts(&",".repeat(255)),
        vec![each("inner", "inner_word", vec![])],
    );
    let report = run(request(
        &bytes,
        &id("labels"),
        &StopSignal::default().control(),
        &HashMap::new(),
    ));
    assert_eq!(
        report.terminal,
        Terminal::Failed(Failure::ExecutedStepLimit)
    );
    assert_eq!(report.rejected_node, Some(id("inner")));
    assert!(report.outputs.is_empty());
    let charged = report
        .events
        .iter()
        .filter(|e| matches!(e.phase, Phase::Started | Phase::Iteration { .. }))
        .count();
    assert_eq!(charged, MAX_EXECUTED_STEPS);
}

#[test]
fn loop_snapshot_survives_source_write() {
    let mut overwrite = parts("new");
    let Node::Action { id: node, .. } = &mut overwrite else {
        unreachable!()
    };
    *node = id("overwrite");
    let bytes = wire(parts("a,b,c"), vec![overwrite, trim()]);
    let report = run(request(
        &bytes,
        &id("labels"),
        &StopSignal::default().control(),
        &HashMap::new(),
    ));
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(matches!(&report.outputs[..],[(_,Value::Text(s))] if s=="c"));
}

#[test]
fn item_limit_is_independent_of_the_current_smaller_split_and_regex_limits() {
    let control = StopSignal::default().control();
    let (flow, outer, source, item) = (id("labels"), id("outer"), id("parts"), id("word"));
    let steps = [Step::ForEach {
        id: &outer,
        items: &source,
        item: &item,
        cells: vec![],
        body: vec![],
    }];
    for count in [MAX_LOOP_ITEMS, MAX_LOOP_ITEMS + 1] {
        let mut values =
            HashMap::from([(source.clone(), Value::ListText(vec![String::new(); count]))]);
        let mut budget = Budget {
            control: &control,
            deadline: deadline(),
            waits_until: None,
            bytes: 0,
            data: 0,
            last: false,
            person: None,
            web_limits: Default::default(),
            web: None,
            script: None,
            python: None,
            stepper: None,
            calls: Vec::new(),
        };
        let mut events = Vec::new();
        let mut trace = Trace {
            workflow_id: &flow,
            revision: 7,
            generation: 12,
            events: &mut events,
            cells: &mut Vec::new(),
            expired_writers: Default::default(),
            call_writes: Vec::new(),
            tables: &mut Vec::new(),
            first_rows: &mut FirstRows::default(),
            log: &mut RunLog::default(),
            business_reason: &mut None,
            sink: None,
            executed: 0,
            last_loop: None,
            size_loop: None,
            around: &[],
            failed_step: None,
            refused_file: None,
            refused_column: None,
            refused_column_table: None,
            refused_variable: None,
            script_problem: None,
            caught: &mut Vec::new(),
        };
        let result = execute(
            &steps,
            &HashMap::new(),
            &NoFiles,
            &mut values,
            &mut trace,
            &mut budget,
            None,
        );
        assert!(!values.contains_key(&item));
        if count == MAX_LOOP_ITEMS {
            assert_eq!(result, Ok(Flow::Next));
            assert_eq!(events.len(), count + 2);
        } else {
            assert_eq!(result, Err(Failure::LoopItemLimit));
            assert_eq!(trace.last_loop.as_ref(), Some(&outer));
            assert_eq!(events.len(), 1);
        }
    }
}

#[test]
fn authored_loop_with_if_saves_reopens_runs_and_undo_retires_its_item() {
    use lensweft_editor::{workflow::open, BranchStep, Command, InsertionSlot};
    let doc = WorkflowDocument::with_variables(
        id("labels"),
        4,
        vec![parts(" a , b ")],
        vec![
            Variable {
                ty: Scalar::List,
                ..variable("parts", Scope::Local)
            },
            variable("answer", Scope::Output),
        ],
    )
    .unwrap();
    let mut d = WorkflowDraft::new("Labels", EditorSession::new(doc));
    let gap = |revision, scope, left| InsertionSlot {
        workflow: id("labels"),
        revision,
        scope,
        left,
        right: None,
    };
    d.dispatch(Command::InsertForEach {
        slot: gap(4, vec![], Some(id("split"))),
        node_id: id("each"),
        items: id("parts"),
        item: variable("word", Scope::Local),
    })
    .unwrap();
    let body = BranchStep {
        parent: id("each"),
        branch: Branch::Body,
    };
    d.dispatch(Command::InsertIfV2 {
        slot: gap(5, vec![body.clone()], None),
        node_id: id("check"),
        condition: IfV2Condition::Literal(true),
    })
    .unwrap();
    let Node::Action {
        id: node_id,
        action,
    } = trim()
    else {
        unreachable!()
    };
    d.dispatch(Command::InsertAction {
        slot: gap(
            6,
            vec![
                body,
                BranchStep {
                    parent: id("check"),
                    branch: Branch::Then,
                },
            ],
            None,
        ),
        node_id,
        action,
    })
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("loop.json");
    d.save_as(&path).unwrap();
    let OpenedWorkflow::Editable(reopened) = open(&path).unwrap() else {
        panic!("editable loop")
    };
    let bytes = reopened.to_bytes().unwrap();
    assert_eq!(bytes, d.to_bytes().unwrap());
    let report = run(request(
        &bytes,
        &id("labels"),
        &StopSignal::default().control(),
        &HashMap::new(),
    ));
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(matches!(&report.outputs[..],[(_,Value::Text(s))] if s=="b"));
    for _ in 0..3 {
        d.dispatch(Command::Undo).unwrap();
    }
    assert_eq!(d.editor().document().variables().len(), 2);
    assert_eq!(d.editor().document().body().len(), 1);
}

#[test]
fn continuing_still_spends_the_step_and_round_budgets() {
    let skip = Node::Control {
        id: id("skip"),
        kind: Control::Continue,
    };
    let bytes = wire(
        parts(&",".repeat(100)),
        vec![each("inner", "inner_word", vec![skip])],
    );
    let report = run(request(
        &bytes,
        &id("labels"),
        &StopSignal::default().control(),
        &HashMap::new(),
    ));
    assert_eq!(
        report.terminal,
        Terminal::Failed(Failure::ExecutedStepLimit)
    );
    let charged = report
        .events
        .iter()
        .filter(|e| matches!(e.phase, Phase::Started | Phase::Iteration { .. }))
        .count();
    assert_eq!(charged, MAX_EXECUTED_STEPS);
}
