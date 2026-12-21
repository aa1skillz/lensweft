//! Workflow Outline selection and keyboard navigation are editor-only.
//! The displayed order follows the active canonical AST, not a runtime trace.
use super::*;
use gpui::Modifiers;
use lensweft_editor::Id;
use std::{collections::hash_map::RandomState, hash::BuildHasher, sync::LazyLock};

struct BrowseOwner {
    draft: DraftPin,
    view: View,
    selection: Option<Id>,
}

pub(super) struct Outline {
    pub(super) focus: FocusHandle,
    cursor: Option<Id>,
    browse_owner: Option<BrowseOwner>,
    scope: Rc<()>,
    scroll: ScrollHandle,
}

impl Outline {
    pub(super) fn new(cx: &mut Context<Studio>) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            cursor: None,
            browse_owner: None,
            scope: Rc::new(()),
            scroll: ScrollHandle::new(),
        }
    }

    pub(super) fn reset(&mut self) {
        self.cursor = None;
        self.browse_owner = None;
        self.scope = Rc::new(());
        self.scroll = ScrollHandle::new();
    }
}

enum Row<'a> {
    Heading {
        depth: usize,
        branch: Msg,
    },
    Node {
        depth: usize,
        scope: Msg,
        node: &'a Node,
    },
}

fn collect<'a>(sequence: Sequence<'a>, depth: usize, result: &mut Vec<Row<'a>>) {
    for node in sequence.nodes {
        result.push(Row::Node {
            node,
            depth,
            scope: sequence.name(),
        });
        if let Node::If {
            id,
            then_body,
            else_body,
            ..
        } = node
        {
            for (branch, nodes) in [(Branch::Then, then_body), (Branch::Else, else_body)] {
                let path = sequence.branch(id, branch, nodes);
                result.push(Row::Heading {
                    depth,
                    branch: path.name(),
                });
                collect(path, depth + 1, result);
            }
        }
    }
}

impl Row<'_> {
    fn node(&self) -> Option<&Node> {
        match self {
            Self::Heading { .. } => None,
            Self::Node { node, .. } => Some(node),
        }
    }
}

fn current_row(rows: &[Row<'_>], cursor: Option<&Id>, selected: Option<&Id>) -> Option<usize> {
    let find = |id| {
        rows.iter()
            .position(|row| row.node().map(Node::id) == Some(id))
    };
    cursor
        .and_then(find)
        .or_else(|| selected.and_then(find))
        .or_else(|| rows.iter().position(|row| row.node().is_some()))
}

#[derive(Clone)]
struct TargetNode {
    session: Rc<()>,
    workflow: Id,
    revision: u64,
    node: Id,
}

impl TargetNode {
    fn painted_selection_id(&self) -> ElementId {
        self.painted_id("outline-show-selected")
    }

    fn painted_id(&self, control: &'static str) -> ElementId {
        // A held click painted for the old selection must not acquire a
        // new target simply because the same action is still visible.
        static IDS: LazyLock<RandomState> = LazyLock::new(RandomState::new);
        ElementId::NamedInteger(
            control.into(),
            IDS.hash_one((
                Rc::as_ptr(&self.session),
                &self.workflow,
                self.revision,
                &self.node,
            )),
        )
    }
}

impl Studio {
    fn set_outline_cursor(&mut self, cursor: Option<Id>) {
        let owner = cursor.as_ref().and_then(|_| {
            let draft = self.document.editable()?;
            Some(BrowseOwner {
                draft: DraftPin::current(self)?,
                view: draft.view,
                selection: draft.selected.clone(),
            })
        });
        self.outline_nav.cursor = cursor;
        self.outline_nav.browse_owner = owner;
    }

    fn outline_browse_still_owned(&self) -> bool {
        self.outline_nav.browse_owner.as_ref().is_some_and(|owner| {
            owner.draft.matches(self)
                && self.document.editable().is_some_and(|draft| {
                    draft.view == owner.view && draft.selected == owner.selection
                })
        })
    }

    pub(super) fn choose_outline(&mut self, show: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx)
            || self.document.editable().is_none()
            || self.variables.is_some()
            || self.binding_lens.is_some()
            || self.test_panel.is_some()
        {
            return;
        }
        self.outline = show;
        if show && !self.outline_browse_still_owned() {
            // Reopening the same visit resumes browsing; a newer selection
            // or draft gets its own starting point. Ctrl+Home is explicit.
            let selected = self.document.editable().and_then(|d| d.selected.clone());
            self.set_outline_cursor(selected);
        }
        if !self.show_panel(Panel::Actions, w) {
            self.toggle_panel(Panel::Actions, w, cx);
        }
        if self.show_panel(Panel::Actions, w) {
            if show {
                w.focus(&self.outline_nav.focus, cx);
                self.reveal_outline_focus(w, cx);
            } else {
                w.focus(&self.library_search.focus_handle(cx), cx);
            }
        }
        cx.notify();
    }

    pub(super) fn dismiss_focused_docked_outline(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Root Dismiss reaches this only after incumbent modal, drag and
        // input owners. A drawer or Focus Mode still owns its own Escape.
        if !self.outline
            || self.blocked(cx)
            || !window.is_window_active()
            || self.workbench.drawer.is_some()
            || self.workbench.drag.is_some()
            || self.workbench.focus
            || cx.has_active_drag()
            || self.variables.is_some()
            || self.binding_lens.is_some()
            || self.test_panel.is_some()
            || self.debugger.is_some()
            || self.live_presentation.is_some()
            || self.document.editable().is_none()
            || !self.outline_nav.focus.is_focused(window)
            || !self.outline_nav.focus.is_rendered(window)
            || !self.show_panel(Panel::Actions, window)
        {
            return false;
        }

        // The live list, not an old focus id or panel preference, owns the
        // gesture. A missing/zero viewport must fall through to root.
        let aperture = self.outline_nav.scroll.bounds();
        let window_bounds = Bounds::new(Point::default(), window.viewport_size());
        if aperture.is_empty()
            || [
                aperture.left(),
                aperture.top(),
                aperture.right(),
                aperture.bottom(),
            ]
            .into_iter()
            .any(|bound| !f32::from(bound).is_finite())
            || !window_bounds.contains(&aperture.center())
        {
            return false;
        }
        self.choose_outline(false, window, cx);
        true
    }

    pub(super) fn reveal_outline_focus(&self, window: &Window, cx: &mut Context<Self>) {
        if !self.outline || !self.outline_nav.focus.is_focused(window) {
            return;
        }
        if let Some(draft) = self.document.editable() {
            let mut rows = vec![];
            collect(draft.root(), 0, &mut rows);
            if let Some(index) = current_row(
                &rows,
                self.outline_nav.cursor.as_ref(),
                draft.selected.as_ref(),
            ) {
                self.outline_nav.scroll.scroll_to_item(index);
                cx.notify();
            }
        }
    }

    fn visit_outline(
        &mut self,
        target: &TargetNode,
        insert: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx)
            || !self.outline
            || !self.show_panel(Panel::Actions, w)
            || !Rc::ptr_eq(&target.session, &self.outline_nav.scope)
        {
            return;
        }
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        if draft.document().id() != &target.workflow
            || draft.document().revision() != target.revision
        {
            return;
        }
        let mut rows = vec![];
        collect(draft.root(), 0, &mut rows);
        if !rows
            .iter()
            .any(|r| r.node().is_some_and(|node| node.id() == &target.node))
        {
            return;
        }
        draft.selected = Some(target.node.clone());
        self.retire_branch_caller();
        self.set_outline_cursor(Some(target.node.clone()));
        // The compact drawer is transient. Don't close or change a dock
        // preference when a user selects a real step from a wider layout.
        if self.workbench.drawer == Some(Side::Left) {
            self.workbench.drawer = None;
        }
        if insert {
            self.focus_selection(w, cx);
            self.insert_after(w, cx);
        } else {
            // This route owns its reveal, so don't also enqueue the
            // generic selection reveal on the pre-transition geometry.
            let focus = self
                .canvas_controls
                .borrow()
                .get(&format!("node-{}", target.node.as_str()))
                .map(|control| control.focus.clone());
            w.focus(focus.as_ref().unwrap_or(&self.focus), cx);
            self.reveal_outline_node(target, w, cx);
            // Reflow may remount the canvas, but a later pan or zoom owns
            // the viewport. The delayed reveal must not take it back.
            let pose = (self.camera, self.scroll.offset());
            let target = target.clone();
            cx.on_next_frame(w, move |_, w, c| {
                c.on_next_frame(w, move |s, w, c| {
                    if (s.camera, s.scroll.offset()) == pose {
                        s.reveal_outline_node(&target, w, c);
                    }
                });
            });
        }
        cx.notify();
    }

    fn insert_after_outline_cursor(
        &mut self,
        target: &TargetNode,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !w.is_window_active()
            || !self.outline_browse_still_owned()
            || self.outline_nav.cursor.as_ref() != Some(&target.node)
        {
            return;
        }
        self.visit_outline(target, true, w, cx);
    }

    fn reveal_browsed_outline_condition(
        &mut self,
        target: &TargetNode,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !w.is_window_active()
            || !self.outline_browse_still_owned()
            || self.outline_nav.cursor.as_ref() != Some(&target.node)
            || self
                .document
                .editable()
                .is_none_or(|draft| draft.selected.as_ref() == Some(&target.node))
        {
            return;
        }
        self.visit_outline(target, false, w, cx);
    }

    fn reveal_outline_node(&self, target: &TargetNode, w: &mut Window, cx: &App) {
        if self.blocked(cx) || !Rc::ptr_eq(&target.session, &self.outline_nav.scope) {
            return;
        }
        if !self.document.editable().is_some_and(|draft| {
            draft.document().id() == &target.workflow
                && draft.document().revision() == target.revision
                && draft.selected.as_ref() == Some(&target.node)
        }) {
            return;
        }
        if let Some(control) = self
            .canvas_controls
            .borrow()
            .get(&format!("node-{}", target.node.as_str()))
            .filter(|control| control.drawn && control.focus.is_focused(w))
        {
            self.reveal(control.bounds.get(), w);
        }
    }

    fn outline_selection_target(&self, draft: &Draft) -> Option<TargetNode> {
        Some(TargetNode {
            session: self.outline_nav.scope.clone(),
            workflow: draft.document().id().clone(),
            revision: draft.document().revision(),
            node: draft.selected_node()?.id().clone(),
        })
    }

    fn show_outline_selection(
        &mut self,
        target: &TargetNode,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.blocked(cx)
            || !w.is_window_active()
            || !self.outline
            || !self.show_panel(Panel::Actions, w)
            || !Rc::ptr_eq(&target.session, &self.outline_nav.scope)
            || self.document.editable().is_none_or(|draft| {
                draft.document().id() != &target.workflow
                    || draft.document().revision() != target.revision
                    || draft.selected_node().map(Node::id) != Some(&target.node)
            })
        {
            return false;
        }
        // This is Outline browsing, not Enter/Reveal in Designer. Keep the
        // mounted drawer, draft selection and Camera exactly as they are.
        self.set_outline_cursor(Some(target.node.clone()));
        w.focus(&self.outline_nav.focus, cx);
        self.reveal_outline_focus(w, cx);
        true
    }

    fn outline_branch_child_target(&self) -> Option<TargetNode> {
        if !self.outline_browse_still_owned() {
            return None;
        }
        let draft = self.document.editable()?;
        let node = self.outline_nav.cursor.as_ref()?.clone();
        self.outline_branch_parent(draft, &node)?;
        Some(TargetNode {
            session: self.outline_nav.scope.clone(),
            workflow: draft.document().id().clone(),
            revision: draft.document().revision(),
            node,
        })
    }

    fn outline_branch_parent(&self, draft: &Draft, child: &Id) -> Option<Id> {
        draft
            .sequence_edge(child, false)?
            .scope
            .last()
            .map(|step| step.parent.clone())
    }

    fn browse_outline_branch_parent(
        &mut self,
        child: &TargetNode,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.blocked(cx)
            || !w.is_window_active()
            || !self.outline
            || !self.show_panel(Panel::Actions, w)
            || !Rc::ptr_eq(&child.session, &self.outline_nav.scope)
            || !self.outline_browse_still_owned()
            || self.outline_nav.cursor.as_ref() != Some(&child.node)
        {
            return false;
        }
        let Some(parent) = self.document.editable().and_then(|draft| {
            if draft.document().id() != &child.workflow
                || draft.document().revision() != child.revision
            {
                return None;
            }
            self.outline_branch_parent(draft, &child.node)
        }) else {
            return false;
        };
        self.set_outline_cursor(Some(parent));
        w.focus(&self.outline_nav.focus, cx);
        self.reveal_outline_focus(w, cx);
        true
    }

    fn outline_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx) || !self.outline_nav.focus.is_focused(w) {
            return;
        }
        let key = e.keystroke.key.as_str();
        let modifiers = e.keystroke.modifiers;
        if key == "home" && modifiers == Modifiers::control() {
            if let Some(target) = self
                .document
                .editable()
                .and_then(|draft| self.outline_selection_target(draft))
            {
                if !e.is_held {
                    self.show_outline_selection(&target, w, cx);
                }
                w.prevent_default();
                cx.stop_propagation();
            }
            return;
        }
        if key == "up" && modifiers == Modifiers::alt() {
            if !e.is_held
                && let Some(target) = self.outline_branch_child_target()
                && self.browse_outline_branch_parent(&target, w, cx)
            {
                w.prevent_default();
                cx.stop_propagation();
            }
            return;
        }
        let peer = modifiers == Modifiers::control() && matches!(key, "up" | "down");
        if !peer && modifiers != Modifiers::default() {
            return;
        }
        if key == "escape" {
            if self.workbench.drawer == Some(Side::Left) {
                self.dismiss_layout(w, cx);
            } else {
                self.choose_outline(false, w, cx);
            }
        } else {
            let Some(draft) = self.document.editable() else {
                return;
            };
            let mut rows = vec![];
            collect(draft.root(), 0, &mut rows);
            let current = current_row(
                &rows,
                self.outline_nav.cursor.as_ref(),
                draft.selected.as_ref(),
            );
            let next = match key {
                "up" | "down" if peer => current.and_then(|i| {
                    let anchor = rows[i].node()?;
                    let id = camera::sequence_peer(draft, anchor.id(), key == "down")?;
                    rows.iter()
                        .position(|row| row.node().is_some_and(|node| node.id() == &id))
                }),
                "home" => rows.iter().position(|r| r.node().is_some()),
                "end" => rows.iter().rposition(|r| r.node().is_some()),
                "down" => {
                    current.and_then(|i| ((i + 1)..rows.len()).find(|&j| rows[j].node().is_some()))
                }
                "up" => current.and_then(|i| (0..i).rev().find(|&j| rows[j].node().is_some())),
                "pageup" | "pagedown" => current.and_then(|index| {
                    let scroll = &self.outline_nav.scroll;
                    let extent = scroll.bounds().size.height;
                    if extent <= px(0.) {
                        return None;
                    }
                    let pivot = scroll.bounds_for_item(index)?.top();
                    let forward = key == "pagedown";
                    let mut page = None;
                    // Branch headings take real space but are never cursor targets.
                    let candidates = (0..rows.len()).filter_map(|step| {
                        if forward {
                            index.checked_add(step + 1).filter(|&i| i < rows.len())
                        } else {
                            index.checked_sub(step + 1)
                        }
                    });
                    for next in candidates.filter(|&i| rows[i].node().is_some()) {
                        let Some(bounds) = scroll.bounds_for_item(next) else {
                            break;
                        };
                        let delta = if forward {
                            bounds.top() - pivot
                        } else {
                            pivot - bounds.top()
                        };
                        if delta <= px(0.) || (page.is_some() && delta > extent) {
                            break;
                        }
                        page = Some(next);
                        if delta >= extent {
                            break;
                        }
                    }
                    page
                }),
                "enter" | "space" | "a" => {
                    if !e.is_held
                        && let Some(node) = current.and_then(|i| rows[i].node())
                    {
                        let target = TargetNode {
                            session: self.outline_nav.scope.clone(),
                            workflow: draft.document().id().clone(),
                            revision: draft.document().revision(),
                            node: node.id().clone(),
                        };
                        self.visit_outline(&target, key == "a", w, cx);
                        w.prevent_default();
                        cx.stop_propagation();
                        return;
                    }
                    None
                }
                _ => return,
            };
            if let Some(i) = next {
                let cursor = rows[i].node().map(|node| node.id().clone());
                self.set_outline_cursor(cursor);
                self.outline_nav.scroll.scroll_to_item(i);
                cx.notify();
            }
        }
        w.prevent_default();
        cx.stop_propagation();
    }

    pub(super) fn workflow_outline(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = self.locale;
        let mut rows = vec![];
        collect(draft.root(), 0, &mut rows);
        let cursor = current_row(
            &rows,
            self.outline_nav.cursor.as_ref(),
            draft.selected.as_ref(),
        );
        let insertion = self
            .outline_browse_still_owned()
            .then_some(self.outline_nav.cursor.as_ref())
            .flatten()
            .and_then(|id| {
                rows.iter().find_map(|r| match r {
                    Row::Node { node, scope, .. } if node.id() == id => Some((
                        TargetNode {
                            session: self.outline_nav.scope.clone(),
                            workflow: draft.document().id().clone(),
                            revision: draft.document().revision(),
                            node: id.clone(),
                        },
                        draft.localized_title(node, locale).to_owned(),
                        locale.label(*scope),
                    )),
                    _ => None,
                })
            });
        let reveal_condition = insertion
            .as_ref()
            .filter(|(target, _, _)| {
                draft.selected.as_ref() != Some(&target.node)
                    && cursor
                        .and_then(|index| rows.get(index))
                        .and_then(Row::node)
                        .is_some_and(|node| matches!(node, Node::If { .. }))
            })
            .cloned();
        let empty = rows.is_empty();
        let mut position = 0;
        let list = rows.into_iter().enumerate().map(|(i, row)| match row {
            Row::Heading { depth, branch } => div()
                .pl(px(14. + 12. * depth.min(8) as f32))
                .flex()
                .items_center()
                .flex_none()
                .h(px(self.row_height()))
                .text_size(px(metrics::CAPTION))
                .text_color(rgb(theme.muted))
                .child(locale.label(branch))
                .into_any_element(),
            Row::Node { depth, scope, node } => {
                let label = draft.localized_title(node, locale).to_owned();
                let target = TargetNode {
                    session: self.outline_nav.scope.clone(),
                    workflow: draft.document().id().clone(),
                    revision: draft.document().revision(),
                    node: node.id().clone(),
                };
                let selected = draft.selected.as_ref() == Some(node.id());
                let item_id = format!("outline-{}", node.id().as_str());
                let pos = position;
                position += 1;
                button(theme, item_id.clone())
                    .tab_stop(false)
                    .debug_selector(move || item_id.clone())
                    .role(Role::ListBoxOption)
                    .h(px(self.row_height().max(metrics::BUTTON)))
                    .w_full()
                    .pl(px(8. + 12. * depth.min(8) as f32))
                    .aria_label(format!("{label} · {}", locale.label(scope)))
                    .aria_selected(selected)
                    .aria_position_in_set(pos)
                    .when(cursor == Some(i), |row| {
                        row.bg(rgb(theme.hover)).aria_active_descendant()
                    })
                    .when(selected, |row| row.text_color(rgb(theme.accent)))
                    .child(node_icon(node).glyph(if selected { theme.accent } else { theme.muted }))
                    .child(div().min_w_0().flex_1().truncate().child(label))
                    // The branch heading can be above the viewport when a
                    // compact keyboard browse jumps to a nested step.
                    .when(
                        self.workbench.drawer == Some(Side::Left) && depth > 0 && cursor == Some(i),
                        |row| {
                            let key = format!("outline-cursor-scope-{}", target.node.as_str());
                            row.child(
                                div()
                                    .debug_selector(move || key.clone())
                                    .flex_none()
                                    .ml_1()
                                    .text_size(px(metrics::CAPTION))
                                    .text_color(rgb(theme.muted))
                                    .child(locale.label(scope)),
                            )
                        },
                    )
                    .on_click(cx.listener(move |s, _, w, c| s.visit_outline(&target, false, w, c)))
                    .into_any_element()
            }
        });
        let list = div()
            .id("outline-scroll")
            .debug_selector(|| "outline-scroll".into())
            .role(Role::ListBox)
            .aria_label(locale.label(Msg::Outline))
            .aria_description(locale.label(Msg::Source(
                "Arrow keys move; Page Up and Page Down browse a page. Ctrl+Up and Ctrl+Down stay in the same branch. Ctrl+Home finds the selected step. Enter reveals it; A inserts after it.",
                "Dùng phím mũi tên để di chuyển, Page Up và Page Down để duyệt từng trang. Ctrl+Up và Ctrl+Down di chuyển trong cùng nhánh. Ctrl+Home tìm bước đã chọn. Enter hiện bước; A chèn sau bước.",
            )))
            .key_context("WorkflowOutline")
            .aria_keyshortcuts("Control+Home Control+ArrowUp Control+ArrowDown Alt+ArrowUp PageUp PageDown")
            .track_focus(&self.outline_nav.focus)
            .focus_visible(move |style| theme.focus_ring(style))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.outline_nav.scroll)
            .px_3()
            .capture_key_down(cx.listener(Self::outline_key))
            .when(empty, |list| {
                list.child(div().p_2().text_color(rgb(theme.muted)).child(locale.label(
                    Msg::Source(
                        "No steps yet. Press Escape to return to Actions.",
                        "Chưa có bước nào. Nhấn Escape để quay lại Hành động.",
                    ),
                )))
            })
            .children(list);
        let toolbar = div()
            .flex()
            .gap_1()
            .px_3()
            .py_1()
            .when_some(self.outline_selection_target(draft), |panel, target| {
                let label = locale.label(Msg::Source(
                    "Show selected step in Outline",
                    "Tìm bước đã chọn trong đề cương",
                ));
                let keyboard = target.clone();
                panel.child(
                    button(theme, target.painted_selection_id())
                        .debug_selector(|| "outline-show-selected".into())
                        .key_context("ActivateChoice WorkflowOutline")
                        .aria_label(label)
                        .tooltip(commands::tip(theme, label))
                        .flex_1()
                        .min_w_0()
                        .px_2()
                        .child(Icon::Canvas.glyph(theme.muted))
                        .child(div().min_w_0().truncate().child(
                            locale.label(Msg::Source("Show selected step", "Hiện bước đã chọn")),
                        ))
                        .capture_any_mouse_down(|event, window, _| {
                            if event.button == MouseButton::Left {
                                window.prevent_default();
                            }
                        })
                        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                            s.show_outline_selection(&keyboard, w, c);
                        }))
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.show_outline_selection(&target, w, c);
                        })),
                )
            })
            .when_some(self.outline_branch_child_target(), |bar, target| {
                let label = locale.label(Msg::Source(
                    "Browse controlling If (Alt+Up)",
                    "Duyệt điều kiện If điều khiển (Alt+Lên)",
                ));
                let keyboard = target.clone();
                bar.child(
                    button(theme, target.painted_id("outline-browse-parent"))
                        .debug_selector(|| "outline-browse-parent".into())
                        .key_context("ActivateChoice WorkflowOutline")
                        .aria_label(label)
                        .tooltip(commands::tip(theme, label))
                        .flex_none()
                        .px_1()
                        .child(Icon::Canvas.glyph(theme.muted))
                        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                            s.browse_outline_branch_parent(&keyboard, w, c);
                        }))
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.browse_outline_branch_parent(&target, w, c);
                        })),
                )
            })
            .when_some(reveal_condition, |bar, (target, title, scope)| {
                let label = locale.label(Msg::Source(
                    "Reveal browsed condition in Designer",
                    "Hiện điều kiện đang duyệt trong Trình thiết kế",
                ));
                let description = format!("{label}: {title} · {scope}");
                let keyboard = target.clone();
                bar.child(
                    button(theme, target.painted_id("outline-reveal-browsed-condition"))
                        .debug_selector(|| "outline-reveal-browsed-condition".into())
                        .key_context("ActivateChoice WorkflowOutline")
                        .aria_label(description.clone())
                        .tooltip(commands::tip(theme, &description))
                        .flex_none()
                        .px_1()
                        .child(Icon::Canvas.glyph(theme.accent))
                        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                            s.reveal_browsed_outline_condition(&keyboard, w, c);
                        }))
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.reveal_browsed_outline_condition(&target, w, c);
                        })),
                )
            })
            .when_some(insertion, |bar, (target, title, scope)| {
                let label = locale.label(Msg::Source("Insert after", "Chèn sau"));
                let description = format!("{label}: {title} · {scope}");
                let keyboard = target.clone();
                bar.child(
                    button(theme, target.painted_id("outline-insert-after-cursor"))
                        .debug_selector(|| "outline-insert-after-cursor".into())
                        .key_context("ActivateChoice WorkflowOutline")
                        .aria_label(description.clone())
                        .tooltip(commands::tip(theme, &description))
                        .flex_1()
                        .min_w_0()
                        .px_2()
                        .child(Icon::Plus.glyph(theme.accent))
                        .child(div().min_w_0().truncate().child(label))
                        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                            s.insert_after_outline_cursor(&keyboard, w, c);
                        }))
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.insert_after_outline_cursor(&target, w, c);
                        })),
                )
            });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(toolbar)
            .child(list)
    }
}

#[cfg(test)]
#[path = "outline_test.rs"]
mod tests;
