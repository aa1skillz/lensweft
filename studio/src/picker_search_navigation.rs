//! Return from a live Picker result to the same native Search input.
use super::*;

/// Retain the actual search entity (including text selection and IME ownership)
/// only while a canonical Insert configuration owns this exact Picker visit.
pub(in crate::studio) struct ConfigurationReturn {
    draft: DraftPin,
    target: Target,
    picker: FocusHandle,
    entry: &'static Entry,
    search: Rc<ActionSearch>,
    return_to_row: bool,
    fields: Option<Rc<picker_action_preview::ActionPreview>>,
    button: FocusHandle,
}

impl ConfigurationReturn {
    fn current(&self, studio: &Studio, picker: &Picker, cx: &App) -> bool {
        !studio.file_busy
            && self.draft.matches(studio)
            && picker.cancel == self.picker
            && picker.target.slot == self.target.slot
            && picker.action_preview.is_none()
            && match &picker.phase {
                Phase::Bindings(form) => !form.of_step(),
                Phase::Loop(form) => !form.editing(),
                Phase::Configure(_, form) => !form.changes_step(),
                _ => false,
            }
            && !picker.is_composing(cx)
    }
}

impl Studio {
    pub(in crate::studio) fn configuration_search_return(
        &self,
        entry: &'static Entry,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Rc<ConfigurationReturn>> {
        let picker = self.picker.as_ref()?;
        let Phase::Search(search) = &picker.phase else {
            return None;
        };
        if picker.action_preview.is_some() || search.is_composing(cx) || !entry.can_insert() {
            return None;
        }
        // A Library invocation opens an internal Picker Search and configures
        // synchronously before it paints. It is not a user-owned Search visit.
        let row = picker.results.get(&(entry.id, entry.version))?;
        if !search.focus_handle(cx).is_rendered(window) && !row.is_rendered(window) {
            return None;
        }
        Some(Rc::new(ConfigurationReturn {
            draft: DraftPin::current(self)?,
            target: picker.target.clone(),
            picker: picker.cancel.clone(),
            entry,
            search: search.clone(),
            return_to_row: row.is_focused(window),
            fields: None,
            button: cx.focus_handle().tab_stop(true),
        }))
    }

    pub(super) fn configuration_fields_return(
        &self,
        entry: &'static Entry,
        fields: Rc<picker_action_preview::ActionPreview>,
        cx: &mut Context<Self>,
    ) -> Option<Rc<ConfigurationReturn>> {
        let picker = self.picker.as_ref()?;
        let Phase::Search(search) = &picker.phase else {
            return None;
        };
        Some(Rc::new(ConfigurationReturn {
            draft: DraftPin::current(self)?,
            target: picker.target.clone(),
            picker: picker.cancel.clone(),
            entry,
            search: search.clone(),
            return_to_row: false,
            fields: Some(fields),
            button: cx.focus_handle().tab_stop(true),
        }))
    }

    pub(in crate::studio) fn configuration_back_focus(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<FocusHandle> {
        let picker = self.picker.as_ref()?;
        let back = picker.configuration_return.as_ref()?;
        (back.current(self, picker, cx) && back.button.is_rendered(window))
            .then(|| back.button.clone())
    }

    pub(in crate::studio) fn configuration_back_button(
        &self,
        picker: &Picker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let back = picker.configuration_return.as_ref()?.clone();
        if !back.current(self, picker, cx) {
            return None;
        }
        let key = back.clone();
        let (label, reason) = if back.fields.is_some() {
            (
                Msg::Source("Back to fields", "Về các trường"),
                Msg::Source(
                    "Discard this unadded configuration and return to the same field inspection.",
                    "Bỏ cấu hình chưa thêm này và trở về khung xem trường hiện tại.",
                ),
            )
        } else {
            (
                Msg::Source("Search again", "Tìm lại"),
                Msg::Source(
                    "Discard this unadded configuration and return to the same search.",
                    "Bỏ cấu hình chưa thêm này và trở về cùng nội dung tìm kiếm.",
                ),
            )
        };
        let locale = picker.filter.locale;
        let label = locale.label(label);
        let reason = locale.label(reason);
        Some(
            button(
                theme,
                ("picker-configuration-back", Rc::as_ptr(&back) as usize),
            )
            .debug_selector(|| "picker-configuration-back".into())
            .track_focus(&back.button)
            .key_context("ActivateChoice")
            .size(px(adaptive::TOGGLE))
            .justify_center()
            .aria_label(label)
            .aria_description(reason)
            .tooltip(commands::tip(theme, label))
            .child(Icon::Search.glyph(theme.muted))
            .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                s.back_from_configuration(&key, w, c);
            }))
            .on_click(cx.listener(move |s, _, w, c| {
                if s.back_from_configuration(&back, w, c) {
                    w.prevent_default();
                    c.stop_propagation();
                }
            })),
        )
    }

    fn back_from_configuration(
        &mut self,
        back: &Rc<ConfigurationReturn>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !window.is_window_active()
            || !back.button.is_rendered(window)
            || !self.picker.as_ref().is_some_and(|picker| {
                back.current(self, picker, cx)
                    && picker
                        .configuration_return
                        .as_ref()
                        .is_some_and(|p| Rc::ptr_eq(p, back))
            })
        {
            return false;
        }
        let picker = self.picker.as_mut().unwrap();
        picker.configuration_return = None;
        picker.phase = Phase::Search(back.search.clone());
        picker.error = None;
        if let Some(fields) = &back.fields {
            let focus = fields
                .fields_return_focus()
                .unwrap_or_else(|| picker.cancel.clone());
            picker.action_preview = Some(fields.clone());
            window.focus(&focus, cx);
            cx.notify();
            return true;
        }
        let focus = if back.return_to_row {
            let results = picker.search_results(cx);
            results
                .iter()
                .position(|entry| std::ptr::eq(*entry, back.entry))
                .map(|index| {
                    let slot = picker_list::result_slot(&results, index);
                    picker.results_scroll.scroll_to_item(slot);
                    picker.result_focus(back.entry).clone()
                })
        } else {
            None
        }
        .unwrap_or_else(|| back.search.focus_handle(cx));
        window.focus(&focus, cx);
        cx.notify();
        true
    }

    pub(super) fn return_to_picker_search(
        &self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key != "up"
            || event.keystroke.modifiers != gpui::Modifiers::control()
            || event.is_held
            || self.file_busy
            || !window.is_window_active()
        {
            return;
        }
        let Some(picker) = self
            .picker
            .as_ref()
            .filter(|p| p.action_preview.is_none() && !p.family_menu_open && !p.is_composing(cx))
        else {
            return;
        };
        let Phase::Search(search) = &picker.phase else {
            return;
        };
        let search = search.focus_handle(cx);
        if !search.is_rendered(window) || search.is_focused(window) {
            return;
        }
        let scroll = &picker.results_scroll;
        let viewport = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
        let aperture = scroll.bounds().intersect(&viewport);
        if aperture.size.width <= px(0.) || aperture.size.height <= px(0.) {
            return;
        }
        let results = picker.search_results(cx);
        let on_result = results.iter().enumerate().any(|(index, row)| {
            if !row.can_insert() {
                return false;
            }
            let focus = picker.result_focus(row);
            focus.is_focused(window)
                && focus.is_rendered(window)
                && scroll
                    .bounds_for_item(picker_list::result_slot(&results, index))
                    .is_some_and(|mut bounds| {
                        bounds.origin += scroll.offset();
                        bounds.size.width > px(0.)
                            && bounds.size.height > px(0.)
                            && bounds.intersects(&aperture)
                    })
        });
        if !on_result {
            return;
        }
        // Keep the same search entity and selection. Never clear the filter,
        // mutate the document, change the slot, or activate a result here.
        window.prevent_default();
        cx.stop_propagation();
        window.focus(&search, cx);
        cx.notify();
    }
}

#[cfg(all(test, debug_assertions, target_os = "linux"))]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    fn settle(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.simulate_next_frame(c);
            w.refresh();
            w.draw(c).clear(c);
        });
        cx.run_until_parked();
    }

    fn press(cx: &mut VisualTestContext, key: &'static str, held: bool) {
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: held,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        settle(cx);
    }

    #[gpui::test]
    fn picker_exact_version_search_never_substitutes_and_configures_projected_confirm(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let wire = serde_json::json!({
            "schema_version": 1, "workflow_id": "version-picker", "name": "Versioned Picker",
            "revision": 3, "resources": [], "subflows": [], "layout": {"positions": {}},
            "variables": [
                {"id": "approved", "name": "Approved", "type": "Boolean", "scope": "output"}
            ], "body": []
        });
        for (locale, width, height, dark) in [
            (Locale::En, 1320., 820., false),
            (Locale::Vi, 352., 320., true),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("SETUP: eligible Confirm authoring fixture");
            };
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.library_show_all = true;
                s.apply_theme(dark, c);
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
            });
            settle(cx);
            press(cx, "a", false);
            cx.simulate_input("system.confirm@1");
            press(cx, "enter", false);
            let (search, slot, original) = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                assert!(p.searching() && p.search_results(c).is_empty());
                assert!(p.action_preview.is_none() && p.phase.focus_handle(c).is_focused(w));
                let draft = s.document.editable().unwrap();
                (
                    p.phase.focus_handle(c),
                    p.target.slot.clone(),
                    (draft.workflow_bytes(), draft.editor().history_state()),
                )
            });
            press(cx, "ctrl-a", false);
            cx.simulate_input("system.confirm@2");
            press(cx, "home", false);
            press(cx, "shift-right", false);
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("typing an exact version must not stage it");
                };
                let entries = p.search_results(c);
                assert!(matches!(entries.as_slice(), [entry]
                    if (entry.id, entry.version) == ("system.confirm", 2)
                        && entry.factory_insert_only()));
                assert!(search.is_focused(w) && input.focus_handle(c) == search);
                assert_eq!(input.selection(c), Some((0, 1)));
            });
            press(cx, "enter", false);
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let Phase::Bindings(form) = &p.phase else {
                    panic!("explicit Enter must open existing Confirm v2 typed configuration");
                };
                assert!(!form.editing() && form.controls(c)[0].is_focused(w));
                assert_eq!(p.target.slot, slot);
            });
            let back = cx
                .debug_bounds("picker-configuration-back")
                .expect("Back from typed Configure");
            cx.simulate_click(back.center(), Default::default());
            settle(cx);
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("Back restores the same version query");
                };
                assert!(search.is_focused(w) && input.focus_handle(c) == search);
                assert_eq!(input.value(c), "system.confirm@2");
                assert_eq!(input.selection(c), Some((0, 1)));
                assert_eq!(p.target.slot, slot);
            });
            press(cx, "escape", false);
            cx.update(|_, c| {
                let s = studio.read(c);
                let draft = s.document.editable().unwrap();
                assert!(s.no_open_form());
                assert_eq!(
                    (draft.workflow_bytes(), draft.editor().history_state()),
                    original
                );
            });
        }
    }

    #[gpui::test]
    fn picker_returns_from_live_result_to_exact_search_before_typed_trim(cx: &mut TestAppContext) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height, dark) in [
            (Locale::En, 1320., 820., false),
            (Locale::Vi, 352., 320., true),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let mut fixture: serde_json::Value =
                serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
            fixture["body"].as_array_mut().unwrap().truncate(1);
            fixture["body"][0]["outputs"]["text"] = serde_json::json!("local");
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
            else {
                panic!("SETUP: typed editable workflow");
            };
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
            });
            cx.simulate_accessibility_activation();
            settle(cx);
            press(cx, "a", false);
            cx.simulate_input("text.");
            press(cx, "home", false);
            press(cx, "shift-right", false);
            let (search, result, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("SETUP: normal Picker Search");
                };
                assert!(input.focus_handle(c).is_focused(w));
                assert_eq!(input.selection(c), Some((0, 1)));
                let second = p
                    .search_results(c)
                    .into_iter()
                    .filter(|entry| entry.can_insert())
                    .nth(1)
                    .expect("SETUP: real text discovery subset");
                let d = s.document.editable().unwrap();
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Dialog"
                        && node["aria"]["keyboard_shortcut"] == "Control+Up"
                }));
                (
                    input.focus_handle(c),
                    p.result_focus(second).clone(),
                    p.target.slot.clone(),
                    (d.workflow_bytes(), d.editor().history_state()),
                )
            });
            press(cx, "tab", false);
            press(cx, "ctrl-up", false);
            cx.update(|w, c| {
                assert!(studio.read(c).picker.as_ref().unwrap().group.is_focused(w));
            });
            for _ in 0..2 {
                press(cx, "tab", false);
            }
            let offset = cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert!(result.is_focused(w) && result.is_rendered(w));
                p.results_scroll.offset()
            });
            press(cx, "ctrl-up", true);
            cx.update(|w, _| assert!(result.is_focused(w)));
            press(cx, "ctrl-up", false);
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("focus return cannot choose a result");
                };
                assert!(search.is_focused(w) && search.is_rendered(w));
                assert_eq!(input.focus_handle(c), search);
                assert_eq!(input.value(c), "text.");
                assert_eq!(input.selection(c), Some((0, 1)));
                assert_eq!(p.results_scroll.offset(), offset);
                assert_eq!(p.target.slot, slot);
                let d = s.document.editable().unwrap();
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
            press(cx, "ctrl-a", false);
            cx.simulate_input("text.trim");
            press(cx, "home", false);
            press(cx, "shift-right", false);
            press(cx, "enter", false);
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let Phase::Bindings(form) = &p.phase else {
                    panic!("subsequent explicit query activates the stock typed Trim form");
                };
                assert!(form.controls(c)[0].is_focused(w) && !form.editing());
                assert_eq!(p.target.slot, slot);
            });
            let back = cx
                .debug_bounds("picker-configuration-back")
                .expect("typed Configure can return to live results without closing the Picker");
            let cancel = cx
                .debug_bounds("cancel-insert")
                .expect("Cancel still exits");
            assert!(back.size.width > px(0.) && back.size.height > px(0.));
            assert!(back.right() <= px(width) && back.bottom() <= px(height));
            assert!(!back.intersects(&cancel));
            if dark {
                cx.simulate_click(back.center(), Default::default());
                settle(cx);
            } else {
                // The way back stands in the head, before the first field.
                press(cx, "shift-tab", false);
                cx.update(|w, c| {
                    let s = studio.read(c);
                    assert!(
                        s.configuration_back_focus(w, c)
                            .is_some_and(|back| back.is_focused(w))
                    );
                });
                press(cx, "enter", false);
            }
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("Back returns to Search without staging or closing");
                };
                assert!(search.is_focused(w) && input.focus_handle(c) == search);
                assert_eq!(input.value(c), "text.trim");
                assert_eq!(input.selection(c), Some((0, 1)));
                assert_eq!(p.target.slot, slot);
            });
            for _ in 0..2 {
                press(cx, "tab", false);
            }
            let exact_row = cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let row = p.results.get(&("text.trim", 1)).unwrap().clone();
                assert!(row.is_focused(w));
                row
            });
            press(cx, "enter", false);
            let back = cx.debug_bounds("picker-configuration-back").unwrap();
            cx.simulate_click(back.center(), Default::default());
            settle(cx);
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert!(p.searching() && exact_row.is_focused(w) && exact_row.is_rendered(w));
                assert_eq!(p.phase.focus_handle(c), search);
                assert_eq!(p.value(c), "text.trim");
                assert_eq!(p.target.slot, slot);
            });
            press(cx, "escape", false);
            cx.update(|_, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.no_open_form());
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }

    #[gpui::test]
    fn picker_cancel_from_live_typed_configuration_closes_to_original_caller(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height, pointer) in [
            (Locale::En, 1320., 820., false),
            (Locale::Vi, 352., 320., true),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let mut fixture: serde_json::Value =
                serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
            fixture["body"].as_array_mut().unwrap().truncate(1);
            fixture["body"][0]["outputs"]["text"] = serde_json::json!("local");
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
            else {
                panic!("canonical in-memory typed fixture");
            };
            cx.simulate_resize(size(px(width), px(height)));
            let origin = studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(pointer, c);
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.activate_window();
                w.focus(&s.focus, c);
                s.focus.clone()
            });
            settle(cx);
            let snapshot = |s: &Studio, _: &App| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.selected.clone(),
                    draft.editor().history_state(),
                    draft.editor().undo_depth(),
                )
            };
            let before = studio.read_with(cx, snapshot);
            let session = studio.read_with(cx, |s, _| s.document_session.clone());
            press(cx, "a", false);
            cx.simulate_input("text.trim");
            press(cx, "enter", false);
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Bindings(form) = &p.phase else {
                    panic!("actual typed Insert configuration");
                };
                assert!(!form.editing() && form.controls(c)[0].is_focused(w));
                assert!(s.configuration_back_focus(w, c).is_some());
                assert!(p.cancel.is_rendered(w));
                assert_eq!(snapshot(s, c), before);
            });
            let back = cx.debug_bounds("picker-configuration-back").unwrap();
            let cancel = cx.debug_bounds("cancel-insert").unwrap();
            assert!(!cancel.intersects(&back));
            if pointer {
                assert!(cancel.size.width > px(0.) && cancel.size.height > px(0.));
                assert!(cancel.right() <= px(width) && cancel.bottom() <= px(height));
                cx.simulate_click(cancel.center(), Default::default());
                settle(cx);
            } else {
                press(cx, "escape", false);
            }
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(
                    s.no_open_form(),
                    "Cancel closes, rather than returning to live results"
                );
                assert!(origin.is_focused(w) && origin.is_rendered(w));
                assert!(Rc::ptr_eq(&s.document_session, &session));
                assert_eq!(snapshot(s, c), before);
            });
            assert!(cx.debug_bounds("picker-configuration-back").is_none());
            assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
        }
    }
}
