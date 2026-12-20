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

pub(super) fn scrollable_passive_results(results: &[&Entry]) -> bool {
    // The existing Picker results viewport is scrollable when it has
    // more than four rows. Never add a second stop among actionable rows.
    results.len() > 4 && results.iter().all(|row| !row.can_insert())
}

impl Studio {
    pub(super) fn scroll_passive_picker_results(
        &self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.is_held
            || event.keystroke.modifiers.modified()
            || !window.is_window_active()
            || self.file_busy
        {
            return false;
        }
        let Some(picker) = self.picker.as_ref().filter(|p| {
            p.searching()
                && p.action_preview.is_none()
                && !p.family_menu_open
                && !p.is_composing(cx)
                && p.passive_results.is_focused(window)
                && p.passive_results.is_rendered(window)
                && scrollable_passive_results(&p.search_results(cx))
        }) else {
            return false;
        };
        let scroll = &picker.results_scroll;
        let limit = scroll.max_offset().y;
        let viewport = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
        let aperture = scroll.bounds().intersect(&viewport);
        if limit <= px(0.) || aperture.size.width <= px(0.) || aperture.size.height <= px(0.) {
            return false;
        }
        let offset = scroll.offset();
        let y = match event.keystroke.key.as_str() {
            "pageup" => offset.y + aperture.size.height,
            "pagedown" => offset.y - aperture.size.height,
            "home" => px(0.),
            "end" => -limit,
            _ => return false,
        };
        window.prevent_default();
        cx.stop_propagation();
        scroll.set_offset(point(offset.x, y.clamp(-limit, px(0.))));
        cx.notify();
        true
    }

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
        let Some(mut source) = scroll.bounds_for_item(current) else {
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
                let bounds = scroll.bounds_for_item(index)?;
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
        scroll.scroll_to_item(index);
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

    #[gpui::test]
    fn picker_pages_a_view_only_result_list_then_returns_to_exact_search(cx: &mut TestAppContext) {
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
                s.apply_theme(dark, c);
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
            });
            settle(cx);
            key(cx, "a", false);
            cx.simulate_input("browser.");
            key(cx, "home", false);
            key(cx, "shift-right", false);
            let (search, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("SETUP: native Picker Search");
                };
                assert!(input.focus_handle(c).is_focused(w));
                assert_eq!(input.value(c), "browser.");
                assert_eq!(input.selection(c), Some((0, 1)));
                let entries = p.search_results(c);
                assert!(
                    entries.len() > 4 && entries.iter().all(|entry| !entry.can_insert()),
                    "SETUP: a canonical Browser query yields only passive results"
                );
                assert!(entries.iter().any(|entry| entry.id == "browser.reload"));
                assert!(p.results_scroll.max_offset().y > px(0.));
                let d = s.document.editable().unwrap();
                (
                    input.focus_handle(c),
                    p.target.slot.clone(),
                    (d.workflow_bytes(), d.editor().history_state()),
                )
            });
            assert!(cx.debug_bounds("commit-insert").is_none());
            let area = cx
                .debug_bounds("picker-search-aperture")
                .expect("a scrollable view-only Picker list needs a native keyboard reading stop");
            assert!(area.size.width > px(0.) && area.size.height > px(0.));
            let dialog = cx
                .debug_bounds("insert-picker")
                .expect("mounted Picker dialog");
            let cancel = cx
                .debug_bounds("cancel-insert")
                .expect("mounted Picker Cancel");
            assert!(
                area.right() <= px(width) && area.bottom() <= px(height),
                "Picker list must fit the {width}×{height} viewport (dark={dark}); list={area:?}, dialog={dialog:?}, cancel={cancel:?}"
            );
            assert!(
                area.bottom() <= cancel.top() && cancel.bottom() <= px(height),
                "Picker results must leave the Cancel footer reachable: list={area:?}, cancel={cancel:?}"
            );
            for _ in 0..3 {
                key(cx, "tab", false);
            }
            let passive_focus = cx.update(|w, c| {
                let focus = w.focused(c).expect("native view-only results focus");
                let p = studio.read(c).picker.as_ref().unwrap();
                assert!(
                    focus.is_rendered(w)
                        && focus != search
                        && focus != p.group
                        && focus != p.language
                        && focus != p.cancel
                );
                let ax: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let label = locale.label(Msg::Source("View-only results", "Kết quả chỉ xem"));
                assert!(
                    ax["nodes"]
                        .as_object()
                        .unwrap()
                        .values()
                        .any(|n| n["aria"]["role"] == "List" && n["aria"]["label"] == label)
                );
                let entry = p
                    .search_results(c)
                    .into_iter()
                    .next()
                    .expect("a real passive Browser entry at the top of the mounted list");
                assert!(!entry.can_insert());
                let row_label = format!(
                    "{} · {} · {}",
                    locale.label(entry.title),
                    locale.label(entry.group.labels()),
                    locale.label(Msg::ViewOnly),
                );
                let reason = locale.label(Msg::Source(
                    "Catalog reference only. You cannot add or configure this action in Studio.",
                    "Chỉ để tham khảo. Không thể thêm hoặc cấu hình hành động này trong Studio.",
                ));
                let row = ax["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .find(|node| node["aria"]["label"] == row_label)
                    .expect("exact passive action has its own accessible support disclosure");
                assert_eq!(row["aria"]["role"], "ListItem");
                assert_eq!(row["aria"]["description"], reason);
                focus
            });
            let offset = |cx: &mut VisualTestContext| {
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let p = s.picker.as_ref().unwrap();
                    let Phase::Search(input) = &p.phase else {
                        panic!("reading must never stage an action");
                    };
                    let d = s.document.editable().unwrap();
                    assert!(passive_focus.is_focused(w));
                    assert_eq!(input.focus_handle(c), search);
                    assert_eq!(input.value(c), "browser.");
                    assert_eq!(input.selection(c), Some((0, 1)));
                    assert_eq!(p.target.slot, slot);
                    assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
                    p.results_scroll.offset().y
                })
            };
            let _start = offset(cx);
            key(cx, "home", false);
            assert_eq!(offset(cx), px(0.));
            key(cx, "pagedown", true);
            assert_eq!(
                offset(cx),
                px(0.),
                "held paging does not issue a second command"
            );
            key(cx, "pagedown", false);
            assert!(offset(cx) < px(0.));
            key(cx, "end", false);
            let end = offset(cx);
            cx.update(|_, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert_eq!(end, -p.results_scroll.max_offset().y);
                let mut last = p
                    .results_scroll
                    .bounds_for_item(p.search_results(c).len() - 1)
                    .unwrap();
                last.origin += p.results_scroll.offset();
                assert!(last.intersects(&p.results_scroll.bounds()));
            });
            key(cx, "enter", false);
            assert_eq!(offset(cx), end);
            key(cx, "pageup", false);
            assert!(offset(cx) > end);
            for _ in 0..3 {
                key(cx, "shift-tab", false);
            }
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert!(search.is_focused(w) && search.is_rendered(w));
                let Phase::Search(input) = &p.phase else {
                    panic!("normal Search has been restored");
                };
                assert_eq!(input.value(c), "browser.");
                assert_eq!(input.selection(c), Some((0, 1)));
            });
            // Leave passive browsing through the same native Search, then
            // explicitly configure one truly supported action and cancel it.
            key(cx, "ctrl-a", false);
            cx.simulate_input("text.trim");
            settle(cx);
            cx.update(|w, _| assert!(!passive_focus.is_rendered(w)));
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
            // Search, group and language still precede the first real result.
            for _ in 0..3 {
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
                    let mut row = p.results_scroll.bounds_for_item(index).unwrap();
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
