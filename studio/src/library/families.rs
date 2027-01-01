//! Family filter and folding for the Library list. View state only: neither
//! choice edits the search text, the workflow or its history.
use super::*;
use crate::catalog::Group;
use crate::studio::picker_family::{category_id, choices};
use crate::ui::menu::{self, Choice};

/// The one row of the filter menu that is not a family.
pub(in crate::studio) const EVERY_ACTION: &str = "every-action";

/// What a filter menu leaves in its list. The Actions panel and the Add popup
/// have the same button and the same rows.
pub(in crate::studio) struct FilterView<'a> {
    pub(in crate::studio) locale: Locale,
    pub(in crate::studio) only: Option<Group>,
    pub(in crate::studio) show_all: bool,
    pub(in crate::studio) open: bool,
    pub(in crate::studio) focus: &'a FocusHandle,
}

impl FilterView<'_> {
    fn name(&self, group: Option<Group>) -> &'static str {
        self.locale.label(match group {
            Some(Group::Data) => Msg::Source("Data", "Dữ liệu"),
            Some(group) => group.labels(),
            None => Msg::Source("All actions", "Mọi hành động"),
        })
    }

    /// The families that have something to show. A family that would leave the
    /// list empty is no choice.
    pub(in crate::studio) fn families(&self, shown: &[&Entry]) -> Vec<Option<Group>> {
        choices(self.locale)
            .into_iter()
            .map(|(group, _)| group)
            .filter(|group| {
                group.is_none()
                    || *group == self.only
                    || shown.iter().any(|entry| Some(entry.group) == *group)
            })
            .collect()
    }

    pub(in crate::studio) fn items(&self, families: &[Option<Group>]) -> Vec<Option<Choice>> {
        families
            .iter()
            .map(|group| {
                Some(Choice {
                    key: category_id(*group).into(),
                    label: self.name(*group).into(),
                    checked: *group == self.only,
                })
            })
            .chain([
                None,
                Some(Choice {
                    key: EVERY_ACTION.into(),
                    label: self.locale.label(SHOW_ALL).into(),
                    checked: self.show_all,
                }),
            ])
            .collect()
    }

    pub(in crate::studio) fn button(&self, id: &'static str, theme: Theme) -> Stateful<Div> {
        let caption = self
            .locale
            .label(Msg::Source("Filter actions", "Lọc hành động"));
        let mut words = format!("{caption}: {}", self.name(self.only));
        if self.show_all {
            words = format!("{words} · {}", self.locale.label(SHOW_ALL));
        }
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Button)
            .aria_label(words.clone())
            .aria_expanded(self.open)
            .track_focus(self.focus)
            .when(!self.open, |button| {
                button.tooltip(super::super::commands::tip(theme, &words))
            })
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(metrics::BUTTON))
            .rounded(px(metrics::CONTROL_RADIUS))
            .border_1()
            .border_color(gpui::transparent_black())
            // The button says that the list is not the usual one.
            .when(self.only.is_some() || self.show_all, |button| {
                button
                    .bg(rgb(theme.selection))
                    .border_color(rgb(theme.accent))
            })
            .hover(move |style| style.bg(rgb(theme.hover)))
            .focus_visible(move |style| style.border_color(rgb(theme.accent)))
            .child(Icon::Filter.glyph(theme.ink))
    }
}

/// Checkmark used by Studio's own choice rows.
pub(in crate::studio) fn check(theme: Theme, on: bool) -> AnyElement {
    match on {
        true => Icon::Check.glyph(theme.ink).into_any_element(),
        false => div().into_any_element(),
    }
}

/// Every family with something in it, in the order of the list.
pub(in crate::studio) fn groups() -> impl Iterator<Item = Group> {
    choices(Locale::En)
        .into_iter()
        .filter_map(|(group, _)| group)
}

/// The view choices, and one stable focus target for each family heading.
pub(in crate::studio) struct Families {
    pub(super) only: Option<Group>,
    pub(super) menu_open: bool,
    pub(super) filter: FocusHandle,
    headings: Vec<FocusHandle>,
}

impl Families {
    pub(in crate::studio) fn new(cx: &mut App) -> Self {
        Self {
            only: None,
            menu_open: false,
            filter: cx.focus_handle().tab_stop(true),
            headings: choices(Locale::En)
                .iter()
                .map(|_| cx.focus_handle())
                .collect(),
        }
    }

    /// Only a folded heading is a Tab stop. An open family is reached
    /// through its first row, as before.
    pub(super) fn heading(&self, group: Group) -> &FocusHandle {
        &self.headings[group as usize]
    }

    /// The family whose heading holds keyboard focus.
    pub(in crate::studio) fn focused(&self, window: &Window) -> Option<Group> {
        choices(Locale::En)
            .iter()
            .filter_map(|(group, _)| *group)
            .find(|group| self.heading(*group).is_focused(window))
    }
}

impl Studio {
    pub(super) fn library_family(&self) -> Option<Group> {
        self.library_families.only
    }

    /// Folding tidies browsing. A search or a single family always shows
    /// every match.
    pub(super) fn library_can_fold(&self, cx: &App) -> bool {
        self.library_family().is_none() && self.library_search.value(cx).trim().is_empty()
    }

    pub(super) fn library_folded(&self, group: Group, cx: &App) -> bool {
        self.choices.closed.contains(&group) && self.library_can_fold(cx)
    }

    pub(super) fn show_all_library_families(&mut self) {
        self.library_families.only = None;
    }

    pub(super) fn fold_library_family(
        &mut self,
        group: Group,
        fold: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.library_search_navigation_current(window, cx)
            || !self.library_can_fold(cx)
            || self.library_folded(group, cx) == fold
        {
            return false;
        }
        if fold {
            self.choose(|choices| choices.closed.push(group));
        } else {
            self.choose(|choices| choices.closed.retain(|one| *one != group));
        }
        window.focus(self.library_families.heading(group), cx);
        self.reveal_library_focus(window, cx);
        true
    }

    /// One button closes every group, and opens them when all are closed.
    pub(super) fn library_fold_all(
        &self,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        self.library_can_fold(cx).then(|| {
            let closed = |s: &Self, cx: &App| {
                let entries = s.library_results(cx);
                entries
                    .iter()
                    .all(|entry| s.library_folded(entry.group, cx))
            };
            let (icon, words) = if closed(self, cx) {
                (
                    Icon::UnfoldAll,
                    Msg::Source("Open all groups", "Mở mọi nhóm"),
                )
            } else {
                (
                    Icon::FoldAll,
                    Msg::Source("Close all groups", "Thu gọn mọi nhóm"),
                )
            };
            let words = self.locale.label(words);
            button(theme, "library-fold-all")
                .debug_selector(|| "library-fold-all".into())
                // Tab goes from the search to the list; a heading folds with Left.
                .tab_stop(false)
                .aria_label(words)
                .tooltip(super::super::commands::tip(theme, words))
                .flex_none()
                .justify_center()
                .w(px(metrics::BUTTON))
                .child(icon.glyph(theme.ink))
                .on_click(cx.listener(move |s, _, w, c| {
                    if !s.library_search_navigation_current(w, c) || !s.library_can_fold(c) {
                        return;
                    }
                    let open = closed(s, c);
                    s.choose(|choices| {
                        choices.closed = if open { Vec::new() } else { groups().collect() };
                    });
                    s.library_scroll.set_offset(point(px(0.), px(0.)));
                    c.notify();
                }))
        })
    }

    /// Left folds the family of the focused row. Right opens a folded family.
    pub(super) fn fold_library_from_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let fold = match event.keystroke.key.as_str() {
            "left" => true,
            "right" => false,
            _ => return false,
        };
        if event.keystroke.modifiers.modified() || event.is_held {
            return false;
        }
        let group = self.library_results(cx).into_iter().find_map(|entry| {
            let heading = self.library_families.heading(entry.group);
            let row = self.library_rows.get(&(entry.id, entry.version));
            (heading.is_focused(window) || row.is_some_and(|row| row.is_focused(window)))
                .then_some(entry.group)
        });
        group.is_some_and(|group| self.fold_library_family(group, fold, window, cx))
    }

    /// The menu closes with its own control, so nothing stays open unseen.
    pub(in crate::studio) fn reconcile_library_family_menu(&mut self, window: &Window) {
        if !self.show_panel(Panel::Actions, window) {
            self.library_families.menu_open = false;
        }
    }

    pub(in crate::studio) fn dismiss_library_family_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !std::mem::take(&mut self.library_families.menu_open) {
            return false;
        }
        if self.library_families.filter.is_rendered(window) {
            window.focus(&self.library_families.filter, cx);
        }
        cx.notify();
        true
    }

    /// The list starts at its top again, with or without the actions that
    /// cannot run yet.
    pub(super) fn turn_every_action(&mut self, cx: &mut Context<Self>) {
        self.library_show_all = !self.library_show_all;
        self.library_scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    /// One menu for what the list leaves out: every family but one, and the
    /// actions that cannot run yet.
    pub(super) fn library_filter(
        &self,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let view = FilterView {
            locale: self.locale,
            only: self.library_family(),
            show_all: self.library_show_all,
            open: self.library_families.menu_open,
            focus: &self.library_families.filter,
        };
        let mut shown = Filter {
            locale: self.locale,
            group: None,
        }
        .results("");
        shown.retain(|entry| self.library_shows(entry));
        let families = view.families(&shown);
        let trigger = view.button("library-filter", theme);
        let items = view.items(&families);
        let studio = cx.entity().downgrade();
        let toggle = studio.clone();
        div()
            .key_context(crate::ui::KIT_SURFACE)
            .flex_none()
            .child(menu::choices(
                "library-family-menu",
                (trigger, view.focus),
                gpui::Anchor::TopRight,
                self.library_families.menu_open,
                items,
                move |open, window, cx| {
                    let open = *open;
                    let _ = toggle.update(cx, |studio, cx| {
                        if !open {
                            studio.dismiss_library_family_menu(window, cx);
                        } else if studio.library_search_navigation_current(window, cx) {
                            studio.library_families.menu_open = true;
                            cx.notify();
                        }
                    });
                },
                move |key, window, cx| {
                    let family = families
                        .iter()
                        .copied()
                        .find(|group| category_id(*group) == key);
                    if family.is_none() && key != EVERY_ACTION {
                        return;
                    }
                    let studio = studio.clone();
                    // The stock menu moves focus while it closes. Settle afterwards on
                    // Search: an Enter release on the trigger would open it again.
                    window.defer(cx, move |window, cx| {
                        let _ = studio.update(cx, |studio, cx| {
                            if !studio.library_search_navigation_current(window, cx) {
                                return;
                            }
                            match family {
                                Some(group) => studio.library_families.only = group,
                                None => studio.turn_every_action(cx),
                            }
                            studio.library_families.menu_open = false;
                            studio.library_scroll.set_offset(point(px(0.), px(0.)));
                            window.focus(&studio.library_search.focus_handle(cx), cx);
                            cx.notify();
                        });
                    });
                },
            ))
    }
}

#[cfg(all(test, debug_assertions, target_os = "linux"))]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};

    fn settle(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|w, app| {
            w.simulate_next_frame(app);
            w.refresh();
            w.draw(app).clear(app);
        });
        cx.run_until_parked();
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let at = cx.debug_bounds(selector).expect(selector).center();
        cx.simulate_click(at, Default::default());
        settle(cx);
    }

    fn press(cx: &mut VisualTestContext, key: &'static str) {
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        settle(cx);
    }

    fn mount(
        cx: &mut TestAppContext,
        locale: Locale,
        (width, height): (f32, f32),
        dark: bool,
    ) -> (Entity<Studio>, &mut VisualTestContext) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(width), px(height)));
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            w.activate_window();
            c.notify();
        });
        cx.simulate_accessibility_activation();
        settle(cx);
        if !cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.actions");
            cx.simulate_keystrokes("enter");
            settle(cx);
        }
        (studio, cx)
    }

    fn unchanged(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (Vec<u8>, usize) {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            (draft.workflow_bytes(), draft.editor().undo_depth())
        })
    }

    #[gpui::test]
    fn folding_a_family_hides_its_rows_from_view_and_keyboard(cx: &mut TestAppContext) {
        let (studio, cx) = mount(cx, Locale::En, (1320., 820.), false);
        toggle_every_action(&studio, cx);
        let before = unchanged(&studio, cx);
        let all = studio.read_with(cx, |s, c| s.library_stops(c).count());
        let system = studio.read_with(cx, |s, c| {
            s.library_results(c)
                .iter()
                .filter(|e| e.group == Group::System && e.can_insert())
                .count()
        });
        assert!(cx.debug_bounds("library-system.log").is_some());
        click(cx, "library-family-fold-System");
        assert!(cx.debug_bounds("library-system.log").is_none());
        assert!(cx.debug_bounds("library-family-fold-System").is_some());
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.library_families.heading(Group::System).is_focused(w));
            // The heading replaces its rows as one keyboard stop.
            assert_eq!(s.library_stops(c).count(), all - system + 1);
            let (slot, first) = s.library_stops(c).next().unwrap();
            assert!(slot == 0 && first.is_focused(w));
        });
        // The next stop is the first row of the next open family.
        press(cx, "down");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.library_stops(c).nth(1).unwrap().1.is_focused(w));
        });
        press(cx, "up");
        press(cx, "enter");
        assert!(cx.debug_bounds("library-system.log").is_some());
        assert_eq!(unchanged(&studio, cx), before);
        assert!(studio.read_with(cx, |s, _| s.no_open_form()));
    }

    #[gpui::test]
    fn arrow_keys_fold_and_open_the_focused_family(cx: &mut TestAppContext) {
        let (studio, cx) = mount(cx, Locale::Vi, (1024., 768.), true);
        toggle_every_action(&studio, cx);
        cx.update(|w, c| w.focus(&studio.read(c).library_rows[&("system.log", 1)].clone(), c));
        settle(cx);
        press(cx, "left");
        assert!(cx.debug_bounds("library-system.log").is_none());
        press(cx, "left"); // Already folded.
        assert!(cx.debug_bounds("library-system.log").is_none());
        press(cx, "right");
        assert!(cx.debug_bounds("library-system.log").is_some());
    }

    #[gpui::test]
    fn a_family_heading_is_a_full_keyboard_stop(cx: &mut TestAppContext) {
        let (studio, cx) = mount(cx, Locale::En, (1320., 820.), false);
        toggle_every_action(&studio, cx);
        let before = unchanged(&studio, cx);
        let on = |cx: &mut VisualTestContext, group| {
            cx.update(|w, c| studio.read(c).library_families.focused(w) == Some(group))
        };
        click(cx, "library-family-fold-System");
        // Canvas keys stay away from the selected step.
        for key in ["delete", "alt-down", "a"] {
            press(cx, key);
        }
        assert_eq!(unchanged(&studio, cx), before);
        assert!(studio.read_with(cx, |s, _| s.no_open_form()));
        press(cx, "end");
        assert!(!on(cx, Group::System));
        press(cx, "home");
        assert!(on(cx, Group::System));
        press(cx, "ctrl-pagedown");
        assert!(!on(cx, Group::System));
        press(cx, "ctrl-pageup");
        assert!(on(cx, Group::System));
        // An opened family keeps its heading, and Down enters its rows.
        press(cx, "right");
        assert!(on(cx, Group::System));
        press(cx, "down");
        cx.update(|w, c| {
            assert!(studio.read(c).library_rows[&("system.log", 1)].is_focused(w));
        });
        press(cx, "left");
        press(cx, "escape");
        cx.update(|w, c| assert!(studio.read(c).library_search.focus_handle(c).is_focused(w)));
        // Enter in Search never adds a row its folded family hides.
        press(cx, "enter");
        studio.read_with(cx, |s, c| {
            let picker = s.picker.as_ref().expect("first visible action");
            let first = s
                .library_results(c)
                .into_iter()
                .find(|e| e.can_insert() && e.group != Group::System)
                .unwrap();
            let Phase::Bindings(form) = &picker.phase else {
                panic!("the first visible action opens its own form");
            };
            assert!(std::ptr::eq(form.action(), first));
        });
        assert_eq!(unchanged(&studio, cx), before);
    }

    #[gpui::test]
    fn folding_from_a_deep_row_keeps_its_heading_in_view(cx: &mut TestAppContext) {
        let (studio, cx) = mount(cx, Locale::Vi, (1024., 600.), true);
        cx.update(|w, c| {
            let s = studio.read(c);
            let (_, _, last) = s
                .library_stop_list(None, c)
                .into_iter()
                .rfind(|(_, group, _)| *group == Group::File)
                .unwrap();
            w.focus(&last.clone(), c);
        });
        studio.update_in(cx, |s, w, c| s.reveal_library_focus(w, c));
        settle(cx);
        press(cx, "left");
        let heading = cx.debug_bounds("library-family-fold-File").unwrap();
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.library_families.heading(Group::File).is_focused(w));
            let view = s.library_scroll.bounds();
            assert!(heading.top() >= view.top() && heading.bottom() <= view.bottom());
        });
    }

    #[gpui::test]
    fn the_family_menu_closes_with_its_control(cx: &mut TestAppContext) {
        let (studio, cx) = mount(cx, Locale::En, (640., 520.), false);
        cx.update(|w, c| w.focus(&studio.read(c).library_families.filter.clone(), c));
        settle(cx);
        press(cx, "enter");
        assert!(studio.read_with(cx, |s, _| s.library_families.menu_open));
        studio.update_in(cx, |s, w, c| s.toggle_panel(Panel::Actions, w, c));
        settle(cx);
        assert!(!studio.read_with(cx, |s, _| s.library_families.menu_open));
    }

    #[gpui::test]
    fn search_shows_matches_inside_a_folded_family(cx: &mut TestAppContext) {
        let (studio, cx) = mount(cx, Locale::En, (1320., 820.), false);
        toggle_every_action(&studio, cx);
        click(cx, "library-family-fold-System");
        cx.update(|w, c| w.focus(&studio.read(c).library_search.focus_handle(c), c));
        cx.simulate_input("system.log");
        settle(cx);
        assert!(cx.debug_bounds("library-system.log").is_some());
        assert!(cx.debug_bounds("library-family-fold-System").is_none());
        cx.simulate_keystrokes("ctrl-a backspace");
        settle(cx);
        assert!(cx.debug_bounds("library-system.log").is_none());
    }

    #[gpui::test]
    fn family_filter_limits_rows_and_offers_the_way_back(cx: &mut TestAppContext) {
        for (locale, viewport, dark) in [
            (Locale::En, (1320., 820.), false),
            (Locale::Vi, (640., 520.), true),
        ] {
            let (studio, cx) = mount(cx, locale, viewport, dark);
            let before = unchanged(&studio, cx);
            cx.update(|w, c| w.focus(&studio.read(c).library_families.filter.clone(), c));
            settle(cx);
            press(cx, "enter");
            assert!(studio.read_with(cx, |s, _| s.library_families.menu_open));
            press(cx, "escape");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(!s.library_families.menu_open);
                assert!(s.library_families.filter.is_focused(w));
            });
            press(cx, "enter");
            press(cx, "end");
            press(cx, "up"); // Flow control, then Data.
            press(cx, "up");
            press(cx, "enter");
            // Let the stock menu finish its exit before the next pointer press.
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(200));
            settle(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(!s.library_families.menu_open);
                assert!(s.library_search.focus_handle(c).is_focused(w));
                assert_eq!(s.library_family(), Some(Group::Data));
                let rows = s.library_results(c);
                assert!(!rows.is_empty() && rows.iter().all(|e| e.group == Group::Data));
            });
            cx.simulate_input("text.trim");
            settle(cx);
            studio.read_with(cx, |s, c| assert!(s.library_results(c).is_empty()));
            click(cx, "library-all-families");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert_eq!(s.library_family(), None);
                assert_eq!(s.library_search.value(c), "text.trim");
                assert!(s.library_search.focus_handle(c).is_focused(w));
                assert_eq!(s.library_results(c).len(), 1);
            });
            assert_eq!(unchanged(&studio, cx), before);
        }
    }

    #[gpui::test]
    fn the_shortest_drawer_keeps_the_filter_and_says_what_it_does(cx: &mut TestAppContext) {
        let (studio, cx) = mount(cx, Locale::En, (640., 520.), false);
        studio.update(cx, |s, _| s.library_families.only = Some(Group::Data));
        cx.simulate_resize(size(px(640.), px(400.)));
        settle(cx);
        studio.read_with(cx, |s, c| {
            assert_eq!(s.library_family(), Some(Group::Data));
            assert!(s.library_results(c).iter().all(|e| e.group == Group::Data));
        });
        let filter = cx.debug_bounds("library-filter").unwrap();
        assert!(filter.right() <= px(640.) && filter.bottom() <= px(400.));
        cx.update(|w, _| {
            let tree = w.debug_a11y_tree_json().unwrap();
            assert!(tree.contains("Filter actions: Data"), "{tree}");
        });
    }
}
