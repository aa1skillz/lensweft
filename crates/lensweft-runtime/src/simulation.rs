//! Effect-free draft test. The plan owns only literal values and stable IDs.
//! It cannot acquire resources, issue a Log effect or authorize a live run.
use lensweft_catalog::{resolve, Effect, Field, FieldType, Kind, Role};
use lensweft_editor::{Action, Id, Node, WorkflowDocument};
use lensweft_wait::{Deadline, StopSignal, WaitControl};
use std::time::Duration;

const NODE_LIMIT: usize = 64;
const TEXT_LIMIT: usize = 8192;

#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    Empty,
    Blank(Id),
    Unsupported(Id, &'static str),
    TooManyNodes(Id),
    TooMuchText(Id),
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
        if document.body().is_empty() {
            return Err(Problem::Empty);
        }
        let mut steps = Vec::new();
        let mut nodes = NODE_LIMIT;
        let mut bytes = TEXT_LIMIT;
        let mut stack = vec![(document.body().iter(), true)];
        while let Some((iter, active)) = stack.last_mut() {
            let Some(node) = iter.next() else {
                stack.pop();
                continue;
            };
            let active = *active;
            let id = node.id();
            nodes = nodes
                .checked_sub(1)
                .ok_or_else(|| Problem::TooManyNodes(id.clone()))?;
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
                        return Err(Problem::Unsupported(id.clone(), "system.log"));
                    }
                    bytes = bytes
                        .checked_sub(message.len())
                        .ok_or_else(|| Problem::TooMuchText(id.clone()))?;
                    if message.trim().is_empty() {
                        return Err(Problem::Blank(id.clone()));
                    }
                    Outcome::Message(
                        public_literals
                            .iter()
                            .copied()
                            .find(|&text| text == message),
                    )
                }
                Node::Action { action, .. } => {
                    return Err(Problem::Unsupported(id.clone(), action.id()))
                }
                Node::If {
                    condition,
                    then_body,
                    else_body,
                    ..
                } => {
                    stack.push((else_body.iter(), active && !condition));
                    stack.push((then_body.iter(), active && *condition));
                    Outcome::Branch(*condition)
                }
            };
            if active {
                steps.push(Step {
                    id: id.clone(),
                    outcome,
                });
            }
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

    pub fn start(self, stop: &StopSignal) -> Simulation {
        Simulation {
            plan: self,
            completed: 0,
            control: stop.control(),
            deadline: Deadline::after(Duration::from_secs(30)).expect("fixed test budget"),
            status: Status::Running,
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
        Node::Action {
            id: id(name),
            action: Action::Log {
                message: name.into(),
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
    fn deny_inactive_bad_messages_and_overflow_before_start() {
        let mut other = log("no");
        if let Node::Action { action, .. } = &mut other {
            *action = Action::Log {
                message: " ".into(),
            };
        }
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
