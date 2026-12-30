//! Effect-free draft test. The plan owns only literal values and stable IDs.
//! It cannot acquire resources, issue a Log effect or authorize a live run.
use lensweft_catalog::{resolve, Effect, Field, FieldType, Kind, Role};
use lensweft_editor::{Action, Branch, BranchStep, Id, Node, TextField, WorkflowDocument};
use lensweft_wait::{Deadline, StopSignal, WaitControl};
use std::time::Duration;

const NODE_LIMIT: usize = 64;
const TEXT_LIMIT: usize = 8192;

#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    Empty,
    Blank(Id),
    BlankInput(Id, TextField),
    Unsupported(Id, &'static str),
    TooManyNodes(Id),
    TooMuchText(Id),
}

/// Where a blocker sits under the draft's literal If conditions. Keep only the
/// nearest active decision or the first decision that bypassed the subtree.
/// This is structural context, not evidence that any step ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    Main,
    Active(BranchStep),
    Inactive(BranchStep),
}

impl Location {
    fn descend(&self, parent: &Id, branch: Branch, condition: bool) -> Self {
        if let Self::Inactive(skipped) = self {
            return Self::Inactive(skipped.clone());
        }
        let step = BranchStep {
            parent: parent.clone(),
            branch,
        };
        if (branch == Branch::Then) == condition {
            Self::Active(step)
        } else {
            Self::Inactive(step)
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub problem: Problem,
    pub location: Location,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Message(Option<&'static str>),
    Branch(bool),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Step {
    pub id: Id,
    pub outcome: Outcome,
}

#[derive(Debug)]
pub struct Plan {
    steps: Vec<Step>,
    revision: u64,
}

impl Plan {
    /// Check even unreachable branches. No partial plan escapes on failure.
    /// Only independently classified public fixtures may appear in the trace.
    pub fn validate(
        document: &WorkflowDocument,
        public_literals: &[&'static str],
    ) -> Result<Self, Problem> {
        Self::validate_all(document, public_literals).map_err(|problems| {
            problems
                .into_iter()
                .next()
                .expect("validation failed without a problem")
        })
    }

    /// Collect blockers in document order, including inactive branches.
    /// The first exceeded budget ends traversal and is the last reported problem.
    pub fn validate_all(
        document: &WorkflowDocument,
        public_literals: &[&'static str],
    ) -> Result<Self, Vec<Problem>> {
        Self::diagnose(document, public_literals)
            .map_err(|reports| reports.into_iter().map(|d| d.problem).collect())
    }

    /// Same bounded traversal and masking as validate_all. Never return a
    /// partial plan or retain action inputs in the diagnostic records.
    pub fn diagnose(
        document: &WorkflowDocument,
        public_literals: &[&'static str],
    ) -> Result<Self, Vec<Diagnostic>> {
        if document.body().is_empty() {
            return Err(vec![Diagnostic {
                problem: Problem::Empty,
                location: Location::Main,
            }]);
        }
        let mut problems = Vec::new();
        let mut steps = Vec::new();
        let mut nodes = NODE_LIMIT;
        let mut bytes = TEXT_LIMIT;
        let mut stack = vec![(document.body().iter(), Location::Main)];
        while let Some((iter, location)) = stack.last_mut() {
            let Some(node) = iter.next() else {
                stack.pop();
                continue;
            };
            let active = !matches!(location, Location::Inactive(_));
            let report = |problem| Diagnostic {
                problem,
                location: location.clone(),
            };
            let id = node.id();
            if nodes == 0 {
                problems.push(report(Problem::TooManyNodes(id.clone())));
                break;
            }
            nodes -= 1;
            let outcome = match node {
                Node::Action {
                    action: Action::Log { message },
                    ..
                } => {
                    let supported = resolve("system.log", Some(1)).is_ok_and(|entry| {
                        matches!(&entry.kind, Kind::Action(action)
                            if action.effect == Effect::Conditional && action.capabilities.is_empty()
                            && matches!(action.fields, [Field { key:"message", role:Role::Input, ty:FieldType::Text, required:true, .. }]))
                    });
                    if !supported {
                        problems.push(report(Problem::Unsupported(id.clone(), "system.log")));
                        continue;
                    }
                    if message.len() > bytes {
                        problems.push(report(Problem::TooMuchText(id.clone())));
                        break;
                    }
                    bytes -= message.len();
                    if message.trim().is_empty() {
                        problems.push(report(Problem::Blank(id.clone())));
                        continue;
                    }
                    Outcome::Message(
                        public_literals
                            .iter()
                            .copied()
                            .find(|&text| text == message),
                    )
                }
                Node::Action { action, .. } => {
                    if let Action::Catalog(node) = action {
                        for field in node.blank_fields() {
                            problems.push(report(Problem::BlankInput(id.clone(), field)));
                        }
                    }
                    problems.push(report(Problem::Unsupported(id.clone(), action.id())));
                    continue;
                }
                Node::Control { kind, .. } => {
                    problems.push(report(Problem::Unsupported(id.clone(), kind.catalog_id())));
                    continue;
                }
                Node::ForEach { .. } => {
                    problems.push(report(Problem::Unsupported(id.clone(), "control.for_each")));
                    continue;
                }
                Node::Try { .. } => {
                    problems.push(report(Problem::Unsupported(id.clone(), "control.try")));
                    continue;
                }
                Node::Call { .. } => {
                    problems.push(report(Problem::Unsupported(id.clone(), "control.call")));
                    continue;
                }
                Node::IfV2 { .. } => {
                    problems.push(report(Problem::Unsupported(id.clone(), "control.if")));
                    continue;
                }
                Node::If {
                    condition,
                    then_body,
                    else_body,
                    ..
                } => {
                    let otherwise = location.descend(id, Branch::Else, *condition);
                    let then = location.descend(id, Branch::Then, *condition);
                    stack.push((else_body.iter(), otherwise));
                    stack.push((then_body.iter(), then));
                    Outcome::Branch(*condition)
                }
            };
            if active && problems.is_empty() {
                steps.push(Step {
                    id: id.clone(),
                    outcome,
                });
            }
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        Ok(Self {
            steps,
            revision: document.revision(),
        })
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn count(&self) -> usize {
        self.steps.len()
    }

    /// A stop already latched at admission leaves this simulation terminal
    /// without a first tick. Later stops are observed by `advance`.
    pub fn start(self, stop: &StopSignal) -> Simulation {
        let control = stop.control();
        Simulation {
            plan: self,
            completed: 0,
            deadline: Deadline::after(Duration::from_secs(30)).expect("fixed test budget"),
            status: if control.check().is_err() {
                Status::Stopped
            } else {
                Status::Running
            },
            control,
        }
    }
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Status {
    Running,
    Complete,
    Stopped,
    TimedOut,
}

pub struct Simulation {
    plan: Plan,
    completed: usize,
    control: WaitControl,
    deadline: Deadline,
    status: Status,
}

impl Simulation {
    pub fn plan(&self) -> &Plan {
        &self.plan
    }
    pub fn results(&self) -> &[Step] {
        &self.plan.steps[..self.completed]
    }
    pub fn status(&self) -> Status {
        self.status
    }

    /// One cooperative step per tick. A terminal test can never resume.
    pub fn advance(&mut self) -> Status {
        if self.status == Status::Running {
            self.status = match self.control.check() {
                Err(_) => Status::Stopped,
                Ok(()) if self.deadline.remaining().is_zero() => Status::TimedOut,
                Ok(()) => {
                    self.completed += 1;
                    if self.completed == self.plan.count() {
                        Status::Complete
                    } else {
                        Status::Running
                    }
                }
            };
        }
        self.status
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str) -> Id {
        Id::new(name).unwrap()
    }
    fn log(name: &str) -> Node {
        message(name, name)
    }
    fn message(name: &str, text: &str) -> Node {
        Node::Action {
            id: id(name),
            action: Action::Log {
                message: text.into(),
            },
        }
    }
    fn branch(condition: bool, other: Node) -> Node {
        Node::If {
            id: id("check"),
            condition,
            then_body: vec![log("yes")],
            else_body: vec![other],
        }
    }
    fn validate(body: Vec<Node>) -> Result<Plan, Problem> {
        Plan::validate(
            &WorkflowDocument::new(id("test"), 7, body).unwrap(),
            &["yes", "no"],
        )
    }
    #[test]
    fn branch_and_sibling_order_are_pinned() {
        for (condition, expected) in [(true, "yes"), (false, "no")] {
            let plan = validate(vec![branch(condition, log("no")), log("tail")]).unwrap();
            assert_eq!(plan.revision(), 7);
            let mut test = plan.start(&StopSignal::default());
            assert!(test.results().is_empty());
            assert_eq!(test.advance(), Status::Running);
            assert_eq!(test.advance(), Status::Running);
            assert_eq!(test.advance(), Status::Complete);
            assert_eq!(test.advance(), Status::Complete);
            assert_eq!(test.results()[0].outcome, Outcome::Branch(condition));
            assert_eq!(test.results()[1].id, id(expected));
            assert_eq!(test.results()[1].outcome, Outcome::Message(Some(expected)));
            assert_eq!(test.results()[2].id, id("tail"));
            assert_eq!(test.results()[2].outcome, Outcome::Message(None));
        }
    }
    #[test]
    fn stopped_scope_refuses_new_simulations_without_rewriting_completed_results() {
        let stop = StopSignal::default();
        let mut finished = validate(vec![log("first")]).unwrap().start(&stop);
        assert_eq!(finished.advance(), Status::Complete);

        stop.stop();
        let mut refused = validate(vec![log("second")]).unwrap().start(&stop);
        assert_eq!(refused.status(), Status::Stopped);
        assert!(refused.results().is_empty());
        assert_eq!(refused.advance(), Status::Stopped);
        assert!(refused.results().is_empty());

        assert_eq!(finished.status(), Status::Complete);
        assert_eq!(finished.advance(), Status::Complete);
        assert_eq!(finished.results().len(), 1);
        assert_eq!(finished.results()[0].id, id("first"));
    }

    #[test]
    fn stop_and_expiry_withhold_the_next_result() {
        for stopped in [true, false] {
            let stop = StopSignal::default();
            let mut test = validate(vec![log("first"), log("second")])
                .unwrap()
                .start(&stop);
            test.advance();
            if stopped {
                stop.stop();
            } else {
                test.deadline = Deadline::after(Duration::from_millis(1)).unwrap();
                std::thread::sleep(Duration::from_millis(2));
            }
            for _ in 0..2 {
                assert_eq!(
                    test.advance(),
                    if stopped {
                        Status::Stopped
                    } else {
                        Status::TimedOut
                    }
                );
                assert_eq!(test.results().len(), 1);
            }
        }
    }
    #[test]
    fn blockers_include_inactive_actions_in_document_order() {
        use lensweft_editor::{Bindings, Input, Scalar, Scope, Variable};

        let unsupported = Node::Action {
            id: id("inactive"),
            action: Action::catalog(
                "text.trim",
                1,
                Bindings {
                    inputs: [("text".into(), Input::Text("masked".into()))].into(),
                    outputs: [("text".into(), id("dest"))].into(),
                },
            )
            .unwrap(),
        };
        let doc = WorkflowDocument::with_variables(
            id("test"),
            7,
            vec![
                message("first", " "),
                branch(true, unsupported),
                message("last", ""),
            ],
            vec![Variable {
                id: id("dest"),
                name: "dest".into(),
                ty: Scalar::Text,
                scope: Scope::Local,
            }],
        )
        .unwrap();
        assert_eq!(
            Plan::validate_all(&doc, &[]).unwrap_err(),
            vec![
                Problem::Blank(id("first")),
                Problem::Unsupported(id("inactive"), "text.trim"),
                Problem::Blank(id("last")),
            ]
        );
        assert_eq!(
            Plan::validate(&doc, &[]).unwrap_err(),
            Problem::Blank(id("first"))
        );
    }

    #[test]
    fn budgets_end_collection_at_the_first_overflow() {
        let mut exact = vec![message("head", &"x".repeat(TEXT_LIMIT - (NODE_LIMIT - 1)))];
        exact.extend((1..NODE_LIMIT).map(|i| message(&format!("n{i}"), "x")));
        assert_eq!(validate(exact).unwrap().count(), NODE_LIMIT);

        let mut body: Vec<_> = (0..NODE_LIMIT)
            .map(|i| message(&format!("n{i}"), ""))
            .collect();
        body.extend([message("overflow", ""), message("later", "")]);
        let doc = WorkflowDocument::new(id("test"), 7, body).unwrap();
        let errors = Plan::validate_all(&doc, &[]).unwrap_err();
        assert_eq!(errors.len(), NODE_LIMIT + 1);
        assert_eq!(
            errors[NODE_LIMIT - 1],
            Problem::Blank(id(&format!("n{}", NODE_LIMIT - 1)))
        );
        assert_eq!(errors[NODE_LIMIT], Problem::TooManyNodes(id("overflow")));

        let doc = WorkflowDocument::new(
            id("test"),
            7,
            vec![
                message("first", " "),
                message("full", &"é".repeat((TEXT_LIMIT - 2) / 2)),
                message("overflow", "é"),
                message("later", ""),
            ],
        )
        .unwrap();
        assert_eq!(
            Plan::validate_all(&doc, &[]).unwrap_err(),
            vec![
                Problem::Blank(id("first")),
                Problem::TooMuchText(id("overflow")),
            ]
        );
    }

    #[test]
    fn deny_inactive_bad_messages_and_overflow_before_start() {
        let other = message("no", " ");
        assert_eq!(
            validate(vec![branch(true, other)]).unwrap_err(),
            Problem::Blank(id("no"))
        );
        assert_eq!(validate(vec![]).unwrap_err(), Problem::Empty);
        assert!(matches!(
            validate((0..=NODE_LIMIT).map(|i| log(&format!("n{i}"))).collect()),
            Err(Problem::TooManyNodes(_))
        ));
        let large = Node::Action {
            id: id("large"),
            action: Action::Log {
                message: "x".repeat(TEXT_LIMIT + 1),
            },
        };
        assert_eq!(
            validate(vec![large]).unwrap_err(),
            Problem::TooMuchText(id("large"))
        );
    }
}
