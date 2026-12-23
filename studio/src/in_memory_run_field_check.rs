//! R4 Studio-owned authored field check. Runtime reports do not name fields.
//! Only exact authored literal constraints of admitted Trim and Replace are projected.
use super::*;
use crate::catalog::action_factory::{ActionIdentity, FieldIdentity, present};
use lensweft_catalog::{Field, FieldType, Role as FieldRole};
use lensweft_editor::{Input, TextField};
use lensweft_runtime::portable_text::MAX_TEXT_BYTES;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Issue {
    EmptyFind,
    LiteralTooLarge { bytes: usize },
}

#[derive(Clone)]
pub(super) struct Target {
    node: Id,
    entry: &'static Entry,
    field: &'static Field,
    issue: Issue,
}

impl Target {
    fn same(&self, other: &Self) -> bool {
        self.node == other.node
            && std::ptr::eq(self.entry, other.entry)
            && std::ptr::eq(self.field, other.field)
            && self.issue == other.issue
    }
}

pub(super) struct Finding {
    targets: Vec<Target>,
    selected: usize,
    more: bool,
    previous: FocusHandle,
    next: FocusHandle,
    pub(super) focus: FocusHandle,
}

impl Finding {
    pub(super) fn new(draft: &Draft, cx: &mut Context<Studio>) -> Option<Self> {
        let (targets, more) = known_checks(draft)?;
        if targets.is_empty() {
            return None;
        }
        Some(Self {
            targets,
            selected: 0,
            more,
            previous: cx.focus_handle().tab_stop(true),
            next: cx.focus_handle().tab_stop(true),
            focus: cx.focus_handle().tab_stop(true),
        })
    }

    fn target(&self) -> &Target {
        &self.targets[self.selected]
    }
}

const FIND_LIMIT: usize = 64;

fn known_checks(draft: &Draft) -> Option<(Vec<Target>, bool)> {
    let mut targets = Vec::new();
    let mut pending: Vec<_> = draft.document().body().iter().rev().collect();
    while let Some(node) = pending.pop() {
        match node {
            Node::Action {
                id,
                action: action @ Action::Catalog(catalog),
            } => {
                // The signed Runtime SetTextV1 admission uses this exact
                // existing Text-only specialization of the catalog Any rows.
                // No general Any field is admitted, and the native form must
                // prove its exact writable Text destination first.
                if (action.id(), action.version()) == (lensweft_editor::SET_VARIABLE_ID, 1) {
                    if let Some((entry, field, text)) = file_form::saved_set_text_literal_check(
                        action,
                        draft.document().variables(),
                    ) && text.len() > MAX_TEXT_BYTES
                    {
                        if targets.len() == FIND_LIMIT {
                            return Some((targets, true));
                        }
                        targets.push(Target {
                            node: id.clone(),
                            entry,
                            field,
                            issue: Issue::LiteralTooLarge { bytes: text.len() },
                        });
                    }
                    continue;
                }
                // Private Runtime V1 MemoryText::resolve admits exactly these two
                // versions. Do not turn other catalog or Draft Test defects into
                // Run preflight. Literal Source whitespace is legal in Runtime.
                let keys: &[&str] = match (action.id(), action.version()) {
                    ("text.trim", 1) => &["text"],
                    ("text.replace", 1) => &["text", "from", "to"],
                    _ => continue,
                };
                let identity = ActionIdentity {
                    id: action.id(),
                    version: action.version(),
                };
                let Ok(presentation) = present(identity) else {
                    continue;
                };
                let Some(entry) = binding_entry(action) else {
                    continue;
                };
                for &key in keys {
                    let Some(Input::Text(text)) = catalog.bindings().inputs.get(key) else {
                        continue;
                    };
                    let issue = if text.len() > MAX_TEXT_BYTES {
                        Issue::LiteralTooLarge { bytes: text.len() }
                    } else if (identity.id, key) == ("text.replace", "from")
                        && catalog.blank_fields().any(|field| field == TextField::Find)
                    {
                        Issue::EmptyFind
                    } else {
                        continue;
                    };
                    let Some(field) = presentation
                        .field(FieldIdentity {
                            action: identity,
                            role: &FieldRole::Input,
                            key,
                        })
                        .map(|row| row.descriptor)
                    else {
                        continue;
                    };
                    if field.ty != FieldType::Text
                        || !entry
                            .fields()
                            .any(|candidate| std::ptr::eq(candidate, field))
                    {
                        continue;
                    }
                    if targets.len() == FIND_LIMIT {
                        return Some((targets, true));
                    }
                    targets.push(Target {
                        node: id.clone(),
                        entry,
                        field,
                        issue,
                    });
                }
            }
            // Both authored arms: same literal Find issue can block Runtime
            // planning regardless of the branch taken. No branch was run.
            Node::IfV2 {
                then_body,
                else_body,
                ..
            }
            | Node::If {
                then_body,
                else_body,
                ..
            } => {
                pending.extend(else_body.iter().rev());
                pending.extend(then_body.iter().rev());
            }
            Node::ForEach { body, .. } => pending.extend(body.iter().rev()),
            _ => {}
        }
    }
    Some((targets, false))
}

/// A native Single form may carry this once, only after Go to field opened
/// the exact current checked binding. It never grants execution.
pub(in super::super) struct RepairOrigin {
    target: Target,
    pin: DraftPin,
    visit: FocusHandle,
}

pub(in super::super) struct RecheckNotice {
    repaired: Id,
    pin: DraftPin,
    focus: FocusHandle,
}

impl RecheckNotice {
    fn current(&self, studio: &Studio) -> bool {
        self.pin.matches(studio)
            && studio
                .document
                .editable()
                .is_some_and(|draft| draft.selected.as_ref() == Some(&self.repaired))
    }
}

impl Studio {
    pub(in super::super) fn run_recheck_origin(&self) -> Option<Id> {
        let picker = self.picker.as_ref()?;
        let origin = picker.run_repair.as_ref()?;
        (origin.pin.matches(self)
            && origin.visit == picker.cancel
            && matches!(&picker.phase, crate::studio::Phase::Bindings(form) if form.editing())
            && self.document.editable().is_some_and(|draft| {
                draft.selected.as_ref() == Some(&origin.target.node)
                    && known_checks(draft).is_some_and(|(targets, _)| {
                        targets.iter().any(|current| origin.target.same(current))
                    })
            }))
        .then(|| origin.target.node.clone())
    }

    pub(in super::super) fn offer_run_recheck(&mut self, repaired: Id, cx: &mut Context<Self>) {
        self.run_recheck = DraftPin::current(self).map(|pin| RecheckNotice {
            repaired,
            pin,
            focus: cx.focus_handle().tab_stop(true),
        });
    }

    pub(in super::super) fn prune_run_recheck(&mut self) {
        if self
            .run_recheck
            .as_ref()
            .is_some_and(|notice| !notice.current(self))
        {
            self.run_recheck = None;
        }
    }

    pub(in super::super) fn run_recheck_view(
        &self,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let receipt = self
            .run_recheck
            .as_ref()
            .filter(|notice| notice.current(self) && self.can_open_in_memory(cx))?;
        let painted = receipt.focus.clone();
        let label = self
            .locale
            .label(Msg::Source("Check Run again", "Kiểm tra lượt chạy lại"));
        let key_focus = painted.clone();
        Some(
            div()
                .id("run-authored-repair-notice")
                .flex()
                .items_center()
                .w_full()
                .h(px(super::super::draft_test::RECHECK_HEIGHT))
                .flex_none()
                .min_w_0()
                .px_3()
                .gap_2()
                .bg(rgb(theme.titlebar))
                .border_t_1()
                .border_color(rgb(theme.border))
                .child(
                    div()
                        .id("runtime-v1-recheck-status")
                        .role(Role::Status)
                        .min_w_0()
                        .truncate()
                        .child(self.locale.label(Msg::Source(
                            "Field updated. No run started.",
                            "Đã cập nhật trường. Chưa bắt đầu lượt chạy.",
                        ))),
                )
                .child(
                    button(theme, ElementId::from(&painted))
                        .debug_selector(|| "runtime-v1-check-again".into())
                        .track_focus(&receipt.focus)
                        .aria_label(label)
                        .flex_none()
                        .ml_auto()
                        .h(px(26.))
                        .px_2()
                        .child(label)
                        .on_click(
                            cx.listener(move |s, _, w, c| s.activate_run_recheck(&painted, w, c)),
                        )
                        .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, c| {
                            if !e.is_held
                                && e.keystroke.modifiers == Modifiers::default()
                                && matches!(e.keystroke.key.as_str(), "enter" | "space")
                                && key_focus.is_focused(w)
                            {
                                s.activate_run_recheck(&key_focus, w, c);
                                w.prevent_default();
                                c.stop_propagation();
                            }
                        })),
                ),
        )
    }

    fn activate_run_recheck(
        &mut self,
        painted: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if w.is_window_active()
            && painted.is_rendered(w)
            && self.can_open_in_memory(cx)
            && self
                .run_recheck
                .as_ref()
                .is_some_and(|notice| &notice.focus == painted && notice.current(self))
        {
            // Explicitly re-evaluate current authored diagnostics and show setup
            // (or the next check). No submission, no generated Run identity.
            self.open_in_memory(None, w, cx);
        }
    }

    fn go_to_run_checked_field(
        &mut self,
        painted: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.in_memory.as_ref() else {
            return;
        };
        let Some(finding) = &panel.authored_check else {
            return;
        };
        if panel.active.is_some()
            || !panel.current(self)
            || !w.is_window_active()
            || !painted.is_rendered(w)
            || &finding.focus != painted
            || self.blocked_except_in_memory(cx)
            || self.variables.is_some()
            || self.binding_lens.is_some()
            || self.test_panel.is_some()
            || self.debugger.is_some()
            || self
                .document
                .editable()
                .and_then(known_checks)
                .is_none_or(|(targets, _)| {
                    !targets.iter().any(|current| finding.target().same(current))
                })
        {
            return;
        }
        let checked_target = finding.target().clone();
        let node = finding.target().node.clone();
        let entry = finding.target().entry;
        let field = finding.target().field;
        let previous = self
            .document
            .editable()
            .and_then(|draft| draft.selected.clone());
        let panel = self.in_memory.take().expect("validated current run check");
        self.document
            .editable_mut()
            .expect("checked editable")
            .selected = Some(node);
        self.edit_fields(
            entry,
            file_form::FormMode::Single(field),
            self.focus.clone(),
            w,
            cx,
        );
        if !matches!(self.picker.as_ref().map(|picker| &picker.phase),Some(crate::studio::Phase::Bindings(form)) if form.editing())
        {
            self.close_picker(w, cx);
            if let Some(draft) = self.document.editable_mut() {
                draft.selected = previous;
            }
            w.focus(painted, cx);
            self.in_memory = Some(panel);
        } else if let Some(picker) = self.picker.as_mut() {
            picker.run_repair = Some(RepairOrigin {
                target: checked_target,
                pin: panel.pin,
                visit: picker.cancel.clone(),
            });
        }
        cx.notify();
    }

    fn browse_run_check(
        &mut self,
        painted: &FocusHandle,
        forward: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !w.is_window_active() || !painted.is_rendered(w) || self.blocked_except_in_memory(cx) {
            return;
        }
        let Some(panel) = self.in_memory.as_ref() else {
            return;
        };
        if panel.active.is_some() || !panel.current(self) {
            return;
        }
        let Some(finding) = panel.authored_check.as_ref() else {
            return;
        };
        if &finding.focus != painted {
            return;
        }
        let Some(index) = (if forward {
            finding
                .selected
                .checked_add(1)
                .filter(|i| *i < finding.targets.len())
        } else {
            finding.selected.checked_sub(1)
        }) else {
            return;
        };
        let finding = self
            .in_memory
            .as_mut()
            .unwrap()
            .authored_check
            .as_mut()
            .unwrap();
        finding.selected = index;
        // Retire all painted callbacks for the previous exact field identity.
        finding.focus = cx.focus_handle().tab_stop(true);
        finding.previous = cx.focus_handle().tab_stop(true);
        finding.next = cx.focus_handle().tab_stop(true);
        w.focus(&finding.focus, cx);
        cx.notify();
    }

    pub(super) fn run_authored_field_check(
        &self,
        panel: &Panel,
        finding: &Finding,
        cx: &Context<Self>,
    ) -> (AnyElement, Vec<FocusHandle>) {
        let theme = self.theme();
        let l = self.locale;
        let label = |en, vi| l.label(Msg::Source(en, vi));
        let focus = finding.focus.clone();
        let keyboard_focus = focus.clone();
        let back = panel.back.clone();
        let keyboard_back = back.clone();
        let click_back = back.clone();
        let previous = finding.previous.clone();
        let next = finding.next.clone();
        let has_previous = finding.selected > 0;
        let has_next = finding.selected + 1 < finding.targets.len();
        let mut controls = vec![focus.clone()];
        if has_previous {
            controls.push(previous.clone());
        }
        if has_next {
            controls.push(next.clone());
        }
        controls.push(back.clone());
        let previous_paint = focus.clone();
        let next_paint = focus.clone();
        let keyboard_previous = previous.clone();
        let keyboard_next = next.clone();
        let count = if finding.more {
            format!("{} / {}+", finding.selected + 1, FIND_LIMIT)
        } else {
            format!("{} / {}", finding.selected + 1, finding.targets.len())
        };
        let caption = format!(
            "{} · {} · {}",
            l.label(finding.target().entry.title),
            l.label(crate::catalog::binding_label(finding.target().field).unwrap_or(Msg::Required)),
            finding.target().node.as_str()
        );
        let detail = match finding.target().issue {
            Issue::EmptyFind => label(
                "The authored Find value is empty. Set a non-empty value, apply, then Check Run again.",
                "Giá trị Tìm chuỗi đã soạn đang trống. Nhập giá trị không trống, áp dụng rồi kiểm tra lại."
            ).to_owned(),
            Issue::LiteralTooLarge { bytes } => format!("{} {} / {} {}. {}",
                label("Authored value:", "Giá trị đã soạn:"), l.quantity(bytes), l.quantity(MAX_TEXT_BYTES),
                label("UTF-8 bytes", "byte UTF-8"),
                label("Reduce the value, apply, then Check Run again.", "Rút ngắn giá trị, áp dụng rồi kiểm tra lại.")
            ),
        };
        let container = div()
            .id("runtime-v1-authored-check")
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .overflow_y_scroll()
            .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
                let key = &event.keystroke;
                if event.is_held || key.modifiers != Modifiers::default() {
                    return;
                } else if key.key == "escape"
                    || (keyboard_back.is_focused(w)
                        && matches!(key.key.as_str(), "enter" | "space"))
                {
                    s.invoke_in_memory_back(&keyboard_back, false, w, c);
                } else if key.key == "right"
                    || (keyboard_next.is_focused(w)
                        && matches!(key.key.as_str(), "enter" | "space"))
                {
                    s.browse_run_check(&keyboard_focus, true, w, c);
                } else if key.key == "left"
                    || (keyboard_previous.is_focused(w)
                        && matches!(key.key.as_str(), "enter" | "space"))
                {
                    s.browse_run_check(&keyboard_focus, false, w, c);
                } else if keyboard_focus.is_focused(w)
                    && matches!(key.key.as_str(), "enter" | "space")
                {
                    s.go_to_run_checked_field(&keyboard_focus, w, c);
                } else {
                    return;
                }
                w.prevent_default();
                c.stop_propagation();
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .min_w_0()
                    .child(
                        div()
                            .id("runtime-v1-authored-check-status")
                            .role(Role::Status)
                            .text_color(rgb(theme.warning))
                            .child(label(
                                "Can’t run yet. Nothing ran.",
                                "Chưa thể chạy. Chưa có bước nào chạy.",
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                div()
                                    .id("runtime-v1-authored-check-count")
                                    .role(Role::Status)
                                    .child(format!(
                                        "{} · {count}",
                                        label(
                                            "Known authored checks",
                                            "Các kiểm tra trường đã biết"
                                        )
                                    )),
                            )
                            .when(has_previous, |row| {
                                row.child(
                                    button(theme, ElementId::from(&previous))
                                        .debug_selector(|| "runtime-v1-check-previous".into())
                                        .track_focus(&previous)
                                        .child(label("Previous", "Trước"))
                                        .on_click(cx.listener(move |s, _, w, c| {
                                            s.browse_run_check(&previous_paint, false, w, c)
                                        })),
                                )
                            })
                            .when(has_next, |row| {
                                row.child(
                                    button(theme, ElementId::from(&next))
                                        .debug_selector(|| "runtime-v1-check-next".into())
                                        .track_focus(&next)
                                        .child(label("Next", "Tiếp"))
                                        .on_click(cx.listener(move |s, _, w, c| {
                                            s.browse_run_check(&next_paint, true, w, c)
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id("runtime-v1-authored-check-field")
                            .role(Role::Label)
                            .aria_label(caption.clone())
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_normal()
                            .child(caption),
                    )
                    .child(
                        div()
                            .id("runtime-v1-authored-check-detail")
                            .role(Role::Status)
                            .aria_label(detail.clone())
                            .debug_selector(|| "runtime-v1-authored-check-detail".into())
                            .text_color(rgb(theme.muted))
                            .whitespace_normal()
                            .child(detail),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .justify_end()
                            .child(
                                button(theme, (ElementId::from(&focus), "runtime-v1-go-to-field"))
                                    .debug_selector(|| "runtime-v1-go-to-field".into())
                                    .track_focus(&focus)
                                    .child(label("Go to field", "Đi tới trường"))
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        s.go_to_run_checked_field(&focus, w, c)
                                    })),
                            )
                            .child(
                                button(theme, (ElementId::from(&back), "runtime-v1-check-back"))
                                    .debug_selector(|| "runtime-v1-check-back".into())
                                    .track_focus(&back)
                                    .child(label("Back", "Quay lại"))
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        s.invoke_in_memory_back(&click_back, false, w, c)
                                    })),
                            ),
                    ),
            );
        (container.into_any_element(), controls)
    }
}
