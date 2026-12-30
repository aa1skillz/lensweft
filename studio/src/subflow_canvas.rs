//! A pinned visit. Only the parent ever occupies Studio's document slot.
//! No child file, history or run results cross this boundary.
use super::*;
use crate::ui::parts::{Button, Density, Parts};
use lensweft_editor::{Input, Scope};

#[path = "subflow_edit.rs"]
mod edit;

pub(super) struct Visit {
    edit: Option<edit::Edit>,
    cards: std::collections::HashMap<Id, FocusHandle>,
    pin: DraftPin,
    caller: Id,
    child: Draft,
    calls: Vec<(String, Vec<String>)>,
    back: FocusHandle,
    graph: ScrollHandle,
    data: ScrollHandle,
    data_focus: FocusHandle,
}

impl Visit {
    pub(super) fn editing(&self) -> bool {
        self.edit.is_some()
    }

    pub(super) fn current(&self, studio: &Studio) -> bool {
        self.pin.matches(studio) && studio.document.editable().is_some_and(|parent| {
            parent.additional_steps.is_empty() && matches!(parent.selected_node(),
                Some(Node::Call { id, subflow, .. }) if id == &self.caller && subflow == self.child.document().id())
        })
    }
}

// Inspect mappings themselves. A fixed argument has no variable read, and
// transitive calls of a sibling are not calls of this document.
fn callers(parent: &Draft, child: &Draft, locale: Locale) -> Vec<(String, Vec<String>)> {
    let doc = parent.document();
    let target = child.document();
    let mut result = Vec::new();
    for (name, owner) in std::iter::once((parent.authored_name(), doc)).chain(
        doc.subflows()
            .iter()
            .map(|s| (s.name.as_str(), &s.document)),
    ) {
        let mut sibling = None;
        for node in subflow_steps::all(owner.body()) {
            let Node::Call {
                subflow,
                inputs,
                outputs,
                ..
            } = node
            else {
                continue;
            };
            if subflow != target.id() {
                continue;
            }
            let source = if owner.id() == doc.id() {
                parent
            } else {
                sibling.get_or_insert_with(|| {
                    Draft::new(
                        parent
                            .workflow_draft()
                            .open_subflow(owner.id())
                            .expect("listed subflow"),
                    )
                })
            };
            let step = source.localized_title(node, locale);
            let heading = format!("{name} › {step} · {}", node.id().as_str());
            let mut lines = Vec::new();
            for port in target.variables() {
                let label = format!("{} ({})", port.name, port.id.as_str());
                match port.scope {
                    Scope::Input => {
                        let Some(value) = inputs.get(&port.id) else {
                            continue;
                        };
                        let from = match value {
                            Input::Variable(id) => id.as_str(),
                            Input::TextParts(_) => {
                                locale.label(Msg::Source("Composed text", "Văn bản ghép"))
                            }
                            _ => locale.label(Msg::Source("Fixed value", "Giá trị cố định")),
                        };
                        lines.push(format!("{from} → {label}"));
                    }
                    Scope::Output => {
                        if let Some(to) = outputs.get(&port.id) {
                            lines.push(format!("{label} → {}", to.as_str()));
                        }
                    }
                    Scope::Local => {}
                }
            }
            result.push((heading, lines));
        }
    }
    result
}

impl Studio {
    pub(super) fn open_subflow_button(
        &self,
        draft: &Draft,
        node: &Node,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let pin = DraftPin::for_draft(&self.document_session, draft);
        let caller = node.id().clone();
        let title = self
            .locale
            .label(Msg::Source("Open subflow", "Mở quy trình con"));
        let button = Parts::new(self.theme(), Density::Compact)
            .action("open-subflow", Button::Secondary, title)
            .debug_selector(|| "open-subflow".into())
            .track_focus(&self.open_subflow_focus)
            // Resolve edits on activation before focus-out can advance the pinned revision.
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .child(Icon::Canvas.glyph(self.theme().accent))
            .child(title);
        in_memory_run::pressed(button, cx, move |studio, w, c| {
            if studio.blocked(c)
                || studio.is_covered()
                || !pin.matches(studio)
                || !w.is_window_active()
                || !studio.open_subflow_focus.is_rendered(w)
                || studio.reorder.is_some()
                || studio.workbench.drag.is_some()
                || c.has_active_drag()
            {
                return;
            }
            let Some(parent) = studio
                .document
                .editable()
                .filter(|d| d.additional_steps.is_empty())
            else {
                return;
            };
            if parent.selected.as_ref() != Some(&caller) {
                return;
            }
            // Commit pending edits before pinning. A later focus-out rename
            // would advance the revision and immediately retire this visit.
            studio.finish_step_name(true, w, c);
            if studio.step_name.is_some() || studio.saved_value_holds(w, c) {
                return;
            }
            let Some(parent) = studio.document.editable() else {
                return;
            };
            let Some(Node::Call { id, subflow, .. }) = parent.selected_node() else {
                return;
            };
            if id != &caller {
                return;
            }
            let Some(child) = parent.workflow_draft().open_subflow(subflow) else {
                return;
            };
            let child = Draft::new(child);
            let calls = callers(parent, &child, studio.locale);
            let back = c.focus_handle().tab_stop(true);
            w.focus(&back, c);
            studio.subflow_canvas = Some(Visit {
                pin: DraftPin::for_draft(&studio.document_session, parent),
                caller: caller.clone(),
                edit: None,
                cards: subflow_steps::all(child.document().body())
                    .into_iter()
                    .filter(|node| edit::field(&child, node).is_some())
                    .map(|node| (node.id().clone(), c.focus_handle().tab_stop(true)))
                    .collect(),
                child,
                calls,
                back,
                graph: ScrollHandle::new(),
                data: ScrollHandle::new(),
                data_focus: c.focus_handle().tab_stop(true),
            });
            c.notify();
        })
    }

    fn back_to_call(&mut self, back: &FocusHandle, w: &mut Window, c: &mut Context<Self>) {
        if self
            .subflow_canvas
            .as_ref()
            .is_some_and(|v| &v.back == back && !v.editing() && v.current(self))
        {
            self.subflow_canvas = None;
            w.focus(&self.open_subflow_focus, c);
            c.notify();
        }
    }

    pub(super) fn subflow_screen(
        &self,
        visit: &Visit,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        if let Some(edit) = &visit.edit {
            return self.child_editor(visit, edit, cx);
        }
        let parent = self.document.editable().expect("current parent");
        let child = &visit.child;
        let theme = self.theme();
        let locale = self.locale;
        let back = visit.back.clone();
        let escape = back.clone();
        let label = locale.label(Msg::Source("Back to call", "Về bước gọi"));
        let button = Parts::new(theme, Density::Compact)
            .action("back-to-call", Button::Secondary, label)
            .debug_selector(|| "back-to-call".into())
            .track_focus(&back)
            .child(label);
        let title = format!("{}  ›  {}", parent.authored_name(), child.authored_name());
        let hint = locale.label(if visit.cards.is_empty() {
            edit::READ_ONLY
        } else {
            Msg::Source("Select a step to edit", "Chọn bước để sửa")
        });
        let narrow = window_frame::screen_size(window).width < px(700.);
        let graph = visit.graph.clone();
        let data = visit.data.clone();
        let focus = visit.data_focus.clone();
        div()
            .id("subflow-visit")
            .role(Role::Dialog)
            .aria_label(format!("{title} · {hint}"))
            .key_context("Studio")
            .size_full()
            .flex()
            .flex_col()
            .font_family(adaptive::FAMILY)
            .text_size(px(metrics::BODY))
            .text_color(rgb(theme.ink))
            .bg(rgb(theme.workspace))
            .on_action(|_: &Tab, w, c| {
                w.focus_next(c);
                c.stop_propagation();
            })
            .on_action(|_: &BackTab, w, c| {
                w.focus_prev(c);
                c.stop_propagation();
            })
            .on_action(cx.listener(move |s, _: &Dismiss, w, c| s.back_to_call(&escape, w, c)))
            .on_key_down(move |e, w, c| {
                if e.keystroke.modifiers != Default::default() {
                    return;
                }
                let scroll = if focus.is_focused(w) { &data } else { &graph };
                let mut offset = scroll.offset();
                match e.keystroke.key.as_str() {
                    "left" => offset.x += px(40.),
                    "right" => offset.x -= px(40.),
                    "up" => offset.y += px(40.),
                    "down" => offset.y -= px(40.),
                    "pageup" => offset.y += scroll.bounds().size.height,
                    "pagedown" => offset.y -= scroll.bounds().size.height,
                    _ => return,
                }
                scroll.set_offset(offset);
                w.refresh();
                c.stop_propagation();
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_3()
                    .p_2()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .child(in_memory_run::pressed(button, cx, move |s, w, c| {
                        s.back_to_call(&back, w, c)
                    }))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(div().text_color(rgb(theme.muted)).child(hint)),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(narrow, |d| d.flex_col())
                    .child(
                        div()
                            .id("subflow-canvas")
                            .debug_selector(|| "subflow-canvas".into())
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_scroll()
                            .track_scroll(&visit.graph)
                            .bg(rgb(theme.canvas))
                            .child(self.child_graph(visit, theme, cx)),
                    )
                    .child(
                        self.child_data(visit, theme)
                            .when(narrow, |d| d.w_full().flex_1()),
                    ),
            )
            .into_any_element()
    }

    fn child_data(&self, visit: &Visit, theme: Theme) -> Stateful<Div> {
        let locale = self.locale;
        let child = &visit.child;
        let title = locale.label(data_page::TITLE);
        let heading = |name: String| {
            div()
                .id(SharedString::from(name.clone()))
                .role(Role::Label)
                .aria_label(name.clone())
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(metrics::TITLE))
                .child(name)
        };
        let calls = &visit.calls;
        let direct = locale.label(Msg::Source("Direct calls", "Bước gọi trực tiếp"));
        let muted = |text: String| {
            div()
                .text_size(px(metrics::BODY))
                .text_color(rgb(theme.muted))
                .child(text)
        };
        div()
            .id("subflow-data")
            .debug_selector(|| "subflow-data".into())
            .role(Role::Group)
            .track_focus(&visit.data_focus)
            .aria_label(title)
            .w(px(326.))
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&visit.data)
            .border_1()
            .border_color(rgb(theme.border))
            .focus_visible(move |d| d.border_color(rgb(theme.accent)))
            .p_3()
            .child(heading(format!(
                "{title} · {}",
                child.document().variables().len()
            )))
            .children(child.document().variables().iter().map(|v| {
                let scope = locale.label(match v.scope {
                    Scope::Input => Msg::Source("Input", "Đầu vào"),
                    Scope::Output => Msg::Source("Output", "Đầu ra"),
                    Scope::Local => Msg::Source("Local", "Cục bộ"),
                });
                let description = format!(
                    "{scope} · {} · {}",
                    data_page::type_words(v.ty, locale),
                    v.id.as_str()
                );
                div()
                    .id(SharedString::from(format!("port-{}", v.id.as_str())))
                    .role(Role::Label)
                    .aria_label(format!("{} · {description}", v.name))
                    .py_2()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .child(v.name.clone())
                    .child(muted(description))
            }))
            .child(heading(format!("{direct} · {}", calls.len())).mt_3())
            .children(calls.iter().enumerate().map(|(index, (name, lines))| {
                let empty = locale.label(Msg::Source("No mappings", "Không có ánh xạ"));
                let description = if lines.is_empty() {
                    empty.to_owned()
                } else {
                    lines.join(", ")
                };
                div()
                    .id(("direct-call", index))
                    .role(Role::Label)
                    .aria_label(format!("{name} · {description}"))
                    .py_2()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .child(div().font_weight(FontWeight::MEDIUM).child(name.clone()))
                    .when(lines.is_empty(), |d| d.child(muted(empty.into())))
                    .children(lines.iter().cloned().map(muted))
            }))
    }

    fn child_graph(&self, visit: &Visit, theme: Theme, cx: &Context<Self>) -> Div {
        let child = &visit.child;
        let orientation = child.editor().orientation();
        let graph = Graph::new(child.root(), orientation);
        let paths = Self::graph_paths(&graph, orientation, 1., |_, _| theme.meaningful_edge.into());
        let items = graph.items.into_iter().filter_map(|item| {
            let (x, y) = item.origin;
            let (w, h) = item.size;
            let face = match item.kind {
                Kind::Start | Kind::End => {
                    let start = matches!(item.kind, Kind::Start);
                    let label =
                        self.locale
                            .label(if start { Msg::FlowStart } else { Msg::FlowEnd });
                    Self::flowchart_terminal(start, label.into(), 1., theme)
                }
                Kind::Node(node, _) => {
                    let name = child.localized_title(node, self.locale).to_owned();
                    let card = self.child_card(visit, node, &name, cx);
                    card.size_full()
                        .border_1()
                        .flex()
                        .flex_col()
                        .justify_center()
                        .px_3()
                        .child(div().truncate().font_weight(FontWeight::MEDIUM).child(name))
                        .child(
                            div()
                                .truncate()
                                .text_color(rgb(theme.muted))
                                .text_size(px(metrics::CAPTION))
                                .child(format!(
                                    "{} · {}",
                                    node.id().as_str(),
                                    self.locale.label(edit::card_label(visit, node))
                                )),
                        )
                        .into_any_element()
                }
                Kind::Branch(label) => flowchart_paint::branch_caption(
                    orientation,
                    label == Msg::FlowThen || label == crate::model::TRY_ARM,
                    self.locale.label(label),
                    1.,
                )
                .text_color(rgb(theme.muted))
                .into_any_element(),
                Kind::Join => div()
                    .size_full()
                    .rounded_full()
                    .bg(rgb(theme.meaningful_edge))
                    .into_any_element(),
                _ => return None,
            };
            Some(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(h))
                    .child(face)
                    .into_any_element(),
            )
        });
        Self::flowchart_frame(graph.size, 1., (vec![], paths), items)
    }
}
