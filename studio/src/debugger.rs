//! Editor-side Debugger; this pane is never a run or an observer endpoint.
use super::*;
use gpui::Modifiers;
use lensweft_editor::Id;
use lensweft_runtime::live_observation::View as WaveKView;
#[path = "debugger_observation.rs"]
mod observation;
pub(super) use observation::measured_elapsed;

type ContextPath = Option<(Id, Branch)>;
const ROW_LIMIT: usize = 256;

struct Step {
    id: Id,
    title: String,
    path: ContextPath,
    action: bool,
}

struct Steps {
    visible: Vec<Step>,
    total: usize,
}

fn steps(draft: &Draft, locale: Locale) -> Steps {
    let mut visible = Vec::new();
    let mut total = 0;
    // Canonical structural preorder, never an execution order or branch trace.
    let mut pending = vec![(draft.document().body(), None)];
    while let Some((nodes, path)) = pending.pop() {
        let Some((node, rest)) = nodes.split_first() else {
            continue;
        };
        if !rest.is_empty() {
            pending.push((rest, path.clone()));
        }
        total += 1;
        if visible.len() < ROW_LIMIT {
            visible.push(Step {
                id: node.id().clone(),
                title: locale.label(draft.title_key(node)).to_owned(),
                path,
                action: matches!(node, Node::Action { .. }),
            });
        }
        if let Node::If {
            id,
            then_body,
            else_body,
            ..
        } = node
        {
            pending.push((else_body, Some((id.clone(), Branch::Else))));
            pending.push((then_body, Some((id.clone(), Branch::Then))));
        }
    }
    Steps { visible, total }
}

struct DraftPin {
    workflow: Id,
    revision: u64,
    instance: Rc<()>,
}

pub(super) struct Panel {
    draft: Option<DraftPin>,
    // Retain the previous passive Studio panel, not another host or attachment.
    from_live: Option<super::live_presentation::Panel>,
    steps: Steps,
    selected: usize,
    restore: FocusHandle,
    list: FocusHandle,
    show: FocusHandle,
    evidence: FocusHandle,
    evidence_body: FocusHandle,
    evidence_scroll: ScrollHandle,
    evidence_refresh: Option<gpui::Task<()>>,
    observing: bool,
    mark: FocusHandle,
    vars: FocusHandle,
    check: FocusHandle,
    close: FocusHandle,
    scroll: ScrollHandle,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Pick {
    Evidence,
    Show,
    Mark,
    Variables,
    Check,
    Close,
}

impl Panel {
    fn current(&self, draft: &Draft) -> bool {
        self.draft.as_ref().is_some_and(|pin| {
            Rc::ptr_eq(&pin.instance, &draft.debugger_draft)
                && draft.document().id() == &pin.workflow
                && draft.document().revision() == pin.revision
        })
    }

    fn row(&self) -> Option<&Step> {
        self.steps.visible.get(self.selected)
    }

    fn handle(&self, pick: Pick) -> &FocusHandle {
        match pick {
            Pick::Show => &self.show,
            Pick::Evidence => &self.evidence,
            Pick::Mark => &self.mark,
            Pick::Variables => &self.vars,
            Pick::Check => &self.check,
            Pick::Close => &self.close,
        }
    }

    fn choices(&self, current: bool, attached: bool) -> Vec<Pick> {
        let mut choices = vec![Pick::Close];
        if self.draft.is_some() && (attached || self.observing) {
            choices.push(Pick::Evidence);
        }
        if current && !self.observing {
            if let Some(row) = self.row() {
                choices.push(Pick::Show);
                if row.action {
                    choices.push(Pick::Mark);
                }
            }
            choices.extend([Pick::Variables, Pick::Check]);
        }
        choices
    }
}

impl Studio {
    pub(super) fn open_debugger(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let _ = self.open_debugger_panel(None, w, c);
    }

    #[cfg(test)]
    pub(super) fn has_live_operation_detail(&self, window: &Window) -> bool {
        self.debugger.as_ref().is_some_and(|panel| {
            panel.from_live.is_some() && panel.observing && panel.evidence_body.is_rendered(window)
        })
    }

    pub(super) fn open_live_operation_detail(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if !self.live_operation_detail_available() {
            return;
        }
        let Some(live) = self.live_presentation.take() else {
            return;
        };
        let live = self.open_debugger_panel(Some(live), w, c);
        if let Some(live) = live {
            // Refusals never remove the mounted Studio presentation.
            self.restore_live_operation_summary(live, w, c);
        } else {
            self.debug_pick(Pick::Evidence, w, c);
        }
    }

    fn open_debugger_panel(
        &mut self,
        from_live: Option<super::live_presentation::Panel>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> Option<super::live_presentation::Panel> {
        if self.blocked(c)
            || self.debugger.is_some()
            || self.test_panel.is_some()
            || self.variables.is_some()
            || self.binding_lens.is_some()
            || self.live_presentation.is_some()
        {
            return from_live;
        }
        let (draft, steps, selected) = if let Some(draft) = self.document.editable_mut() {
            let pin = DraftPin {
                workflow: draft.document().id().clone(),
                revision: draft.document().revision(),
                instance: draft.debugger_draft.clone(),
            };
            if draft.debugger_marks.0 != Some(pin.revision) {
                draft.debugger_marks = (Some(pin.revision), Default::default());
            }
            let steps = steps(draft, self.locale);
            let selected = draft
                .selected
                .as_ref()
                .and_then(|id| steps.visible.iter().position(|step| &step.id == id))
                .unwrap_or(0);
            (Some(pin), steps, selected)
        } else if from_live.is_some() {
            // Passive observation is independent of the current editor draft.
            (
                None,
                Steps {
                    visible: Vec::new(),
                    total: 0,
                },
                0,
            )
        } else {
            return None;
        };
        let panel = Panel {
            draft,
            from_live,
            steps,
            selected,
            restore: w
                .focused(c)
                .filter(|f| f.is_rendered(w))
                .unwrap_or_else(|| self.focus.clone()),
            list: c.focus_handle(),
            show: c.focus_handle(),
            evidence: c.focus_handle(),
            evidence_body: c.focus_handle(),
            evidence_scroll: ScrollHandle::new(),
            evidence_refresh: None,
            observing: false,
            mark: c.focus_handle(),
            vars: c.focus_handle(),
            check: c.focus_handle(),
            close: c.focus_handle(),
            scroll: ScrollHandle::new(),
        };
        self.cancel_resize();
        self.cancel_navigation();
        c.stop_active_drag(w);
        if panel.row().is_some() {
            w.focus(&panel.list, c);
            panel.scroll.scroll_to_item(selected);
        } else {
            w.focus(&panel.close, c);
        }
        self.debugger = Some(panel);
        c.notify();
        None
    }

    fn debug_pick(&mut self, pick: Pick, w: &mut Window, c: &mut Context<Self>) {
        if pick == Pick::Evidence {
            let attached = self
                .wave_k_debugger()
                .is_some_and(|(view, _)| view != WaveKView::Detached);
            if let Some(panel) = &mut self.debugger
                && (attached || panel.observing)
            {
                panel.observing = !panel.observing;
                if panel.observing {
                    w.focus(&panel.evidence_body, c);
                    let executor = c.background_executor().clone();
                    let mut before = self.wave_k_debugger().map(|(view, _)| view);
                    let refresh = c.spawn(async move |studio, cx| {
                        loop {
                            // Wake only the visible page, and redraw only a
                            // real change. K's own display cutoff remains the
                            // authority; this never advances or samples a run.
                            executor.timer(std::time::Duration::from_millis(250)).await;
                            let active = studio.update(cx, |studio, cx| {
                                if !studio.debugger.as_ref().is_some_and(|p| p.observing) {
                                    return false;
                                }
                                let current = studio.wave_k_debugger().map(|(view, _)| view);
                                if current != before {
                                    before = current;
                                    cx.notify();
                                }
                                true
                            });
                            if !matches!(active, Ok(true)) {
                                break;
                            }
                        }
                    });
                    self.debugger
                        .as_mut()
                        .expect("open debugger")
                        .evidence_refresh = Some(refresh);
                } else if self.document.editable().is_some_and(|d| panel.current(d))
                    && panel.row().is_some()
                {
                    w.focus(&panel.list, c);
                    panel.scroll.scroll_to_item(panel.selected);
                } else {
                    w.focus(&panel.close, c);
                }
                if let Some(panel) = &mut self.debugger
                    && !panel.observing
                {
                    panel.evidence_refresh = None;
                }
                c.notify();
            }
            return;
        }
        let Some(panel) = self.debugger.as_ref() else {
            return;
        };
        let mut focus = panel.restore.clone();
        if pick != Pick::Close {
            let Some(draft) = self.document.editable_mut().filter(|d| panel.current(d)) else {
                w.focus(&panel.close, c);
                c.notify();
                return;
            };
            match pick {
                Pick::Mark => {
                    let Some(row) = panel.row().filter(|s| s.action) else {
                        return;
                    };
                    if !draft.debugger_marks.1.remove(&row.id) {
                        draft.debugger_marks.1.insert(row.id.clone());
                    }
                    c.notify();
                    return;
                }
                Pick::Show => {
                    let Some(row) = panel.row() else { return };
                    draft.selected = Some(row.id.clone());
                    focus = match draft.selected_node() {
                        Some(Node::If { .. }) => self.condition_focus.clone(),
                        Some(Node::Action {
                            action: Action::Log { .. },
                            ..
                        }) => self.message_focus.clone(),
                        Some(Node::Action { action, .. })
                            if crate::catalog::binding_entry(action).is_some() =>
                        {
                            self.file_focus[0].clone()
                        }
                        _ => self.properties_trigger.clone(),
                    };
                    if !self.show_panel(super::Panel::Properties, w) {
                        self.workbench.drawer = Some(Side::Right);
                    }
                }
                _ => {}
            }
        }
        let panel = self.debugger.take().expect("open debugger");
        if pick == Pick::Close
            && let Some(live) = panel.from_live
        {
            self.restore_live_operation_summary(live, w, c);
            return;
        }
        w.focus(&focus, c);
        if pick == Pick::Variables {
            self.open_variables(w, c);
        } else if pick == Pick::Check {
            // This is the existing effect-free draft diagnostic entry only.
            self.check_draft(w, c);
        } else {
            c.on_next_frame(w, move |s, w, c| {
                if pick == Pick::Show {
                    s.reveal_binding(w, c);
                }
                if focus.is_focused(w) && !focus.is_rendered(w) {
                    w.focus(&s.focus, c);
                }
            });
        }
        c.notify();
    }

    fn debug_move(&mut self, index: usize, w: &mut Window, c: &mut Context<Self>) {
        if let Some(panel) = &mut self.debugger
            && self
                .document
                .editable()
                .is_some_and(|draft| panel.current(draft))
            && index < panel.steps.visible.len()
        {
            panel.selected = index;
            panel.scroll.scroll_to_item(index);
            w.focus(&panel.list, c);
            c.notify();
        }
    }

    fn debugger_keys(&mut self, event: &KeyDownEvent, w: &mut Window, c: &mut Context<Self>) {
        let Some(panel) = &self.debugger else { return };
        let current = self.document.editable().is_some_and(|d| panel.current(d));
        let attached = self
            .wave_k_debugger()
            .is_some_and(|(view, _)| view != WaveKView::Detached);
        let choices = panel.choices(current, attached);
        let focused = choices
            .iter()
            .position(|&pick| panel.handle(pick).is_focused(w));
        let list = !panel.observing && current && panel.row().is_some() && panel.list.is_focused(w);
        let evidence = panel.observing && panel.evidence_body.is_focused(w);
        let unmodified = event.keystroke.modifiers == Modifiers::default();
        match event.keystroke.key.as_str() {
            "escape" if unmodified => self.debug_pick(Pick::Close, w, c),
            "tab" if unmodified || event.keystroke.modifiers == Modifiers::shift() => {
                let mut handles: Vec<_> = choices.iter().map(|&pick| panel.handle(pick)).collect();
                if panel.observing {
                    handles.insert(0, &panel.evidence_body);
                } else if current && panel.row().is_some() {
                    handles.insert(0, &panel.list);
                }
                let at = handles.iter().position(|h| h.is_focused(w)).unwrap_or(0);
                let by = if unmodified { 1 } else { handles.len() - 1 };
                w.focus(handles[(at + by) % handles.len()], c);
            }
            "enter" | "space" if unmodified && !event.is_held => {
                if evidence {
                    // The read-only card has no command to activate.
                    return;
                }
                let pick = if list {
                    Pick::Show
                } else {
                    focused.map_or(Pick::Close, |i| choices[i])
                };
                self.debug_pick(pick, w, c);
            }
            "up" | "down" | "home" | "end" if unmodified && list => {
                let last = panel.steps.visible.len() - 1;
                let next = match event.keystroke.key.as_str() {
                    "up" => panel.selected.saturating_sub(1),
                    "down" => (panel.selected + 1).min(last),
                    "home" => 0,
                    _ => last,
                };
                self.debug_move(next, w, c);
            }
            "up" | "down" | "pageup" | "pagedown" | "home" | "end" if unmodified && evidence => {
                let scroll = &panel.evidence_scroll;
                let height = scroll.bounds().size.height;
                let limit = scroll.max_offset().y;
                let y = scroll.offset().y;
                let next = match event.keystroke.key.as_str() {
                    "up" => y + px(24.),
                    "down" => y - px(24.),
                    "pageup" => y + height,
                    "pagedown" => y - height,
                    "home" => px(0.),
                    _ => -limit,
                };
                scroll.set_offset(point(px(0.), next.clamp(-limit, px(0.))));
                c.notify();
            }
            "b" if unmodified && !event.is_held && list => self.debug_pick(Pick::Mark, w, c),
            _ => return,
        }
        w.prevent_default();
        c.stop_propagation();
    }

    pub(super) fn debugger_view(
        &self,
        panel: &Panel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let locale = self.locale;
        let label = |key| locale.label(key);
        let draft = self.document.editable().filter(|d| panel.current(d));
        let current = draft.is_some();
        // The host lens is sampled at paint, never copied to Panel. The draft
        // revision and run usually differ; never substitute one for the other.
        let observed = self
            .wave_k_observation
            .as_ref()
            .map(crate::wave_k_presentation::LabObservation::evidence);
        let attached = observed
            .as_ref()
            .is_some_and(|fact| fact.view != WaveKView::Detached);
        if !panel.observing
            && ((!current && !panel.close.is_focused(window))
                || (!attached && panel.evidence.is_focused(window)))
        {
            // The pinned list and action buttons disappear on invalidation.
            window.focus(&panel.close, cx);
        }
        let marked = |step: &Step| draft.is_some_and(|d| d.debugger_marks.1.contains(&step.id));
        let total = panel.steps.visible.len();
        let rows = panel.steps.visible.iter().enumerate().map(|(i, row)| {
            let context = if let Some((id, branch)) = &row.path {
                let arm = label(match branch {
                    Branch::Then => Msg::ThenBranch,
                    Branch::Else => Msg::ElseBranch,
                });
                format!("{id} · {arm}", id = id.as_str())
            } else {
                label(Msg::DraftMain).to_owned()
            };
            let title = format!("{:02} · {} · {}", i + 1, row.title, row.id.as_str());
            let is_marked = marked(row);
            let description = if is_marked {
                format!("{title} · {context} · {}", label(Msg::DebuggerMarked))
            } else {
                format!("{title} · {context}")
            };
            div()
                .id(("debugger-step", i))
                .debug_selector(move || format!("debugger-step-{i}"))
                .role(Role::ListBoxOption)
                .aria_label(description)
                .aria_selected(i == panel.selected)
                .aria_position_in_set(i)
                .when(i == panel.selected, |d| {
                    d.bg(rgb(theme.selection)).aria_active_descendant()
                })
                .flex_none()
                .p_1()
                .px_2()
                .border_b_1()
                .border_color(rgb(theme.border))
                .cursor_pointer()
                .on_click(cx.listener(move |s, _, w, c| s.debug_move(i, w, c)))
                .child(div().truncate().child(title))
                .child(
                    div()
                        .truncate()
                        .text_color(rgb(theme.muted))
                        .text_size(px(metrics::CAPTION))
                        .child(if is_marked {
                            format!("{context} · {}", label(Msg::DebuggerMarked))
                        } else {
                            context
                        }),
                )
        });
        let choices = panel.choices(current, attached).into_iter().map(|pick| {
            let (id, text) = match pick {
                Pick::Close => (
                    "debugger-close",
                    label(if panel.from_live.is_some() {
                        Msg::DebuggerReturnLive
                    } else {
                        Msg::Close
                    }),
                ),
                Pick::Evidence => (
                    "debugger-evidence",
                    label(if panel.observing {
                        Msg::DebuggerDraftSteps
                    } else {
                        Msg::DebuggerEvidenceView
                    }),
                ),
                Pick::Show => ("debugger-show-step", label(Msg::DebuggerShow)),
                Pick::Mark => (
                    "debugger-mark",
                    if panel.row().is_some_and(marked) {
                        label(Msg::DebuggerClear)
                    } else {
                        label(Msg::DebuggerSet)
                    },
                ),
                Pick::Variables => ("debugger-variables", label(Msg::DebuggerVariables)),
                Pick::Check => ("debugger-check", label(Msg::TestDraft)),
            };
            button(theme, id)
                .debug_selector(move || id.into())
                .track_focus(panel.handle(pick))
                .aria_label(text)
                .when(pick == Pick::Mark, |d| d.aria_keyshortcuts("B"))
                .px_2()
                .py_1()
                .h_auto()
                .min_h(px(metrics::BUTTON))
                .max_w_full()
                .child(div().min_w_0().child(text))
                .on_click(cx.listener(move |s, _, w, c| s.debug_pick(pick, w, c)))
        });
        let dialog = div()
            .id("debugger-review")
            .debug_selector(|| "debugger-review".into())
            .role(Role::Dialog)
            .aria_label(label(Msg::DebuggerReview))
            .flex()
            .flex_col()
            .gap_1()
            .w(px(630.))
            .max_w_full()
            .max_h_full()
            .p_2()
            .bg(rgb(theme.workspace))
            .border_1()
            .border_color(rgb(theme.control_outline))
            .rounded(px(metrics::DIALOG_RADIUS))
            .on_key_down(cx.listener(Self::debugger_keys))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label(if panel.observing {
                        Msg::DebuggerSessionDetails
                    } else {
                        Msg::DebuggerReview
                    })),
            )
            .when(!panel.observing && !attached, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_color(rgb(theme.muted))
                        .text_size(px(metrics::CAPTION))
                        .child(label(Msg::DebuggerRuntimeUnavailable)),
                )
            })
            .when(panel.observing, |d| {
                d.child(
                    div()
                        .id("debugger-evidence-body")
                        .aria_label(label(Msg::DebuggerEvidenceTitle))
                        .track_focus(&panel.evidence_body)
                        .focus_visible(move |style| theme.focus_ring(style))
                        .min_h_0()
                        .max_h(px(372.))
                        .overflow_y_scroll()
                        .track_scroll(&panel.evidence_scroll)
                        // The stand-in lab has no trusted owner HistoryView;
                        // do not turn the current operation into a history row.
                        .child(observation::card(observed.as_ref(), None, locale, theme)),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(label(Msg::DebuggerEvidenceNoFrame)),
                )
            })
            .when(!panel.observing && current, |d| {
                let draft = draft.expect("current draft");
                let context = format!(
                    "{} · r{} · {}/{} · {}: {}",
                    label(Msg::DebuggerDraftSteps),
                    draft.document().revision(),
                    total,
                    panel.steps.total,
                    label(Msg::DebuggerDeclared),
                    draft.document().variables().len()
                );
                d.child(
                    div()
                        .flex_none()
                        .text_size(px(metrics::CAPTION))
                        .child(context),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(rgb(theme.muted))
                        .text_size(px(metrics::CAPTION))
                        .child(label(Msg::DebuggerMarkScope)),
                )
                .child(
                    div()
                        .id("debugger-steps")
                        .role(Role::ListBox)
                        .aria_label(label(Msg::DebuggerDraftSteps))
                        .aria_size_of_set(total)
                        .track_focus(&panel.list)
                        .focus_visible(move |style| theme.focus_ring(style))
                        .min_h_0()
                        .overflow_y_scroll()
                        .max_h(px(328.))
                        .track_scroll(&panel.scroll)
                        .when(total == 0, |d| {
                            d.child(div().p_2().child(label(Msg::DebuggerEmpty)))
                        })
                        .children(rows),
                )
            })
            .when(!panel.observing && !current, |d| {
                d.child(
                    div()
                        .id("debugger-stale")
                        .role(Role::Alert)
                        .child(label(Msg::DebuggerStale)),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .gap_1()
                    .justify_end()
                    .children(choices),
            );
        div()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p_1()
            .bg(rgb(theme.canvas))
            .text_color(rgb(theme.ink))
            .font_family(super::adaptive::FAMILY)
            .text_size(px(metrics::BODY))
            .line_height(px(18.))
            .on_mouse_down(MouseButton::Left, |_, w, c| {
                w.prevent_default();
                c.stop_propagation();
            })
            .child(dialog)
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "debugger_test.rs"]
mod tests;
