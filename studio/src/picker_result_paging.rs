//! Page the Picker's painted authoring results without choosing an Action.
use super::*;

fn landing(
    stops: &[(usize, Pixels)],
    current: usize,
    backward: bool,
    page: Pixels,
) -> Option<usize> {
    if page <= px(0.) || stops.windows(2).any(|pair| pair[0].1 >= pair[1].1) {
        return None;
    }
    let at = stops.iter().position(|(index, _)| *index == current)?;
    let y = stops[at].1;
    let mut nearest = None;
    let mut candidate = None;
    let mut consider = |(index, next): (usize, Pixels)| {
        nearest.get_or_insert(index);
        let distance = if backward { y - next } else { next - y };
        if distance < px(0.) || distance > page {
            return false;
        }
        candidate = Some(index);
        true
    };
    if backward {
        for &row in stops[..at].iter().rev() {
            if !consider(row) {
                break;
            }
        }
    } else {
        for &row in &stops[at + 1..] {
            if !consider(row) {
                break;
            }
        }
    }
    // A large intervening set of passive rows must not strand keyboard focus.
    candidate.or(nearest)
}

impl Studio {
    pub(super) fn page_picker_result(
        &self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let backward = match event.keystroke.key.as_str() {
            "pageup" => true,
            "pagedown" => false,
            _ => return,
        };
        if event.is_held
            || event.keystroke.modifiers.modified()
            || !window.is_window_active()
            || self.file_busy
        {
            return;
        }
        let Some(picker) = self.picker.as_ref().filter(|p| {
            p.searching()
                && !p.family_menu_open
                && p.action_preview.is_none()
                && !p.is_composing(cx)
        }) else {
            return;
        };
        let scroll = &picker.results_scroll;
        let viewport = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
        let aperture = scroll.bounds().intersect(&viewport);
        if aperture.size.width <= px(0.)
            || aperture.size.height <= px(0.)
            || scroll.max_offset().y <= px(0.)
        {
            return;
        }
        let results = picker.search_results(cx);
        // Use the same live Search subtree as Ctrl+Up; do not trust a
        // retained row callback or relabel the Search field as a result.
        let Some(current) = results.iter().position(|row| {
            if !row.can_insert() {
                return false;
            }
            let focus = picker.result_focus(row);
            focus.is_focused(window) && focus.is_rendered(window)
        }) else {
            return;
        };
        let offset = scroll.offset();
        let Some(mut source) = scroll.bounds_for_item(picker_list::result_slot(&results, current))
        else {
            return;
        };
        source.origin += offset;
        if source.size.width <= px(0.)
            || source.size.height <= px(0.)
            || !source.intersects(&aperture)
        {
            return;
        }
        let stops = results
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                if !row.can_insert() || !picker.result_focus(row).is_rendered(window) {
                    return None;
                }
                let bounds = scroll.bounds_for_item(picker_list::result_slot(&results, index))?;
                (bounds.size.width > px(0.) && bounds.size.height > px(0.))
                    .then_some((index, bounds.origin.y))
            })
            .collect::<Vec<_>>();
        let Some(index) = landing(&stops, current, backward, aperture.size.height) else {
            return;
        };
        let target = picker.result_focus(results[index]);
        window.prevent_default();
        cx.stop_propagation();
        self.reveal_picker_result(picker, &results, index);
        window.focus(target, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pager_skips_passive_slots_and_declines_exhausted_direction() {
        let stops = [
            (0, px(0.)),
            (2, px(76.)),
            (4, px(145.)),
            (8, px(349.)),
            (9, px(401.)),
        ];
        assert_eq!(landing(&stops, 0, false, px(149.)), Some(4));
        assert_eq!(landing(&stops, 4, true, px(149.)), Some(0));
        assert_eq!(landing(&stops, 4, false, px(149.)), Some(8));
        assert_eq!(landing(&stops, 8, false, px(149.)), Some(9));
        assert_eq!(landing(&stops, 9, false, px(149.)), None);
        assert_eq!(landing(&stops, 0, true, px(149.)), None);
        assert_eq!(landing(&stops, 1, false, px(149.)), None);
        assert_eq!(landing(&stops, 0, false, px(0.)), None);
        assert_eq!(
            landing(&[(0, px(1.)), (1, px(1.))], 0, false, px(149.)),
            None
        );
    }
}

#[cfg(all(test, debug_assertions, target_os = "linux"))]
mod mounted {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    fn settle(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|w, app| {
            w.simulate_next_frame(app);
            w.refresh();
            w.draw(app).clear(app);
        });
        cx.run_until_parked();
    }

    fn key(cx: &mut VisualTestContext, value: &'static str, held: bool) {
        let keystroke = gpui::Keystroke::parse(value).unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: held,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        settle(cx);
    }

    fn assert_passive_rows(
        window: &mut Window,
        locale: Locale,
        entries: impl IntoIterator<Item = &'static Entry>,
    ) {
        let ax: serde_json::Value =
            serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
        let nodes = ax["nodes"].as_object().unwrap();
        let reason = locale.label(Msg::Source(
            "Catalog reference only. You cannot add or configure this action in Studio.",
            "Chỉ để tham khảo. Không thể thêm hoặc cấu hình hành động này trong Studio.",
        ));
        for entry in entries {
            assert!(!entry.can_insert());
            let name = format!(
                "{} · {} · {}",
                locale.label(entry.title),
                locale.label(entry.group.labels()),
                locale.label(Msg::ViewOnly),
            );
            let row = nodes
                .values()
                .find(|node| node["aria"]["label"] == name)
                .expect("a row that says what it is");
            assert_eq!(row["aria"]["role"], "Label");
            assert_eq!(row["aria"]["description"], reason);
        }
    }

    #[gpui::test]
    fn a_view_only_result_list_shows_whole_and_the_search_goes_on(cx: &mut TestAppContext) {
        const PASSIVE_QUERY: &str = "verify navigation";
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height, dark) in [
            (Locale::En, 1320., 820., false),
            // The least window the program has.
            (Locale::Vi, 640., 430., true),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_accessibility_activation();
            let mut fixture: serde_json::Value =
                serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
            fixture["body"].as_array_mut().unwrap().truncate(1);
            fixture["body"][0]["outputs"]["text"] = serde_json::json!("local");
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
            else {
                panic!("SETUP: typed authoring workflow");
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
            key(cx, "a", false);
            cx.simulate_input(PASSIVE_QUERY);
            key(cx, "home", false);
            key(cx, "shift-right", false);
            let (search, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("SETUP: native Picker Search");
                };
                assert!(input.focus_handle(c).is_focused(w));
                assert_eq!(input.value(c), PASSIVE_QUERY);
                assert_eq!(input.selection(c), Some((0, 1)));
                let entries = p.search_results(c);
                for id in ["browser.back", "browser.forward"] {
                    assert!(entries.iter().any(|entry| entry.id == id));
                }
                assert!(entries.iter().all(|entry| !entry.can_insert()));
                let d = s.document.editable().unwrap();
                (
                    input.focus_handle(c),
                    p.target.slot.clone(),
                    (d.workflow_bytes(), d.editor().history_state()),
                )
            });
            assert!(cx.debug_bounds("commit-insert").is_none());
            // No row of such a list takes the keyboard, so nothing may lie
            // outside of what shows.
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert_eq!(p.results_scroll.max_offset().y, px(0.));
                assert!(p.search_stops(w, c).is_empty());
                assert_passive_rows(w, locale, p.search_results(c));
            });
            // Neither the arrows nor Enter leave the field or change a thing.
            for press in ["down", "pagedown", "enter", "pageup", "up"] {
                key(cx, press, false);
            }
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("reading must never stage an action");
                };
                assert!(input.focus_handle(c) == search && search.is_focused(w));
                assert_eq!(input.value(c), PASSIVE_QUERY);
                let d = s.document.editable().unwrap();
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });

            key(cx, "ctrl-a", false);
            cx.simulate_input("browser.");
            settle(cx);
            let first = cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert!(p.searching() && search.is_focused(w));
                assert_eq!(p.value(c), "browser.");
                let results = p.search_results(c);
                assert!(results.len() > 4, "the broad Browser list stays long");
                if height == 430. {
                    assert!(p.results_scroll.max_offset().y > px(0.));
                }
                assert!(results.iter().all(|entry| !library::runs(entry)));
                assert!(results.iter().any(|entry| {
                    entry.id == crate::catalog::BROWSER_WAIT_ID && entry.can_insert()
                }));
                for id in ["browser.back", "browser.forward", "browser.reload"] {
                    assert!(
                        results
                            .iter()
                            .any(|entry| entry.id == id && !entry.can_insert())
                    );
                }
                let (insertable, passive): (Vec<_>, Vec<_>) =
                    results.into_iter().partition(|entry| entry.can_insert());
                assert_passive_rows(w, locale, passive);
                let stops: Vec<_> = insertable
                    .iter()
                    .map(|entry| p.result_focus(entry).clone())
                    .collect();
                assert_eq!(p.search_stops(w, c), stops);
                stops.into_iter().next().unwrap()
            });
            key(cx, "down", false);
            cx.update(|w, _| assert!(first.is_focused(w)));
            key(cx, "up", false);
            cx.update(|w, _| assert!(search.is_focused(w)));

            // Go on with the same native Search, then
            // explicitly configure one truly supported action and cancel it.
            key(cx, "ctrl-a", false);
            cx.simulate_input("text.trim");
            settle(cx);
            key(cx, "enter", false);
            cx.update(|_, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert!(matches!(p.phase, Phase::Bindings(_)));
                assert_eq!(p.target.slot, slot);
            });
            key(cx, "escape", false);
            cx.update(|_, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.picker.is_none());
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }

    #[gpui::test]
    fn picker_pages_eligible_rows_without_staging_or_rewriting_search(cx: &mut TestAppContext) {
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
                panic!("SETUP: typed authoring example");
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
            key(cx, "a", false);
            // The canonical catalog ignores token boundaries without
            // replacing the raw Hero query or its character selection.
            cx.simulate_input(" ");
            key(cx, "home", false);
            key(cx, "shift-right", false);
            let (search, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("stock Search");
                };
                assert!(input.focus_handle(c).is_focused(w));
                assert_eq!(input.selection(c), Some((0, 1)));
                let results = p.search_results(c);
                assert!(results.iter().any(|entry| !entry.can_insert()));
                assert!(results.iter().filter(|entry| entry.can_insert()).count() > 4);
                assert!(p.results_scroll.max_offset().y > px(0.));
                let d = s.document.editable().unwrap();
                (
                    input.focus_handle(c),
                    p.target.slot.clone(),
                    (d.workflow_bytes(), d.editor().history_state()),
                )
            });
            // Search and the filter precede the first real result.
            for _ in 0..2 {
                key(cx, "tab", false);
            }
            let cursor = |cx: &mut VisualTestContext| {
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let p = s.picker.as_ref().unwrap();
                    assert!(p.searching() && p.action_preview.is_none());
                    assert_eq!(p.target.slot, slot);
                    assert_eq!(p.phase.focus_handle(c), search);
                    assert_eq!(p.value(c), " ");
                    let Phase::Search(input) = &p.phase else {
                        panic!("same Search phase");
                    };
                    assert_eq!(input.selection(c), Some((0, 1)));
                    let d = s.document.editable().unwrap();
                    assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
                    let index = p
                        .search_results(c)
                        .iter()
                        .position(|entry| {
                            entry.can_insert()
                                && p.result_focus(entry).is_focused(w)
                                && p.result_focus(entry).is_rendered(w)
                        })
                        .expect("the focused item is an actual authorable row");
                    let slot = picker_list::result_slot(&p.search_results(c), index);
                    let mut row = p.results_scroll.bounds_for_item(slot).unwrap();
                    row.origin += p.results_scroll.offset();
                    assert!(row.intersects(&p.results_scroll.bounds()));
                    (index, p.results_scroll.offset())
                })
            };
            let start = cursor(cx);
            key(cx, "pageup", false);
            assert_eq!(cursor(cx), start, "no wrap at the first result");
            key(cx, "pagedown", true);
            assert_eq!(cursor(cx), start, "held PageDown has no second command");
            key(cx, "pagedown", false);
            let next = cursor(cx);
            assert!(next.0 > start.0);
            key(cx, "pageup", false);
            assert!(cursor(cx).0 < next.0);
            key(cx, "escape", false);
            cx.update(|_, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.picker.is_none());
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }
}
