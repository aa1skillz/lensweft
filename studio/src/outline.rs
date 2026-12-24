//! Workflow Outline selection and keyboard navigation are editor-only.
//! The displayed order follows the active canonical AST, not a runtime trace.
use super::*;
use gpui::Modifiers;
use lensweft_editor::Id;
use std::{
    collections::{HashSet, hash_map::RandomState},
    hash::BuildHasher,
    sync::LazyLock,
};

struct BrowseOwner {
    visit: Rc<()>,
    draft: DraftPin,
    view: View,
    selection: Option<Id>,
}

struct BranchComparison {
    from: Id,
    reached: Id,
}

struct OutlinePeer {
    source: TargetNode,
    condition: Id,
    destination: Option<Id>,
    arm: Branch,
}

pub(super) struct Outline {
    pub(super) focus: FocusHandle,
    cursor: Option<Id>,
    browse_owner: Option<BrowseOwner>,
    comparison: Option<BranchComparison>,
    scope: Rc<()>,
    folded: HashSet<Id>,
    focused_path: Option<FocusedPath>,
    scroll: ScrollHandle,
}

impl Outline {
    pub(super) fn new(cx: &mut Context<Studio>) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            cursor: None,
            browse_owner: None,
            comparison: None,
            scope: Rc::new(()),
            folded: HashSet::new(),
            focused_path: None,
            scroll: ScrollHandle::new(),
        }
    }

    pub(super) fn reset(&mut self) {
        self.cursor = None;
        self.browse_owner = None;
        self.comparison = None;
        self.scope = Rc::new(());
        self.folded.clear();
        self.focused_path = None;
        self.scroll = ScrollHandle::new();
    }
}

struct FocusedPath {
    target: TargetNode,
    previous: HashSet<Id>,
    applied: HashSet<Id>,
}

#[derive(Clone)]
struct FocusPathPaint {
    target: TargetNode,
    expected: HashSet<Id>,
    next: HashSet<Id>,
    restore: bool,
}

fn path_fold_projection(draft: &Draft, selected: &Id) -> Option<HashSet<Id>> {
    let path = draft.sequence_edge(selected, false)?;
    let ancestors: HashSet<_> = path.scope.into_iter().map(|step| step.parent).collect();
    // Use the real AST rather than visible rows: every unrelated nested
    // condition is folded even if it was already occluded by another one.
    let mut rows = Vec::new();
    collect(draft.root(), 0, &HashSet::new(), &mut rows);
    Some(
        rows.into_iter()
            .filter_map(|row| match row.node() {
                Some(node) if is_container(node) && !ancestors.contains(node.id()) => {
                    Some(node.id().clone())
                }
                _ => None,
            })
            .collect(),
    )
}

enum Row<'a> {
    Heading {
        depth: usize,
        branch: Msg,
        condition: &'a Id,
        arm: Branch,
        first: Option<&'a Id>,
    },
    Node {
        depth: usize,
        scope: Msg,
        node: &'a Node,
    },
}

fn hidden_steps(node: &Node) -> usize {
    node.arms()
        .flat_map(|(_, nodes)| nodes)
        .map(|child| 1 + hidden_steps(child))
        .sum()
}

/// An If or a loop: a step that holds other steps.
fn is_container(node: &Node) -> bool {
    !matches!(node, Node::Action { .. })
}

fn collect<'a>(
    sequence: Sequence<'a>,
    depth: usize,
    folded: &HashSet<Id>,
    result: &mut Vec<Row<'a>>,
) {
    for node in sequence.nodes {
        result.push(Row::Node {
            node,
            depth,
            scope: sequence.name(),
        });
        let id = node.id();
        if !folded.contains(id) {
            for (branch, nodes) in node.arms() {
                let path = sequence.branch(id, branch, nodes);
                result.push(Row::Heading {
                    depth,
                    branch: path.name(),
                    condition: id,
                    arm: branch,
                    first: nodes.first().map(Node::id),
                });
                collect(path, depth + 1, folded, result);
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

fn outline_branch_start(sequence: Sequence<'_>, condition: &Id, arm: Branch) -> Option<Target> {
    sequence.nodes.iter().find_map(|node| {
        let id = node.id();
        if id == condition {
            let body = node.branch(arm)?;
            return Some(sequence.branch(id, arm, body).target(0));
        }
        node.arms().find_map(|(branch, nodes)| {
            outline_branch_start(sequence.branch(id, branch, nodes), condition, arm)
        })
    })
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
    #[cfg(test)]
    pub(super) fn outline_cursor_for_test(&self) -> Option<&Id> {
        self.outline_nav.cursor.as_ref()
    }

    fn set_outline_cursor(&mut self, cursor: Option<Id>) {
        let owner = cursor.as_ref().and_then(|_| {
            let draft = self.document.editable()?;
            Some(BrowseOwner {
                visit: Rc::new(()),
                draft: DraftPin::current(self)?,
                view: draft.view,
                selection: draft.selected.clone(),
            })
        });
        self.outline_nav.cursor = cursor;
        self.outline_nav.browse_owner = owner;
        self.outline_nav.comparison = None;
    }

    fn outline_browse_still_owned(&self) -> bool {
        self.outline_nav.browse_owner.as_ref().is_some_and(|owner| {
            owner.draft.matches(self)
                && self.document.editable().is_some_and(|draft| {
                    draft.view == owner.view && draft.selected == owner.selection
                })
        })
    }

    fn live_outline_cursor(&self) -> Option<&Id> {
        if self.outline_browse_still_owned() {
            self.outline_nav.cursor.as_ref()
        } else {
            None
        }
    }

    fn reconcile_outline_browse(&mut self) -> bool {
        if self.outline_browse_still_owned() {
            return false;
        }
        let selected = self.document.editable().and_then(|d| d.selected.clone());
        if self.outline_nav.focused_path.as_ref().is_some_and(|r| {
            selected.as_ref() != Some(&r.target.node)
                || self
                    .document
                    .editable()
                    .is_none_or(|d| d.document().revision() != r.target.revision)
        }) {
            self.outline_nav.focused_path = None;
        }
        if selected.is_none() && self.outline_nav.cursor.is_none() {
            return false;
        }
        if let Some(selected) = &selected {
            self.expand_outline_ancestors(selected);
        }
        self.set_outline_cursor(selected);
        true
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
        if show {
            // Reopening the same visit resumes browsing; a newer selection
            // or draft gets its own starting point. Ctrl+Home is explicit.
            self.reconcile_outline_browse();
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

    pub(super) fn reveal_outline_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.outline || !self.outline_nav.focus.is_focused(window) || self.blocked(cx) {
            return;
        }
        if self.reconcile_outline_browse()
            && let Some(owner) = &self.outline_nav.browse_owner
        {
            // Tab can return here without Choose Outline. If the new
            // selection unfolded an ancestor, wait for its new list items.
            let visit = owner.visit.clone();
            cx.on_next_frame(window, move |_, w, c| {
                c.on_next_frame(w, move |s, w, c| {
                    if w.is_window_active()
                        && s.outline_nav.focus.is_rendered(w)
                        && s.outline_browse_still_owned()
                        && s.outline_nav
                            .browse_owner
                            .as_ref()
                            .is_some_and(|current| Rc::ptr_eq(&current.visit, &visit))
                    {
                        s.reveal_outline_focus(w, c);
                    }
                });
            });
            cx.notify();
            return;
        }
        if let Some(draft) = self.document.editable() {
            let mut rows = vec![];
            collect(draft.root(), 0, &self.outline_nav.folded, &mut rows);
            if let Some(index) =
                current_row(&rows, self.live_outline_cursor(), draft.selected.as_ref())
            {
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
        collect(draft.root(), 0, &self.outline_nav.folded, &mut rows);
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

    fn open_outline_step_menu(
        &mut self,
        target: &TargetNode,
        anchor: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .outline_branch_owner(target, w, cx)
            .is_some_and(|draft| draft.action_target_for(&target.node).is_some())
        {
            return;
        }
        self.visit_outline(target, false, w, cx);
        self.open_node_menu(Some((&target.node, anchor)), w, cx);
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

    fn outline_apply_return_available(&self, w: &Window, cx: &App) -> bool {
        w.is_window_active()
            && !self.blocked(cx)
            && self.workbench.drag.is_none()
            && !cx.has_active_drag()
            && self.variables.is_none()
            && self.binding_lens.is_none()
            && self.test_panel.is_none()
            && self.debugger.is_none()
            && self.live_presentation.is_none()
    }

    // A successful insertion advances the document, so the original
    // Outline browse cursor no longer describes the user's new action.
    // Prove the exact before/after empty arm before making a fresh visit.
    pub(super) fn outline_return_after_empty_arm_apply(
        &mut self,
        target: &Target,
        caller: Option<&FocusHandle>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let slot = &target.slot;
        if caller != Some(&self.outline_nav.focus)
            || slot.scope.is_empty()
            || slot.left.is_some()
            || slot.right.is_some()
            || !self.outline
            || !self.outline_nav.focus.is_rendered(w)
            || !self.show_panel(Panel::Actions, w)
            || !self.outline_apply_return_available(w, cx)
        {
            return false;
        }
        let Some(owner) = &self.outline_nav.browse_owner else {
            return false;
        };
        let Some(draft) = self.document.editable() else {
            return false;
        };
        if !Rc::ptr_eq(&owner.draft.session, &self.document_session)
            || owner.draft.revision != slot.revision
            || owner.draft.orientation != draft.editor().orientation()
            || owner.view != draft.view
            || draft.document().id() != &slot.workflow
            || slot.revision.checked_add(1) != Some(draft.document().revision())
            || draft.selected == owner.selection
        {
            return false;
        }
        let Some(Node::Action { id, .. }) = draft.selected_node() else {
            return false;
        };
        let (Some(first), Some(last)) = (
            draft.sequence_edge(id, false),
            draft.sequence_edge(id, true),
        ) else {
            return false;
        };
        if first.scope != slot.scope
            || last.scope != slot.scope
            || first.right.as_ref() != Some(id)
            || last.left.as_ref() != Some(id)
        {
            return false;
        }
        let Some(pin) = DraftPin::current(self) else {
            return false;
        };
        let id = id.clone();
        let scope = self.outline_nav.scope.clone();
        self.expand_outline_ancestors(&id);
        self.set_outline_cursor(Some(id.clone()));
        w.focus(&self.outline_nav.focus, cx);
        let visit = self
            .outline_nav
            .browse_owner
            .as_ref()
            .map(|owner| owner.visit.clone());
        // The next measured list includes the new row. A newer focus,
        // cursor, draft or panel visit must not get scrolled by this Apply.
        cx.on_next_frame(w, move |_, w, cx| {
            cx.on_next_frame(w, move |s, w, cx| {
                if pin.matches(s)
                    && Rc::ptr_eq(&s.outline_nav.scope, &scope)
                    && s.outline_nav.cursor.as_ref() == Some(&id)
                    && s.outline_nav.browse_owner.as_ref().is_some_and(|current| {
                        visit
                            .as_ref()
                            .is_some_and(|visit| Rc::ptr_eq(visit, &current.visit))
                    })
                    && s.outline_browse_still_owned()
                    && s.outline_nav.focus.is_focused(w)
                    && s.outline_nav.focus.is_rendered(w)
                    && s.outline
                    && s.show_panel(Panel::Actions, w)
                    && s.outline_apply_return_available(w, cx)
                {
                    s.reveal_outline_focus(w, cx);
                }
            });
        });
        cx.notify();
        true
    }

    fn outline_selection_target(&self, draft: &Draft) -> Option<TargetNode> {
        Some(TargetNode {
            session: self.outline_nav.scope.clone(),
            workflow: draft.document().id().clone(),
            revision: draft.document().revision(),
            node: draft.selected_node()?.id().clone(),
        })
    }

    fn focus_path_paint(&self, draft: &Draft) -> Option<FocusPathPaint> {
        let target = self.outline_selection_target(draft)?;
        let expected = self.outline_nav.folded.clone();
        if let Some(r) = self.outline_nav.focused_path.as_ref().filter(|r| {
            Rc::ptr_eq(&r.target.session, &target.session)
                && r.target.workflow == target.workflow
                && r.target.revision == target.revision
                && r.target.node == target.node
                && r.applied == expected
        }) {
            return Some(FocusPathPaint {
                target,
                expected,
                next: r.previous.clone(),
                restore: true,
            });
        }
        let next = path_fold_projection(draft, &target.node)?;
        (next.len() >= 2 && next != expected).then_some(FocusPathPaint {
            target,
            expected,
            next,
            restore: false,
        })
    }

    fn apply_focus_path(&mut self, paint: &FocusPathPaint, w: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx)
            || !w.is_window_active()
            || !self.outline
            || !self.show_panel(Panel::Actions, w)
            || self.outline_nav.folded != paint.expected
        {
            return;
        }
        let Some(current) = self
            .document
            .editable()
            .and_then(|d| self.focus_path_paint(d))
        else {
            return;
        };
        if !Rc::ptr_eq(&current.target.session, &paint.target.session)
            || current.target.workflow != paint.target.workflow
            || current.target.revision != paint.target.revision
            || current.target.node != paint.target.node
            || current.next != paint.next
            || current.restore != paint.restore
        {
            return;
        }
        if paint.restore {
            self.outline_nav.focused_path = None;
        } else {
            // Reopen only the selected ancestor path before remembering the
            // previous unrelated folds; Restore never hides the selected row.
            self.expand_outline_ancestors(&paint.target.node);
            self.outline_nav.focused_path =
                (self.outline_nav.folded != paint.next).then(|| FocusedPath {
                    target: paint.target.clone(),
                    previous: self.outline_nav.folded.clone(),
                    applied: paint.next.clone(),
                });
        }
        self.outline_nav.folded = paint.next.clone();
        if self.show_outline_selection(&paint.target, w, cx)
            && let Some(owner) = &self.outline_nav.browse_owner
        {
            let visit = owner.visit.clone();
            cx.on_next_frame(w, move |_, w, c| {
                c.on_next_frame(w, move |s, w, c| {
                    if w.is_window_active()
                        && s.outline_nav.focus.is_focused(w)
                        && s.outline_nav.focus.is_rendered(w)
                        && s.outline_browse_still_owned()
                        && s.outline_nav
                            .browse_owner
                            .as_ref()
                            .is_some_and(|current| Rc::ptr_eq(&current.visit, &visit))
                    {
                        s.reveal_outline_focus(w, c);
                    }
                });
            });
        }
        cx.notify();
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
        self.expand_outline_ancestors(&target.node);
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

    fn outline_peer(&self) -> Option<OutlinePeer> {
        let source = self.outline_branch_child_target()?;
        let draft = self.document.editable()?;
        let mut scope = draft.sequence_edge(&source.node, false)?.scope;
        let controlling = scope.last_mut()?;
        controlling.branch = match controlling.branch {
            Branch::Body => return None,
            Branch::Then => Branch::Else,
            Branch::Else => Branch::Then,
        };
        let arm = controlling.branch;
        let condition = controlling.parent.clone();
        // A round trip must return to the exact child, rather than the
        // first step or a different step with the same display label.
        let exact_return = self.outline_nav.comparison.as_ref().filter(|visit| {
            visit.reached == source.node
                && draft
                    .sequence_edge(&visit.from, false)
                    .is_some_and(|slot| slot.scope == scope)
        });
        let destination = if let Some(visit) = exact_return {
            Some(visit.from.clone())
        } else {
            outline_branch_start(draft.root(), &condition, arm)?
                .slot
                .right
        };
        Some(OutlinePeer {
            source,
            condition,
            destination,
            arm,
        })
    }

    fn browse_outline_peer(
        &mut self,
        intent: &OutlinePeer,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(draft) = self.outline_branch_owner(&intent.source, w, cx) else {
            return false;
        };
        let Some(current) = self.outline_peer().filter(|peer| {
            peer.source.node == intent.source.node
                && peer.condition == intent.condition
                && peer.destination == intent.destination
                && peer.arm == intent.arm
        }) else {
            return false;
        };
        let Some(destination) = current.destination else {
            let target = outline_branch_start(draft.root(), &current.condition, current.arm);
            let Some(slot) =
                target.filter(|slot| slot.slot.left.is_none() && slot.slot.right.is_none())
            else {
                return false;
            };
            // Add uses the existing exact branch gap. Opening or cancelling
            // the Picker must not select the If or move the Outline cursor.
            let caller = self.outline_nav.focus.clone();
            w.focus(&caller, cx);
            self.insert_at(slot, Some(caller), w, cx);
            return true;
        };
        self.expand_outline_ancestors(&destination);
        self.set_outline_cursor(Some(destination.clone()));
        self.outline_nav.comparison = Some(BranchComparison {
            from: current.source.node,
            reached: destination,
        });
        w.focus(&self.outline_nav.focus, cx);
        self.reveal_outline_focus(w, cx);
        true
    }

    fn outline_branch_owner(&self, target: &TargetNode, w: &Window, cx: &App) -> Option<&Draft> {
        if self.blocked(cx)
            || !w.is_window_active()
            || !self.outline
            || !self.outline_nav.focus.is_rendered(w)
            || !self.show_panel(Panel::Actions, w)
            || !Rc::ptr_eq(&target.session, &self.outline_nav.scope)
            || self.workbench.drag.is_some()
            || cx.has_active_drag()
            || self.variables.is_some()
            || self.binding_lens.is_some()
            || self.test_panel.is_some()
            || self.debugger.is_some()
            || self.live_presentation.is_some()
        {
            return None;
        }
        self.document.editable().filter(|draft| {
            draft.document().id() == &target.workflow
                && draft.document().revision() == target.revision
        })
    }

    fn expand_outline_ancestors(&mut self, node: &Id) {
        let Some(path) = self
            .document
            .editable()
            .and_then(|draft| draft.sequence_edge(node, false))
        else {
            return;
        };
        for step in path.scope {
            self.outline_nav.folded.remove(&step.parent);
        }
    }

    fn set_outline_fold(
        &mut self,
        target: &TargetNode,
        fold: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.outline_branch_owner(target, w, cx) else {
            return;
        };
        if self.outline_nav.folded.contains(&target.node) == fold {
            return;
        }
        let mut rows = vec![];
        collect(draft.root(), 0, &self.outline_nav.folded, &mut rows);
        if !rows.iter().any(|row| {
            row.node()
                .is_some_and(|node| node.id() == &target.node && is_container(node))
        }) {
            return;
        }

        self.outline_nav.focused_path = None;
        if fold {
            // Prune removed conditions while keeping still-existing edits folded.
            let Some(draft) = self.document.editable() else {
                return;
            };
            self.outline_nav
                .folded
                .retain(|id| draft.sequence_edge(id, false).is_some());
            self.outline_nav.folded.insert(target.node.clone());
        } else {
            self.outline_nav.folded.remove(&target.node);
        }
        self.set_outline_cursor(Some(target.node.clone()));
        w.focus(&self.outline_nav.focus, cx);
        self.reveal_outline_focus(w, cx);
    }

    fn visit_outline_branch(
        &mut self,
        target: &TargetNode,
        arm: Branch,
        first: Option<&Id>,
        keyboard: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.outline_branch_owner(target, w, cx) else {
            return;
        };
        let folded = &self.outline_nav.folded;
        if (!keyboard && folded.contains(&target.node))
            || !draft
                .sequence_edge(&target.node, false)
                .is_some_and(|path| path.scope.iter().all(|step| !folded.contains(&step.parent)))
        {
            return;
        }
        let Some(slot) = outline_branch_start(draft.root(), &target.node, arm) else {
            return;
        };
        // Validate the exact projected arm before interpreting an empty
        // heading as Add or routing a painted nonempty heading to its child.
        if slot.slot.right.as_ref() != first {
            return;
        }
        if let Some(first) = first {
            self.outline_nav.focused_path = None;
            self.outline_nav.folded.remove(&target.node);
            self.set_outline_cursor(Some(first.clone()));
            w.focus(&self.outline_nav.focus, cx);
            self.reveal_outline_focus(w, cx);
        } else {
            let caller = self.outline_nav.focus.clone();
            w.focus(&caller, cx);
            self.insert_at(slot, Some(caller), w, cx);
        }
    }

    fn outline_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx) || !self.outline_nav.focus.is_focused(w) {
            return;
        }
        if self.reconcile_outline_browse() {
            cx.notify();
        }
        let key = e.keystroke.key.as_str();
        let modifiers = e.keystroke.modifiers;
        if key == "f10"
            && modifiers.shift
            && !modifiers.control
            && !modifiers.alt
            && !modifiers.platform
        {
            if !e.is_held
                && let Some(draft) = self.document.editable()
                && let Some(node) = self.live_outline_cursor().or(draft.selected.as_ref())
            {
                let target = TargetNode {
                    session: self.outline_nav.scope.clone(),
                    workflow: draft.document().id().clone(),
                    revision: draft.document().revision(),
                    node: node.clone(),
                };
                self.open_outline_step_menu(
                    &target,
                    self.outline_nav.scroll.bounds().center(),
                    w,
                    cx,
                );
            }
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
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
        if key == "down" && modifiers == Modifiers::alt() {
            if !e.is_held
                && let Some(peer) = self.outline_peer()
                && self.browse_outline_peer(&peer, w, cx)
            {
                w.prevent_default();
                cx.stop_propagation();
            }
            return;
        }
        let enter_arm = (key == "right" && modifiers == Modifiers::control())
            .then_some(Branch::Then)
            .or_else(|| {
                (key == "right"
                    && modifiers
                        == Modifiers {
                            control: true,
                            shift: true,
                            ..Default::default()
                        })
                .then_some(Branch::Else)
            });
        let peer = modifiers == Modifiers::control() && matches!(key, "up" | "down");
        if enter_arm.is_none() && !peer && modifiers != Modifiers::default() {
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
            collect(draft.root(), 0, &self.outline_nav.folded, &mut rows);
            let current = current_row(&rows, self.live_outline_cursor(), draft.selected.as_ref());
            if let Some(arm) = enter_arm {
                if !e.is_held
                    && let Some(node) = current.and_then(|index| rows[index].node())
                    // A loop has one body, entered with the same key as Then.
                    && let arm = if arm == Branch::Then && matches!(node, Node::ForEach { .. }) {
                        Branch::Body
                    } else {
                        arm
                    }
                    && let Some(body) = node.branch(arm)
                {
                    let id = node.id();
                    let target = TargetNode {
                        session: self.outline_nav.scope.clone(),
                        workflow: draft.document().id().clone(),
                        revision: draft.document().revision(),
                        node: id.clone(),
                    };
                    let first = body.first().map(|node| node.id().clone());
                    self.visit_outline_branch(&target, arm, first.as_ref(), true, w, cx);
                }
                w.prevent_default();
                cx.stop_propagation();
                return;
            }
            if matches!(key, "left" | "right")
                && let Some(node) = current.and_then(|index| rows[index].node())
                && is_container(node)
            {
                let id = node.id();
                if !e.is_held {
                    let target = TargetNode {
                        session: self.outline_nav.scope.clone(),
                        workflow: draft.document().id().clone(),
                        revision: draft.document().revision(),
                        node: id.clone(),
                    };
                    self.set_outline_fold(&target, key == "left", w, cx);
                }
                w.prevent_default();
                cx.stop_propagation();
                return;
            }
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
        collect(draft.root(), 0, &self.outline_nav.folded, &mut rows);
        let cursor = current_row(&rows, self.live_outline_cursor(), draft.selected.as_ref());
        let insertion = self.live_outline_cursor().and_then(|id| {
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
                        .is_some_and(is_container)
            })
            .cloned();
        let empty = rows.is_empty();
        let mut position = 0;
        let list = rows.into_iter().enumerate().map(|(i, row)| match row {
            Row::Heading {
                depth,
                branch,
                condition,
                arm,
                first,
            } => {
                let label = locale.label(branch);
                let inset = px(14. + 12. * depth.min(8) as f32);
                let first = first.cloned();
                let empty = first.is_none();
                let (slug, element_name) = match (arm, empty) {
                    (Branch::Body, _) => ("body", "outline-loop-body"),
                    (Branch::Then, false) => ("then", "outline-enter-then"),
                    (Branch::Else, false) => ("else", "outline-enter-else"),
                    (Branch::Then, true) => ("then", "outline-add-first-then"),
                    (Branch::Else, true) => ("else", "outline-add-first-else"),
                };
                let selector = if empty {
                    format!("outline-add-first-{}-{slug}", condition.as_str())
                } else {
                    format!("outline-branch-{}-{slug}", condition.as_str())
                };
                let prefix = locale.label(if empty {
                    Msg::Source("Add first action", "Thêm hành động đầu tiên")
                } else {
                    Msg::Source("Browse branch", "Duyệt nhánh")
                });
                let text = if empty {
                    format!("{label} · {prefix}")
                } else {
                    label.to_owned()
                };
                let icon = if empty { Icon::Plus } else { Icon::Right };
                let target = TargetNode {
                    session: self.outline_nav.scope.clone(),
                    workflow: draft.document().id().clone(),
                    revision: draft.document().revision(),
                    node: condition.clone(),
                };
                button(theme, target.painted_id(element_name))
                    .debug_selector(move || selector.clone())
                    .tab_stop(false)
                    .aria_label(format!("{prefix} · {label}"))
                    .aria_keyshortcuts(match arm {
                        Branch::Body | Branch::Then => "Control+ArrowRight",
                        Branch::Else => "Control+Shift+ArrowRight",
                    })
                    .flex_none()
                    .h(px(self.row_height()))
                    .w_full()
                    .pl(inset)
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(div().min_w_0().truncate().child(text))
                    .child(
                        icon.glyph(if empty { theme.accent } else { theme.muted })
                            .size(px(12.)),
                    )
                    .capture_any_mouse_down(|event, window, _| {
                        if event.button == MouseButton::Left {
                            window.prevent_default();
                        }
                    })
                    .on_click(cx.listener(move |s, _, w, c| {
                        s.visit_outline_branch(&target, arm, first.as_ref(), false, w, c);
                    }))
                    .into_any_element()
            }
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
                let disclosure = target.clone();
                let menu_target = target.clone();
                let folded = self.outline_nav.folded.contains(node.id());
                let row = button(theme, item_id.clone())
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
                    .when(selected, |row| {
                        row.bg(rgb(theme.selection)).text_color(rgb(theme.accent))
                    })
                    .when(depth > 0, |row| {
                        row.child(div().flex_none().w(px(1.)).h_full().bg(rgb(theme.border)))
                    })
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
                    .when(Draft::supports_step_edits(node), |row| {
                        row.on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |s, e: &gpui::MouseDownEvent, w, c| {
                                c.stop_propagation();
                                s.open_outline_step_menu(&menu_target, e.position, w, c);
                            }),
                        )
                    })
                    .on_click(cx.listener(move |s, _, w, c| s.visit_outline(&target, false, w, c)));
                if !is_container(node) {
                    return row.into_any_element();
                }
                let row = row.when(folded, |row| {
                    let count = hidden_steps(node);
                    let noun = locale.label(Msg::Source(
                        if count == 1 {
                            "hidden step"
                        } else {
                            "hidden steps"
                        },
                        "bước ẩn",
                    ));
                    let detail = format!("{} {noun}", locale.quantity(count));
                    row.aria_description(detail.clone())
                        .tooltip(commands::tip(theme, &detail))
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(metrics::CAPTION))
                                .text_color(rgb(theme.muted))
                                .child(locale.quantity(count)),
                        )
                });
                let (name, action, icon) = if folded {
                    (
                        "outline-expand-branch",
                        Msg::Source("Expand branches", "Mở rộng các nhánh"),
                        Icon::Right,
                    )
                } else {
                    (
                        "outline-collapse-branch",
                        Msg::Source("Collapse branches", "Thu gọn các nhánh"),
                        Icon::Down,
                    )
                };
                let selector = format!("outline-fold-{}", node.id().as_str());
                let action = format!(
                    "{}: {}",
                    locale.label(action),
                    draft.localized_title(node, locale)
                );
                div()
                    .flex()
                    .w_full()
                    .h(px(self.row_height().max(metrics::BUTTON)))
                    .child(row.flex_1().min_w_0())
                    .child(
                        button(theme, disclosure.painted_id(name))
                            .debug_selector(move || selector.clone())
                            .tab_stop(false)
                            .w(px(metrics::BUTTON))
                            .h_full()
                            .justify_center()
                            .aria_label(action.clone())
                            .aria_expanded(!folded)
                            .aria_keyshortcuts(if folded { "ArrowRight" } else { "ArrowLeft" })
                            .tooltip(commands::tip(theme, &action))
                            .child(icon.glyph(theme.muted).size(px(12.)))
                            .capture_any_mouse_down(|event, window, _| {
                                if event.button == MouseButton::Left {
                                    window.prevent_default();
                                }
                            })
                            .on_click(cx.listener(move |s, _, w, c| {
                                s.set_outline_fold(&disclosure, !folded, w, c);
                            })),
                    )
                    .into_any_element()
            }
        });
        let list = div()
            .id("outline-scroll")
            .debug_selector(|| "outline-scroll".into())
            .role(Role::ListBox)
            .aria_label(locale.label(Msg::Outline))
            .aria_description(locale.label(Msg::Source(
                "Up and Down move; Left collapses and Right expands branches. Page Up and Page Down browse a page. Ctrl+Up and Ctrl+Down stay in the same branch. Alt+Up finds the enclosing If or loop. Alt+Down compares its other branch or opens Add first action if it is empty. From an If, Ctrl+Right browses Then; Ctrl+Shift+Right browses Else. From a loop, Ctrl+Right browses its body. On an empty arm this opens Add first action. Ctrl+Home finds the selected step. Enter reveals it; A inserts after it.",
                "Lên và Xuống để di chuyển; Trái thu gọn và Phải mở rộng các nhánh. Page Up và Page Down để duyệt từng trang. Ctrl+Up và Ctrl+Down di chuyển trong cùng nhánh. Alt+Lên tìm khối Nếu hoặc vòng lặp chứa bước. Alt+Xuống đối chiếu nhánh còn lại hoặc mở Thêm hành động đầu tiên nếu nhánh đó trống. Từ khối Nếu, Ctrl+Right duyệt nhánh Thì; Ctrl+Shift+Right duyệt nhánh Nếu không. Từ vòng lặp, Ctrl+Right duyệt thân vòng lặp. Với nhánh trống, phím tắt mở Thêm hành động đầu tiên. Ctrl+Home tìm bước đã chọn. Enter hiện bước; A chèn sau bước.",
            )))
            .key_context("WorkflowOutline")
            .aria_keyshortcuts("Control+Home Control+ArrowUp Control+ArrowDown Alt+ArrowUp Alt+ArrowDown Control+ArrowRight Control+Shift+ArrowRight ArrowLeft ArrowRight PageUp PageDown Shift+F10")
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
                let in_loop = self
                    .outline_branch_parent(draft, &target.node)
                    .is_some_and(|parent| draft.is_loop(&parent));
                let label = locale.label(if in_loop {
                    Msg::Source(
                        "Browse enclosing loop (Alt+Up)",
                        "Duyệt vòng lặp chứa bước này (Alt+Lên)",
                    )
                } else {
                    Msg::Source(
                        "Browse controlling If (Alt+Up)",
                        "Duyệt điều kiện If điều khiển (Alt+Lên)",
                    )
                });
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
            .when_some(self.outline_peer(), |bar, peer| {
                let empty = peer.destination.is_none();
                let (label, selector, icon) = if empty {
                    (
                        Msg::Source(
                            "Add first action in other branch",
                            "Thêm hành động đầu tiên vào nhánh còn lại",
                        ),
                        "outline-add-first-other-branch",
                        Icon::Plus,
                    )
                } else {
                    (
                        Msg::Source("Browse other branch", "Duyệt nhánh còn lại"),
                        "outline-browse-other-branch",
                        Icon::Branch,
                    )
                };
                let label = locale.label(label);
                let arm = locale.label(match peer.arm {
                    Branch::Body => Msg::Source("Loop body", "Thân vòng lặp"),
                    Branch::Then => Msg::ThenBranch,
                    Branch::Else => Msg::ElseBranch,
                });
                let description = format!("{label}: {arm}");
                let click = Rc::new(peer);
                let keyboard = click.clone();
                bar.child(
                    button(theme, click.source.painted_id(selector))
                        .debug_selector(move || selector.into())
                        .key_context("ActivateChoice WorkflowOutline")
                        .aria_label(description.clone())
                        .aria_keyshortcuts("Alt+ArrowDown")
                        .tooltip(commands::tip(theme, &description))
                        .flex_none()
                        .px_1()
                        .child(icon.glyph(if empty { theme.accent } else { theme.muted }))
                        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                            s.browse_outline_peer(&keyboard, w, c);
                        }))
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.browse_outline_peer(&click, w, c);
                        })),
                )
            })
            .when_some(reveal_condition, |bar, (target, title, scope)| {
                let label = locale.label(if draft.is_loop(&target.node) {
                    Msg::Source(
                        "Reveal browsed loop in Designer",
                        "Hiện vòng lặp đang duyệt trong Trình thiết kế",
                    )
                } else {
                    Msg::Source(
                        "Reveal browsed condition in Designer",
                        "Hiện điều kiện đang duyệt trong Trình thiết kế",
                    )
                });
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
            .when_some(self.focus_path_paint(draft), |panel, paint| {
                let label = locale.label(if paint.restore {
                    Msg::Source(
                        "Restore previous branch folds",
                        "Khôi phục nhánh đã thu gọn",
                    )
                } else {
                    Msg::Source(
                        "Focus selected branch path",
                        "Tập trung đường dẫn nhánh đã chọn",
                    )
                });
                let selector = if paint.restore {
                    "outline-restore-path"
                } else {
                    "outline-focus-path"
                };
                let key = paint.clone();
                panel.child(
                    div().px_3().pb_1().child(
                        button(theme, paint.target.painted_id(selector))
                            .debug_selector(move || selector.into())
                            .key_context("ActivateChoice WorkflowOutline")
                            .aria_label(label)
                            .tooltip(commands::tip(theme, label))
                            .w_full()
                            .px_2()
                            .min_w_0()
                            .child(Icon::Branch.glyph(theme.muted))
                            .child(div().min_w_0().truncate().child(label))
                            .capture_any_mouse_down(|event, w, _| {
                                if event.button == MouseButton::Left {
                                    w.prevent_default();
                                }
                            })
                            .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                                s.apply_focus_path(&key, w, c)
                            }))
                            .on_click(
                                cx.listener(move |s, _, w, c| s.apply_focus_path(&paint, w, c)),
                            ),
                    ),
                )
            })
            .child(list)
    }
}

#[cfg(test)]
#[path = "outline_test.rs"]
mod tests;
