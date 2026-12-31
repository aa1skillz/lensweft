//! A pinned visit. Only the parent ever occupies Studio's document slot.
//! No child file, history or run results cross this boundary.
use super::home::zoom::Steps;
use super::*;
use crate::ui::parts::{Button, Density, Parts};
use lensweft_editor::{Input, Scalar, Scope};
use std::sync::Arc;

#[path = "subflow_edit.rs"]
mod edit;
#[path = "subflow_frame.rs"]
mod frame;

pub(super) struct Visit {
    edit: Option<edit::Edit>,
    cards: std::collections::HashMap<Id, FocusHandle>,
    pin: DraftPin,
    caller: Id,
    child: Draft,
    calls: Vec<(Passed, Vec<Passed>)>,
    origin: Origin,
    /// Where the card was that opened it.
    card: Option<Bounds<Pixels>>,
    back: FocusHandle,
    graph: ScrollHandle,
    data: ScrollHandle,
    data_focus: FocusHandle,
}

/// What opened the subflow. The keyboard goes back to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Origin {
    Card,
    Button,
}

/// One value between a call and its subflow: as it is shown, and with the ids
/// that tell two of one name apart.
struct Passed {
    shown: String,
    exact: String,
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
fn callers(parent: &Draft, child: &Draft, locale: Locale) -> Vec<(Passed, Vec<Passed>)> {
    let doc = parent.document();
    let target = child.document();
    let mut result = Vec::new();
    let counts = file_form::name_counts(target.variables());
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
            let heading = Passed {
                // Of this workflow itself the name of the step is enough.
                shown: match owner.id() == doc.id() {
                    true => step.to_owned(),
                    false => format!("{name} › {step}"),
                },
                exact: format!("{name} › {step} · {}", node.id().as_str()),
            };
            let mut lines = Vec::new();
            let named = |id: &Id| {
                let mut known = owner.variables().iter();
                known
                    .find(|variable| variable.id == *id)
                    .map_or_else(|| id.as_str().to_owned(), |variable| variable.name.clone())
            };
            for port in target.variables() {
                let label = format!("{} ({})", port.name, port.id.as_str());
                let name = file_form::variable_label(port, &counts);
                match port.scope {
                    Scope::Input => {
                        let Some(value) = inputs.get(&port.id) else {
                            continue;
                        };
                        if let Input::Variable(id) = value {
                            lines.push(Passed {
                                shown: format!("{} → {name}", named(id)),
                                exact: format!("{} → {label}", id.as_str()),
                            });
                            continue;
                        }
                        let from = match value {
                            Input::TextParts(_) => {
                                locale.label(Msg::Source("Composed text", "Văn bản ghép"))
                            }
                            _ => locale.label(Msg::Source("Fixed value", "Giá trị cố định")),
                        };
                        lines.push(Passed {
                            shown: format!("{from} → {name}"),
                            exact: format!("{from} → {label}"),
                        });
                    }
                    Scope::Output => {
                        if let Some(to) = outputs.get(&port.id) {
                            lines.push(Passed {
                                shown: format!("{name} → {}", named(to)),
                                exact: format!("{label} → {}", to.as_str()),
                            });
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
            .action("open-subflow", Button::Primary, title)
            .debug_selector(|| "open-subflow".into())
            .track_focus(&self.open_subflow_focus)
            // Resolve edits on activation before focus-out can advance the pinned revision.
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .child(Icon::Canvas.glyph(self.theme().accent_on))
            .child(title);
        in_memory_run::pressed(button, cx, move |studio, w, c| {
            if pin.matches(studio) && studio.open_subflow_focus.is_rendered(w) && {
                studio.document.editable()
            }
            .is_some_and(|parent| parent.selected.as_ref() == Some(&caller))
            {
                studio.open_subflow(Origin::Button, w, c);
            }
        })
    }

    /// The steps of the chosen call, in the place of the canvas.
    pub(super) fn open_subflow(&mut self, origin: Origin, w: &mut Window, c: &mut Context<Self>) {
        if self.blocked(c)
            || self.is_covered()
            || !w.is_window_active()
            || self.reorder.is_some()
            || self.workbench.drag.is_some()
            || c.has_active_drag()
        {
            return;
        }
        let alone = { self.document.editable() }.is_some_and(|draft| {
            draft.additional_steps.is_empty()
                && matches!(draft.selected_node(), Some(Node::Call { .. }))
        });
        if !alone {
            return;
        }
        // Commit pending edits before pinning. A later focus-out rename
        // would advance the revision and immediately retire this visit.
        self.finish_step_name(true, w, c);
        if self.step_name.is_some() || self.saved_value_holds(w, c) {
            return;
        }
        let Some(parent) = self.document.editable() else {
            return;
        };
        let Some(Node::Call { id, subflow, .. }) = parent.selected_node() else {
            return;
        };
        let Some(child) = parent.workflow_draft().open_subflow(subflow) else {
            return;
        };
        let child = Draft::new(child);
        let calls = callers(parent, &child, self.locale);
        let caller = id.clone();
        let card = self.card_in_view(&caller);
        let steps = card.and_then(|card| self.steps_on_card(parent, &caller, card));
        let back = c.focus_handle().tab_stop(true);
        w.focus(&back, c);
        self.subflow_canvas = Some(Visit {
            pin: DraftPin::for_draft(&self.document_session, parent),
            caller,
            edit: None,
            cards: subflow_steps::all(child.document().body())
                .into_iter()
                .filter(|node| edit::field(&child, node).is_some())
                .map(|node| (node.id().clone(), c.focus_handle().tab_stop(true)))
                .collect(),
            child,
            calls,
            origin,
            card,
            back,
            graph: ScrollHandle::new(),
            data: ScrollHandle::new(),
            data_focus: c.focus_handle().tab_stop(true),
        });
        if let Some(visit) = &self.subflow_canvas {
            self.bring_failed_step(visit);
        }
        // The card grows into what it holds.
        self.zoom_from(card.map(|card| (card, steps)), c);
        c.notify();
    }

    /// Where the card of this step is, when the window shows it.
    fn card_in_view(&self, step: &Id) -> Option<Bounds<Pixels>> {
        if self.document.editable()?.view == View::Steps {
            return None;
        }
        let controls = self.canvas_controls.borrow();
        let card = { controls.get(&format!("node-{}", step.as_str())) }?
            .bounds
            .get();
        (!card.is_empty() && card.intersects(&self.scroll.bounds())).then_some(card)
    }

    /// The small picture on that card, which goes as the card grows.
    fn steps_on_card(&self, draft: &Draft, step: &Id, card: Bounds<Pixels>) -> Option<Steps> {
        let wide = match draft.editor().orientation() {
            Orientation::Vertical => 272.,
            Orientation::Horizontal => 216.,
        };
        let zoom = f32::from(card.size.width) / wide;
        if !flowchart_paint::show_detail(zoom) {
            return None;
        }
        let inside = self.inside(draft, draft.node(step)?)?;
        let letters = flowchart_paint::letters(zoom);
        let at = point(px(10. * zoom), card.size.height / 2. + px(-letters));
        Some(Steps {
            sketch: Arc::new(inside.sketch),
            went: inside.went,
            scale: subflow_card::scale(letters),
            room: f32::from(card.size.width) - 20. * zoom - 24. * letters,
            place: Bounds::new(card.origin + at, card.size),
        })
    }

    /// The canvas as it was, and the keyboard on what opened the subflow.
    pub(super) fn leave_subflow(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(visit) = self.subflow_canvas.take() else {
            return;
        };
        match visit.origin {
            Origin::Button => w.focus(&self.open_subflow_focus, c),
            Origin::Card => self.focus_step_in_view(w, c),
        }
        if let Some(card) = visit.card {
            self.zoom_back(Rc::new(Cell::new(Some(card))), c);
        }
        c.notify();
    }

    fn back_to_call(&mut self, back: &FocusHandle, w: &mut Window, c: &mut Context<Self>) {
        if self
            .subflow_canvas
            .as_ref()
            .is_some_and(|v| &v.back == back && !v.editing() && v.current(self))
        {
            self.leave_subflow(w, c);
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
        let label = locale.label(Msg::Source("Back to", "Về"));
        // The same name as above the canvas.
        let whole = self.document.title();
        let whole = whole.strip_suffix(".lwflow").unwrap_or(&whole).to_owned();
        let label = format!("{label} {whole}");
        let button = Parts::new(theme, Density::Compact)
            .action("back-to-call", Button::Quiet, label)
            .debug_selector(|| "back-to-call".into())
            .track_focus(&back)
            .max_w(px(320.))
            .child(Icon::Back.glyph(theme.muted).flex_none())
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(theme.muted))
                    .child(whole),
            );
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
            .bg(rgb(theme.canvas))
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
                    .gap(px(6.))
                    .h(px(metrics::BAR))
                    .px(px(metrics::SPACE_8))
                    .child(in_memory_run::pressed(button, cx, move |s, w, c| {
                        s.back_to_call(&back, w, c)
                    }))
                    .child(Icon::Collapsed.glyph(theme.muted).flex_none())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(child.authored_name().to_owned()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .pr(px(metrics::SPACE_8))
                            .text_color(rgb(theme.muted))
                            .child(hint),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(narrow, |d| d.flex_col())
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, (), window, _| {
                                flowchart_paint::paint_dots(bounds, [12., 12.], 1., theme, window);
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(
                        div()
                            .id("subflow-canvas")
                            .debug_selector(|| "subflow-canvas".into())
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_scroll()
                            .track_scroll(&visit.graph)
                            .child(self.child_graph(visit, theme, cx)),
                    )
                    .child(
                        self.child_data(visit, theme)
                            .when(narrow, |d| d.w_auto().flex_1()),
                    ),
            )
            .into_any_element()
    }

    fn child_data(&self, visit: &Visit, theme: Theme) -> Stateful<Div> {
        let locale = self.locale;
        let child = &visit.child;
        let title = locale.label(data_page::TITLE);
        let heading = |name: &'static str, count: usize| {
            let said = format!("{name} · {count}");
            div()
                .id(SharedString::from(said.clone()))
                .role(Role::Label)
                .aria_label(said)
                .flex()
                .gap(px(metrics::SPACE_8))
                .pb(px(metrics::SPACE_4))
                .font_weight(FontWeight::SEMIBOLD)
                .child(name)
                .child(
                    div()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(rgb(theme.muted))
                        .child(count.to_string()),
                )
        };
        let calls = &visit.calls;
        let direct = locale.label(Msg::Source("Direct calls", "Bước gọi trực tiếp"));
        let muted = |text: String| {
            div()
                .text_size(px(metrics::CAPTION))
                .text_color(rgb(theme.muted))
                .child(text)
        };
        let variables = child.document().variables();
        div()
            .id("subflow-data")
            .debug_selector(|| "subflow-data".into())
            .role(Role::Group)
            .track_focus(&visit.data_focus)
            .aria_label(title)
            .flex_none()
            .w(px(310.))
            .m(px(metrics::SPACE_8))
            .mt_0()
            .max_h_full()
            .min_h_0()
            .self_start()
            .overflow_y_scroll()
            .track_scroll(&visit.data)
            .rounded(px(metrics::CARD_RADIUS))
            .shadow(theme.floats())
            .bg(rgb(theme.workspace))
            .border_1()
            .border_color(rgb(theme.border))
            .focus_visible(move |d| d.border_color(rgb(theme.accent)))
            .p(px(metrics::SPACE_12))
            .child(heading(title, variables.len()))
            .children(variables.iter().map(|v| {
                let scope = locale.label(match v.scope {
                    Scope::Input => Msg::Source("Input", "Đầu vào"),
                    Scope::Output => Msg::Source("Output", "Đầu ra"),
                    Scope::Local => Msg::Source("Local", "Cục bộ"),
                });
                let ty = data_page::type_words(v.ty, locale);
                let exact = format!("{ty} · {}", v.id.as_str());
                div()
                    .id(SharedString::from(format!("port-{}", v.id.as_str())))
                    .role(Role::Label)
                    .aria_label(format!("{} · {scope} · {exact}", v.name))
                    .tooltip(rail::status_tip(theme, &exact))
                    .flex()
                    .items_center()
                    .gap(px(metrics::SPACE_8))
                    .h(px(28.))
                    .child(
                        { subflow_card::type_icon(v.ty).glyph(theme.muted) }
                            .size(px(14.))
                            .flex_none(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_ellipsis_middle()
                            .child(v.name.clone()),
                    )
                    .child(muted(scope.into()).flex_none())
            }))
            .child(heading(direct, calls.len()).mt(px(metrics::SPACE_12)))
            .children(calls.iter().enumerate().map(|(index, (name, lines))| {
                let empty = locale.label(Msg::Source("No mappings", "Không có ánh xạ"));
                let exact: Vec<_> = lines.iter().map(|line| line.exact.as_str()).collect();
                let description = match exact.is_empty() {
                    true => empty.to_owned(),
                    false => exact.join(", "),
                };
                div()
                    .id(("direct-call", index))
                    .role(Role::Label)
                    .aria_label(format!("{} · {description}", name.exact))
                    .pt(px(metrics::SPACE_4))
                    .child(div().truncate().child(name.shown.clone()))
                    .when(lines.is_empty(), |d| d.child(muted(empty.into())))
                    .children({ lines.iter() }.map(|line| muted(line.shown.clone())))
            }))
    }
}
