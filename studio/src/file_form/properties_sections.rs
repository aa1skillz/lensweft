//! Keyboard navigation between canonical role groups in the existing Properties fields.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Inputs,
    Outputs,
}

impl Kind {
    pub(super) fn from_role(role: &FieldRole) -> Self {
        match role {
            FieldRole::Input | FieldRole::VariableInput | FieldRole::CredentialInput => {
                Self::Inputs
            }
            FieldRole::Output => Self::Outputs,
        }
    }
    pub(super) fn label(self, locale: Locale) -> &'static str {
        locale.label(match self {
            Self::Inputs => Msg::Source("Inputs", "Đầu vào"),
            Self::Outputs => Msg::Source("Outputs", "Đầu ra"),
        })
    }
}

/// Find the first field in the adjacent canonical role group without changing
/// Catalog order or aliasing a field by its localized caption.
pub(super) fn adjacent<'a, I>(roles: impl Fn() -> I, index: usize, forward: bool) -> Option<usize>
where
    I: Iterator<Item = &'a FieldRole>,
{
    let kind = Kind::from_role(roles().nth(index)?);
    if forward {
        return roles()
            .enumerate()
            .skip(index + 1)
            .find_map(|(i, field)| (Kind::from_role(field) != kind).then_some(i));
    }

    let mut previous = None;
    let mut current = None;
    for (i, field) in roles().enumerate().take(index + 1) {
        let role = Kind::from_role(field);
        if current.is_none_or(|(k, _)| k != role) {
            previous = current;
            current = Some((role, i));
        }
    }
    previous.map(|(_, i)| i)
}

pub(super) fn section_keys(
    control: Stateful<Div>,
    studio: &Studio,
    draft: &Draft,
    entry: &'static Entry,
    index: usize,
    cx: &Context<Studio>,
) -> Stateful<Div> {
    let Some(node) = draft.selected.clone() else {
        return control;
    };
    let roles = || entry.fields().map(|field| &field.role);
    let next = adjacent(roles, index, true);
    let previous = adjacent(roles, index, false);
    let keys = match (previous.is_some(), next.is_some()) {
        (false, false) => return control,
        (false, true) => "Alt+PageDown",
        (true, false) => "Alt+PageUp",
        (true, true) => "Alt+PageUp Alt+PageDown",
    };
    let guidance = match (previous.is_some(), next.is_some()) {
        (false, true) => Msg::Source(
            "Alt+Page Down: Next input or output group",
            "Alt+Page Down: Nhóm đầu vào hoặc đầu ra tiếp theo",
        ),
        (true, false) => Msg::Source(
            "Alt+Page Up: Previous input or output group",
            "Alt+Page Up: Nhóm đầu vào hoặc đầu ra trước",
        ),
        _ => Msg::Source(
            "Alt+Page Up or Down: Move between input and output groups",
            "Alt+Page Up hoặc Down: Chuyển giữa các nhóm đầu vào và đầu ra",
        ),
    };
    let pin = DraftPin::for_draft(&studio.document_session, draft);
    control
        .aria_keyshortcuts(keys)
        .aria_description(studio.locale.label(guidance))
        .on_key_down(cx.listener(move |studio, event: &KeyDownEvent, w, app| {
            if event.keystroke.modifiers != gpui::Modifiers::alt()
                || !w.is_window_active()
                || studio.blocked(app)
                || studio.binding_lens.is_some()
                || studio.debugger.is_some()
                || studio.test_panel.is_some()
                || studio.live_presentation.is_some()
                || !studio.show_panel(Panel::Properties, w)
                || !pin.matches(studio)
                || !studio.document.editable().is_some_and(|d| {
                    d.selected.as_ref() == Some(&node)
                        && matches!(d.selected_node(), Some(Node::Action { action, .. })
                            if binding_entry(action).is_some_and(|live| std::ptr::eq(live, entry)))
                })
                || !studio.file_focus[index].is_focused(w)
                || !studio.file_focus[index].is_rendered(w)
            {
                return;
            }
            let destination = match event.keystroke.key.as_str() {
                "pageup" => previous,
                "pagedown" => next,
                _ => return,
            };
            let Some(target) = destination
                .and_then(|i| studio.file_focus.get(i))
                .filter(|target| target.is_rendered(w))
            else {
                return;
            };
            w.prevent_default();
            app.stop_propagation();
            if !event.is_held {
                w.focus(target, app);
                studio.reveal_binding(w, app);
            }
        }))
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    #[gpui::test]
    fn compact_properties_jumps_between_exact_catalog_sections(cx: &mut TestAppContext) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let OpenedWorkflow::Editable(workflow) =
            decode(include_bytes!("../../samples/typed-provenance.lwflow")).unwrap()
        else {
            panic!("valid authored Text Replace fixture");
        };
        let (studio, test) = cx.add_window_view(Studio::new);
        test.simulate_resize(size(px(352.), px(320.)));
        studio.update_in(test, |s, w, app| {
            s.locale = Locale::Vi;
            s.apply_theme(true, app);
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("replace").unwrap());
            s.replace_document(
                Document::Editable(Box::new(draft)),
                "Authored inspection",
                w,
                app,
            );
            w.activate_window();
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, app);
            }
        });
        let settle = |test: &mut VisualTestContext| {
            for _ in 0..2 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        settle(test);
        let snapshot = |s: &Studio, _: &App| {
            let d = s.document.editable().unwrap();
            (
                d.portable_test_wire().unwrap(),
                d.selected.clone(),
                d.editor().history_state(),
                d.editor().undo_depth(),
            )
        };
        let before = studio.read_with(test, snapshot);
        let (first, output) = studio.update_in(test, |s, w, app| {
            assert!(s.binding_scroll.scroll.max_offset().y > px(0.));
            let first = s.file_focus[0].clone();
            w.focus(&first, app);
            s.reveal_binding(w, app);
            (first, s.file_focus[3].clone())
        });
        settle(test);
        let aperture = test.debug_bounds("properties-scroll").unwrap();
        assert!(aperture.contains(&test.debug_bounds("file-edit-0").unwrap().center()));
        test.update(|w, app| {
            assert!(first.is_focused(w), "requires the real first input focus");
            assert!(studio.read(app).picker.is_none());
        });
        for (keys, id, focus) in [
            ("alt-pagedown", "file-edit-3", output),
            ("alt-pageup", "file-edit-0", first),
        ] {
            test.simulate_keystrokes(keys);
            settle(test);
            test.update(|w, app| {
                assert!(
                    focus.is_focused(w),
                    "PROPERTIES_ROLE_JUMP_DID_NOT_FOCUS_{id}"
                );
                assert!(studio.read(app).picker.is_none());
            });
            let aperture = test.debug_bounds("properties-scroll").unwrap();
            assert!(aperture.contains(&test.debug_bounds(id).unwrap().center()));
            assert_eq!(studio.read_with(test, snapshot), before);
            if id == "file-edit-3" {
                // There is no next group: don't wrap from Output to an Input.
                test.simulate_keystrokes("alt-pagedown");
                settle(test);
                test.update(|w, app| {
                    assert!(focus.is_focused(w));
                    assert!(studio.read(app).picker.is_none());
                });
                assert_eq!(studio.read_with(test, snapshot), before);
            }
        }
    }
}
