//! Direct category discovery for the existing Picker Search phase.
use super::*;
use crate::catalog::Group;
use herogpui_components::{Dropdown, MenuItem, SelectionMode};

pub(super) fn category_id(group: Option<Group>) -> &'static str {
    match group {
        None => "all",
        Some(Group::System) => "system",
        Some(Group::Desktop) => "desktop",
        Some(Group::Browser) => "browser",
        Some(Group::File) => "file",
        Some(Group::Excel) => "excel",
        Some(Group::Pdf) => "pdf",
        Some(Group::Text) => "text",
        Some(Group::Data) => "data",
        Some(Group::Clipboard) => "clipboard",
    }
}

pub(super) fn choices(locale: Locale) -> Vec<(Option<Group>, &'static str)> {
    let mut filter = Filter {
        locale,
        group: None,
    };
    let mut rows = Vec::new();
    loop {
        rows.push((filter.group, filter.group_name()));
        filter.next_group();
        if filter.group.is_none() {
            return rows;
        }
    }
}

const ONLY_AUTHORABLE: &str = "picker-only-authorable";

fn include_view_only(locale: Locale) -> &'static str {
    locale.label(Msg::Source(
        "Include view-only actions",
        "Hiện cả hành động chỉ xem",
    ))
}

struct FamilyOrigin {
    draft: DraftPin,
    caller: FocusHandle,
    search: FocusHandle,
    target: Target,
    group: Option<Group>,
    authorable_only: bool,
    locale: Locale,
    query: String,
}

impl FamilyOrigin {
    fn capture(studio: &Studio, picker: &Picker, cx: &App) -> Option<Self> {
        let Phase::Search(input) = &picker.phase else {
            return None;
        };
        if input.is_composing(cx) {
            return None;
        }
        Some(Self {
            draft: DraftPin::current(studio)?,
            caller: picker.group.clone(),
            search: input.focus_handle(cx),
            target: picker.target.clone(),
            group: picker.filter.group,
            authorable_only: picker.authorable_only,
            locale: picker.filter.locale,
            query: input.value(cx).to_owned(),
        })
    }

    fn current(&self, studio: &Studio, window: &Window, cx: &App) -> bool {
        window.is_window_active()
            && !studio.file_busy
            && self.draft.matches(studio)
            && studio.picker.as_ref().is_some_and(|picker| {
                matches!(&picker.phase, Phase::Search(input)
                    if input.focus_handle(cx) == self.search && !input.is_composing(cx))
                    && picker.group == self.caller
                    && picker.target.slot == self.target.slot
                    && picker.filter.group == self.group
                    && picker.authorable_only == self.authorable_only
                    && picker.filter.locale == self.locale
                    && picker.value(cx) == self.query.as_str()
            })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EmptyPickerRecovery {
    WidenFamily,
    ClearSearch,
}

impl Picker {
    fn empty_recovery(&self, cx: &App) -> Option<EmptyPickerRecovery> {
        if !self.searching()
            || self.action_preview.is_some()
            || self.family_menu_open
            || self.is_composing(cx)
            || self.value(cx).trim().is_empty()
            || !self.search_results(cx).is_empty()
            || self.view_only_results_hidden(cx)
        {
            return None;
        }
        Some(if self.can_widen_picker_results(cx) {
            EmptyPickerRecovery::WidenFamily
        } else {
            EmptyPickerRecovery::ClearSearch
        })
    }

    pub(super) fn has_search_recovery(&self, cx: &App) -> bool {
        self.empty_recovery(cx).is_some()
    }

    pub(super) fn view_only_results_hidden(&self, cx: &App) -> bool {
        if !self.authorable_only || !self.searching() || self.is_composing(cx) {
            return false;
        }
        let unfiltered = self.filter.results(self.value(cx));
        !unfiltered.is_empty() && !unfiltered.iter().any(|entry| entry.can_insert())
    }

    pub(super) fn can_widen_picker_results(&self, cx: &App) -> bool {
        if !self.searching()
            || self.action_preview.is_some()
            || self.family_menu_open
            || self.is_composing(cx)
            || self.filter.group.is_none()
        {
            return false;
        }
        let query = self.value(cx);
        !query.trim().is_empty()
            && self.filter.results(query).is_empty()
            && Filter {
                locale: self.filter.locale,
                group: None,
            }
            .results(query)
            .iter()
            .any(|entry| entry.can_insert())
    }
}

impl Studio {
    pub(super) fn picker_search_recovery(
        &self,
        picker: &Picker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if !picker.view_only_results_hidden(cx) {
            return self.empty_picker_recovery(picker, theme, cx);
        }
        let origin = Rc::new(FamilyOrigin::capture(self, picker, cx)?);
        let typed = origin.clone();
        let label = include_view_only(picker.filter.locale);
        let reason = picker.filter.locale.label(Msg::Source(
            "Only view-only actions match.",
            "Chỉ có hành động chỉ xem phù hợp.",
        ));
        Some(
            div()
                .flex()
                .items_center()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(reason),
                )
                .child(
                    button(theme, "picker-show-view-only")
                        .debug_selector(|| "picker-show-view-only".into())
                        .track_focus(&picker.show_view_only)
                        .key_context("ActivateChoice")
                        .aria_label(label)
                        .aria_description(reason)
                        .text_size(px(metrics::CAPTION))
                        .px_1()
                        .child(label)
                        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                            s.restore_view_only(&typed, w, c)
                        }))
                        .on_click(
                            cx.listener(move |s, _, w, c| s.restore_view_only(&origin, w, c)),
                        ),
                )
                .into_any_element(),
        )
    }

    fn empty_picker_recovery(
        &self,
        picker: &Picker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let recovery = picker.empty_recovery(cx)?;
        let origin = Rc::new(FamilyOrigin::capture(self, picker, cx)?);
        let typed = origin.clone();
        let locale = picker.filter.locale;
        let (selector, caption, reason) = match recovery {
            EmptyPickerRecovery::WidenFamily => (
                "picker-widen-search",
                Msg::Source("Search all families", "Tìm trong mọi nhóm"),
                Msg::Source(
                    "No actions match in this family.",
                    "Không có hành động phù hợp trong nhóm này.",
                ),
            ),
            EmptyPickerRecovery::ClearSearch => (
                "picker-clear-search",
                Msg::Source("Clear search", "Xóa nội dung tìm kiếm"),
                Msg::NoMatchingActions,
            ),
        };
        let caption = locale.label(caption);
        let reason = locale.label(reason);
        Some(
            div()
                .flex()
                .flex_col()
                .items_start()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(reason),
                )
                .child(
                    button(theme, selector)
                        .debug_selector(move || selector.into())
                        .track_focus(&picker.widen_search)
                        .key_context("ActivateChoice")
                        .aria_label(caption)
                        .aria_description(reason)
                        .text_size(px(metrics::CAPTION))
                        .px_1()
                        .child(caption)
                        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                            s.recover_picker_search(&typed, recovery, false, w, c);
                        }))
                        .on_click(cx.listener(move |s, _, w, c| {
                            if s.recover_picker_search(&origin, recovery, true, w, c) {
                                w.prevent_default();
                                c.stop_propagation();
                            }
                        })),
                )
                .into_any_element(),
        )
    }

    fn recover_picker_search(
        &mut self,
        origin: &FamilyOrigin,
        recovery: EmptyPickerRecovery,
        pointer: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !origin.current(self, window, cx) || !origin.search.is_rendered(window) {
            return false;
        }
        let Some(picker) = self.picker.as_mut().filter(|p| {
            p.widen_search.is_rendered(window) && p.empty_recovery(cx) == Some(recovery)
        }) else {
            return false;
        };
        match recovery {
            EmptyPickerRecovery::WidenFamily => {
                // Retain the same live input and selection when widening.
                picker.filter.group = None;
            }
            EmptyPickerRecovery::ClearSearch => {
                // Change only the text through the existing guarded Hero input.
                let Phase::Search(input) = &picker.phase else {
                    return false;
                };
                if !input.replace_if_current(&origin.query, "", cx) {
                    return false;
                }
            }
        }
        picker.results_scroll.set_offset(point(px(0.), px(0.)));
        window.focus(&origin.search, cx);
        if pointer
            && let Some(current) = self
                .picker
                .as_ref()
                .and_then(|picker| FamilyOrigin::capture(self, picker, cx))
        {
            // Compact pointer release can finish on an underlying focus
            // target as the recovery row disappears. Complete the same click
            // at the end of this effect cycle, never on a different Picker.
            cx.defer_in(window, move |s, w, c| {
                if current.current(s, w, c)
                    && current.search.is_rendered(w)
                    && s.picker
                        .as_ref()
                        .is_some_and(|p| !p.family_menu_open && p.action_preview.is_none())
                {
                    w.focus(&current.search, c);
                }
            });
        }
        cx.notify();
        true
    }

    fn restore_view_only(
        &mut self,
        origin: &FamilyOrigin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !origin.current(self, window, cx) || !origin.search.is_rendered(window) {
            return;
        }
        let Some(picker) = self
            .picker
            .as_mut()
            .filter(|p| !p.family_menu_open && p.view_only_results_hidden(cx))
        else {
            return;
        };
        picker.authorable_only = false;
        picker.results_scroll.set_offset(point(px(0.), px(0.)));
        window.focus(&origin.search, cx);
        cx.notify();
    }
    pub(super) fn dismiss_picker_family_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(picker) = self
            .picker
            .as_mut()
            .filter(|picker| picker.family_menu_open)
        else {
            return false;
        };
        picker.family_menu_open = false;
        if picker.group.is_rendered(window) {
            window.focus(&picker.group, cx);
        }
        cx.notify();
        true
    }

    pub(super) fn picker_family_controls(
        &self,
        picker: &Picker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let locale = picker.filter.locale;
        let label = locale.label(Msg::Source("Choose action family", "Chọn nhóm hành động"));
        let cycle = button(theme, "picker-group")
            .track_focus(&picker.group)
            .min_w_0()
            .px_2()
            .aria_label(locale.format(Pattern::NextGroup {
                name: picker.filter.group_name(),
            }))
            .aria_description(locale.label(if picker.authorable_only {
                Msg::Source(
                    "Showing actions you can add. Alt+Down opens options.",
                    "Đang hiện hành động có thể thêm. Alt+Mũi tên xuống mở tùy chọn.",
                )
            } else {
                Msg::Source(
                    "Alt+Down opens all families. Enter cycles.",
                    "Alt+Mũi tên xuống mở danh sách nhóm. Enter chuyển nhóm.",
                )
            }))
            .aria_keyshortcuts("Alt+Down")
            .key_context("PickerGroup")
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(format!("{} →", picker.filter.group_name())),
            )
            .when(picker.authorable_only, |button| {
                button.child(Icon::Check.glyph(theme.accent).size(px(12.)))
            })
            .on_click(|_, window, cx| {
                window.dispatch_action(Box::new(NextGroup), cx);
                cx.stop_propagation();
            });
        let Some(origin) = FamilyOrigin::capture(self, picker, cx).map(Rc::new) else {
            return cycle.into_any_element();
        };
        // Keep the existing group button and Tab order. Its parent is the
        // stock menu trigger; the fixed-size arrow provides the pointer route.
        let trigger = div().flex().items_center().min_w_0().child(cycle).child(
            div()
                .id("picker-family-menu-trigger")
                .debug_selector(|| "picker-family-menu-trigger".into())
                .role(Role::Button)
                .aria_label(label)
                .aria_expanded(picker.family_menu_open)
                // Register AccessKit Click on this exact node; leave GPUI
                // propagation intact so the stock wrapper opens the menu.
                .on_click(|_, _, _| {})
                .size(px(metrics::BUTTON))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(metrics::CONTROL_RADIUS))
                .hover(move |style| style.bg(rgb(theme.hover)))
                .child(Icon::Down.glyph(theme.muted).size(px(12.))),
        );
        let rows = choices(locale);
        // Show viable scopes before the user switches away from an exact query.
        // Start with the canonical all-family projection; the current family
        // must not hide matches in a different menu choice.
        let query = picker.value(cx);
        let matches = (picker.family_menu_open && !query.trim().is_empty()).then(|| {
            Filter {
                locale,
                group: None,
            }
            .results(query)
            .into_iter()
            .filter(|entry| !picker.authorable_only || entry.can_insert())
            .collect::<Vec<_>>()
        });
        let availability_label = if picker.authorable_only {
            include_view_only(locale)
        } else {
            locale.label(Msg::Source(
                "Show only actions you can add",
                "Chỉ hiện hành động có thể thêm",
            ))
        };
        let items = [
            MenuItem::new(ONLY_AUTHORABLE, availability_label),
            MenuItem::Separator,
        ]
        .into_iter()
        .chain(rows.iter().map(|(group, title)| {
            let key = category_id(*group);
            if let Some(matches) = &matches {
                let count = matches
                    .iter()
                    .filter(|entry| group.is_none_or(|family| entry.group == family))
                    .count();
                // Keep the canonical name first for Hero typeahead, and use
                // the same native row height and action key even at zero.
                MenuItem::new(key, format!("{title} ({})", locale.quantity(count)))
            } else {
                MenuItem::new(key, *title)
            }
        }))
        .collect();
        let open_from = origin.clone();
        let studio = cx.entity().downgrade();
        let toggle_studio = studio.clone();
        let selecting = Rc::new(Cell::new(false));
        let toggle_selecting = selecting.clone();
        Dropdown::new(
            ElementId::from(&picker.group),
            trigger,
            items,
            picker.family_menu_open,
        )
        .sx(|shell| shell.min_w_0())
        .selection_mode(SelectionMode::Single)
        .selected_keys([category_id(picker.filter.group)])
        .disallow_empty_selection(true)
        .on_open_change(move |open, window, cx| {
            let open = *open;
            let _ = toggle_studio.update(cx, |studio, cx| {
                if open_from.current(studio, window, cx) {
                    studio.picker.as_mut().unwrap().family_menu_open = open;
                    cx.notify();
                }
            });
            if !open && !toggle_selecting.get() {
                let from = open_from.clone();
                let studio = toggle_studio.clone();
                window.defer(cx, move |window, cx| {
                    let _ = studio.update(cx, |studio, cx| {
                        if from.current(studio, window, cx)
                            && from.caller.is_rendered(window)
                            && studio.picker.as_ref().is_some_and(|p| !p.family_menu_open)
                        {
                            window.focus(&from.caller, cx);
                        }
                    });
                });
            }
        })
        .on_action(move |key, window, cx| {
            if !studio.upgrade().is_some_and(|handle| {
                let studio = handle.read(cx);
                origin.current(studio, window, cx)
                    && studio.picker.as_ref().is_some_and(|p| p.family_menu_open)
            }) {
                return;
            }
            let toggle_filter = key.as_str() == ONLY_AUTHORABLE;
            let category = rows
                .iter()
                .find(|(group, _)| category_id(*group) == key.as_str())
                .map(|(group, _)| *group);
            if !toggle_filter && category.is_none() {
                return;
            }
            selecting.set(true);
            let studio = studio.clone();
            let from = origin.clone();
            // The stock menu can return focus to its internal trigger during
            // dismissal. Restore the same native Hero input afterwards.
            window.defer(cx, move |window, cx| {
                let _ = studio.update(cx, |studio, cx| {
                    if !from.current(studio, window, cx) || !from.search.is_rendered(window) {
                        return;
                    }
                    let picker = studio.picker.as_mut().unwrap();
                    picker.family_menu_open = false;
                    if let Some(category) = category {
                        picker.filter.group = category;
                    } else if toggle_filter {
                        picker.authorable_only = !from.authorable_only;
                    }
                    picker.results_scroll.set_offset(point(px(0.), px(0.)));
                    window.focus(&from.search, cx);
                    cx.notify();
                });
            });
        })
        .into_any_element()
    }
}

#[cfg(all(test, debug_assertions, target_os = "linux"))]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    fn frames(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|w, app| {
            w.simulate_next_frame(app);
            w.refresh();
            w.draw(app).clear(app);
        });
        cx.run_until_parked();
    }

    fn press(cx: &mut VisualTestContext, key: &'static str) {
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        frames(cx);
    }

    #[gpui::test]
    fn r3_picker_widens_only_for_an_authorable_match_and_keeps_exact_search(
        cx: &mut TestAppContext,
    ) {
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
                panic!("SETUP: canonical Text workflow");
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
            frames(cx);
            press(cx, "a");
            cx.simulate_input("browser.navigate");
            press(cx, "tab");
            press(cx, "enter"); // Cycle All families to System.
            assert!(cx.debug_bounds("picker-widen-search").is_none());
            press(cx, "alt-down");
            press(cx, "home");
            press(cx, "enter"); // Keep the independently selected authorable-only policy.
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert!(p.phase.focus_handle(c).is_focused(w) && p.authorable_only);
                assert_eq!(p.filter.group, Some(Group::System));
                assert!(p.search_results(c).is_empty());
            });
            assert!(cx.debug_bounds("picker-widen-search").is_none());
            press(cx, "ctrl-a");
            cx.simulate_input("no-such-action-f629");
            frames(cx);
            assert!(cx.debug_bounds("picker-widen-search").is_none());
            let (search, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let search = p.phase.focus_handle(c);
                assert!(search.is_focused(w) && p.search_results(c).is_empty());
                let draft = s.document.editable().unwrap();
                (
                    search,
                    p.target.slot.clone(),
                    (draft.workflow_bytes(), draft.editor().history_state()),
                )
            });
            let clear = cx
                .debug_bounds("picker-clear-search")
                .expect("unmatched Picker query has a Clear search action");
            let modal = cx.debug_bounds("insert-picker").unwrap();
            assert!(clear.size.width > px(0.) && clear.size.height > px(0.));
            assert!(modal.contains(&clear.center()) && clear.bottom() <= px(height));
            if dark {
                cx.simulate_click(clear.center(), Default::default());
                frames(cx);
            } else {
                for _ in 0..3 {
                    press(cx, "tab");
                }
                cx.update(|w, c| {
                    assert!(
                        studio
                            .read(c)
                            .picker
                            .as_ref()
                            .unwrap()
                            .widen_search
                            .is_focused(w)
                    );
                });
                press(cx, "enter");
            }
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                assert!(p.searching() && p.action_preview.is_none());
                assert!(search.is_focused(w) && p.phase.focus_handle(c) == search);
                assert!(p.value(c).is_empty() && p.authorable_only);
                assert_eq!(p.filter.group, Some(Group::System));
                assert_eq!(p.target.slot, slot);
                assert!(p.search_results(c).iter().any(|e| e.can_insert()));
                let draft = s.document.editable().unwrap();
                assert_eq!(
                    (draft.workflow_bytes(), draft.editor().history_state()),
                    before
                );
            });
            assert!(cx.debug_bounds("picker-clear-search").is_none());
            cx.simulate_input("text.trim");
            press(cx, "home");
            press(cx, "shift-right");
            let (search, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("SETUP: original picker search");
                };
                assert!(p.authorable_only && p.search_results(c).is_empty());
                assert_eq!(p.filter.group, Some(Group::System));
                assert!(input.focus_handle(c).is_focused(w));
                assert_eq!(input.selection(c), Some((0, 1)));
                let d = s.document.editable().unwrap();
                (
                    input.focus_handle(c),
                    p.target.slot.clone(),
                    (d.workflow_bytes(), d.editor().history_state()),
                )
            });
            // Search itself still cannot stage a cross-family result.
            press(cx, "enter");
            let hit = cx
                .debug_bounds("picker-widen-search")
                .expect("separate explicit Search all families control");
            let modal = cx.debug_bounds("insert-picker").unwrap();
            assert!(hit.size.width > px(0.) && hit.size.height > px(0.));
            assert!(hit.left() >= modal.left() && hit.right() <= modal.right());
            assert!(hit.top() >= modal.top() && hit.bottom() <= modal.bottom());
            assert!(hit.right() <= px(width) && hit.bottom() <= px(height));
            if dark {
                cx.simulate_click(hit.center(), Default::default());
                frames(cx);
            } else {
                for _ in 0..3 {
                    press(cx, "tab");
                }
                cx.update(|w, c| {
                    let p = studio.read(c).picker.as_ref().unwrap();
                    assert!(p.widen_search.is_rendered(w) && p.widen_search.is_focused(w));
                });
                press(cx, "enter");
            }
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("widening may not stage an action");
                };
                assert!(p.authorable_only && p.filter.group.is_none());
                assert!(search.is_focused(w));
                assert_eq!(input.focus_handle(c), search);
                assert_eq!(input.value(c), "text.trim");
                assert_eq!(input.selection(c), Some((0, 1)));
                assert_eq!(p.target.slot, slot);
                assert_eq!(
                    p.search_results(c).iter().map(|e| e.id).collect::<Vec<_>>(),
                    ["text.trim"]
                );
                let d = s.document.editable().unwrap();
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
            assert!(cx.debug_bounds("picker-widen-search").is_none());
            press(cx, "enter");
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let Phase::Bindings(form) = &p.phase else {
                    panic!("later explicit selection opens stock typed Trim configuration");
                };
                assert!(!form.editing() && form.controls(c)[0].is_focused(w));
                assert_eq!(p.target.slot, slot);
            });
            press(cx, "escape");
            cx.update(|_, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.picker.is_none());
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }

    #[gpui::test]
    fn r3_picker_family_menu_keeps_search_and_targets_explicit_trim(cx: &mut TestAppContext) {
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
                panic!("SETUP: typed authoring workflow");
            };
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.document = Document::Editable(Box::new(Draft::new(workflow)));
                s.locale = locale;
                s.apply_theme(dark, c);
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
            });
            cx.simulate_accessibility_activation();
            frames(cx);
            press(cx, "a");
            cx.simulate_input("text.trim");
            press(cx, "home");
            press(cx, "shift-right");
            let (search, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("SETUP: Picker Search");
                };
                assert!(input.focus_handle(c).is_focused(w));
                assert_eq!(input.selection(c), Some((0, 1)));
                let d = s.document.editable().unwrap();
                (
                    input.focus_handle(c),
                    p.target.slot.clone(),
                    (d.workflow_bytes(), d.editor().history_state()),
                )
            });
            press(cx, "tab");
            press(cx, "enter"); // Existing control cycles All to System.
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert!(p.group.is_focused(w) && !p.family_menu_open);
                assert_eq!(p.filter.group, Some(Group::System));
                assert!(p.search_results(c).is_empty());
            });
            cx.update(|w, _| {
                let label =
                    locale.label(Msg::Source("Choose action family", "Chọn nhóm hành động"));
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = tree["nodes"].as_object().unwrap();
                let arrow = nodes.values().filter(|node| {
                    node["aria"]["label"] == label && node["aria"]["role"] == "Button"
                });
                assert_eq!(
                    arrow
                        .filter(|node| node["aria"]["on_action"]
                            .as_array()
                            .is_some_and(|actions| actions.iter().any(|action| action == "Click")))
                        .count(),
                    1
                );
            });
            press(cx, "alt-down");
            assert!(cx.debug_bounds("dropdown-menu").is_some());
            press(cx, "escape");
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert!(p.group.is_focused(w) && !p.family_menu_open);
                assert_eq!(p.filter.group, Some(Group::System));
            });
            if dark {
                let trigger = cx.debug_bounds("picker-family-menu-trigger").unwrap();
                cx.simulate_click(trigger.center(), Default::default());
                frames(cx);
                press(cx, "down");
            } else {
                press(cx, "alt-down");
            }
            let menu = cx
                .debug_bounds("dropdown-menu")
                .expect("actual pinned Hero menu");
            assert!(menu.origin.x >= px(0.) && menu.origin.y >= px(0.));
            assert!(menu.right() <= px(width) && menu.bottom() <= px(height));
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert!(p.family_menu_open && p.search_results(c).is_empty());
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = tree["nodes"].as_object().unwrap();
                for (group, count) in [(Some(Group::Text), 1), (Some(Group::System), 0)] {
                    let name = Filter { locale, group }.group_name();
                    let expected = format!("{name} ({})", locale.quantity(count));
                    assert!(
                        nodes.values().any(|row| {
                            row["aria"]["role"] == "MenuItemRadio"
                                && row["aria"]["label"] == expected
                        }),
                        "the open Hero menu must advertise {expected:?} for the retained Trim query"
                    );
                }
            });
            // Hero End selects the last family. Count real menu steps back to
            // Text; Clipboard now follows Data, so one Up would select Data.
            let to_text = choices(locale)
                .iter()
                .rev()
                .position(|(group, _)| *group == Some(Group::Text))
                .expect("native family chooser offers Text");
            press(cx, "end");
            for _ in 0..to_text {
                press(cx, "up");
            }
            press(cx, "enter");
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("choice must not stage a form");
                };
                assert!(search.is_focused(w) && search.is_rendered(w));
                assert_eq!(input.focus_handle(c), search);
                assert_eq!(input.value(c), "text.trim");
                assert_eq!(input.selection(c), Some((0, 1)));
                assert_eq!(p.filter.group, Some(Group::Text));
                let results = p.search_results(c);
                let [trim] = results.as_slice() else {
                    panic!("Text plus the retained query offers only exact Trim");
                };
                assert_eq!((trim.id, trim.version), ("text.trim", 1));
                assert!(trim.can_insert());
                assert!(!p.family_menu_open);
                assert_eq!(p.target.slot, slot);
                let d = s.document.editable().unwrap();
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
            press(cx, "enter"); // Only this explicit Search activation configures Trim.
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let Phase::Bindings(form) = &p.phase else {
                    panic!("canonical typed Trim");
                };
                assert!(!form.editing() && form.controls(c)[0].is_focused(w));
                assert_eq!(p.target.slot, slot);
            });
            press(cx, "escape");
            cx.update(|_, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.picker.is_none());
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }
}

#[cfg(all(test, debug_assertions, target_os = "linux"))]
mod authorable_tests {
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

    fn key(cx: &mut VisualTestContext, value: &'static str) {
        let keystroke = gpui::Keystroke::parse(value).unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        settle(cx);
    }

    #[gpui::test]
    fn r3_picker_can_add_filter_preserves_passive_discovery_and_explicit_trim(
        cx: &mut TestAppContext,
    ) {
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
                panic!("SETUP: typed authoring workflow");
            };
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.document = Document::Editable(Box::new(Draft::new(workflow)));
                s.locale = locale;
                s.apply_theme(dark, c);
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
            });
            cx.simulate_accessibility_activation();
            settle(cx);
            key(cx, "a");
            cx.simulate_input("browser.navigate");
            key(cx, "home");
            key(cx, "shift-right");
            let (search, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("SETUP: Picker Search");
                };
                assert!(input.focus_handle(c).is_focused(w));
                assert!(
                    p.search_results(c)
                        .iter()
                        .any(|entry| entry.id == "browser.navigate" && !entry.can_insert())
                );
                assert!(!p.authorable_only);
                let d = s.document.editable().unwrap();
                (
                    input.focus_handle(c),
                    p.target.slot.clone(),
                    (d.workflow_bytes(), d.editor().history_state()),
                )
            });
            key(cx, "tab");
            key(cx, "alt-down");
            key(cx, "home");
            key(cx, "enter");
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("the menu is not authoring");
                };
                assert!(search.is_focused(w) && p.authorable_only);
                assert!(p.view_only_results_hidden(c) && p.search_results(c).is_empty());
                assert_eq!(input.value(c), "browser.navigate");
                assert_eq!(input.selection(c), Some((0, 1)));
                assert_eq!(p.target.slot, slot);
                assert!(p.filter.group.is_none());
            });
            let hit = cx
                .debug_bounds("picker-show-view-only")
                .expect("visible recovery control");
            assert!(
                hit.size.width > px(0.) && hit.right() <= px(width) && hit.bottom() <= px(height)
            );
            if dark {
                cx.simulate_click(hit.center(), Default::default());
                settle(cx);
            } else {
                key(cx, "tab");
                key(cx, "tab");
                key(cx, "tab");
                cx.update(|w, c| {
                    assert!(
                        studio
                            .read(c)
                            .picker
                            .as_ref()
                            .unwrap()
                            .show_view_only
                            .is_focused(w)
                    )
                });
                key(cx, "enter");
            }
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("the recovery is not authoring");
                };
                assert!(search.is_focused(w) && !p.authorable_only);
                assert_eq!(input.value(c), "browser.navigate");
                assert_eq!(input.selection(c), Some((0, 1)));
                assert_eq!(p.target.slot, slot);
                assert!(
                    p.search_results(c)
                        .iter()
                        .any(|entry| entry.id == "browser.navigate" && !entry.can_insert())
                );
            });
            // The authorable projection still goes through the normal typed
            // entry point: neither toggling nor restoring has touched the draft.
            key(cx, "tab");
            key(cx, "alt-down");
            key(cx, "home");
            key(cx, "enter");
            key(cx, "ctrl-a");
            cx.simulate_input("text.trim");
            settle(cx);
            assert!(cx.debug_bounds("picker-show-view-only").is_none());
            key(cx, "enter");
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let Phase::Bindings(form) = &p.phase else {
                    panic!("canonical typed Trim");
                };
                assert!(!form.editing() && form.controls(c)[0].is_focused(w));
                assert_eq!(p.target.slot, slot);
            });
            key(cx, "escape");
            cx.update(|_, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.picker.is_none());
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }
}
