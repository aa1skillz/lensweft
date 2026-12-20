//! AccessKit properties for the existing Library status row.
use super::*;
use gpui::{
    Bounds, Element, GlobalElementId, InspectorElementId, LayoutId, Pixels,
    accesskit::{Live, Node},
};

/// Registry inventory is descriptive, not eligibility to insert or run.
pub(super) fn catalog_inventory(locale: Locale) -> String {
    use lensweft_catalog::{ENTRIES, Kind};
    let (actions, controls) =
        ENTRIES
            .iter()
            .fold((0, 0), |(actions, controls), entry| match &entry.kind {
                Kind::Action(_) => (actions + 1, controls),
                Kind::Control(_) => (actions, controls + 1),
            });
    let noun = |count, one_en, many_en, vi| {
        locale.label(Msg::Source(if count == 1 { one_en } else { many_en }, vi))
    };
    format!(
        "{}: {} {} · {} {}",
        locale.label(Msg::Source("Catalog", "Danh mục")),
        locale.quantity(actions),
        noun(actions, "action", "actions", "hành động"),
        locale.quantity(controls),
        noun(controls, "control", "controls", "điều khiển"),
    )
}

/// Count only catalog capabilities. A match never grants permission to execute.
pub(super) fn library_matches(locale: Locale, entries: &[&Entry], listed: usize) -> String {
    let matching = entries.len();
    let view_only = entries.iter().filter(|entry| !entry.can_insert()).count();
    let matches = format!(
        "{} / {} {}",
        locale.quantity(matching),
        locale.quantity(listed),
        locale.label(Msg::Source(
            "Library actions match",
            "hành động trong thư viện phù hợp",
        )),
    );
    if view_only == 0 {
        matches
    } else {
        format!(
            "{} {} · {matches}",
            locale.quantity(view_only),
            locale.label(Msg::ViewOnly),
        )
    }
}

pub(super) fn library_inventory(theme: Theme, text: String) -> impl IntoElement {
    InventoryStatus(
        div()
            .id("library-catalog-inventory")
            .debug_selector(|| "library-catalog-inventory".into())
            .role(Role::Status)
            .aria_label(text.clone())
            .flex_none()
            .min_w_0()
            .px_2()
            .truncate()
            .text_size(px(metrics::CAPTION))
            .text_color(rgb(theme.muted))
            .tooltip(super::super::commands::tip(theme, &text))
            .child(text),
    )
}

// The pinned GPUI Div does not have an aria-live builder. Forward its stock
// layout/paint, adding only explicit polite/atomic metadata on the same ID.
struct InventoryStatus(Stateful<Div>);

impl Element for InventoryStatus {
    type RequestLayoutState = <Stateful<Div> as Element>::RequestLayoutState;
    type PrepaintState = <Stateful<Div> as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        Element::id(&self.0)
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        self.0.source_location()
    }

    fn a11y_role(&self) -> Option<Role> {
        self.0.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut Node) {
        self.0.write_a11y_info(node);
        node.set_live(Live::Polite);
        node.set_live_atomic();
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.0.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.0.prepaint(id, inspector, bounds, state, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0
            .paint(id, inspector, bounds, state, prepaint, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_summary_separates_view_only_from_authorable_matches() {
        for locale in [Locale::En, Locale::Vi] {
            let all = Filter {
                locale,
                group: None,
            }
            .results("");
            let locked = *all.iter().find(|e| !e.can_insert()).unwrap();
            let writable = *all.iter().find(|e| e.can_insert()).unwrap();
            let view = locale.label(Msg::ViewOnly);
            let mixed = library_matches(locale, &[locked, writable], all.len());
            assert!(mixed.starts_with(&format!("{} {view}", locale.quantity(1))));
            assert!(!library_matches(locale, &[writable], all.len()).contains(view));
            assert!(!library_matches(locale, &[], all.len()).contains(view));
        }
    }

    #[test]
    fn library_inventory_live_status_is_explicitly_polite_and_atomic() {
        let status = InventoryStatus(
            div()
                .id("sample-inventory")
                .role(Role::Status)
                .aria_label("Sample"),
        );
        let mut node = Node::new(status.a11y_role().unwrap());
        status.write_a11y_info(&mut node);
        assert_eq!(node.label(), Some("Sample"));
        assert_eq!(node.live(), Some(Live::Polite));
        assert!(node.is_live_atomic());
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn library_inventory_tracks_search_with_one_status_and_retains_an_action_row(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::VisualTestContext;

        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height, dark) in [
            (Locale::En, 1320., 820., false),
            (Locale::Vi, 352., 320., true),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                w.activate_window();
                c.notify();
            });
            cx.simulate_accessibility_activation();
            cx.run_until_parked();

            let toggle_library = |cx: &mut VisualTestContext| {
                cx.simulate_keystrokes("ctrl-k");
                cx.simulate_input("view.actions");
                cx.simulate_keystrokes("enter");
                cx.run_until_parked();
            };
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                toggle_library(cx);
            }
            toggle_library(cx);
            let read_status = |cx: &mut VisualTestContext, expected: &str| {
                cx.update(|w, _| {
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    let mut matching = tree["nodes"].as_object().unwrap().values().filter(|node| {
                        node["aria"]["role"] == "Status" && node["aria"]["label"] == expected
                    });
                    let id = matching.next().expect("Library live status")["accesskit_id"]
                        .as_str()
                        .unwrap()
                        .to_owned();
                    assert!(matching.next().is_none(), "one status for {expected}");
                    id
                })
            };
            let listed = Filter {
                locale,
                group: None,
            }
            .results("")
            .len();
            let (search, wire, history, undo) = cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                assert!(search.is_focused(w));
                let d = s.document.editable().unwrap();
                (
                    search,
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.editor().undo_depth(),
                )
            });
            let initial = read_status(cx, &catalog_inventory(locale));
            let status = cx.debug_bounds("library-catalog-inventory").unwrap();
            assert!(status.size.height > px(0.) && status.size.width > px(0.));
            cx.simulate_input("text.trim");
            cx.run_until_parked();
            let trimmed = Filter {
                locale,
                group: None,
            }
            .results("text.trim");
            assert_eq!(trimmed.len(), 1);
            assert_eq!(
                read_status(cx, &library_matches(locale, &trimmed, listed)),
                initial
            );
            let row = cx.debug_bounds("library-text.trim").unwrap();
            cx.update(|_, c| {
                let viewport = studio.read(c).library_scroll.bounds();
                assert!(row.top() >= viewport.top() && row.bottom() <= viewport.bottom());
            });

            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input("r3-no-such-action");
            cx.run_until_parked();
            assert_eq!(
                read_status(cx, &library_matches(locale, &[], listed)),
                initial
            );
            assert!(cx.debug_bounds("library-text.trim").is_none());

            cx.simulate_keystrokes("ctrl-a backspace");
            cx.run_until_parked();
            assert_eq!(read_status(cx, &catalog_inventory(locale)), initial);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(search.is_focused(w) && s.picker.is_none());
                let d = s.document.editable().unwrap();
                assert_eq!(d.workflow_bytes(), wire);
                assert_eq!(d.editor().history_state(), history);
                assert_eq!(d.editor().undo_depth(), undo);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn compact_library_reflow_reveals_same_committed_single_match_without_moving_search_focus(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::VisualTestContext;

        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(640.), px(430.)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            s.locale = Locale::Vi;
            s.apply_theme(true, c);
            w.activate_window();
            c.notify();
        });
        let draw = |test: &mut VisualTestContext| {
            test.run_until_parked();
            test.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
        };
        draw(test);
        test.simulate_keystrokes("ctrl-k");
        test.simulate_input("view.actions");
        test.simulate_keystrokes("enter");
        draw(test);
        test.simulate_input("text.trim");
        draw(test);
        let check_bounds = |test: &mut VisualTestContext| {
            let row = test
                .debug_bounds("library-text.trim")
                .expect("same exact match");
            let viewport = studio.read_with(test, |s, _| s.library_scroll.bounds());
            assert!(
                row.top() >= viewport.top() && row.bottom() <= viewport.bottom(),
                "exact Search match must be wholly visible after resize: row={row:?}, viewport={viewport:?}"
            );
            viewport
        };
        check_bounds(test);
        let (search, selection, authored, history, undo) = test.update(|w, c| {
            let s = studio.read(c);
            let focus = s.library_search.focus_handle(c);
            assert!(focus.is_focused(w));
            let draft = s.document.editable().unwrap();
            (
                focus,
                s.library_search.selection(c),
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.editor().undo_depth(),
            )
        });

        // The current header already leaves enough space at the original
        // compact reference size. Keep that check, then actually shorten the
        // same mounted drawer to exercise a clipped one-row aperture.
        test.simulate_resize(size(px(352.), px(320.)));
        draw(test);
        check_bounds(test);
        test.simulate_resize(size(px(352.), px(308.)));
        draw(test);
        let viewport = studio.read_with(test, |s, _| {
            let scroll = &s.library_scroll;
            let viewport = scroll.bounds();
            let row = scroll
                .bounds_for_item(1)
                .expect("single match after family heading");
            assert!(
                row.size.height <= viewport.size.height && row.bottom() > viewport.bottom(),
                "setup: the unscrolled result must clip, but its full row must fit"
            );
            viewport
        });
        assert_eq!(check_bounds(test), viewport);
        test.update(|w, c| {
            let s = studio.read(c);
            assert_eq!(s.library_search.focus_handle(c), search);
            assert!(search.is_focused(w));
            assert_eq!(s.library_search.value(c), "text.trim");
            assert_eq!(s.library_search.selection(c), selection);
            assert!(s.library_scroll.offset().y < px(0.));
        });

        // Reading the family heading by scrolling is legitimate. An equal-size
        // viewport callback or caret notification must not undo that wheel.
        test.simulate_event(gpui::ScrollEvent {
            position: viewport.center(),
            modifiers: Default::default(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(80.))),
            ..Default::default()
        });
        draw(test);
        let manual = studio.read_with(test, |s, _| s.library_scroll.offset());
        assert_eq!(manual.y, px(0.), "wheel revealed the family heading");
        studio.update_in(test, |s, w, c| s.viewport_changed(w, c));
        test.simulate_keystrokes("left");
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert_eq!(s.library_scroll.offset(), manual);
            assert!(search.is_focused(w));
            assert_eq!(s.library_search.value(c), "text.trim");
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.workflow_bytes(), authored);
            assert_eq!(draft.editor().history_state(), history);
            assert_eq!(draft.editor().undo_depth(), undo);
            assert!(s.picker.is_none());
        });
    }
}
