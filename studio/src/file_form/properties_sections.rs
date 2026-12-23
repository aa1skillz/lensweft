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

/// The caption above the first field of a role group.
pub(super) fn heading(index: usize, kind: Kind, locale: Locale, theme: Theme) -> impl IntoElement {
    let heading = kind.label(locale);
    div()
        .id(("properties-role-heading", index))
        .when(index > 0, |h| {
            h.border_t_1().border_color(rgb(theme.border))
        })
        .debug_selector(move || format!("properties-role-heading-{index}"))
        .role(Role::Heading)
        .aria_level(2)
        .aria_label(heading)
        .pt_1()
        .text_size(px(metrics::CAPTION))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme.muted))
        .child(heading)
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
    let Some(field) = entry.fields().nth(index) else {
        return control;
    };
    let (_, _, description) = field_anatomy::metadata(field, studio.locale);
    let roles = || entry.fields().map(|field| &field.role);
    let next = adjacent(roles, index, true);
    let previous = adjacent(roles, index, false);
    let keys = match (previous.is_some(), next.is_some()) {
        (false, false) => return control.aria_description(description),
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
        .aria_description(format!("{description}. {}", studio.locale.label(guidance)))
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
                            if binding_entry(action)
                                .or_else(|| saved_all::editable(d))
                                .is_some_and(|live| std::ptr::eq(live, entry)))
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
    fn r4_native_properties_typed_summary_reuses_descriptor_and_exact_edit_controls(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1200.), px(780.))),
            (Locale::Vi, size(px(352.), px(430.))),
        ] {
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../../samples/typed-provenance.lwflow")).unwrap()
            else {
                panic!("authored Text Replace fixture")
            };
            let (studio, test) = cx.add_window_view(Studio::new);
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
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
                let draft = s.document.editable().unwrap();
                (
                    draft.portable_test_wire().unwrap(),
                    draft.editor().undo_depth(),
                )
            };
            let before = studio.read_with(test, snapshot);
            for (row, heading, required, kind, edit, role) in [
                (
                    "r4-property-row-0",
                    "r4-property-field-heading-0",
                    "r4-property-field-required-0",
                    "r4-property-field-type-0",
                    "file-edit-0",
                    Msg::Source("Input", "Đầu vào"),
                ),
                (
                    "r4-property-row-3",
                    "r4-property-field-heading-3",
                    "r4-property-field-required-3",
                    "r4-property-field-type-3",
                    "file-edit-3",
                    Msg::Source("Output destination", "Biến đích"),
                ),
            ] {
                let field = test.debug_bounds(row).unwrap();
                let heading = test.debug_bounds(heading).unwrap();
                let edit = test.debug_bounds(edit).unwrap();
                assert!(field.contains(&heading.center()) && field.contains(&edit.center()));
                assert!(heading.bottom() <= edit.top());
                assert!(edit.size.height >= px(metrics::BUTTON));
                for marker in [required, kind] {
                    assert!(heading.contains(&test.debug_bounds(marker).unwrap().center()));
                }
                let description = format!(
                    "{} · Text · {}",
                    locale.label(role),
                    locale.label(Msg::Source("Required", "Bắt buộc"))
                );
                test.update(|w, _| {
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    assert!(tree["nodes"].as_object().unwrap().values().any(
                        |node| node["aria"]["role"] == "Button"
                            && node["aria"]["description"].as_str().is_some_and(|d| {
                                d.starts_with(&description) && d.contains("Alt+Page")
                            })
                    ));
                    assert!(
                        tree["nodes"].as_object().unwrap().values().any(
                            |node| node["aria"]["role"] == "Label"
                                && node["aria"]["description"].as_str()
                                    == Some(description.as_str())
                        )
                    );
                });
            }
            assert!(test.debug_bounds("r4-property-field-scope-3").is_some());
            studio.update_in(test, |s, w, app| {
                w.focus(&s.file_focus[3], app);
                s.reveal_binding(w, app);
            });
            settle(test);
            let aperture = test.debug_bounds("properties-scroll").unwrap();
            let edit = test.debug_bounds("file-edit-3").unwrap();
            assert!(aperture.contains(&edit.center()));
            test.simulate_click(edit.center(), gpui::Modifiers::default());
            settle(test);
            assert!(test.debug_bounds("r4-field-heading-0").is_some());
            assert!(test.debug_bounds("insert-picker").is_some());
            test.simulate_keystrokes("escape");
            settle(test);
            assert!(test.debug_bounds("insert-picker").is_none());
            assert_eq!(studio.read_with(test, snapshot), before);
            test.update(|w, app| assert!(studio.read(app).file_focus[3].is_focused(w)));
        }
    }

    #[gpui::test]
    fn r4_edit_all_is_centered_wide_or_compact_without_changing_single_field_host(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport, width) in [
            (Locale::En, size(px(1440.), px(900.)), px(520.)),
            (Locale::Vi, size(px(352.), px(430.)), px(328.)),
        ] {
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../../samples/typed-provenance.lwflow")).unwrap()
            else {
                panic!("authored Text Replace fixture")
            };
            let (studio, test) = cx.add_window_view(Studio::new);
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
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
                let draft = s.document.editable().unwrap();
                (
                    draft.portable_test_wire().unwrap(),
                    draft.editor().undo_depth(),
                )
            };
            let before = studio.read_with(test, snapshot);
            studio.update_in(test, |s, w, app| {
                w.focus(&s.edit_all_focus, app);
                s.reveal_edit_all_focus(w, app);
            });
            settle(test);
            let aperture = test.debug_bounds("properties-scroll").unwrap();
            let bulk = test.debug_bounds("edit-all-fields").unwrap();
            assert!(aperture.contains(&bulk.center()));
            test.simulate_click(bulk.center(), gpui::Modifiers::default());
            settle(test);
            let sheet = test.debug_bounds("r4-edit-all-sheet").unwrap();
            let dialog = test.debug_bounds("insert-picker").unwrap();
            assert_eq!(sheet, dialog);
            assert!(test.debug_bounds("r4-saved-scope-3").is_some());
            assert_eq!(dialog.size.width, width);
            assert!((dialog.center().x - viewport.width * 0.5).abs() <= px(1.));
            assert!((dialog.center().y - viewport.height * 0.5).abs() <= px(1.));
            let fields = test.debug_bounds("r4-config-fields-aperture").unwrap();
            for selector in ["cancel-insert", "commit-insert"] {
                let footer = test.debug_bounds(selector).unwrap();
                assert!(dialog.contains(&footer.center()) && fields.bottom() <= footer.top());
            }
            test.simulate_keystrokes("escape");
            settle(test);
            assert!(test.debug_bounds("insert-picker").is_none());
            assert_eq!(studio.read_with(test, snapshot), before);
            test.update(|w, app| assert!(studio.read(app).edit_all_focus.is_focused(w)));
            // The output field still opens its original narrow, anchored host.
            studio.update_in(test, |s, w, app| {
                w.focus(&s.file_focus[3], app);
                s.reveal_binding(w, app);
            });
            settle(test);
            let edit = test.debug_bounds("file-edit-3").unwrap();
            assert!(
                test.debug_bounds("properties-scroll")
                    .unwrap()
                    .contains(&edit.center())
            );
            test.simulate_click(edit.center(), gpui::Modifiers::default());
            settle(test);
            assert!(test.debug_bounds("r4-edit-all-sheet").is_none());
            assert_eq!(
                test.debug_bounds("insert-picker").unwrap().size.width,
                (viewport.width - px(24.)).min(px(364.))
            );
            test.simulate_keystrokes("escape");
            settle(test);
            assert_eq!(studio.read_with(test, snapshot), before);
            test.update(|w, app| assert!(studio.read(app).file_focus[3].is_focused(w)));
        }
    }

    #[gpui::test]
    fn r4_action_header_shows_authored_title_catalog_effect_and_no_run_grant(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1440.), px(900.))),
            (Locale::Vi, size(px(352.), px(430.))),
        ] {
            let mut wire: serde_json::Value =
                serde_json::from_slice(include_bytes!("../../samples/typed-provenance.lwflow"))
                    .unwrap();
            wire["body"][0]["label"] =
                serde_json::Value::String("Normalize invoice key · Mã hóa đơn".into());
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("authored labelled Replace fixture")
            };
            let (studio, test) = cx.add_window_view(Studio::new);
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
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
                let draft = s.document.editable().unwrap();
                (
                    draft.portable_test_wire().unwrap(),
                    draft.editor().undo_depth(),
                )
            };
            let before = studio.read_with(test, snapshot);
            let check = |test: &mut VisualTestContext, ids: [&'static str; 5]| {
                let header = test.debug_bounds(ids[0]).unwrap();
                for id in &ids[1..4] {
                    let child = test.debug_bounds(id).unwrap();
                    assert!(
                        header.contains(&child.center()),
                        "identity element {id} must be inside header"
                    );
                }
                assert!(test.debug_bounds(ids[4]).is_some());
                let effect = locale.label(Msg::Source("Catalog effect", "Hiệu ứng Catalog"));
                let pure = locale.label(Msg::Source("Pure", "Thuần túy"));
                let disclaimer = locale.label(Msg::Source(
                    "Catalog classification only, not permission to run.",
                    "Chỉ là phân loại Catalog, không phải quyền chạy.",
                ));
                test.update(|w, _| {
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    let nodes = tree["nodes"].as_object().unwrap();
                    assert!(nodes.values().any(|node| {
                        node["aria"]["role"] == "Heading"
                            && node["aria"]["label"] == "Normalize invoice key · Mã hóa đơn"
                            && node["aria"]["description"].as_str().is_some_and(|desc| {
                                desc.contains("text.replace@1")
                                    && desc.contains(&format!("{effect}: {pure}"))
                                    && desc.contains(disclaimer)
                            })
                    }));
                    assert!(nodes.values().any(|node| node["aria"]["role"] == "Label"
                        && node["aria"]["label"]
                            == locale.label(Msg::Source(
                                "Editing does not run this action.",
                                "Chỉnh sửa không chạy hành động này."
                            ))));
                });
            };
            check(
                test,
                [
                    "r4-properties-action-header",
                    "r4-properties-action-icon",
                    "r4-properties-action-effect",
                    "r4-properties-catalog-title",
                    "r4-properties-support-notice",
                ],
            );
            studio.update_in(test, |s, w, app| {
                w.focus(&s.edit_all_focus, app);
                s.reveal_edit_all_focus(w, app);
            });
            settle(test);
            let bulk = test.debug_bounds("edit-all-fields").unwrap();
            assert!(
                test.debug_bounds("properties-scroll")
                    .unwrap()
                    .contains(&bulk.center())
            );
            test.simulate_click(bulk.center(), gpui::Modifiers::default());
            settle(test);
            check(
                test,
                [
                    "r4-config-action-header",
                    "r4-config-action-icon",
                    "r4-config-action-effect",
                    "r4-config-catalog-title",
                    "r4-config-support-notice",
                ],
            );
            test.simulate_keystrokes("escape");
            settle(test);
            assert_eq!(studio.read_with(test, snapshot), before);
            test.update(|w, app| assert!(studio.read(app).edit_all_focus.is_focused(w)));
            assert!(test.debug_bounds("r4-config-action-header").is_none());
        }
    }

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
