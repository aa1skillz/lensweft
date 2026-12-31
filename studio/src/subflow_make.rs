//! The chosen steps become one card that runs them: a subflow of this workflow.
//! What they read goes in and what is read after them comes out. Where the
//! result of a run could differ the editor refuses, and then the reason stands
//! beside the command, in the words of these steps, and the step has a mark.
use super::*;
use crate::catalog::Msg;
use lensweft_editor::{
    BranchStep, Command as Edit, Control, EditError, Scope, SubflowRefusal, SubflowSelection,
    workflow::DraftEditError,
};
use palette::Command as Cmd;
use std::collections::HashSet;

const IN_THE_WAY: Msg = Msg::Source("In the way of the subflow", "Vướng khi tạo quy trình con");

/// Why these steps could not become a subflow. It goes when others are chosen
/// or the workflow changes.
pub(super) struct Refused {
    pin: DraftPin,
    chosen: (Option<Id>, HashSet<Id>),
    words: SharedString,
    step: Option<Id>,
}

impl Draft {
    /// The chosen steps, when they stand directly after each other.
    pub(super) fn chosen_run(&self) -> Result<(Vec<BranchStep>, Vec<Id>), Msg> {
        let chosen = self.chosen_steps().ok_or(step_blocks::TOO_FEW)?;
        let (scope, ids) = chosen?;
        let first = ids.first().ok_or(step_blocks::TOO_FEW)?;
        let place = self.root().locate(first);
        let (sequence, at) = place.ok_or(step_blocks::NOT_TOGETHER)?;
        let run = sequence.nodes[at..].iter().map(Node::id);
        if sequence.scope != scope || !run.take(ids.len()).eq(ids.iter()) {
            return Err(step_blocks::NOT_TOGETHER);
        }
        Ok((scope, ids))
    }

    /// The chosen steps with everything inside them.
    fn run_of(&self, ids: &[Id]) -> &[Node] {
        let place = ids.first().and_then(|id| self.root().locate(id));
        let nodes = place.map(|(sequence, at)| &sequence.nodes[at..]);
        nodes.and_then(|run| run.get(..ids.len())).unwrap_or(&[])
    }

    fn subflow_plan(&self, locale: Locale) -> Result<SubflowSelection, Msg> {
        let (scope, steps) = self.chosen_run()?;
        let run = self.run_of(&steps);
        if step_blocks::all_steps(run) < 2 {
            return Err(step_blocks::TOO_FEW);
        }
        // A block has a name that the user gave. It is written over at once
        // when it was none.
        let name = match (self.chosen_block(), run) {
            (Some(block), _) => block.name,
            (None, [one]) => self.localized_title(one, locale).to_owned(),
            (None, [first, .., last]) => {
                let [first, last] = [first, last].map(|node| self.localized_title(node, locale));
                format!("{first} → {last}")
            }
            (None, []) => return Err(step_blocks::TOO_FEW),
        };
        let name = tidy(&name).ok_or(step_blocks::TOO_FEW)?;
        let revision = self.document().revision();
        Ok(SubflowSelection {
            workflow: self.document().id().clone(),
            revision,
            owner: None,
            scope,
            steps,
            name,
            subflow: self.fresh_authored_id("subflow", revision),
            call: self.fresh_authored_id("run", revision),
        })
    }

    /// The reason in the words of these steps, and the step that it is about.
    fn why_no_subflow(
        &self,
        reason: &SubflowRefusal,
        steps: &[Id],
        locale: Locale,
    ) -> (String, Option<Id>) {
        let vi = locale == Locale::Vi;
        let run = self.run_of(steps);
        let inside = subflow_steps::all(run);
        let is_inside = |node: &&&Node| inside.iter().any(|one| one.id() == node.id());
        let title = |node: &Node| self.localized_title(node, locale).to_owned();
        let named = |id: &Id| self.variable_name(id).unwrap_or(id.as_str()).to_owned();
        let uses = data_page::uses(self.document());
        let reader = |id: &Id, within: bool| {
            let mut readers = uses.get(id)?.readers.iter();
            readers.find(|node| is_inside(node) == within).copied()
        };
        let writer = |id: &Id| uses.get(id)?.writers.iter().find(is_inside).copied();
        // With the step, or without it when nothing names one.
        let about = |step: Option<&Node>, words: &dyn Fn(&str) -> String, plain: String| {
            let words = step.map_or(plain, |step| words(&title(step)));
            (words, step.map(|step| step.id().clone()))
        };
        let label = |text: Msg| (locale.label(text).to_owned(), None);
        match reason {
            SubflowRefusal::CannotPass(id) => {
                let data = named(id);
                let own = { self.document().variables().iter() }
                    .any(|one| one.id == *id && one.scope == Scope::Input);
                match (reader(id, true), reader(id, false)) {
                    (Some(step), _) if !own && writer(id).is_none() => about(
                        Some(step),
                        &|step| match vi {
                            true => format!(
                                "«{step}» cần «{data}», mà loại dữ liệu này không đưa vào quy trình con được. Hãy chọn thêm bước tạo ra nó."
                            ),
                            false => format!(
                                "“{step}” needs “{data}”, and data of this kind cannot go into a subflow. Choose the step that makes it too."
                            ),
                        },
                        String::new(),
                    ),
                    (_, after) => about(
                        after.or_else(|| writer(id)),
                        &|step| match vi {
                            true => format!(
                                "«{data}» không ra vào quy trình con được, mà «{step}» cũng dùng nó. Hãy chọn mọi bước dùng nó."
                            ),
                            false => format!(
                                "“{data}” cannot go into or out of a subflow, and “{step}” works with it too. Choose every step that does."
                            ),
                        },
                        match vi {
                            true => format!("«{data}» không ra vào quy trình con được."),
                            false => format!("“{data}” cannot go into or out of a subflow."),
                        },
                    ),
                }
            }
            SubflowRefusal::LoopValue(id) => {
                let data = named(id);
                about(
                    reader(id, true),
                    &|step| match vi {
                        true => format!(
                            "«{step}» cần «{data}», chỉ có trong vòng lặp. Hãy chọn cả vòng lặp."
                        ),
                        false => format!(
                            "“{step}” needs “{data}”, which only the loop gives. Choose the whole loop."
                        ),
                    },
                    match vi {
                        true => format!("«{data}» chỉ có trong vòng lặp. Hãy chọn cả vòng lặp."),
                        false => format!("Only the loop gives “{data}”. Choose the whole loop."),
                    },
                )
            }
            SubflowRefusal::MissingInitialValue(id) => {
                let data = named(id);
                about(
                    reader(id, true),
                    &|step| match vi {
                        true => format!(
                            "«{step}» cần «{data}», mà không chắc có bước nào trước đó đã đặt giá trị."
                        ),
                        false => format!(
                            "“{step}” needs “{data}”, and it is not certain that a step before gives it a value."
                        ),
                    },
                    match vi {
                        true => format!("Không chắc «{data}» đã có giá trị trước các bước này."),
                        false => {
                            format!(
                                "It is not certain that “{data}” has a value before these steps."
                            )
                        }
                    },
                )
            }
            SubflowRefusal::SharedInitialValue(id) => {
                let data = named(id);
                about(
                    writer(id),
                    &|step| match vi {
                        true => format!(
                            "«{data}» có thể lấy từ trước các bước này hoặc từ «{step}». Hãy chọn thêm bước đặt giá trị đầu tiên."
                        ),
                        false => format!(
                            "“{data}” can come from before these steps or from “{step}”. Choose the step that gives its first value too."
                        ),
                    },
                    match vi {
                        true => format!("«{data}» có thể có giá trị từ trước các bước này."),
                        false => format!("“{data}” can have a value from before these steps."),
                    },
                )
            }
            SubflowRefusal::ConditionalOutput(id) => {
                let data = named(id);
                about(
                    writer(id),
                    &|step| match vi {
                        true => format!(
                            "«{step}» không phải lúc nào cũng tạo ra «{data}», mà phần sau vẫn cần nó. Hãy chọn thêm các bước dùng nó."
                        ),
                        false => format!(
                            "“{step}” gives “{data}” only sometimes, and it is needed after these steps. Choose the steps that use it too."
                        ),
                    },
                    match vi {
                        true => {
                            format!("Không phải lúc nào cũng có «{data}», mà phần sau vẫn cần nó.")
                        }
                        false => {
                            format!(
                                "“{data}” is there only sometimes, and it is needed after these steps."
                            )
                        }
                    },
                )
            }
            SubflowRefusal::TableResult(id) => {
                let data = named(id);
                about(
                    writer(id),
                    &|step| match vi {
                        true => format!(
                            "Kết quả sẽ khác đi: «{data}» từ «{step}» đang hiện sau khi chạy, và sẽ không còn nữa."
                        ),
                        false => format!(
                            "The results would change: “{data}” from “{step}” shows after a run, and it would not any more."
                        ),
                    },
                    match vi {
                        true => format!("Kết quả sẽ khác đi ở «{data}»."),
                        false => format!("The results would change at “{data}”."),
                    },
                )
            }
            SubflowRefusal::BrowserTarget(id) => {
                let step = inside.iter().find(|node| node.id() == id).copied();
                about(
                    step,
                    &|step| match vi {
                        true => format!(
                            "«{step}» dùng một chỗ trên trang web, chưa đưa vào quy trình con được."
                        ),
                        false => format!(
                            "“{step}” uses a place on a web page, which cannot go into a subflow yet."
                        ),
                    },
                    match vi {
                        true => "Một bước dùng một chỗ trên trang web.".into(),
                        false => "One of these steps uses a place on a web page.".into(),
                    },
                )
            }
            SubflowRefusal::OuterJump => about(
                leaves_a_loop(run),
                &|step| match vi {
                    true => format!(
                        "«{step}» thuộc về vòng lặp bao quanh các bước này. Hãy chọn cả vòng lặp."
                    ),
                    false => format!(
                        "“{step}” belongs to the loop around these steps. Choose the whole loop."
                    ),
                },
                locale.label(step_blocks::NOT_TOGETHER).to_owned(),
            ),
            SubflowRefusal::Selection => label(step_blocks::NOT_TOGETHER),
            SubflowRefusal::SubflowLimit => label(Msg::Source(
                "This workflow has as many subflows as it can hold.",
                "Quy trình này đã có đủ số quy trình con tối đa.",
            )),
            SubflowRefusal::PlanLimit => label(Msg::Source(
                "The workflow is so long that one step more does not fit.",
                "Quy trình đã dài đến mức không thêm được bước nào nữa.",
            )),
            SubflowRefusal::WireLimit => label(Msg::Source(
                "The file of the workflow would get too large.",
                "Tệp quy trình sẽ quá lớn.",
            )),
            SubflowRefusal::Name
            | SubflowRefusal::Identity(_)
            | SubflowRefusal::InvalidReplacement => label(Msg::Source(
                "These steps cannot become a subflow in this version.",
                "Phiên bản này chưa gom được các bước này thành quy trình con.",
            )),
        }
    }

    /// The subflow of this card, when the card is the only one that runs it and
    /// has no name of its own: its name is then the one of the subflow.
    pub(super) fn names_its_subflow(&self, node: &Node) -> Option<(Id, String)> {
        let called = self.called(node)?;
        let of = called.document.id();
        if self.has_own_name(node.id()) {
            return None;
        }
        let document = self.document();
        let bodies = document.subflows().iter().map(|one| one.document.body());
        let calls = std::iter::once(document.body())
            .chain(bodies)
            .flat_map(subflow_steps::all)
            .filter(|node| matches!(node, Node::Call { subflow, .. } if subflow == of));
        (calls.count() == 1).then(|| (of.clone(), called.name.clone()))
    }

    pub(super) fn rename_subflow(&mut self, id: &Id, name: &str) -> Result<(), DraftEditError> {
        let document = self.document();
        let mut subflows = document.subflows().to_vec();
        let mut found = subflows.iter_mut().filter(|one| one.document.id() == id);
        let (Some(one), Some(name)) = (found.next(), tidy(name)) else {
            return Err(DraftEditError::Edit(EditError::InvalidScope));
        };
        one.name = name;
        let command = Edit::SetSubflows {
            workflow: document.id().clone(),
            revision: document.revision(),
            subflows,
        };
        self.edit_steps(command)
    }
}

/// The step that leaves a loop, or goes to its next round, though the loop is
/// not among these steps.
fn leaves_a_loop(nodes: &[Node]) -> Option<&Node> {
    nodes.iter().find_map(|node| match node {
        Node::ForEach { .. } => None,
        Node::Control {
            kind: Control::Break | Control::Continue,
            ..
        } => Some(node),
        _ => node.arms().find_map(|(_, nodes)| leaves_a_loop(nodes)),
    })
}

/// A name as a subflow can have it: one line, not empty.
fn tidy(name: &str) -> Option<String> {
    let name: String = { name.chars() }
        .filter(|letter| !letter.is_control())
        .take(step_name::LONGEST)
        .collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

impl Studio {
    /// Why it cannot be tried now. What the editor says about these steps comes
    /// after the press.
    pub(super) fn subflow_reason(&self) -> Option<&'static str> {
        let draft = self.document.editable()?;
        let words = draft.subflow_plan(self.locale).err()?;
        Some(self.locale.label(words))
    }

    pub(super) fn make_subflow(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.blocked(c) || self.property.is_some() || self.in_memory.is_some() {
            return;
        }
        let locale = self.locale;
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        let plan = match draft.subflow_plan(locale) {
            Ok(plan) => plan,
            Err(reason) => {
                self.set_status(locale.label(reason), true);
                c.notify();
                return;
            }
        };
        let count = step_blocks::all_steps(draft.run_of(&plan.steps));
        let (steps, call) = (plan.steps.clone(), plan.call.clone());
        match draft.edit_steps(Edit::ExtractSubflow(plan)) {
            Err(DraftEditError::Edit(EditError::ExtractSubflow(reason))) => {
                let (words, step) = draft.why_no_subflow(&reason, &steps, locale);
                self.refuse_subflow(words, step, w, c);
            }
            Err(DraftEditError::WireTooLarge) => {
                let (words, step) =
                    draft.why_no_subflow(&SubflowRefusal::WireLimit, &steps, locale);
                self.refuse_subflow(words, step, w, c);
            }
            Err(error) => self.end_group_edit(Err(error), String::new(), w, c),
            Ok(()) => {
                draft.additional_steps.clear();
                draft.selected = Some(call);
                self.subflow_refused = None;
                let says = match locale {
                    Locale::En => format!("{count} steps are one subflow now · Ctrl+Z to undo"),
                    Locale::Vi => {
                        format!("Đã gom {count} bước thành một quy trình con · Ctrl+Z để hoàn tác")
                    }
                };
                self.end_group_edit(Ok(()), says, w, c);
                // The card is drawn first; the keyboard then goes to its name.
                c.on_next_frame(w, |_, w, c| {
                    c.on_next_frame(w, |s, w, c| s.start_step_name(w, c));
                });
            }
        }
    }

    fn refuse_subflow(
        &mut self,
        words: String,
        step: Option<Id>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        // Said once: beside the command, or below when that is not in sight.
        if !self.show_panel(Panel::Properties, w) {
            self.set_status(words.clone(), true);
        }
        if let Some(step) = &step {
            self.show_running_node(step, w);
        }
        let draft = self.document.editable().expect("the pin is from it");
        self.subflow_refused = Some(Refused {
            pin,
            chosen: (draft.selected.clone(), draft.additional_steps.clone()),
            words: words.into(),
            step,
        });
        c.notify();
    }

    fn refused(&self, draft: &Draft) -> Option<&Refused> {
        self.subflow_refused.as_ref().filter(|refused| {
            refused.pin.same_steps(self)
                && refused.chosen.0 == draft.selected
                && refused.chosen.1 == draft.additional_steps
        })
    }

    /// The mark on the step that is in the way.
    pub(super) fn refused_mark(&self, draft: &Draft, id: &Id) -> Option<flowchart_card::RunMark> {
        let refused = self.refused(draft)?;
        let step = refused.step.as_ref()?;
        let shown = draft.put_away_by(step);
        (shown.as_ref().unwrap_or(step) == id).then(|| flowchart_card::RunMark {
            kind: "subflow",
            label: self.locale.label(IN_THE_WAY),
            glyph: (Icon::Warning, self.theme().danger),
            ended: true,
        })
    }

    /// The command in Properties, and why it did not go.
    pub(super) fn subflow_offer(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        use crate::ui::parts::{Button, Density, Parts};
        draft.subflow_plan(self.locale).ok()?;
        let words = Cmd::MakeSubflow.label(self.locale);
        Some(
            Parts::new(theme, Density::Compact)
                .button(
                    "subflow-make",
                    Button::Secondary,
                    words,
                    Some(Icon::Actions),
                )
                .debug_selector(|| "subflow-make".into())
                .on_click(cx.listener(|s, _, w, c| s.execute(Cmd::MakeSubflow, w, c))),
        )
    }

    pub(super) fn subflow_refusal(&self, draft: &Draft, theme: Theme) -> Option<Stateful<Div>> {
        let words = self.refused(draft)?.words.clone();
        Some(
            div()
                .id("subflow-refused")
                .debug_selector(|| "subflow-refused".into())
                .role(Role::Alert)
                .aria_label(words.clone())
                .flex()
                .gap_2()
                .child(
                    Icon::Warning
                        .glyph(theme.danger)
                        .size(px(16.))
                        .flex_none()
                        .mt(px(2.)),
                )
                .child(div().min_w_0().child(words)),
        )
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "subflow_make_test.rs"]
mod tests;
