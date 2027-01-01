//! Passive Properties scope derived from the selected authored node.
use super::*;

pub(super) fn selected_scope(draft: &Draft, selected: &Id, locale: Locale) -> Option<String> {
    // The exact Editor projection exposes the Main flow. Unsupported subflows
    // open through read-only Document and never enter this editable renderer.
    let mut sequence = draft.root();
    let mut path = format!(
        "{}: {}",
        locale.label(Msg::Source("Location", "Vị trí")),
        locale.label(sequence.name())
    );
    for step in draft.sequence_edge(selected, false)?.scope {
        let owner = sequence
            .nodes
            .iter()
            .find(|node| node.id() == &step.parent)?;
        let nodes = owner.branch(step.branch)?;
        let title = draft.localized_title(owner, locale);
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let title = if title.is_empty() {
            locale.label(draft.title_key(owner))
        } else {
            &title
        };
        sequence = sequence.branch(&step.parent, step.branch, nodes);
        path.push_str(" › ");
        path.push_str(title);
        path.push_str(" · ");
        path.push_str(locale.label(sequence.name()));
    }
    Some(path)
}

pub(super) fn caption(
    draft: &Draft,
    session: &Rc<()>,
    locale: Locale,
    theme: Theme,
) -> Option<Stateful<Div>> {
    let selected = draft.selected.as_ref()?;
    // Main is where every step starts; only a nested step has a place to name.
    if draft.sequence_edge(selected, false)?.scope.is_empty() {
        return None;
    }
    let label = selected_scope(draft, selected, locale)?;
    // A repainted selection/locale/document must not retain the old hovered
    // tooltip. Its GPUI owner unmounts, including on a same-ID document reopen.
    let paint = ElementId::Name(
        format!(
            "properties-scope-{:p}-{}-{}-{}",
            Rc::as_ptr(session),
            draft.document().revision(),
            selected.as_str(),
            locale.name(),
        )
        .into(),
    );
    Some(
        div()
            .id(paint)
            .debug_selector(|| "properties-scope-caption".into())
            .role(Role::Label)
            .aria_label(label.clone())
            .w_full()
            .min_w_0()
            .flex_none()
            .px_3()
            .py_1()
            .whitespace_nowrap()
            .text_ellipsis_start()
            .overflow_hidden()
            .text_size(px(metrics::CAPTION))
            .line_height(px(16.))
            .text_color(rgb(theme.muted))
            .child(label.clone())
            .hoverable_tooltip(move |_, cx| {
                cx.new(|_| rail::RailTip::scope(label.clone(), theme))
                    .into()
            }),
    )
}

struct Selection {
    session: Rc<()>,
    revision: u64,
    node: Id,
}

impl Selection {
    fn nested(draft: &Draft, session: &Rc<()>) -> Option<Self> {
        let node = draft.selected.as_ref()?;
        (!draft.sequence_edge(node, false)?.scope.is_empty()).then(|| Self {
            session: Rc::clone(session),
            revision: draft.document().revision(),
            node: node.clone(),
        })
    }

    fn current(&self, draft: &Draft, session: &Rc<()>) -> bool {
        Rc::ptr_eq(&self.session, session)
            && self.revision == draft.document().revision()
            && draft.selected.as_ref() == Some(&self.node)
    }
}

struct Expanded {
    receipt: Rc<()>,
    selection: Selection,
    previous_offset: Point<Pixels>,
}

pub(super) struct Disclosure {
    focus: FocusHandle,
    designer_focus: FocusHandle,
    expanded: Option<Expanded>,
}

impl Disclosure {
    pub(super) fn new(cx: &mut Context<Studio>) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            designer_focus: cx.focus_handle().tab_stop(true),
            expanded: None,
        }
    }
}

impl Studio {
    pub(super) fn reconcile_properties_scope(&mut self, w: &Window, c: &App) {
        if let Some(open) = &self.scope_disclosure.expanded
            && (!self.scope_available(w, c)
                || !self
                    .document
                    .editable()
                    .is_some_and(|draft| open.selection.current(draft, &self.document_session)))
        {
            self.scope_disclosure.expanded = None;
        }
    }

    fn scope_available(&self, w: &Window, c: &App) -> bool {
        !self.blocked(c)
            && self.test_panel.is_none()
            && self.debugger.is_none()
            && self.live_presentation.is_none()
            && self.binding_lens.is_none()
            && self.variables.is_none()
            && self.show_panel(Panel::Properties, w)
    }

    fn switch_scope(
        &mut self,
        painted: &Selection,
        expand_if_closed: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> bool {
        if !w.is_window_active()
            || !self.scope_available(w, c)
            || !self.scope_disclosure.focus.is_rendered(w)
            || !self
                .document
                .editable()
                .is_some_and(|draft| painted.current(draft, &self.document_session))
        {
            return false;
        }
        let scroll = &self.binding_scroll.scroll;
        if let Some(open) = &self.scope_disclosure.expanded
            && open.selection.node == painted.node
            && Rc::ptr_eq(&open.selection.session, &painted.session)
            && open.selection.revision == painted.revision
        {
            scroll.set_offset(open.previous_offset);
            self.scope_disclosure.expanded = None;
        } else if expand_if_closed {
            let previous_offset = scroll.offset();
            scroll.set_offset(point(px(0.), px(0.)));
            self.scope_disclosure.expanded = Some(Expanded {
                receipt: Rc::new(()),
                selection: Selection {
                    session: Rc::clone(&painted.session),
                    revision: painted.revision,
                    node: painted.node.clone(),
                },
                previous_offset,
            });
        } else {
            return false;
        }
        w.focus(&self.scope_disclosure.focus, c);
        c.notify();
        true
    }

    pub(super) fn scope_header(&self, draft: &Draft, theme: Theme, cx: &Context<Self>) -> Div {
        let label = self
            .locale
            .label(Msg::Source("Full step location", "Vị trí đầy đủ của bước"));
        // A press here first saves an open field, then acts.
        let control = (!self.blocked(cx) || self.editing_inline())
            .then(|| Selection::nested(draft, &self.document_session))
            .flatten()
            .map(|painted| {
                let expand = self
                    .scope_disclosure
                    .expanded
                    .as_ref()
                    .is_some_and(|open| open.selection.current(draft, &self.document_session));
                let dismiss = Selection {
                    session: Rc::clone(&painted.session),
                    revision: painted.revision,
                    node: painted.node.clone(),
                };
                button(theme, "properties-scope-disclosure")
                    .debug_selector(|| "properties-scope-disclosure".into())
                    .track_focus(&self.scope_disclosure.focus)
                    .aria_label(label)
                    .aria_expanded(expand)
                    .flex_none()
                    .h(px(24.))
                    .w(px(24.))
                    .mr_2()
                    .child(
                        if expand { Icon::Down } else { Icon::Right }
                            .glyph(theme.ink)
                            .size(px(14.)),
                    )
                    .on_click(cx.listener(move |s, _, w, c| {
                        s.switch_scope(&painted, true, w, c);
                    }))
                    .on_action(cx.listener(move |s, _: &Dismiss, w, c| {
                        if s.scope_disclosure.focus.is_focused(w)
                            && s.switch_scope(&dismiss, false, w, c)
                        {
                            c.stop_propagation();
                        }
                    }))
            });
        div()
            .flex()
            .flex_col()
            .flex_none()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .children(
                        caption(draft, &self.document_session, self.locale, theme)
                            .map(|caption| div().flex_1().min_w_0().child(caption)),
                    )
                    .children(control),
            )
            .children(self.scope_designer_button(draft, theme, cx))
    }

    fn scope_designer_button(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let open = self.scope_disclosure.expanded.as_ref()?;
        if !open.selection.current(draft, &self.document_session) || self.blocked(cx) {
            return None;
        }
        let label = self.locale.label(Msg::Source(
            "Show step in Designer",
            "Hiện bước trong Thiết kế",
        ));
        let shown = Rc::clone(&open.receipt);
        let keyboard = Rc::clone(&shown);
        let cancel = Rc::clone(&shown);
        Some(
            button(
                theme,
                ("properties-scope-designer", Rc::as_ptr(&shown) as usize),
            )
            .debug_selector(|| "properties-scope-designer".into())
            .track_focus(&self.scope_disclosure.designer_focus)
            .key_context("ActivateChoice")
            .aria_label(label)
            .mx_3()
            .px_2()
            .text_size(px(metrics::CAPTION))
            .child(Icon::Canvas.glyph(theme.ink).size(px(14.)))
            .child(label)
            .on_click(cx.listener(move |s, _, w, c| {
                s.show_scope_in_designer(&shown, w, c);
            }))
            .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                if s.scope_disclosure.designer_focus.is_focused(w) {
                    s.show_scope_in_designer(&keyboard, w, c);
                }
            }))
            .on_action(cx.listener(move |s, _: &Dismiss, w, c| {
                if s.scope_disclosure.designer_focus.is_focused(w)
                    && let Some(selection) = s.current_scope_return(&cancel, w, c)
                    && s.switch_scope(&selection, false, w, c)
                {
                    c.stop_propagation();
                }
            })),
        )
    }

    fn current_scope_return(&self, receipt: &Rc<()>, w: &Window, c: &App) -> Option<Selection> {
        let open = self.scope_disclosure.expanded.as_ref()?;
        let draft = self.document.editable()?;
        (w.is_window_active()
            && self.scope_available(w, c)
            && self.scope_disclosure.designer_focus.is_rendered(w)
            && Rc::ptr_eq(receipt, &open.receipt)
            && open.selection.current(draft, &self.document_session))
        .then(|| Selection {
            session: Rc::clone(&open.selection.session),
            revision: open.selection.revision,
            node: open.selection.node.clone(),
        })
    }

    fn show_scope_in_designer(&mut self, receipt: &Rc<()>, w: &mut Window, c: &mut Context<Self>) {
        let Some(selection) = self.current_scope_return(receipt, w, c) else {
            return;
        };
        let view = self.document.editable().expect("validated scope").view;
        if !self.switch_scope(&selection, false, w, c) {
            return;
        }
        let (width, height) = adaptive::viewport(w);
        if self.presentation().solve_r4(width, height).drawer.is_some() {
            self.cancel_resize();
            self.dismiss_layout(w, c);
        }
        // The overlay may just have unmounted. Let the Designer adopt the
        // current aperture before giving its exact card keyboard focus.
        w.focus(&self.focus, c);
        let pose = (self.camera, self.scroll.offset());
        c.on_next_frame(w, move |_, w, c| {
            c.on_next_frame(w, move |s, w, c| {
                if w.is_window_active()
                    && s.focus.is_focused(w)
                    && !s.blocked(c)
                    && s.binding_lens.is_none()
                    && s.variables.is_none()
                    && s.debugger.is_none()
                    && s.test_panel.is_none()
                    && s.live_presentation.is_none()
                    && (s.camera, s.scroll.offset()) == pose
                    && s.document.editable().is_some_and(|draft| {
                        draft.view == view && selection.current(draft, &s.document_session)
                    })
                {
                    s.focus_selection(w, c);
                }
            });
        });
        c.notify();
    }

    pub(super) fn scope_details(&self, draft: &Draft, theme: Theme) -> Option<Stateful<Div>> {
        let open = self.scope_disclosure.expanded.as_ref()?;
        if !open.selection.current(draft, &self.document_session) {
            return None;
        }
        let label = selected_scope(draft, &open.selection.node, self.locale)?;
        Some(
            div()
                .id("properties-scope-details")
                .debug_selector(|| "properties-scope-details".into())
                .role(Role::Label)
                .aria_label(label.clone())
                .mx_3()
                .mt_2()
                .min_w_0()
                .p_2()
                .rounded(px(metrics::CONTROL_RADIUS))
                .border_1()
                .border_color(rgb(theme.border))
                .bg(rgb(theme.canvas))
                .whitespace_normal()
                .child(label),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use serde_json::json;

    fn title(depth: usize) -> String {
        if depth == 8 {
            "Bước đã chọn".into()
        } else {
            format!("Đối soát khu vực {}", depth + 1)
        }
    }

    fn nested_draft() -> Draft {
        let mut nodes = Vec::new();
        for depth in (0..=8).rev() {
            let (a, b) = if depth % 2 == 0 {
                (nodes, Vec::new())
            } else {
                (Vec::new(), nodes)
            };
            nodes = vec![json!({
                "id": format!("scope-{depth}"),
                "label": title(depth),
                "kind": "if",
                "condition": {"kind":"literal","value":{"type":"Boolean","value":true}},
                "then": a,
                "else": b
            })];
        }
        let wire = json!({
            "schema_version":1,"workflow_id":"scope-test","name":"A project name is not the Main flow label",
            "revision":0,"variables":[],"resources":[],"subflows":[],"layout":{"positions":{}},
            "body":nodes
        });
        let Ok(OpenedWorkflow::Editable(workflow)) = decode(&serde_json::to_vec(&wire).unwrap())
        else {
            panic!("nested authored conditions must remain editable");
        };
        Draft::new(workflow)
    }

    fn expected(depth: usize, locale: Locale) -> String {
        let (root, then, otherwise) = match locale {
            Locale::En => ("Location: Main", "Yes branch", "No branch"),
            Locale::Vi => ("Vị trí: Luồng chính", "Nhánh Có", "Nhánh Không"),
        };
        let mut s = root.to_owned();
        for level in 0..depth {
            let name = title(level);
            let branch = if level % 2 == 0 { then } else { otherwise };
            s.push_str(&format!(" › {name} · {branch}"));
        }
        s
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn mounted_typed_if_properties_offer_the_exact_editor_and_both_branches_keep_their_scope(
        cx: &mut gpui::TestAppContext,
    ) {
        use lensweft_editor::{
            Action, EditorSession, IfV2Condition, Scalar, Scope, Variable, WorkflowDocument,
            workflow::WorkflowDraft,
        };
        let id = |name| Id::new(name).unwrap();
        let condition = id("check");
        let flag = id("flag");
        let then = id("approve");
        let otherwise = id("decline");
        let leaf = |id| Node::Action {
            id,
            action: Action::Log {
                message: "Review only".into(),
            },
        };
        let doc = WorkflowDocument::with_variables(
            id("typed_scope"),
            1,
            vec![Node::IfV2 {
                id: condition.clone(),
                condition: IfV2Condition::Variable(flag.clone()),
                then_body: vec![leaf(then.clone())],
                else_body: vec![leaf(otherwise.clone())],
            }],
            vec![Variable {
                id: flag.clone(),
                name: "Approval flag".into(),
                ty: Scalar::Boolean,
                scope: Scope::Input,
            }],
        )
        .unwrap();
        let mut draft = Draft::new(WorkflowDraft::new("Review", EditorSession::new(doc)));
        let lens = crate::studio::binding_lens_query::inspect_declaration(&draft, &flag).unwrap();
        assert_eq!(lens.typed_if_conditions, 1);
        assert_eq!((lens.total, lens.shown_range()), (1, (1, 1)));
        assert_eq!(lens.steps[0].node, condition);
        assert_eq!(lens.steps[0].ordinal, 1);
        assert!(lens.steps[0].reads && !lens.steps[0].writes);
        assert!(
            lens.uses.is_empty(),
            "an authored condition is not a Catalog edit route"
        );
        for (node, branch, suffix) in [
            (&then, Branch::Then, "Yes branch"),
            (&otherwise, Branch::Else, "No branch"),
        ] {
            let slot = draft.sequence_edge(node, false).unwrap();
            assert_eq!(slot.scope.len(), 1);
            assert_eq!(slot.scope[0].parent, condition);
            assert_eq!(slot.scope[0].branch, branch);
            assert!(
                selected_scope(&draft, node, Locale::En)
                    .unwrap()
                    .ends_with(suffix)
            );
        }
        draft.selected = Some(condition);
        let bytes = draft.workflow_bytes();
        let history = draft.editor().history_state();
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(1320.), px(820.)));
        cx.simulate_accessibility_activation();
        studio.update_in(cx, |s, w, c| {
            s.document = Document::Editable(Box::new(draft));
            s.document_session = Rc::new(());
            s.locale = Locale::En;
            w.activate_window();
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, c);
            }
            c.notify();
        });
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
        // The condition is there to fill in, with nothing to open first.
        assert!(studio.read_with(cx, |s, _| s.shows_step_form()));
        assert!(cx.debug_bounds("typed-if-edit").is_none());
        assert!(
            cx.debug_bounds("if-condition").is_none(),
            "no legacy toggle for Typed If"
        );
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.workflow_bytes(), bytes);
            assert_eq!(draft.editor().history_state(), history);
        });
    }

    #[test]
    fn scope_resolves_every_depth_in_both_locales_and_refuses_missing_nodes() {
        let mut draft = nested_draft();
        for locale in [Locale::En, Locale::Vi] {
            for depth in 0..=8 {
                let id = Id::new(&format!("scope-{depth}")).unwrap();
                assert_eq!(
                    selected_scope(&draft, &id, locale),
                    Some(expected(depth, locale))
                );
                draft.selected = Some(id);
                let view = caption(&draft, &Rc::new(()), locale, Theme::DARK);
                if depth == 0 {
                    // Main needs no line of its own.
                    assert!(view.is_none());
                    continue;
                }
                let mut view = view.unwrap();
                assert!(matches!(
                    view.style().text.text_overflow.as_ref(),
                    Some(gpui::TextOverflow::TruncateStart(_))
                ));
            }
            let missing = Id::new("retired-scope").unwrap();
            assert_eq!(selected_scope(&draft, &missing, locale), None);
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn keyboard_can_show_full_nested_properties_scope_without_editing(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::VisualTestContext;
        cx.update(bind_keys);
        for (locale, dark, geometry) in [
            (Locale::Vi, true, size(px(352.), px(320.))),
            (Locale::En, false, size(px(1320.), px(820.))),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(geometry);
            cx.simulate_accessibility_activation();
            let selected = Id::new("scope-8").unwrap();
            let (wire, history, pin) = studio.update_in(cx, |s, w, c| {
                let mut draft = nested_draft();
                draft.selected = Some(selected.clone());
                s.document = Document::Editable(Box::new(draft));
                s.document_session = Rc::new(());
                s.locale = locale;
                s.apply_theme(dark, c);
                w.activate_window();
                if !s.show_panel(Panel::Properties, w) {
                    s.toggle_panel(Panel::Properties, w, c);
                }
                c.notify();
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    DraftPin::current(s).unwrap(),
                )
            });
            let draw = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            draw(cx);
            let trigger = cx
                .debug_bounds("properties-scope-disclosure")
                .expect("nested Properties needs a keyboard-accessible scope disclosure");
            assert!(trigger.right() <= geometry.width && trigger.bottom() <= geometry.height);
            cx.update(|w, c| {
                let focus = studio.read(c).condition_focus.clone();
                assert!(focus.is_rendered(w));
                w.focus(&focus, c);
            });
            cx.simulate_keystrokes("shift-tab");
            draw(cx);
            let check = |cx: &mut VisualTestContext, expanded: bool| {
                cx.update(|w, _| {
                    let caption =
                        locale.label(Msg::Source("Full step location", "Vị trí đầy đủ của bước"));
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    let focused = tree["gpui_focus"]
                        .as_str()
                        .expect("scope is in real Tab order");
                    let aria = &tree["nodes"][focused]["aria"];
                    assert_eq!(aria["role"], "Button");
                    assert_eq!(aria["label"], caption);
                    assert_eq!(aria["expanded"], expanded);
                    assert_eq!(
                        tree["nodes"]
                            .as_object()
                            .unwrap()
                            .values()
                            .filter(|node| node["element_id"]
                                .as_str()
                                .is_some_and(|id| id.contains("properties-scope-details"))
                                && node["aria"]["label"] == expected(8, locale))
                            .count(),
                        usize::from(expanded)
                    );
                });
            };
            check(cx, false);
            let enter = |cx: &mut VisualTestContext| {
                let stroke = gpui::Keystroke::parse("enter").unwrap();
                cx.simulate_event(gpui::KeyDownEvent {
                    keystroke: stroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                });
                cx.simulate_event(gpui::KeyUpEvent { keystroke: stroke });
                draw(cx);
            };
            enter(cx);
            check(cx, true);
            let detail = cx.debug_bounds("properties-scope-details").unwrap();
            assert!(detail.left() >= px(0.) && detail.right() <= geometry.width);
            assert!(detail.size.height > px(28.), "the full authored path wraps");
            cx.simulate_keystrokes("escape");
            draw(cx);
            check(cx, false);
            cx.update(|w, c| {
                let s = studio.read(c);
                let draft = s.document.editable().unwrap();
                assert!(s.show_panel(Panel::Properties, w) && pin.matches(s));
                assert!(s.property.is_none());
                assert_eq!(draft.selected.as_ref(), Some(&selected));
                assert_eq!(draft.workflow_bytes(), wire);
                assert_eq!(draft.editor().history_state(), history);
            });

            enter(cx);
            check(cx, true);
            let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
                panic!("same authored workflow");
            };
            studio.update_in(cx, |s, w, c| {
                let mut draft = Draft::new(reopened);
                draft.selected = Some(selected.clone());
                s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
                assert!(!pin.matches(s));
                if !s.show_panel(Panel::Properties, w) {
                    s.toggle_panel(Panel::Properties, w, c);
                }
            });
            draw(cx);
            assert!(cx.debug_bounds("properties-scope-disclosure").is_some());
            assert!(cx.debug_bounds("properties-scope-details").is_none());

            studio.update(cx, |s, c| {
                s.document.editable_mut().unwrap().selected = Some(Id::new("scope-0").unwrap());
                c.notify();
            });
            draw(cx);
            assert!(cx.debug_bounds("properties-scope-caption").is_none());
            assert!(cx.debug_bounds("properties-scope-disclosure").is_none());
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn expanded_properties_scope_shows_exact_step_in_designer_without_editing(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::{Modifiers, VisualTestContext};
        cx.update(bind_keys);
        let settle = |cx: &mut VisualTestContext| {
            for _ in 0..4 {
                cx.run_until_parked();
                cx.update(|w, app| {
                    w.refresh();
                    w.draw(app).clear(app);
                    w.simulate_next_frame(app);
                });
            }
        };
        for (locale, width, height, mode, keyboard) in [
            (Locale::En, 1320., 820., Mode::Docked, true),
            (Locale::Vi, 352., 320., Mode::Docked, false),
            (Locale::Vi, 340., 320., Mode::Overlay, false),
        ] {
            let (studio, cx) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            let geometry = size(px(width), px(height));
            cx.simulate_resize(geometry);
            cx.simulate_accessibility_activation();
            let target = Id::new("scope-8").unwrap();
            let (wire, history, prefs, persisted) = studio.update_in(cx, |s, w, app| {
                let mut draft = nested_draft();
                draft.select_view(View::Steps);
                draft.selected = Some(target.clone());
                s.replace_document(Document::Editable(Box::new(draft)), "", w, app);
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                w.activate_window();
                if !s.show_panel(Panel::Properties, w) {
                    s.toggle_panel(Panel::Properties, w, app);
                }
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    s.workbench.prefs,
                    s.workbench.persisted,
                )
            });
            let open = |cx: &mut VisualTestContext| {
                let p = cx.debug_bounds("properties-scope-disclosure").unwrap();
                cx.simulate_click(p.center(), Modifiers::default());
                settle(cx);
                let control = cx
                    .debug_bounds("properties-scope-designer")
                    .expect("PROPERTIES_SCOPE_DESIGNER_ENTRY_MISSING");
                assert!(control.right() <= geometry.width && control.bottom() <= geometry.height);
                control.center()
            };
            settle(cx);
            cx.update(|w, app| {
                let s = studio.read(app);
                let layout = s.measure_shell(w, app.text_scale_factor()).layout;
                assert_eq!(layout.panel(Side::Right).mode, mode, "{width} DIP");
                assert_eq!(
                    layout.drawer,
                    (mode == Mode::Overlay).then_some(Side::Right)
                );
            });
            open(cx);
            cx.simulate_keystrokes("tab");
            settle(cx);
            cx.update(|w, _| {
                let label = locale.label(Msg::Source(
                    "Show step in Designer",
                    "Hiện bước trong Thiết kế",
                ));
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let focused = tree["gpui_focus"].as_str().unwrap();
                assert_eq!(tree["nodes"][focused]["aria"]["role"], "Button");
                assert_eq!(tree["nodes"][focused]["aria"]["label"], label);
            });
            cx.simulate_keystrokes("escape");
            settle(cx);
            assert!(cx.debug_bounds("properties-scope-details").is_none());
            cx.update(|w, app| {
                let s = studio.read(app);
                assert!(s.scope_disclosure.focus.is_focused(w));
                assert!(s.show_panel(Panel::Properties, w));
            });
            let control = open(cx);
            if keyboard {
                cx.simulate_keystrokes("tab enter");
            } else {
                cx.simulate_click(control, Modifiers::default());
            }
            settle(cx);
            cx.update(|w, app| {
                let s = studio.read(app);
                let d = s.document.editable().unwrap();
                let controls = s.canvas_controls.borrow();
                let step = controls.get("node-scope-8").unwrap();
                assert!(step.drawn && step.focus.is_focused(w));
                let row = step.bounds.get();
                let viewport = s.scroll.bounds();
                assert!(
                    !row.intersect(&viewport).is_empty(),
                    "{row:?} in {viewport:?}"
                );
                assert!(s.workbench.drawer.is_none());
                assert_eq!(s.show_panel(Panel::Properties, w), mode == Mode::Docked);
                assert_eq!(s.workbench.prefs, prefs);
                assert_eq!(s.workbench.persisted, persisted);
                assert!(s.property.is_none() && s.scope_disclosure.expanded.is_none());
                assert_eq!(d.selected.as_ref(), Some(&target));
                assert_eq!(d.workflow_bytes(), wire);
                assert_eq!(d.editor().history_state(), history);
            });

            // A pointer depression on the old expansion may not close or
            // operate on an identical document installed before mouse-up.
            studio.update_in(cx, |s, w, app| {
                if !s.show_panel(Panel::Properties, w) {
                    s.toggle_panel(Panel::Properties, w, app);
                }
            });
            settle(cx);
            let stale = open(cx);
            cx.simulate_mouse_down(stale, MouseButton::Left, Modifiers::default());
            studio.update_in(cx, |s, w, app| {
                let OpenedWorkflow::Editable(decoded) = decode(&wire).unwrap() else {
                    panic!("same wire should still decode");
                };
                let mut replacement = Draft::new(decoded);
                replacement.select_view(View::Steps);
                replacement.selected = Some(target.clone());
                s.replace_document(Document::Editable(Box::new(replacement)), "", w, app);
                if !s.show_panel(Panel::Properties, w) {
                    s.toggle_panel(Panel::Properties, w, app);
                }
            });
            settle(cx);
            let focus = cx.update(|w, app| w.focused(app));
            cx.simulate_mouse_up(stale, MouseButton::Left, Modifiers::default());
            settle(cx);
            cx.update(|w, app| {
                let s = studio.read(app);
                let d = s.document.editable().unwrap();
                assert!(s.show_panel(Panel::Properties, w));
                assert_eq!(w.focused(app), focus);
                assert!(s.scope_disclosure.expanded.is_none());
                assert_eq!(d.selected.as_ref(), Some(&target));
                assert_eq!(d.workflow_bytes(), wire);
                assert_eq!(d.editor().history_state(), history);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn mounted_properties_scope_keeps_one_line_and_exposes_the_full_current_path(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::VisualTestContext;
        use std::time::Duration;

        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_accessibility_activation();
        cx.update(|w, _| w.activate_window());
        let draw = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.refresh();
                w.draw(app).clear(app);
            });
        };

        for (width, height, locale, dark) in [
            (1320., 820., Locale::En, false),
            (352., 320., Locale::Vi, true),
        ] {
            cx.simulate_resize(size(px(width), px(height)));
            let deep = Id::new("scope-8").unwrap();
            let (bytes, history) = studio.update_in(cx, |s, w, c| {
                let mut draft = nested_draft();
                draft.selected = Some(deep.clone());
                let before = (draft.workflow_bytes(), draft.editor().history_state());
                s.document = Document::Editable(Box::new(draft));
                s.document_session = Rc::new(());
                s.locale = locale;
                s.apply_theme(dark, c);
                if !s.show_panel(Panel::Properties, w) {
                    s.toggle_panel(Panel::Properties, w, c);
                }
                c.notify();
                before
            });
            draw(cx);
            let label = expected(8, locale);
            let bounds = cx.debug_bounds("properties-scope-caption").unwrap();
            assert!(bounds.size.width > px(0.) && bounds.right() <= px(width));
            assert!(
                (px(16.)..=px(24.)).contains(&bounds.size.height),
                "{bounds:?}"
            );
            cx.update(|w, app| {
                let focus = studio.read(app).condition_focus.clone();
                assert!(focus.is_rendered(w));
                w.focus(&focus, app);
            });
            cx.simulate_mouse_move(bounds.center(), None, Default::default());
            draw(cx);
            cx.executor().advance_clock(Duration::from_millis(600));
            draw(cx);
            let tip = cx.debug_bounds("properties-scope-tip").unwrap();
            assert!(tip.left() >= px(0.) && tip.right() <= px(width), "{tip:?}");
            assert!(tip.top() >= px(0.) && tip.bottom() <= px(height), "{tip:?}");
            assert!(tip.size.height > px(28.), "deep path wraps in the tooltip");

            cx.update(|w, app| {
                let s = studio.read(app);
                assert!(s.condition_focus.is_focused(w));
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = tree["nodes"].as_object().unwrap();
                for role in ["Label", "Tooltip"] {
                    assert!(
                        nodes.values().any(|node| {
                            node["aria"]["role"] == role && node["aria"]["label"] == label
                        }),
                        "{role}: {label}"
                    );
                }
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.selected.as_ref(), Some(&deep));
                assert_eq!(draft.workflow_bytes(), bytes);
                assert_eq!(draft.editor().history_state(), history);
            });

            studio.update(cx, |s, cx| {
                s.document.editable_mut().unwrap().selected = Some(Id::new("scope-0").unwrap());
                cx.notify();
            });
            draw(cx);
            assert!(
                cx.debug_bounds("properties-scope-tip").is_none(),
                "retired tooltip cannot describe the new selection"
            );
            studio.update(cx, |s, cx| {
                s.document.editable_mut().unwrap().selected = None;
                cx.notify();
            });
            draw(cx);
            assert!(cx.debug_bounds("properties-scope-caption").is_none());
        }
    }
}
