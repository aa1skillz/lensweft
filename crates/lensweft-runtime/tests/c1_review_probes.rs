//! Independent review probes. Generated documents: whatever the Editor accepts and
//! reopens, the Runtime must admit, and it must never read an unassigned variable.
//! Every round runs by default. `LENSWEFT_PROBES=quick` runs a fifth of the three
//! slowest probes while editing. The seeds are the same either way.
use lensweft_editor::{
    workflow::{decode, DurationLiteral, OpenedWorkflow, WaitDurationMillis, WorkflowDraft},
    Action, Binding, Bindings, Branch, BranchStep, Change, Command, Date, EditorSession, Id,
    IfV2Condition, IfV2Target, Input, InsertionSlot, Node, PriorTextTarget, Scalar, Scope,
    Variable, WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{
    is_supported, needs_host, run, Failure, Phase, Request, RunReport, Terminal, Value,
};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

/// Rounds and the coverage floors that go with them are divided by this.
fn share() -> usize {
    match std::env::var("LENSWEFT_PROBES") {
        Ok(value) if value == "quick" => 5,
        _ => 1,
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() >> 11) as usize % n
    }
    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}
fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
const KINDS: [(Scalar, &str); 6] = [
    (Scalar::Text, "text"),
    (Scalar::Boolean, "bool"),
    (Scalar::Integer, "int"),
    (Scalar::Date, "date"),
    (Scalar::Json, "json"),
    (Scalar::List, "list"),
];
const INTS: [i64; 12] = [
    i64::MIN,
    i64::MIN + 1,
    -8193,
    -1,
    0,
    1,
    2,
    3,
    255,
    8192,
    i64::MAX - 1,
    i64::MAX,
];
const DATES: [&str; 6] = [
    "0001-01-01",
    "0001-12-31",
    "2024-02-29",
    "1900-02-28",
    "9999-12-01",
    "9999-12-31",
];
const TEXTS: [&str; 7] = [
    "",
    " Đơn e\u{301} ",
    "a,b,,c",
    "{\"a\":[1,2]}",
    "2024-02-29",
    "👩‍👩‍👧,x",
    "x",
];
fn variables() -> Vec<Variable> {
    let mut all = Vec::new();
    for (ty, name) in KINDS {
        for (scope, tag, count) in [
            (Scope::Input, "in", 2),
            (Scope::Local, "local", 2),
            (Scope::Output, "out", 1),
        ] {
            if scope == Scope::Input && matches!(ty, Scalar::Json | Scalar::List) {
                continue;
            }
            for n in 0..count {
                all.push(Variable {
                    id: id(&format!("{name}_{tag}{n}")),
                    name: format!("{name} {tag} {n}"),
                    ty,
                    scope,
                });
            }
        }
    }
    all
}
fn source(rng: &mut Rng, ty: Scalar, reference: usize) -> Input {
    let literal = !matches!(ty, Scalar::Json | Scalar::List) && rng.below(100) >= reference;
    if literal {
        return match ty {
            Scalar::Text => Input::Text((*rng.pick(&TEXTS)).into()),
            Scalar::Boolean => Input::Boolean(rng.below(2) == 0),
            Scalar::Integer => Input::Integer(*rng.pick(&INTS)),
            _ => Input::Date(Date::from_wire(rng.pick(&DATES)).unwrap()),
        };
    }
    let all: Vec<_> = variables().into_iter().filter(|v| v.ty == ty).collect();
    Input::Variable(rng.pick(&all).id.clone())
}
fn target(rng: &mut Rng, ty: Scalar) -> Id {
    let all: Vec<_> = variables()
        .into_iter()
        .filter(|v| v.ty == ty && v.scope != Scope::Input)
        .collect();
    rng.pick(&all).id.clone()
}
use Scalar::{Boolean as B, Date as D, Integer as I, Json as J, List as L, Text as T};
type Row = (
    &'static str,
    u32,
    &'static [(&'static str, Scalar)],
    &'static [(&'static str, &'static [&'static str])],
    &'static [(&'static str, Scalar)],
);
const OPS: &[&str] = &["eq", "ne", "lt", "le", "gt", "ge"];
const DATE_FORMATS: &[&str] = &["yyyy-MM-dd", "dd/MM/yyyy", "MM/dd/yyyy"];
const ROWS: &[Row] = &[
    (
        "number.add",
        1,
        &[("left", I), ("right", I)],
        &[],
        &[("result", I)],
    ),
    (
        "number.subtract",
        1,
        &[("left", I), ("right", I)],
        &[],
        &[("result", I)],
    ),
    (
        "number.multiply",
        1,
        &[("left", I), ("right", I)],
        &[],
        &[("result", I)],
    ),
    (
        "number.divide",
        1,
        &[("left", I), ("right", I)],
        &[],
        &[("result", I)],
    ),
    (
        "number.remainder",
        1,
        &[("left", I), ("right", I)],
        &[],
        &[("result", I)],
    ),
    (
        "number.min",
        1,
        &[("left", I), ("right", I)],
        &[],
        &[("result", I)],
    ),
    (
        "number.max",
        1,
        &[("left", I), ("right", I)],
        &[],
        &[("result", I)],
    ),
    ("number.abs", 1, &[("value", I)], &[], &[("result", I)]),
    ("number.negate", 1, &[("value", I)], &[], &[("result", I)]),
    (
        "number.clamp",
        1,
        &[("value", I), ("min", I), ("max", I)],
        &[],
        &[("result", I)],
    ),
    (
        "number.compare",
        1,
        &[("left", I), ("right", I)],
        &[("operator", OPS)],
        &[("result", B)],
    ),
    (
        "boolean.and",
        1,
        &[("left", B), ("right", B)],
        &[],
        &[("result", B)],
    ),
    (
        "boolean.or",
        1,
        &[("left", B), ("right", B)],
        &[],
        &[("result", B)],
    ),
    ("boolean.not", 1, &[("value", B)], &[], &[("result", B)]),
    ("var.set", 2, &[("value", I)], &[], &[("value", I)]),
    ("var.set", 2, &[("value", B)], &[], &[("value", B)]),
    ("var.set", 2, &[("value", T)], &[], &[("value", T)]),
    // Everything below has no independent value model here.
    (
        "var.set",
        1,
        &[],
        &[("value", &["", "seed"])],
        &[("value", T)],
    ),
    (
        "date.compare",
        1,
        &[("left", D), ("right", D)],
        &[("operator", OPS)],
        &[("result", B)],
    ),
    (
        "date.difference",
        1,
        &[("left", D), ("right", D)],
        &[],
        &[("days", I)],
    ),
    ("date.weekday", 1, &[("value", D)], &[], &[("day", I)]),
    (
        "date.components",
        1,
        &[("value", D)],
        &[],
        &[("year", I), ("month", I), ("day", I)],
    ),
    (
        "date.boundary",
        1,
        &[("value", D)],
        &[("which", &["start_of_month", "end_of_month"])],
        &[("date", D)],
    ),
    (
        "date.add",
        1,
        &[("value", D)],
        &[("unit", &["day"])],
        &[("date", D)],
    ),
    (
        "date.parse",
        1,
        &[("text", T)],
        &[("format", DATE_FORMATS)],
        &[("date", D)],
    ),
    (
        "date.format",
        1,
        &[],
        &[("format", DATE_FORMATS)],
        &[("text", T)],
    ),
    ("data.parse_json", 1, &[("text", T)], &[], &[("value", J)]),
    (
        "data.extract_json",
        2,
        &[("value", J)],
        &[("path", &["", "/a", "/a/1"])],
        &[("value", J)],
    ),
    ("list.length", 1, &[("parts", L)], &[], &[("length", I)]),
    (
        "list.get",
        1,
        &[("parts", L), ("index", I)],
        &[],
        &[("text", T)],
    ),
    (
        "list.contains",
        1,
        &[("parts", L), ("text", T)],
        &[],
        &[("result", B)],
    ),
    (
        "list.slice",
        1,
        &[("parts", L), ("start", I), ("count", I)],
        &[],
        &[("parts", L)],
    ),
    ("list.reverse", 1, &[("parts", L)], &[], &[("parts", L)]),
    (
        "text.join",
        1,
        &[("parts", L), ("delimiter", T)],
        &[],
        &[("text", T)],
    ),
    ("text.trim", 1, &[("text", T)], &[], &[("text", T)]),
    (
        "text.sanitize_filename",
        1,
        &[("text", T)],
        &[],
        &[("name", T)],
    ),
    (
        "text.replace",
        1,
        &[("text", T), ("to", T)],
        &[("from", &["a", "x"])],
        &[("text", T)],
    ),
    (
        "text.split",
        1,
        &[("text", T)],
        &[("delimiter", &[","])],
        &[("parts", L)],
    ),
    (
        "text.regex",
        1,
        &[("text", T)],
        &[("pattern", &["", ".", "a+"])],
        &[("matches", L)],
    ),
    (
        "text.compare",
        1,
        &[("left", T), ("right", T)],
        &[("operator", &["eq", "contains"])],
        &[("result", B)],
    ),
    (
        "text.case",
        1,
        &[("text", T)],
        &[("mode", &["upper", "lower"])],
        &[("text", T)],
    ),
    (
        "text.length",
        1,
        &[("text", T)],
        &[("unit", &["unicode_scalar"])],
        &[("length", I)],
    ),
    (
        "text.substring",
        1,
        &[("text", T), ("start", I), ("count", I)],
        &[],
        &[("text", T)],
    ),
    (
        "text.index_of",
        1,
        &[("text", T), ("needle", T)],
        &[],
        &[("index", I)],
    ),
    (
        "text.count",
        1,
        &[("text", T), ("needle", T)],
        &[],
        &[("count", I)],
    ),
    (
        "text.repeat",
        1,
        &[("text", T), ("count", I)],
        &[],
        &[("text", T)],
    ),
    (
        "text.pad",
        1,
        &[("text", T), ("width", I), ("pad", T)],
        &[("side", &["left", "right"])],
        &[("text", T)],
    ),
];
const MODELLED: usize = 17;

fn action(rng: &mut Rng, row: &Row, reference: usize) -> Option<Action> {
    let (name, version, typed, fixed, outputs) = row;
    let mut inputs: BTreeMap<String, Input> = typed
        .iter()
        .map(|(key, ty)| ((*key).into(), source(rng, *ty, reference)))
        .collect();
    for (key, choices) in *fixed {
        inputs.insert((*key).into(), Input::Text((*rng.pick(choices)).into()));
    }
    if *name == "date.add" {
        inputs.insert("amount".into(), Input::Integer(*rng.pick(&INTS)));
    }
    if *name == "date.format" {
        inputs.insert(
            "value".into(),
            Input::Date(Date::from_wire(rng.pick(&DATES)).unwrap()),
        );
    }
    let outputs = outputs
        .iter()
        .map(|(key, ty)| ((*key).into(), target(rng, *ty)))
        .collect();
    Action::catalog(name, *version, Bindings { inputs, outputs }).ok()
}
fn container<'a>(rng: &mut Rng, body: &'a mut Vec<Node>) -> &'a mut Vec<Node> {
    let branches: Vec<usize> = body
        .iter()
        .enumerate()
        .filter(|(_, node)| node.if_branches().is_some())
        .map(|(index, _)| index)
        .collect();
    if branches.is_empty() || rng.below(3) == 0 {
        return body;
    }
    let index = *rng.pick(&branches);
    match &mut body[index] {
        Node::If {
            then_body,
            else_body,
            ..
        }
        | Node::IfV2 {
            then_body,
            else_body,
            ..
        } => {
            let next = if rng.below(2) == 0 {
                then_body
            } else {
                else_body
            };
            container(rng, next)
        }
        // `generate` builds no loops and no Try; they have tests of their own.
        Node::Control { .. }
        | Node::Action { .. }
        | Node::Call { .. }
        | Node::ForEach { .. }
        | Node::Try { .. } => {
            unreachable!()
        }
    }
}
fn document(body: Vec<Node>) -> Option<WorkflowDocument> {
    WorkflowDocument::with_variables(id("flow"), 3, body, variables()).ok()
}
fn generate(rng: &mut Rng, rows: &[Row], tries: usize) -> WorkflowDocument {
    let mut body = Vec::new();
    for n in 0..tries {
        let name = id(&format!("n{n}"));
        let node = match rng.below(6) {
            0 => {
                let condition = match source(rng, Scalar::Boolean, 75) {
                    Input::Boolean(value) => IfV2Condition::Literal(value),
                    Input::Variable(id) => IfV2Condition::Variable(id),
                    _ => unreachable!(),
                };
                Node::IfV2 {
                    id: name,
                    condition,
                    then_body: vec![],
                    else_body: vec![],
                }
            }
            1 if rng.below(3) == 0 => Node::If {
                id: name,
                condition: rng.below(2) == 0,
                then_body: vec![],
                else_body: vec![],
            },
            _ => {
                let row = rng.pick(rows);
                match action(rng, row, 70) {
                    Some(action) => Node::Action { id: name, action },
                    None => continue,
                }
            }
        };
        let mut candidate = body.clone();
        container(rng, &mut candidate).push(node);
        if document(candidate.clone()).is_some() {
            body = candidate;
        }
    }
    document(body).unwrap()
}
fn references(body: &[Node], found: &mut HashSet<Id>) {
    for node in body {
        match node {
            Node::Action {
                action: Action::Catalog(action),
                ..
            } => {
                for input in action.bindings().inputs.values() {
                    if let Input::Variable(id) = input {
                        found.insert(id.clone());
                    }
                }
            }
            Node::IfV2 {
                condition: IfV2Condition::Variable(id),
                ..
            } => {
                found.insert(id.clone());
            }
            _ => {}
        }
        if let Some((a, b)) = node.if_branches() {
            references(a, found);
            references(b, found);
        }
    }
}
fn host(rng: &mut Rng, doc: &WorkflowDocument) -> HashMap<Id, Value> {
    let mut used = HashSet::new();
    references(doc.body(), &mut used);
    doc.variables()
        .iter()
        .filter(|v| v.scope == Scope::Input && used.contains(&v.id))
        .map(|v| {
            let value = match source(rng, v.ty, 0) {
                Input::Text(v) => Value::Text(v),
                Input::Boolean(v) => Value::Boolean(v),
                Input::Integer(v) => Value::Integer(v),
                Input::Date(v) => Value::Date(v),
                _ => unreachable!(),
            };
            (v.id.clone(), value)
        })
        .collect()
}
fn execute(wire: &[u8], doc: &WorkflowDocument, inputs: &HashMap<Id, Value>) -> RunReport {
    run(Request {
        workflow: wire,
        workflow_id: doc.id(),
        revision: doc.revision(),
        revision_hash: Sha256::digest(wire).into(),
        generation: 1,
        inputs,
        control: &StopSignal::default().control(),
        deadline: Deadline::after(Duration::from_secs(20)).unwrap(),
    })
}
fn reopened(doc: WorkflowDocument) -> (Vec<u8>, WorkflowDraft) {
    let wire = WorkflowDraft::new("Flow", EditorSession::new(doc))
        .to_bytes()
        .unwrap();
    let OpenedWorkflow::Editable(draft) = decode(&wire).unwrap() else {
        panic!("Editor-accepted document must reopen editable")
    };
    assert_eq!(draft.to_bytes().unwrap(), wire);
    (wire, draft)
}

#[test]
fn every_editor_accepted_document_is_admitted_and_never_reads_an_unassigned_variable() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let (mut succeeded, mut failed, mut nodes) = (0, BTreeMap::new(), 0);
    let mut seen = HashSet::new();
    for _ in 0..3000 / share() {
        let doc = generate(&mut rng, ROWS, 24);
        let inputs = host(&mut rng, &doc);
        let (wire, draft) = reopened(doc);
        let doc = draft.editor().document();
        nodes += doc.body().len();
        let report = execute(&wire, doc, &inputs);
        for event in report.events.iter().filter(|e| e.phase == Phase::Completed) {
            seen.insert(event.node.clone());
        }
        match report.terminal {
            Terminal::Succeeded => succeeded += 1,
            Terminal::Failed(
                reason @ (Failure::InvalidBinding | Failure::Limit | Failure::EmptyPattern),
            ) => {
                assert!(report.outputs.is_empty());
                *failed.entry(format!("{reason:?}")).or_insert(0) += 1;
            }
            other => panic!(
                "{other:?} at {:?}\n{}",
                report.rejected_node,
                String::from_utf8_lossy(&wire)
            ),
        }
    }
    println!("succeeded {succeeded} failed {failed:?} root nodes {nodes}");
    assert!(succeeded > 300 / share() && nodes > 9000 / share());
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum M {
    I(i64),
    B(bool),
}
fn model(body: &[Node], values: &mut HashMap<Id, M>, arms: &mut Vec<(Id, bool)>) -> Option<()> {
    for node in body {
        let (then_body, else_body, taken) = match node {
            Node::Action {
                action: Action::Catalog(act),
                ..
            } => {
                let bind = act.bindings();
                let get = |key: &str| match &bind.inputs[key] {
                    Input::Integer(n) => M::I(*n),
                    Input::Boolean(b) => M::B(*b),
                    Input::Variable(id) => values[id],
                    _ => unreachable!(),
                };
                let int = |key: &str| match get(key) {
                    M::I(n) => i128::from(n),
                    M::B(_) => unreachable!(),
                };
                let flag = |key: &str| get(key) == M::B(true);
                let number = |n: i128| i64::try_from(n).ok().map(M::I);
                let result = match action_name(node) {
                    "number.add" => number(int("left") + int("right"))?,
                    "number.subtract" => number(int("left") - int("right"))?,
                    "number.multiply" => number(int("left") * int("right"))?,
                    "number.divide" => number(int("left").checked_div(int("right"))?)?,
                    "number.remainder" => {
                        // i64 checked remainder also refuses MIN % -1.
                        number(int("left").checked_div(int("right"))?)?;
                        number(int("left") % int("right"))?
                    }
                    "number.min" => number(int("left").min(int("right")))?,
                    "number.max" => number(int("left").max(int("right")))?,
                    "number.abs" => number(int("value").abs())?,
                    "number.negate" => number(-int("value"))?,
                    "number.clamp" => {
                        if int("min") > int("max") {
                            return None;
                        }
                        number(int("value").max(int("min")).min(int("max")))?
                    }
                    "number.compare" => {
                        let (a, b) = (int("left"), int("right"));
                        let Input::Text(op) = &bind.inputs["operator"] else {
                            unreachable!()
                        };
                        M::B(match op.as_str() {
                            "eq" => a == b,
                            "ne" => a != b,
                            "lt" => a < b,
                            "le" => a <= b,
                            "gt" => a > b,
                            _ => a >= b,
                        })
                    }
                    "boolean.and" => M::B(flag("left") && flag("right")),
                    "boolean.or" => M::B(flag("left") || flag("right")),
                    "boolean.not" => M::B(!flag("value")),
                    "var.set" => get("value"),
                    other => unreachable!("{other}"),
                };
                values.insert(bind.outputs.values().next().unwrap().clone(), result);
                continue;
            }
            Node::If {
                condition,
                then_body,
                else_body,
                ..
            } => (then_body, else_body, *condition),
            Node::IfV2 {
                condition,
                then_body,
                else_body,
                ..
            } => (
                then_body,
                else_body,
                match condition {
                    IfV2Condition::Literal(value) => *value,
                    IfV2Condition::Variable(id) => values[id] == M::B(true),
                    IfV2Condition::Rules(_) => unreachable!("no model has rules"),
                },
            ),
            _ => unreachable!(),
        };
        arms.push((node.id().clone(), taken));
        model(if taken { then_body } else { else_body }, values, arms)?;
    }
    Some(())
}
fn action_name(node: &Node) -> &'static str {
    let Node::Action { action, .. } = node else {
        unreachable!()
    };
    action.id()
}

#[test]
fn integer_boolean_and_branch_results_match_an_independent_model() {
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    let (mut good, mut refused, mut branches) = (0, 0, 0);
    for _ in 0..4000 / share() {
        let doc = generate(&mut rng, &ROWS[..MODELLED - 1], 16);
        let inputs = host(&mut rng, &doc);
        let mut values: HashMap<Id, M> = inputs
            .iter()
            .filter_map(|(id, value)| match value {
                Value::Integer(n) => Some((id.clone(), M::I(*n))),
                Value::Boolean(b) => Some((id.clone(), M::B(*b))),
                _ => None,
            })
            .collect();
        let mut arms = Vec::new();
        let expected = model(doc.body(), &mut values, &mut arms);
        let (wire, draft) = reopened(doc);
        let doc = draft.editor().document();
        let report = execute(&wire, doc, &inputs);
        let context = || String::from_utf8_lossy(&wire).into_owned();
        let selected: Vec<_> = report
            .events
            .iter()
            .filter_map(|e| match e.phase {
                Phase::Selected(b) => Some((e.node.clone(), b == lensweft_editor::Branch::Then)),
                _ => None,
            })
            .collect();
        assert_eq!(selected, arms, "{}", context());
        branches += arms.len();
        if expected.is_none() {
            refused += 1;
            assert_eq!(
                report.terminal,
                Terminal::Failed(Failure::InvalidBinding),
                "{}",
                context()
            );
            continue;
        }
        good += 1;
        assert_eq!(report.terminal, Terminal::Succeeded, "{}", context());
        let actual: Vec<_> = report
            .outputs
            .iter()
            .map(|(id, value)| {
                let value = match value {
                    Value::Integer(n) => M::I(*n),
                    Value::Boolean(b) => M::B(*b),
                    _ => panic!("kind"),
                };
                (id.clone(), value)
            })
            .collect();
        let wanted: Vec<_> = doc
            .variables()
            .iter()
            .filter(|v| v.scope == Scope::Output)
            .filter_map(|v| values.get(&v.id).map(|value| (v.id.clone(), *value)))
            .collect();
        assert_eq!(actual, wanted, "{}", context());
    }
    println!("good {good} refused {refused} branches {branches}");
    let floor = |full: usize| full / share();
    assert!(good > floor(500) && refused > floor(100) && branches > floor(1000));
}

#[test]
fn every_registered_profile_has_a_generator_or_a_specialized_probe() {
    // These profiles have no output to rebind. Exercise their terminal
    // contracts separately from the generated producer/consumer documents.
    let zero = [
        DurationLiteral::from_wire("0").unwrap(),
        DurationLiteral::from_millis(WaitDurationMillis::new(0).unwrap()),
    ];
    let probes = [
        (
            "system.log",
            1,
            "message",
            Input::Text("probe".into()),
            Terminal::Succeeded,
        ),
        (
            "system.wait",
            1,
            "duration",
            Input::Duration(zero[0].clone()),
            Terminal::Succeeded,
        ),
        (
            "system.wait",
            2,
            "duration",
            Input::Duration(zero[1].clone()),
            Terminal::Succeeded,
        ),
        (
            "queue.raise_business",
            1,
            "code",
            Input::Text("PROBE".into()),
            Terminal::Failed(Failure::BusinessException),
        ),
    ];
    for (name, version, key, input, expected) in &probes {
        let action = Action::catalog(
            name,
            *version,
            Bindings {
                inputs: [((*key).into(), input.clone())].into(),
                ..Bindings::default()
            },
        )
        .unwrap();
        let (wire, draft) = reopened(
            document(vec![Node::Action {
                id: id("probe"),
                action,
            }])
            .unwrap(),
        );
        let report = execute(&wire, draft.editor().document(), &HashMap::new());
        assert_eq!(report.terminal, *expected, "{name} {version}");
        assert!(report.outputs.is_empty());
    }
    for entry in lensweft_catalog::ENTRIES {
        for version in 1..=3 {
            assert_eq!(
                is_supported(entry.id, version),
                ROWS.iter().any(|row| (row.0, row.1) == (entry.id, version))
                    // Table and read steps have their own tests with a host.
                    || needs_host(entry.id, version)
                    // runtime_v1_file_reads::file_info_record_can_feed_a_text_template
                    // exercises Format with a genuine Record from File Info.
                    || (entry.id, version) == ("text.format", 1)
                    // `recipes.rs` tries every recipe.
                    || lensweft_editor::recipe::find(entry.id, version).is_some()
                    || probes.iter().any(|row| (row.0, row.1) == (entry.id, version)),
                "{} {version}",
                entry.id
            );
        }
    }
}

/// Independent definite assignment: every read is a host Input or written on all paths before.
fn sound(body: &[Node], known: &mut HashSet<Id>) -> bool {
    let input = |id: &Id| {
        variables()
            .iter()
            .any(|v| v.id == *id && v.scope == Scope::Input)
    };
    for node in body {
        match node {
            Node::Action {
                action: Action::Catalog(act),
                ..
            } => {
                let bind = act.bindings();
                for read in bind.inputs.values() {
                    if let Input::Variable(id) = read {
                        let alias = bind.outputs.values().any(|out| out == id);
                        if alias || !(input(id) || known.contains(id)) {
                            return false;
                        }
                    }
                }
                known.extend(bind.outputs.values().cloned());
                continue;
            }
            Node::IfV2 {
                condition: IfV2Condition::Variable(id),
                ..
            } if !(input(id) || known.contains(id)) => {
                return false;
            }
            _ => {}
        }
        let (a, b) = node.if_branches().unwrap();
        let (mut left, mut right) = (known.clone(), known.clone());
        if !sound(a, &mut left) || !sound(b, &mut right) {
            return false;
        }
        *known = left.intersection(&right).cloned().collect();
    }
    true
}

#[test]
fn editor_accepts_exactly_the_definitely_assigned_scalar_documents() {
    let mut rng = Rng(0xA076_1D64_78BD_642F);
    let (mut yes, mut no) = (0, 0);
    for _ in 0..1500 {
        let mut body = Vec::new();
        for n in 0..14 {
            let name = id(&format!("n{n}"));
            let node = if rng.below(4) == 0 {
                let condition = match source(&mut rng, Scalar::Boolean, 80) {
                    Input::Boolean(value) => IfV2Condition::Literal(value),
                    Input::Variable(id) => IfV2Condition::Variable(id),
                    _ => unreachable!(),
                };
                Node::IfV2 {
                    id: name,
                    condition,
                    then_body: vec![],
                    else_body: vec![],
                }
            } else {
                let row = rng.pick(&ROWS[..MODELLED - 1]);
                match action(&mut rng, row, 70) {
                    Some(action) => Node::Action { id: name, action },
                    None => continue,
                }
            };
            let mut candidate = body.clone();
            let place = container(&mut rng, &mut candidate);
            let at = rng.below(place.len() + 1);
            place.insert(at, node);
            let expected = sound(&candidate, &mut HashSet::new());
            assert_eq!(
                document(candidate.clone()).is_some(),
                expected,
                "{candidate:?}"
            );
            if expected {
                yes += 1;
                body = candidate;
            } else {
                no += 1;
            }
        }
    }
    println!("accepted {yes} refused {no}");
    assert!(yes > 2000 && no > 2000);
}

type Place = (Vec<BranchStep>, Vec<(Id, bool)>);
fn places(body: &[Node], scope: Vec<BranchStep>, found: &mut Vec<Place>) {
    for node in body {
        if let Some((a, b)) = node.if_branches() {
            for (branch, inner) in [(Branch::Then, a), (Branch::Else, b)] {
                let mut next = scope.clone();
                next.push(BranchStep {
                    parent: node.id().clone(),
                    branch,
                });
                places(inner, next, found);
            }
        }
    }
    let nodes = body
        .iter()
        .map(|n| (n.id().clone(), n.if_branches().is_some()))
        .collect();
    found.push((scope, nodes));
}
fn gap(rng: &mut Rng, doc: &WorkflowDocument, place: &Place) -> InsertionSlot {
    let at = rng.below(place.1.len() + 1);
    InsertionSlot {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        scope: place.0.clone(),
        left: at.checked_sub(1).map(|n| place.1[n].0.clone()),
        right: place.1.get(at).map(|(id, _)| id.clone()),
    }
}

#[test]
fn accepted_edits_stay_sound_and_reopen_and_refused_edits_change_nothing() {
    let mut rng = Rng(0xE703_7ED1_A0B4_28DB);
    let mut counts: BTreeMap<&str, (u32, u32)> = BTreeMap::new();
    for _ in 0..250 / share() {
        let doc = document(vec![]).unwrap();
        let mut draft = WorkflowDraft::new("Flow", EditorSession::new(doc));
        let mut undo: Vec<Vec<Node>> = Vec::new();
        for n in 0..60 {
            let doc = draft.editor().document();
            let mut all = Vec::new();
            places(doc.body(), vec![], &mut all);
            let place = rng.pick(&all).clone();
            let slot = gap(&mut rng, doc, &place);
            let node_id = id(&format!("n{n}"));
            let (workflow, revision) = (doc.id().clone(), doc.revision());
            let picked = (!place.1.is_empty()).then(|| rng.pick(&place.1).clone());
            let (name, command) = match (rng.below(10), picked) {
                (0, _) => ("undo", Command::Undo),
                (1, _) => {
                    let root = all.last().unwrap().clone();
                    let slot = gap(&mut rng, doc, &root);
                    let condition = match source(&mut rng, Scalar::Boolean, 80) {
                        Input::Boolean(value) => IfV2Condition::Literal(value),
                        Input::Variable(id) => IfV2Condition::Variable(id),
                        _ => unreachable!(),
                    };
                    (
                        "insert if",
                        Command::InsertIfV2 {
                            slot,
                            node_id,
                            condition,
                        },
                    )
                }
                (2, Some((node_id, true))) => (
                    "delete if",
                    Command::DeleteIfV2 {
                        workflow,
                        revision,
                        scope: place.0,
                        node_id,
                    },
                ),
                (2, Some((node_id, false))) => (
                    "delete",
                    Command::DeleteAction {
                        workflow,
                        revision,
                        scope: place.0,
                        node_id,
                    },
                ),
                (3 | 4, Some((node_id, true))) => ("move if", Command::MoveIfV2 { slot, node_id }),
                (3 | 4, Some((node_id, false))) => ("move", Command::MoveAction { slot, node_id }),
                (5, Some((node_id, false))) => {
                    let mut stack: Vec<&Node> = doc.body().iter().collect();
                    let mut act = None;
                    while let Some(node) = stack.pop() {
                        if *node.id() == node_id {
                            if let Node::Action {
                                action: Action::Catalog(found),
                                ..
                            } = node
                            {
                                act = Some(found);
                            }
                        }
                        if let Some((a, b)) = node.if_branches() {
                            stack.extend(a.iter().chain(b));
                        }
                    }
                    let bind = act.unwrap().bindings().clone();
                    let (action, version) = {
                        let row = ROWS.iter().find(|row| {
                            row.0 == action_name_in(doc.body(), &node_id)
                                && row.2.iter().all(|(key, _)| bind.inputs.contains_key(*key))
                                && row.4.iter().all(|(key, _)| bind.outputs.contains_key(*key))
                        });
                        let row = row.unwrap();
                        (row.0.to_string(), row.1)
                    };
                    let ty = *rng.pick(&KINDS.map(|(ty, _)| ty));
                    let change = if rng.below(2) == 0 {
                        let key = bind.outputs.keys().next().unwrap().clone();
                        Change::Output {
                            key,
                            value: Some(target(&mut rng, ty)),
                        }
                    } else {
                        let Some(key) = bind.inputs.keys().next().cloned() else {
                            continue;
                        };
                        Change::Input {
                            key,
                            value: Some(source(&mut rng, ty, 70)),
                        }
                    };
                    (
                        "rebind",
                        Command::SetBinding {
                            workflow,
                            revision,
                            node_id,
                            binding: Binding::Field {
                                action,
                                version,
                                change,
                            },
                        },
                    )
                }
                _ => {
                    let row = rng.pick(ROWS);
                    let Some(action) = action(&mut rng, row, 60) else {
                        continue;
                    };
                    (
                        "insert",
                        Command::InsertAction {
                            slot,
                            node_id,
                            action,
                        },
                    )
                }
            };
            let before = draft.to_bytes().unwrap();
            let body = doc.body().to_vec();
            let accepted = draft.dispatch(command.clone()).is_ok();
            let after = draft.to_bytes().unwrap();
            let count = counts.entry(name).or_default();
            if !accepted {
                count.1 += 1;
                assert_eq!(after, before, "refused {command:?}");
                continue;
            }
            count.0 += 1;
            let now = draft.editor().document().body();
            if matches!(command, Command::Undo) {
                assert_eq!(now, undo.pop().unwrap(), "undo restores the body");
            } else if after != before {
                undo.push(body);
            }
            assert!(sound(now, &mut HashSet::new()), "{command:?}\n{now:?}");
            let OpenedWorkflow::Editable(again) = decode(&after).unwrap() else {
                panic!("{command:?}")
            };
            assert_eq!(again.to_bytes().unwrap(), after, "{command:?}");
            assert_eq!(again.editor().document().body(), now);
        }
    }
    println!("{counts:?}");
    assert!(
        counts.len() == 8 && counts.values().all(|(ok, _)| *ok as usize > 20 / share()),
        "{counts:?}"
    );
}
fn action_name_in(body: &[Node], wanted: &Id) -> &'static str {
    let mut stack: Vec<&Node> = body.iter().collect();
    while let Some(node) = stack.pop() {
        if node.id() == wanted {
            return action_name(node);
        }
        if let Some((a, b)) = node.if_branches() {
            stack.extend(a.iter().chain(b));
        }
    }
    unreachable!()
}

#[test]
fn pickers_offer_exactly_the_sources_that_insertion_accepts() {
    let mut rng = Rng(0x8EBC_6AF0_9C88_C6E3);
    let (mut offered, mut withheld) = (0, 0);
    for _ in 0..250 {
        let doc = generate(&mut rng, ROWS, 20);
        let draft = WorkflowDraft::new("Flow", EditorSession::new(doc));
        let doc = draft.editor().document();
        let mut all = Vec::new();
        places(doc.body(), vec![], &mut all);
        let accepts = |command: Command| {
            let mut copy = WorkflowDraft::new("Flow", EditorSession::new(doc.clone()));
            copy.dispatch(command).is_ok()
        };
        for _ in 0..4 {
            let place = rng.pick(&all).clone();
            let slot = gap(&mut rng, doc, &place);
            for (name, key, ty) in [("number.negate", "value", I), ("boolean.not", "value", B)] {
                let out = target(&mut rng, ty);
                let entry = lensweft_catalog::resolve(name, Some(1)).unwrap();
                let lensweft_catalog::Kind::Action(descriptor) = &entry.kind else {
                    panic!()
                };
                let field = descriptor.fields.iter().find(|entry| matches!(entry, lensweft_catalog::Field { key: found, .. } if *found == key)).unwrap();
                let found = draft
                    .editor()
                    .prior_produced_fixed_scalar_sources(
                        PriorTextTarget::Insert(&slot),
                        name,
                        1,
                        field,
                        Some(&out),
                    )
                    .unwrap();
                for v in doc.variables().iter().filter(|v| v.scope != Scope::Input) {
                    let ok = Action::catalog(
                        name,
                        1,
                        Bindings {
                            inputs: [(key.into(), Input::Variable(v.id.clone()))].into(),
                            outputs: [("result".into(), out.clone())].into(),
                        },
                    )
                    .is_ok_and(|action| {
                        accepts(Command::InsertAction {
                            slot: slot.clone(),
                            node_id: id("new"),
                            action,
                        })
                    });
                    assert_eq!(
                        found.contains(&&v.id),
                        ok,
                        "{name} {v:?} {slot:?} {:?}",
                        doc.body()
                    );
                    if ok {
                        offered += 1
                    } else {
                        withheld += 1
                    }
                }
            }
            if slot.scope.is_empty() {
                let found = draft
                    .editor()
                    .if_v2_sources(IfV2Target::Insert(&slot))
                    .unwrap();
                for v in doc.variables() {
                    let ok = accepts(Command::InsertIfV2 {
                        slot: slot.clone(),
                        node_id: id("new"),
                        condition: IfV2Condition::Variable(v.id.clone()),
                    });
                    assert_eq!(
                        found.contains(&&v.id),
                        ok,
                        "if {v:?} {slot:?} {:?}",
                        doc.body()
                    );
                }
            }
        }
    }
    println!("offered {offered} withheld {withheld}");
    assert!(offered > 200 && withheld > 1000);
}
