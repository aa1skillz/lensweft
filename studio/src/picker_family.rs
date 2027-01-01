//! Direct category discovery for the existing Picker Search phase.
use super::library::{EVERY_ACTION, FilterView};
use super::*;
use crate::catalog::Group;
use crate::ui::menu;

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
        Some(Group::Flow) => "flow",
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

struct FamilyOrigin {
    draft: DraftPin,
    caller: FocusHandle,
    search: FocusHandle,
    target: Target,
    group: Option<Group>,
    show_all: bool,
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
            show_all: picker.show_all,
            locale: picker.filter.locale,
            query: input.value(cx).to_string(),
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
                    && picker.show_all == self.show_all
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
            || self.hidden_results(cx) > 0
        {
            return None;
        }
        Some(if self.can_widen_picker_results(cx) {
            EmptyPickerRecovery::WidenFamily
        } else {
            EmptyPickerRecovery::ClearSearch
        })
    }

    /// The families that have something for these words, before one is chosen.
    fn families(&self, view: &FilterView<'_>, cx: &App) -> Vec<Option<Group>> {
        let mut shown = Filter {
            locale: self.filter.locale,
            group: None,
        }
        .results(&self.value(cx));
        shown.retain(|entry| self.show_all || library::runs(entry));
        view.families(&shown)
    }

    /// How many matches the list leaves out because they cannot run yet.
    pub(super) fn hidden_results(&self, cx: &App) -> usize {
        if self.show_all || !self.searching() || self.is_composing(cx) {
            return 0;
        }
        self.waiting_results(cx).count()
    }

    /// The matches that can be added and cannot run yet.
    fn waiting_results(&self, cx: &App) -> impl Iterator<Item = &'static Entry> {
        let matches = self.filter.results(&self.value(cx)).into_iter();
        matches.filter(|entry| entry.can_insert() && !library::runs(entry))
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
            && self.filter.results(&query).is_empty()
            && !Filter {
                locale: self.filter.locale,
                group: None,
            }
            .results(&query)
            .is_empty()
    }
}

impl Studio {
    /// What the list leaves out, and the one press that shows it: at the end
    /// of the list, or in its place when nothing else matches.
    pub(super) fn picker_hidden_results(
        &self,
        picker: &Picker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let hidden = picker.hidden_results(cx);
        if hidden == 0 || picker.family_menu_open {
            return None;
        }
        let origin = Rc::new(FamilyOrigin::capture(self, picker, cx)?);
        let typed = origin.clone();
        let locale = picker.filter.locale;
        let alone = picker.search_results(cx).is_empty();
        let words: SharedString = match (locale, alone) {
            (_, true) if hidden == 1 => {
                let entry = picker.waiting_results(cx).next()?;
                let waiting = Msg::Source("can't run yet", "chưa chạy được");
                format!("{} {}", locale.label(entry.title), locale.label(waiting))
            }
            (Locale::En, true) => format!("{hidden} actions can't run yet"),
            (Locale::Vi, true) => format!("{hidden} hành động chưa chạy được"),
            (Locale::En, false) => format!("{hidden} more can't run yet"),
            (Locale::Vi, false) => format!("Còn {hidden} hành động chưa chạy được"),
        }
        .into();
        let label = locale.label(library::SHOW_ANYWAY);
        Some(
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .px_1()
                .py_2()
                .map(|row| {
                    if alone {
                        return row
                            .flex_col()
                            .py_6()
                            .text_center()
                            .child(Self::picker_nothing(words.clone()));
                    }
                    row.text_color(rgb(theme.muted))
                        .child(div().flex_1().min_w_0().child(words.clone()))
                })
                .child(
                    button(theme, "picker-show-every")
                        .debug_selector(|| "picker-show-every".into())
                        .track_focus(&picker.show_every)
                        .key_context("ActivateChoice")
                        .aria_label(label)
                        .aria_description(words)
                        .flex_none()
                        .px_2()
                        .text_color(rgb(theme.ink))
                        .border_color(rgb(theme.control_outline))
                        .child(label)
                        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                            s.show_every_picker_action(&typed, w, c)
                        }))
                        .on_click(
                            cx.listener(move |s, _, w, c| {
                                s.show_every_picker_action(&origin, w, c)
                            }),
                        ),
                )
                .into_any_element(),
        )
    }

    /// Why the list is empty. A screen reader hears it when it comes.
    fn picker_nothing(words: SharedString) -> Stateful<Div> {
        div()
            .id("picker-nothing")
            .role(Role::Status)
            .aria_label(words.clone())
            .w_full()
            .font_weight(FontWeight::SEMIBOLD)
            .child(words)
    }

    pub(super) fn picker_search_recovery(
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
                .items_center()
                .text_center()
                .min_w_0()
                .gap_2()
                .px_2()
                .py_6()
                .child(Self::picker_nothing(reason.into()))
                .child(
                    button(theme, selector)
                        .debug_selector(move || selector.into())
                        .track_focus(&picker.widen_search)
                        .key_context("ActivateChoice")
                        .aria_label(caption)
                        .aria_description(reason)
                        .px_2()
                        .border_color(rgb(theme.control_outline))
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
                // Change only the text through the existing composition guard.
                let Phase::Search(input) = &picker.phase else {
                    return false;
                };
                if !input.replace_if_current(&origin.query, "", window, cx) {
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

    /// The switch is one and the same in the Actions panel and here.
    fn show_every_picker_action(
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
            .filter(|p| !p.family_menu_open && p.hidden_results(cx) > 0)
        else {
            return;
        };
        picker.show_all = true;
        self.library_show_all = true;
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
        let view = FilterView {
            locale: picker.filter.locale,
            only: picker.filter.group,
            show_all: picker.show_all,
            open: picker.family_menu_open,
            focus: &picker.group,
        };
        let trigger = view.button("picker-filter", theme);
        let Some(origin) = FamilyOrigin::capture(self, picker, cx).map(Rc::new) else {
            return trigger.into_any_element();
        };
        let families = picker.families(&view, cx);
        let items = view.items(&families);
        let open_from = origin.clone();
        let studio = cx.entity().downgrade();
        let toggle_studio = studio.clone();
        let selecting = Rc::new(Cell::new(false));
        let toggle_selecting = selecting.clone();
        div()
            .key_context(crate::ui::KIT_SURFACE)
            .flex_none()
            .child(menu::choices(
                "picker-family-menu",
                (trigger, view.focus),
                gpui::Anchor::TopRight,
                picker.family_menu_open,
                items,
                move |open, window, cx| {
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
                },
                move |key, window, cx| {
                    if !studio.upgrade().is_some_and(|handle| {
                        let studio = handle.read(cx);
                        origin.current(studio, window, cx)
                            && studio.picker.as_ref().is_some_and(|p| p.family_menu_open)
                    }) {
                        return;
                    }
                    let toggle_filter = key == EVERY_ACTION;
                    let category = families
                        .iter()
                        .copied()
                        .find(|group| category_id(*group) == key);
                    if !toggle_filter && category.is_none() {
                        return;
                    }
                    selecting.set(true);
                    let studio = studio.clone();
                    let from = origin.clone();
                    // The stock menu can return focus to its internal trigger during
                    // dismissal. Restore the same native search input afterwards.
                    window.defer(cx, move |window, cx| {
                        let _ = studio.update(cx, |studio, cx| {
                            if !from.current(studio, window, cx) || !from.search.is_rendered(window)
                            {
                                return;
                            }
                            let picker = studio.picker.as_mut().unwrap();
                            picker.family_menu_open = false;
                            if let Some(category) = category {
                                picker.filter.group = category;
                            } else if toggle_filter {
                                picker.show_all = !from.show_all;
                                studio.library_show_all = picker.show_all;
                            }
                            picker.results_scroll.set_offset(point(px(0.), px(0.)));
                            window.focus(&from.search, cx);
                            cx.notify();
                        });
                    });
                },
            ))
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

    /// Open the filter menu with the keyboard, go to a row and press it.
    /// Without a family it is the last row, the switch.
    fn choose(cx: &mut VisualTestContext, studio: &Entity<Studio>, family: Option<Option<Group>>) {
        press(cx, "tab");
        cx.update(|w, c| {
            let p = studio.read(c).picker.as_ref().unwrap();
            assert!(p.group.is_focused(w) && !p.family_menu_open);
        });
        press(cx, "enter");
        let down = studio.read_with(cx, |s, c| {
            let p = s.picker.as_ref().unwrap();
            assert!(p.family_menu_open);
            let view = FilterView {
                locale: p.filter.locale,
                only: p.filter.group,
                show_all: p.show_all,
                open: true,
                focus: &p.group,
            };
            let rows = p.families(&view, c);
            family.map(|family| rows.iter().position(|row| *row == family).expect("a row"))
        });
        match down {
            Some(rows) => {
                press(cx, "home");
                for _ in 0..rows {
                    press(cx, "down");
                }
            }
            None => press(cx, "end"),
        }
        press(cx, "enter");
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
        frames(cx);
    }

    #[gpui::test]
    fn r3_picker_widens_only_for_a_match_and_keeps_exact_search(cx: &mut TestAppContext) {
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
            choose(cx, &studio, Some(Some(Group::System)));
            cx.simulate_input("browser.navigate");
            frames(cx);
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert!(p.phase.focus_handle(c).is_focused(w) && !p.show_all);
                assert_eq!(p.filter.group, Some(Group::System));
                assert!(p.search_results(c).is_empty());
            });
            // It exists in another family, although it cannot run yet.
            assert!(cx.debug_bounds("picker-widen-search").is_some());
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
                for _ in 0..2 {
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
                assert!(p.value(c).is_empty() && !p.show_all);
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
                assert!(!p.show_all && p.search_results(c).is_empty());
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
                for _ in 0..2 {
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
                assert!(!p.show_all && p.filter.group.is_none());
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
                assert!(s.no_open_form());
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }

    #[gpui::test]
    fn r3_picker_family_menu_keeps_search_and_targets_explicit_trim(cx: &mut TestAppContext) {
        use gpui::EntityInputHandler as _;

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
            let composing_input = studio.read_with(cx, |s, _| {
                let Phase::Search(search) = &s.picker.as_ref().unwrap().phase else {
                    panic!("expected action search");
                };
                search.input_state()
            });
            composing_input.update_in(cx, |input, w, c| {
                input.replace_and_mark_text_in_range(None, "text.trim", None, w, c);
            });
            press(cx, "enter");
            press(cx, "escape");
            cx.update(|w, c| {
                assert!(composing_input.read(c).is_composing());
                assert!(composing_input.focus_handle(c).is_focused(w));
                assert!(matches!(
                    studio.read(c).picker.as_ref().unwrap().phase,
                    Phase::Search(_)
                ));
            });
            composing_input.update_in(cx, |input, w, c| {
                input.replace_text_in_range(None, "", w, c);
            });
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
            cx.update(|w, c| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = tree["nodes"].as_object().unwrap();
                let name = locale.label(Msg::Source(
                    "Filter actions: All actions",
                    "Lọc hành động: Mọi hành động",
                ));
                let filters = nodes
                    .values()
                    .filter(|n| n["aria"]["label"] == name && n["aria"]["role"] == "Button")
                    .filter(|n| {
                        n["aria"]["on_action"]
                            .as_array()
                            .is_some_and(|actions| actions.iter().any(|action| action == "Click"))
                    });
                // The one behind it is the filter of the Actions panel.
                let panel = studio.read(c).show_panel(Panel::Actions, w);
                assert_eq!(filters.count(), 1 + usize::from(panel));
            });
            press(cx, "enter");
            assert!(cx.debug_bounds("dropdown-menu").is_some());
            press(cx, "escape");
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert!(p.group.is_focused(w) && !p.family_menu_open);
                assert_eq!(p.filter.group, None);
            });
            if dark {
                let trigger = cx.debug_bounds("picker-filter").unwrap();
                cx.simulate_click(trigger.center(), Default::default());
            } else {
                press(cx, "enter");
            }
            frames(cx);
            let menu = cx
                .debug_bounds("dropdown-menu")
                .expect("the mounted family menu");
            assert!(menu.origin.x >= px(0.) && menu.origin.y >= px(0.));
            assert!(menu.right() <= px(width) && menu.bottom() <= px(height));
            cx.update(|w, c| {
                assert!(studio.read(c).picker.as_ref().unwrap().family_menu_open);
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = tree["nodes"].as_object().unwrap();
                let offered = |group| {
                    let name = locale.label(Group::labels(group));
                    nodes.values().any(|row| {
                        row["aria"]["role"] == "MenuItemRadio"
                            && row["aria"]["label"] == name
                            && row["aria"]["toggled"] == "False"
                    })
                };
                // Only a family with a match for the kept words is a choice.
                assert!(offered(Group::Text) && !offered(Group::System));
            });
            if locale == Locale::En {
                cx.simulate_input("t");
                press(cx, "enter");
            } else {
                press(cx, "escape");
                press(cx, "shift-tab");
                choose(cx, &studio, Some(Some(Group::Text)));
            }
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
                assert!(s.no_open_form());
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }
}

#[cfg(all(test, debug_assertions, target_os = "linux"))]
mod every_action_tests {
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
    fn the_popup_offers_what_runs_and_shows_the_rest_on_request(cx: &mut TestAppContext) {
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
            cx.simulate_input("file.mkdir");
            key(cx, "home");
            key(cx, "shift-right");
            let (search, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("SETUP: Picker Search");
                };
                assert!(input.focus_handle(c).is_focused(w));
                // What cannot run is not offered, but the list says so.
                assert!(!p.show_all && !s.library_show_all);
                assert!(p.hidden_results(c) == 1 && p.search_results(c).is_empty());
                let d = s.document.editable().unwrap();
                (
                    input.focus_handle(c),
                    p.target.slot.clone(),
                    (d.workflow_bytes(), d.editor().history_state()),
                )
            });
            let hit = cx
                .debug_bounds("picker-show-every")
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
                cx.update(|w, c| {
                    assert!(
                        studio
                            .read(c)
                            .picker
                            .as_ref()
                            .unwrap()
                            .show_every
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
                assert!(search.is_focused(w) && p.show_all && studio.read(c).library_show_all);
                assert_eq!(input.value(c), "file.mkdir");
                assert_eq!(input.selection(c), Some((0, 1)));
                assert_eq!(p.target.slot, slot);
                assert!(
                    p.search_results(c)
                        .iter()
                        .any(|entry| entry.id == "file.mkdir" && entry.can_insert())
                );
            });
            // Switching has not touched the workflow, and the switch goes back.
            for keys in ["tab", "enter", "end", "enter"] {
                key(cx, keys);
            }
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(200));
            settle(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(!s.picker.as_ref().unwrap().show_all && !s.library_show_all);
                assert!(search.is_focused(w));
            });
            key(cx, "ctrl-a");
            cx.simulate_input("text.trim");
            settle(cx);
            assert!(cx.debug_bounds("picker-show-every").is_none());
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
                assert!(s.no_open_form());
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }
}
