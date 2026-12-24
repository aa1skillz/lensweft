//! Request confirmation asks through the host. How long, Stop and silence are
//! decided by the run. The person here is a script.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_runtime::runtime_v1::*;
use lensweft_wait::{Deadline, StopSignal, WaitError};
use serde_json::{json, Value as Json};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};
use tables::*;

fn confirm(node: &str, message: Json, millis: u64) -> Json {
    let timeout = literal("Duration", json!(millis));
    let mut step = step(
        node,
        "system.confirm",
        json!({"message":message,"timeout":timeout}),
        json!({"approved":"yes"}),
    );
    step["version"] = json!(2);
    step
}

fn workflow(body: Vec<Json>) -> Vec<u8> {
    let variables = [
        ("what", "Text", "input"),
        ("yes", "Boolean", "output"),
        ("again", "Boolean", "local"),
        ("said", "Text", "output"),
        ("parts", "List", "local"),
        ("part", "Text", "local"),
    ];
    wire(&variables, body)
}

fn said(text: &str) -> Json {
    literal("Text", json!(text))
}

/// What happens to each question: the answer, and after how long.
type Script = (Option<bool>, Duration);

#[derive(Default)]
struct Desk {
    script: RefCell<Vec<Script>>,
    seen: RefCell<Vec<String>>,
    open: Rc<Cell<usize>>,
    stop: StopSignal,
    /// Stop when the question is looked at for the second time.
    stops: bool,
    away: bool,
}

struct Shown {
    script: Script,
    since: Instant,
    looks: Cell<usize>,
    stop: Option<StopSignal>,
    open: Rc<Cell<usize>>,
}

impl Asked for Shown {
    fn answer(&self) -> Option<bool> {
        self.looks.set(self.looks.get() + 1);
        if let (2, Some(stop)) = (self.looks.get(), &self.stop) {
            stop.stop();
            return Some(true);
        }
        let (answer, after) = self.script;
        answer.filter(|_| self.since.elapsed() >= after)
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.open.set(self.open.get() - 1);
    }
}

impl Person for Desk {
    fn ask(&self, question: Question<'_>) -> Option<Box<dyn Asked>> {
        assert!(question.ends > Instant::now());
        let line = format!("{}: {}", question.node.as_str(), question.message);
        self.seen.borrow_mut().push(line);
        if self.away {
            return None;
        }
        self.open.set(self.open.get() + 1);
        assert_eq!(self.open.get(), 1, "one question at a time");
        Some(Box::new(Shown {
            script: self.script.borrow_mut().remove(0),
            since: Instant::now(),
            looks: Cell::new(0),
            stop: self.stops.then(|| self.stop.clone()),
            open: self.open.clone(),
        }))
    }
}

impl Desk {
    fn new(script: &[(Option<bool>, u64)]) -> Self {
        let script = script.iter();
        let script = script.map(|(answer, after)| (*answer, Duration::from_millis(*after)));
        Self {
            script: RefCell::new(script.collect()),
            ..Self::default()
        }
    }

    fn run(&self, wire: &[u8], inputs: &[(&str, &str)], work: u64) -> RunReport {
        let inputs: HashMap<_, _> = inputs
            .iter()
            .map(|(name, text)| (id(name), Value::Text((*text).into())))
            .collect();
        let key = run_key(wire);
        let request = Request {
            workflow: wire,
            workflow_id: &key.workflow_id,
            revision: key.revision,
            revision_hash: key.revision_hash,
            generation: key.generation,
            inputs: &inputs,
            control: &self.stop.control(),
            deadline: Deadline::after(Duration::from_millis(work)).unwrap(),
        };
        let host = Host {
            person: Some(self),
            ..Host::default()
        };
        let report = run_with_waits(request, host, &|_| {});
        assert_eq!(self.open.get(), 0, "no question stays on the screen");
        report
    }
}

fn answer(report: &RunReport) -> Option<bool> {
    assert_eq!(report.terminal, Terminal::Succeeded);
    report.outputs.iter().find_map(|(_, value)| match value {
        Value::Boolean(answer) => Some(*answer),
        _ => None,
    })
}

#[test]
fn the_answer_of_the_person_goes_to_the_variable() {
    let wire = workflow(vec![confirm("ask", from("what"), 60_000)]);
    for given in [true, false] {
        let desk = Desk::new(&[(Some(given), 120)]);
        let report = desk.run(&wire, &[("what", "Gửi 12 đơn?")], 20_000);
        assert_eq!(answer(&report), Some(given));
        assert_eq!(*desk.seen.borrow(), ["ask: Gửi 12 đơn?"]);
    }
}

#[test]
fn silence_is_no_and_a_run_waits_no_longer_than_the_step_says() {
    let wire = workflow(vec![confirm("ask", said("Go on?"), 150)]);
    let began = Instant::now();
    let report = Desk::new(&[(None, 0)]).run(&wire, &[], 20_000);
    assert_eq!(answer(&report), Some(false));
    let took = began.elapsed();
    assert!(took >= Duration::from_millis(150) && took < Duration::from_secs(10));
}

#[test]
fn the_time_of_the_person_is_not_working_time() {
    // Each question takes longer than all the work may.
    let questions = ["one", "two"].map(|node| confirm(node, said("?"), 60_000));
    let wire = workflow(questions.to_vec());
    let desk = Desk::new(&[(Some(false), 900), (Some(true), 900)]);
    assert_eq!(answer(&desk.run(&wire, &[], 700)), Some(true));

    // The part of its time that a question did not need is not given to the work.
    let mut pause = step(
        "pause",
        "system.wait",
        json!({"duration":literal("Duration", json!(1))}),
        json!({}),
    );
    pause["inputs"]["duration"]["value"]["value"] = json!(3_000);
    let wire = workflow(vec![confirm("ask", said("?"), 60_000), pause]);
    let key = run_key(&wire);
    let desk = Desk::new(&[(Some(true), 0)]);
    let stop = StopSignal::default();
    let began = Instant::now();
    let report = run_with(
        Request {
            workflow: &wire,
            workflow_id: &key.workflow_id,
            revision: key.revision,
            revision_hash: key.revision_hash,
            generation: key.generation,
            inputs: &HashMap::new(),
            control: &stop.control(),
            deadline: Deadline::after(Duration::from_millis(800)).unwrap(),
        },
        Host {
            person: Some(&desk),
            ..Host::default()
        },
        &|_| {},
    );
    assert_eq!(report.terminal, Terminal::TimedOut);
    assert!(began.elapsed() < Duration::from_millis(2_900));
}

#[test]
fn stop_wins_over_an_answer_and_takes_the_question_away() {
    let wire = workflow(vec![confirm("ask", said("Go on?"), 60_000)]);
    let desk = Desk {
        stops: true,
        ..Desk::new(&[(None, 0)])
    };
    let report = desk.run(&wire, &[], 20_000);
    // The answer that came with Stop may stand, but the run gives nothing.
    assert_eq!(report.terminal, Terminal::Stopped);
    assert!(report.outputs.is_empty());
}

#[test]
fn a_question_that_cannot_be_shown_ends_the_run_at_its_step() {
    let wire = workflow(vec![confirm("ask", said("Go on?"), 60_000)]);
    let desk = Desk {
        away: true,
        ..Desk::default()
    };
    let report = desk.run(&wire, &[], 20_000);
    assert_eq!(report.terminal, Terminal::Failed(Failure::NoPerson));
    assert_eq!(report.rejected_node, Some(id("ask")));
}

#[test]
fn an_empty_or_too_long_question_is_never_shown() {
    let wire = workflow(vec![confirm("ask", from("what"), 60_000)]);
    let desk = Desk::default();
    let report = desk.run(&wire, &[("what", " \n")], 20_000);
    assert_eq!(report.terminal, Terminal::Failed(Failure::InvalidBinding));
    assert_eq!(report.rejected_node, Some(id("ask")));
    let wire = workflow(vec![confirm("ask", said(" "), 60_000)]);
    let report = desk.run(&wire, &[], 20_000);
    assert_eq!(
        report.terminal,
        Terminal::Rejected(Failure::InvalidWorkflow)
    );
    assert!(desk.seen.borrow().is_empty());
}

#[test]
fn without_a_person_the_run_is_refused_before_any_step() {
    let log = step(
        "log",
        "system.log",
        json!({"message":said("before")}),
        json!({}),
    );
    let wire = workflow(vec![log, confirm("ask", said("Go on?"), 60_000)]);
    let stop = StopSignal::default();
    let run = Run {
        wire: &wire,
        columns: &[],
        files: &NoFiles,
        stop: &stop,
        inputs: HashMap::new(),
    };
    let report = run.report();
    assert_eq!(report.terminal, Terminal::Rejected(Failure::NoPerson));
    assert_eq!(report.rejected_node, Some(id("ask")));
    assert!(report.events.is_empty() && report.log.entries.is_empty());
    assert!(needs_person("system.confirm", 2) && needs_host("system.confirm", 2));
    assert!(!is_supported("system.confirm", 1) && !needs_person("system.log", 1));
}

#[test]
fn a_preview_asks_nobody() {
    let after = step(
        "after",
        "text.trim",
        json!({"text":said(" a ")}),
        json!({"text":"said"}),
    );
    let wire = workflow(vec![confirm("ask", said("Go on?"), 60_000), after]);
    let key = run_key(&wire);
    let desk = Desk::default();
    for name in ["ask", "after"] {
        let run = preview_step(
            Request {
                workflow: &wire,
                workflow_id: &key.workflow_id,
                revision: key.revision,
                revision_hash: key.revision_hash,
                generation: key.generation,
                inputs: &HashMap::new(),
                control: &desk.stop.control(),
                deadline: Deadline::after(Duration::from_secs(20)).unwrap(),
            },
            Host {
                person: Some(&desk),
                ..Host::default()
            },
            &id(name),
            0,
            &mut StepPreview::default(),
            &|_| {},
        );
        let refused = Terminal::Rejected(Failure::NoPerson);
        assert_eq!(run.report.terminal, refused, "{name}");
    }
    assert!(desk.seen.borrow().is_empty());
}

#[test]
fn a_loop_asks_in_every_round_with_its_own_text() {
    let split = step(
        "split",
        "text.split",
        json!({"text":said("a,b,c"),"delimiter":said(",")}),
        json!({"parts":"parts"}),
    );
    let mut ask = confirm("ask", from("part"), 60_000);
    ask["outputs"]["approved"] = json!("again");
    let wire = workflow(vec![split, each("loop", "parts", "part", vec![ask])]);
    let desk = Desk::new(&[(Some(true), 0), (Some(false), 60), (Some(true), 0)]);
    let report = desk.run(&wire, &[], 20_000);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(*desk.seen.borrow(), ["ask: a", "ask: b", "ask: c"]);
}

#[test]
fn cancelling_ends_a_question_as_well() {
    let wire = workflow(vec![confirm("ask", said("Go on?"), 60_000)]);
    let key = run_key(&wire);
    let desk = Desk::new(&[(None, 0)]);
    let control = desk.stop.control();
    let report = std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(150));
            control.cancel();
        });
        run_with_waits(
            Request {
                workflow: &wire,
                workflow_id: &key.workflow_id,
                revision: key.revision,
                revision_hash: key.revision_hash,
                generation: key.generation,
                inputs: &HashMap::new(),
                control: &control,
                deadline: Deadline::after(Duration::from_secs(20)).unwrap(),
            },
            Host {
                person: Some(&desk),
                ..Host::default()
            },
            &|_| {},
        )
    });
    assert_eq!(report.terminal, Terminal::Cancelled);
    assert_eq!(control.check(), Err(WaitError::Cancelled));
    assert_eq!(desk.open.get(), 0);
}

#[test]
fn an_if_can_use_the_answer() {
    let write = |node: &str, text: &str| {
        let inputs = json!({"value":said(text)});
        step(node, "var.set", inputs, json!({"value":"said"}))
    };
    let mut ask = confirm("ask", said("Go on?"), 60_000);
    ask["outputs"]["approved"] = json!("again");
    let choice = json!({"id":"if","kind":"if","version":2,"condition":{"kind":"variable","id":"again"},
        "then":[write("a", "sent")],"else":[write("b", "left")]});
    let wire = workflow(vec![ask, choice]);
    for (given, text) in [(true, "sent"), (false, "left")] {
        let report = Desk::new(&[(Some(given), 0)]).run(&wire, &[], 20_000);
        assert_eq!(report.terminal, Terminal::Succeeded);
        let Some((_, Value::Text(found))) = report.outputs.first() else {
            panic!("no text")
        };
        assert_eq!(found, text);
    }
}
