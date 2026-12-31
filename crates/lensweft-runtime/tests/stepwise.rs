//! A run that waits before its steps. The person here is a list of presses.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_editor::Id;
use lensweft_runtime::{runtime_v1::*, ReadError};
use lensweft_wait::{Deadline, StopSignal};
use serde_json::{json, Value as Json};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};
use tables::*;

fn said(text: &str) -> Json {
    literal("Text", json!(text))
}

fn trim(node: &str, text: Json, to: &str) -> Json {
    step(node, "text.trim", json!({"text":text}), json!({"text":to}))
}

fn split(text: &str) -> Json {
    let inputs = json!({"text":said(text),"delimiter":said(",")});
    step("split", "text.split", inputs, json!({"parts":"parts"}))
}

fn workflow(body: Vec<Json>) -> Vec<u8> {
    let variables = [
        ("one", "Text", "local"),
        ("two", "Text", "output"),
        ("parts", "List", "local"),
        ("part", "Text", "local"),
    ];
    wire(&variables, body)
}

#[derive(Default)]
struct Watcher {
    /// The variable to look at before each step.
    shown: &'static str,
    /// How long every look takes.
    looks: Duration,
    /// Stop at this stop, counted from one.
    stops_at: usize,
    /// No more stops after this many.
    most: Option<usize>,
    stop: StopSignal,
    seen: RefCell<Vec<String>>,
    open: Rc<Cell<bool>>,
}

struct Look {
    until: Instant,
    stop: Option<StopSignal>,
    open: Rc<Cell<bool>>,
}

impl Held for Look {
    fn goes_on(&self) -> bool {
        // Stop and the press come together: Stop wins.
        if let Some(stop) = &self.stop {
            stop.stop();
            return false;
        }
        Instant::now() >= self.until
    }
}

impl Drop for Look {
    fn drop(&mut self) {
        self.open.set(false);
    }
}

impl Stepper for Watcher {
    fn before(&self, halt: Halt<'_>) -> Option<Box<dyn Held>> {
        let mut seen = self.seen.borrow_mut();
        if self.most == Some(seen.len()) {
            return None;
        }
        let value = Id::new(self.shown).ok();
        let value = match value.and_then(|id| halt.value(&id)) {
            Some(Value::Text(text)) => text.as_str(),
            Some(_) => "?",
            None => "-",
        };
        let done = halt.done.map_or("-", |done| done.as_str());
        seen.push(format!("{done} > {}: {value}", halt.node.as_str()));
        assert!(!self.open.replace(true), "one stop at a time");
        Some(Box::new(Look {
            until: Instant::now() + self.looks,
            stop: (self.stops_at == seen.len()).then(|| self.stop.clone()),
            open: self.open.clone(),
        }))
    }
}

impl Watcher {
    fn run(&self, wire: &[u8], work: u64) -> RunReport {
        let key = run_key(wire);
        let request = Request {
            workflow: wire,
            workflow_id: &key.workflow_id,
            revision: key.revision,
            revision_hash: key.revision_hash,
            generation: key.generation,
            inputs: &HashMap::new(),
            control: &self.stop.control(),
            deadline: Deadline::after(Duration::from_millis(work)).unwrap(),
        };
        let host = Host {
            stepper: Some(self),
            ..Host::default()
        };
        let report = run_with_waits(request, host, &|_| {});
        assert!(!self.open.get(), "no stop stays on the screen");
        report
    }
}

fn two_steps() -> Vec<u8> {
    workflow(vec![
        trim("first", said(" a "), "one"),
        trim("second", from("one"), "two"),
    ])
}

#[test]
fn every_step_is_waited_for_with_what_the_one_before_it_gave() {
    let person = Watcher {
        shown: "one",
        ..Watcher::default()
    };
    let report = person.run(&two_steps(), 20_000);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(report.outputs.len(), 1);
    assert_eq!(*person.seen.borrow(), ["- > first: -", "first > second: a"]);
}

#[test]
fn the_time_of_the_person_is_not_working_time() {
    let person = Watcher {
        looks: Duration::from_millis(700),
        ..Watcher::default()
    };
    let began = Instant::now();
    let report = person.run(&two_steps(), 600);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(began.elapsed() >= Duration::from_millis(1_400));
}

#[test]
fn stop_at_a_stop_ends_the_run_without_the_next_step() {
    for (stops_at, ran) in [(1, vec![]), (2, vec!["first", "first"])] {
        let person = Watcher {
            stops_at,
            ..Watcher::default()
        };
        let report = person.run(&two_steps(), 20_000);
        assert_eq!(report.terminal, Terminal::Stopped);
        assert!(report.outputs.is_empty());
        let nodes: Vec<_> = report.events.iter().map(|e| e.node.as_str()).collect();
        assert_eq!(nodes, ran);
    }
}

#[test]
fn a_loop_stops_in_every_round_until_the_person_lets_it_go_on() {
    let body = vec![trim("inside", from("part"), "two")];
    let wire = workflow(vec![split("a,b,c"), each("loop", "parts", "part", body)]);
    let person = Watcher {
        shown: "part",
        ..Watcher::default()
    };
    assert_eq!(person.run(&wire, 20_000).terminal, Terminal::Succeeded);
    let all = [
        "- > split: -",
        "split > loop: -",
        "split > inside: a",
        "inside > inside: b",
        "inside > inside: c",
    ];
    assert_eq!(*person.seen.borrow(), all);

    let person = Watcher {
        most: Some(2),
        ..Watcher::default()
    };
    assert_eq!(person.run(&wire, 20_000).terminal, Terminal::Succeeded);
    assert_eq!(person.seen.borrow().len(), 2);
}

#[test]
fn a_subflow_is_one_step() {
    let call = json!({"id":"call","kind":"call","version":1,"subflow":"inner",
        "inputs":{},"outputs":{}});
    let body = vec![call, trim("after", said("b"), "two")];
    let mut whole: Json = serde_json::from_slice(&workflow(body)).unwrap();
    whole["subflows"] = json!([{"id":"inner","name":"Inner","layout":{"positions":{}},
        "variables":[{"id":"deep","name":"deep","type":"Text","scope":"local"}],
        "body":[trim("within", said("a"), "deep")]}]);
    let person = Watcher::default();
    let report = person.run(&serde_json::to_vec(&whole).unwrap(), 20_000);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(*person.seen.borrow(), ["- > call: -", "call > after: -"]);
}

#[test]
fn a_preview_never_waits() {
    let wire = two_steps();
    let key = run_key(&wire);
    let person = Watcher::default();
    let request = Request {
        workflow: &wire,
        workflow_id: &key.workflow_id,
        revision: key.revision,
        revision_hash: key.revision_hash,
        generation: key.generation,
        inputs: &HashMap::new(),
        control: &person.stop.control(),
        deadline: Deadline::after(Duration::from_secs(20)).unwrap(),
    };
    let host = Host {
        stepper: Some(&person),
        ..Host::default()
    };
    let mut kept = StepPreview::default();
    let shown = preview_step(request, host, &id("second"), 1, &mut kept, &|_| {});
    assert!(shown.reached);
    assert!(person.seen.borrow().is_empty());
}

#[test]
fn the_stepper_sees_the_control_but_never_the_skipped_action() {
    let body = vec![
        json!({"kind":"break","version":1,"id":"leave"}),
        trim("skip", from("part"), "one"),
    ];
    let wire = workflow(vec![
        split("a,b"),
        each("loop", "parts", "part", body),
        json!({"kind":"stop","version":1,"id":"end"}),
    ]);
    let person = Watcher {
        shown: "part",
        ..Watcher::default()
    };
    assert_eq!(
        person.run(&wire, 20_000).terminal,
        Terminal::WorkflowStopped
    );
    assert_eq!(
        *person.seen.borrow(),
        [
            "- > split: -",
            "split > loop: -",
            "split > leave: a",
            "loop > end: -"
        ]
    );
}

#[test]
fn external_cancellation_at_stop_takes_priority() {
    let wire = workflow(vec![json!({"kind":"stop","version":1,"id":"end"})]);
    let key = run_key(&wire);
    let control = StopSignal::default().control();
    let request = Request {
        workflow: &wire,
        workflow_id: &key.workflow_id,
        revision: key.revision,
        revision_hash: key.revision_hash,
        generation: key.generation,
        inputs: &HashMap::new(),
        control: &control,
        deadline: Deadline::after(Duration::from_secs(20)).unwrap(),
    };
    let report = run_reporting(request, &|update| {
        if update.event.phase == Phase::Completed {
            control.cancel();
        }
    });
    assert_eq!(report.terminal, Terminal::Cancelled);
    assert!(report.outputs.is_empty());
}

/// Every table stays whole and to look at, at each stop.
#[test]
fn a_whole_table_is_there_to_look_at_while_the_run_waits() {
    struct Rows;
    impl FileHost for Rows {
        fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
            true
        }

        fn content(
            &self,
            _: FileRead<'_>,
            _: usize,
            _: &ReadCheck<'_>,
        ) -> Result<Vec<u8>, ReadError> {
            let rows: String = (1..=500).map(|row| format!("{row}\n")).collect();
            Ok(format!("Number\n{rows}").into_bytes())
        }
    }

    #[derive(Default)]
    struct Eye(RefCell<Vec<(usize, Option<String>, bool)>>);
    impl Stepper for Eye {
        fn before(&self, halt: Halt<'_>) -> Option<Box<dyn Held>> {
            let table = halt.table(&id("raw"));
            let last = { table.as_ref() }.and_then(|table| table.rows().last());
            let last = last.map(|row| row.cells()[0].clone());
            let rows = table.map_or(0, |table| table.rows().len());
            // A text is no table.
            let other = halt.table(&id("one")).is_none();
            self.0.borrow_mut().push((rows, last, other));
            None
        }
    }

    let bytes = wire(
        &[("raw", "DataTable", "output"), ("one", "Text", "output")],
        vec![read("file", "a.csv", "raw"), trim("last", said("x"), "one")],
    );
    let key = run_key(&bytes);
    let eye = Eye::default();
    let request = Request {
        workflow: &bytes,
        workflow_id: &key.workflow_id,
        revision: key.revision,
        revision_hash: key.revision_hash,
        generation: key.generation,
        inputs: &HashMap::new(),
        control: &StopSignal::default().control(),
        deadline: Deadline::after(Duration::from_secs(20)).unwrap(),
    };
    let host = Host {
        files: &Rows,
        stepper: Some(&eye),
        ..Host::default()
    };
    let report = run_with_waits(request, host, &|_| {});
    assert_eq!(report.terminal, Terminal::Succeeded);
    let seen = eye.0.into_inner();
    assert_eq!(seen, [(0, None, true), (500, Some("500".into()), true)]);
}
