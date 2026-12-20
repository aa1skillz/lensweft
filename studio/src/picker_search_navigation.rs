//! Return from a live Picker result to the same native Search input.
use super::*;

impl Studio {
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
        let on_result = picker
            .search_results(cx)
            .iter()
            .enumerate()
            .any(|(index, row)| {
                if !row.can_insert() {
                    return false;
                }
                let focus = picker.result_focus(row);
                focus.is_focused(window)
                    && focus.is_rendered(window)
                    && scroll.bounds_for_item(index).is_some_and(|mut bounds| {
                        bounds.origin += scroll.offset();
                        bounds.size.width > px(0.)
                            && bounds.size.height > px(0.)
                            && bounds.intersects(&aperture)
                    })
            });
        if !on_result {
            return;
        }
        // Keep the same Hero entity and selection. Never clear the filter,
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
            for _ in 0..3 {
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
            press(cx, "enter", false);
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let Phase::Bindings(form) = &p.phase else {
                    panic!("subsequent explicit query activates the stock typed Trim form");
                };
                assert!(form.controls(c)[0].is_focused(w) && !form.editing());
                assert_eq!(p.target.slot, slot);
            });
            press(cx, "escape", false);
            cx.update(|_, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.picker.is_none());
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }
}
