// The panel and the contextual picker share the same bounded catalog projection.
use super::*;
use crate::catalog::Msg;

#[path = "library/family_navigation.rs"]
mod family_navigation;
#[path = "library/live_status.rs"]
mod live_status;

pub(super) fn library_icon(entry: &Entry) -> Icon {
    // R3 owns the semantic name. Only bundled monochrome masks are eligible;
    // neither a translated title nor workflow data is an asset path.
    match lensweft_catalog::resolve(entry.id, Some(entry.version)).map(|item| item.icon) {
        Ok("terminal") => Icon::Log,
        Ok("settings")
            if (entry.id, entry.version) == (crate::catalog::ENVIRONMENT_ID, 1)
                && entry.factory_insert_only()
                && entry.can_insert() =>
        {
            Icon::EnvironmentSettings
        }
        Ok("warning") if (entry.id, entry.version) == (crate::catalog::BUSINESS_ID, 1) => {
            Icon::Warning
        }
        Ok("file-text") => Icon::File,
        Ok("hash") => Icon::Hash,
        Ok("file-check") => Icon::FileCheck,
        Ok("table") => Icon::Table,
        Ok("lookup") => Icon::Lookup,
        Ok("json")
            if (entry.id, entry.version) == ("data.parse_json", 1)
                && entry.factory_insert_only()
                && entry.can_insert() =>
        {
            Icon::Json
        }
        Ok("replace") => Icon::Replace,
        Ok("validate") => Icon::Validate,
        Ok("trim") => Icon::Trim,
        Ok("split") => Icon::Split,
        Ok("calendar") => Icon::Calendar,
        _ => Icon::Actions,
    }
}

struct LibraryDrag {
    entry: &'static Entry,
    workflow: lensweft_editor::Id,
    revision: u64,
}

struct DragPreview(Theme, Locale, &'static Entry);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = self.0;
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .h(px(metrics::ROW_COMFORTABLE))
            .rounded(px(metrics::CONTROL_RADIUS))
            .border_1()
            .border_color(rgb(theme.accent))
            .bg(rgb(theme.selection))
            .text_color(rgb(theme.ink))
            .text_size(px(metrics::BODY))
            .child(library_icon(self.2).glyph(theme.accent))
            .child(self.1.label(self.2.title))
    }
}

fn family_entries(entries: &[&Entry]) -> Vec<(crate::catalog::Group, usize)> {
    family_navigation::starts(
        entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| entry.can_insert().then_some((entry.group, index))),
    )
}

impl Studio {
    pub(super) fn library_results(&self, cx: &App) -> Vec<&'static Entry> {
        Filter {
            locale: self.locale,
            group: None,
        }
        .results(self.library_search.value(cx))
    }

    // Headings and view-only entries take up scroll slots, but neither
    // participates in keyboard traversal. Always use the current filter.
    fn library_stops(&self, cx: &App) -> impl Iterator<Item = (usize, &FocusHandle)> {
        let mut group = None;
        let mut headings = 0;
        self.library_results(cx)
            .into_iter()
            .enumerate()
            .filter_map(move |(index, entry)| {
                if group != Some(entry.group) {
                    group = Some(entry.group);
                    headings += 1;
                }
                self.library_rows
                    .get(&(entry.id, entry.version))
                    .map(|handle| (index + headings, handle))
            })
    }

    // Reveal only on navigation or resize. A normal render must not undo
    // pointer scrolling or move keyboard focus out of another control.
    pub(super) fn reveal_library_focus(&self, window: &Window, cx: &mut Context<Self>) {
        if !self.library_rows.values().any(|f| f.is_focused(window)) {
            return;
        }
        let slot = self
            .library_stops(cx)
            .find_map(|(slot, handle)| handle.is_focused(window).then_some(slot));
        if let Some(slot) = slot {
            self.library_scroll.scroll_to_item(slot);
            cx.notify();
        }
    }

    pub(super) fn move_library(&self, backward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx)
            || self.outline
            || self.document.editable().is_none()
            || !self.show_panel(Panel::Actions, window)
        {
            return;
        }
        let search = self.library_search.focus_handle(cx);
        let mut rows = vec![(None, &search)];
        rows.extend(
            self.library_stops(cx)
                .map(|(slot, handle)| (Some(slot), handle)),
        );
        let Some(current) = rows
            .iter()
            .position(|(_, handle)| handle.is_focused(window))
        else {
            return;
        };
        let next = if backward {
            current + rows.len() - 1
        } else {
            current + 1
        };
        let (slot, handle) = rows[next % rows.len()];
        if let Some(slot) = slot {
            self.library_scroll.scroll_to_item(slot);
        }
        window.focus(handle, cx);
        cx.notify();
    }

    fn move_library_family(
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
        if event.keystroke.modifiers != gpui::Modifiers::control()
            || event.is_held
            || !window.is_window_active()
            || self.blocked(cx)
            || self.outline
            || self.document.editable().is_none()
            || !self.show_panel(Panel::Actions, window)
            || self.workbench.drag.is_some()
            || cx.has_active_drag()
            || self.variables.is_some()
            || self.binding_lens.is_some()
            || self.debugger.is_some()
            || self.test_panel.is_some()
            || self.live_presentation.is_some()
        {
            return;
        }

        // Focus and the current projection are sampled together, synchronously.
        // No previously painted row or deferred event can retarget the move.
        let entries = self.library_results(cx);
        let search = self.library_search.focus_handle(cx);
        let origin = if search.is_focused(window) && search.is_rendered(window) {
            None
        } else {
            let Some(entry) = entries.iter().find(|entry| {
                entry.can_insert()
                    && self
                        .library_rows
                        .get(&(entry.id, entry.version))
                        .is_some_and(|row| row.is_focused(window) && row.is_rendered(window))
            }) else {
                return;
            };
            Some(entry.group)
        };
        let families = family_entries(&entries);
        let Some(index) = family_navigation::landing(&families, origin, backward) else {
            return;
        };
        let entry = entries[index];
        let Some(target) = self.library_rows.get(&(entry.id, entry.version)) else {
            return;
        };
        let Some((slot, _)) = self.library_stops(cx).find(|(_, row)| *row == target) else {
            return;
        };
        let viewport = self.library_scroll.bounds();
        if !target.is_rendered(window)
            || viewport.size.width <= px(0.)
            || viewport.size.height <= px(0.)
            || !self
                .library_scroll
                .bounds_for_item(slot)
                .is_some_and(|row| row.size.width > px(0.) && row.size.height > px(0.))
        {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        window.focus(target, cx);
        self.reveal_library_focus(window, cx);
    }

    pub(super) fn add_library_result(
        &mut self,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self
            .library_results(cx)
            .into_iter()
            .find(|e| e.can_insert())
        else {
            return;
        };
        self.add_library_entry(entry, revision, window, cx);
    }

    fn add_library_entry(
        &mut self,
        entry: &'static Entry,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.document.editable() else {
            return;
        };
        let target = draft.target_after_selection();
        self.configure_library_entry(entry, revision, target, window, cx);
    }

    pub(super) fn configure_library_entry(
        &mut self,
        entry: &'static Entry,
        revision: u64,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx)
            || self.outline
            || !self.show_panel(Panel::Actions, window)
            || !self
                .library_results(cx)
                .iter()
                .any(|e| (e.id, e.version) == (entry.id, entry.version) && e.can_insert())
        {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        if &target.slot.workflow != draft.document().id() {
            return;
        }
        let target = match draft.drop_target(target, revision) {
            Ok(target) => target,
            Err(message) => {
                self.set_status(message, true);
                cx.notify();
                return;
            }
        };
        let position = self.insertion_position(&target);
        // Both pointer and keyboard paths stage the existing form. Only Submit
        // dispatches InsertAction, after validation against the captured slot.
        self.open_picker(
            target,
            position,
            window.focused(cx),
            entry.uses_binding_form(),
            window,
            cx,
        );
        if entry.uses_binding_form() {
            self.configure_bindings(entry, file_form::FormMode::Insert, window, cx);
        }
    }

    pub(super) fn library_gap(
        &self,
        element: Stateful<Div>,
        target: Target,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        if self.blocked(cx) || self.outline {
            return element;
        }
        let workflow = target.slot.workflow.clone();
        let revision = target.slot.revision;
        // GPUI hitboxes already include canvas zoom, pan and clipping.
        element
            .drag_over::<LibraryDrag>(move |style, drag, window, _| {
                if window.is_window_active()
                    && drag.workflow == workflow
                    && drag.revision == revision
                {
                    style
                        .bg(rgb(theme.selection))
                        .border_color(rgb(theme.accent))
                } else {
                    style
                }
            })
            .on_drop(cx.listener(move |this, drag: &LibraryDrag, window, cx| {
                if window.is_window_active() && drag.workflow == target.slot.workflow {
                    this.configure_library_entry(
                        drag.entry,
                        drag.revision,
                        target.clone(),
                        window,
                        cx,
                    );
                }
            }))
    }

    pub(super) fn library(
        &self,
        draft: Option<&Draft>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = self.locale;
        let blocked = self.property.is_some() || self.file_busy;
        let single = crate::workbench::Band::of(self.last_width) == crate::workbench::Band::Single;
        let entries = self.library_results(cx);
        let inventory = if self.library_search.value(cx).trim().is_empty() {
            live_status::catalog_inventory(locale)
        } else {
            let listed = Filter {
                locale,
                group: None,
            }
            .results("")
            .len();
            live_status::library_matches(locale, entries.len(), listed)
        };
        let insertable = draft.is_some() && !blocked && !self.library_search.is_composing(cx);
        let family_shortcut = (insertable && !self.outline && family_entries(&entries).len() > 1)
            .then(|| {
                locale.label(Msg::Source(
                    "Ctrl+PageDown / Ctrl+PageUp: move between action families",
                    "Ctrl+PageDown / Ctrl+PageUp: chuyển giữa các nhóm hành động",
                ))
            });
        let show_shortcut = insertable && entries.iter().any(|e| e.can_insert());
        let shortcut = locale.label(Msg::ChooseActionShortcut);
        let inventory = live_status::library_inventory(theme, inventory);
        // A compact drawer has one status row, not a separate header and
        // footer taking height from the actionable result list.
        let status = if single {
            div()
                .flex()
                .flex_none()
                .items_center()
                .min_w_0()
                .child(div().flex_1().min_w_0().child(inventory))
                .when(show_shortcut, |bar| {
                    bar.child(
                        div()
                            .id("library-compact-shortcut")
                            .role(Role::Label)
                            .aria_label(shortcut)
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .px_2()
                            .text_color(rgb(theme.muted))
                            .text_size(px(metrics::CAPTION))
                            .when_some(family_shortcut, |item, help| item.aria_description(help))
                            .tooltip(super::commands::tip(
                                theme,
                                &family_shortcut.map_or_else(
                                    || shortcut.to_owned(),
                                    |help| format!("{shortcut} · {help}"),
                                ),
                            ))
                            .child(shortcut),
                    )
                })
                .into_any_element()
        } else {
            inventory.into_any_element()
        };
        let mut list = div()
            .id("library-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.library_scroll)
            .px_2();
        let mut group = None;
        for &entry in &entries {
            if group != Some(entry.group) {
                group = Some(entry.group);
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .h(px(self.row_height()))
                        .px_1()
                        .text_color(rgb(theme.muted))
                        .text_size(px(metrics::CAPTION))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(locale.label(entry.group.labels())),
                );
            }
            let title = locale.label(entry.title);
            let id = (entry.id, entry.version);
            if let Some(draft) = draft
                && insertable
                && entry.can_insert()
            {
                let revision = draft.document().revision();
                let studio = cx.entity();
                let drag = LibraryDrag {
                    entry,
                    revision,
                    workflow: draft.document().id().clone(),
                };
                list = list.child(
                    button(theme, id)
                        .debug_selector(move || format!("library-{}", entry.id))
                        .key_context("ActivateChoice LibraryRow")
                        .track_focus(&self.library_rows[&id])
                        .h(px(self.row_height().max(metrics::BUTTON)))
                        .w_full()
                        .px_1()
                        .aria_label(format!(
                            "{title} · {}",
                            locale.label(Msg::InsertAfterSelection)
                        ))
                        .child(library_icon(entry).glyph(theme.accent))
                        .child(div().flex_1().truncate().child(title))
                        .child(Icon::Plus.glyph(theme.accent))
                        .on_action(cx.listener(move |this, _: &ActivateChoice, w, cx| {
                            this.add_library_entry(entry, revision, w, cx)
                        }))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.add_library_entry(entry, revision, w, cx)
                        }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|s, _, _, _| s.library_pressed = true),
                        )
                        .on_drag(drag, move |drag, _, window, cx| {
                            if !studio.read(cx).library_pressed {
                                window.defer(cx, |window, cx| {
                                    cx.stop_active_drag(window);
                                });
                            }
                            cx.new(|_| DragPreview(theme, locale, drag.entry))
                        }),
                );
            } else {
                list = list.child(
                    div()
                        .id(id)
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_1()
                        .h(px(self.row_height()))
                        .text_color(rgb(theme.muted))
                        .child(div().flex_1().truncate().child(title))
                        .child(Icon::Lock.glyph(theme.muted).size(px(12.)))
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(metrics::CAPTION))
                                .child(locale.label(Msg::ViewOnly)),
                        ),
                );
            }
        }
        if entries.is_empty() {
            list = list.child(
                div()
                    .p_2()
                    .text_color(rgb(theme.muted))
                    .child(locale.label(Msg::NoMatchingActions)),
            );
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .when(!blocked, |panel| {
                panel.child(
                    div()
                        .key_context("LibraryQuery")
                        .flex_none()
                        .px_2()
                        .pb_1()
                        .when(single, |header| header.pb_0())
                        .child(
                            self.library_search
                                .field(locale, "lensweft.action-library.search"),
                        ),
                )
            })
            .on_key_down(cx.listener(move |studio, event: &KeyDownEvent, w, c| {
                studio.move_library_family(event, w, c);
            }))
            .child(status)
            .child(list)
            .when(!single && show_shortcut, |panel| {
                panel.child(
                    div()
                        .id("library-shortcut-footer")
                        .flex_none()
                        .px_2()
                        .py_1()
                        .border_t_1()
                        .border_color(rgb(theme.border))
                        .text_color(rgb(theme.muted))
                        .text_size(px(metrics::CAPTION))
                        .when_some(family_shortcut, |footer, help| {
                            footer
                                .role(Role::Label)
                                .aria_label(shortcut)
                                .aria_description(help)
                                .tooltip(super::commands::tip(theme, help))
                        })
                        .child(shortcut),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use crate::catalog::{Filter, Group, LOG, Locale};

    #[test]
    fn insertable_rows_use_their_exact_catalog_masks() {
        use crate::style::Assets;
        use gpui::AssetSource;

        let mut checked = 0;
        for row in Filter::default()
            .results("")
            .into_iter()
            .filter(|e| e.can_insert())
        {
            let entry = lensweft_catalog::resolve(row.id, Some(row.version)).unwrap();
            let path = super::library_icon(row).asset();
            assert_eq!(path, format!("{}.svg", entry.icon), "{}", row.id);
            let mask = Assets.load(path).unwrap().expect("bundled action mask");
            let svg = std::str::from_utf8(&mask).unwrap();
            assert!(svg.contains(r#"width="16" height="16""#), "{path}");
            assert!(svg.contains(r#"stroke-width="1.95""#), "{path}");
            checked += 1;
        }
        assert_eq!(checked, 14);
    }

    #[test]
    fn library_groups_are_contiguous_and_identities_survive_translation() {
        let mut keys = Vec::new();
        for locale in [Locale::En, Locale::Vi] {
            let filter = Filter {
                locale,
                group: None,
            };
            let entries = filter.results("");
            let groups: Vec<_> = entries
                .chunk_by(|a, b| a.group == b.group)
                .map(|rows| (rows[0].group, rows.len()))
                .collect();
            assert_eq!(
                groups,
                [
                    (Group::System, 3),
                    (Group::Desktop, 1),
                    (Group::Browser, 5),
                    (Group::File, 3),
                    (Group::Excel, 1),
                    (Group::Text, 5),
                    (Group::Data, 2),
                ]
            );
            let ids: Vec<_> = entries.iter().map(|e| (e.id, e.version)).collect();
            assert_eq!(
                ids.iter().collect::<std::collections::HashSet<_>>().len(),
                20
            );
            if !keys.is_empty() {
                assert_eq!(ids, keys);
            }
            keys = ids;
            for query in ["message log", "ghi nhat ky", "GHI NHẬT KÝ"] {
                let found = filter.results(query);
                assert_eq!(found.len(), 1);
                assert_eq!((found[0].id, found[0].version), (LOG.id, LOG.version));
            }
            assert_eq!(entries.iter().filter(|e| e.can_insert()).count(), 14);
            assert!(entries.iter().skip(1).all(|e| e.bind("sample").is_err()));
        }
    }
}

#[cfg(test)]
#[path = "library/drag_test.rs"]
mod drag_test;

#[cfg(all(test, debug_assertions, any(target_os = "linux", windows)))]
mod family_navigation_view_tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};

    #[gpui::test]
    fn library_keyboard_pages_by_insertable_family_without_activating(cx: &mut TestAppContext) {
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
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                w.activate_window();
                c.notify();
            });
            cx.simulate_accessibility_activation();
            cx.run_until_parked();
            let toggle = |cx: &mut VisualTestContext| {
                cx.simulate_keystrokes("ctrl-k");
                cx.simulate_input("view.actions");
                cx.simulate_keystrokes("enter");
                cx.run_until_parked();
            };
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                toggle(cx);
            }
            toggle(cx);
            let (search, original) = cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                assert!(search.is_focused(w) && search.is_rendered(w));
                let draft = s.document.editable().unwrap();
                (
                    search,
                    (draft.workflow_bytes(), draft.editor().history_state()),
                )
            });
            cx.simulate_input("text.trim");
            cx.run_until_parked();
            cx.simulate_keystrokes("ctrl-pagedown ctrl-pageup");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(search.is_focused(w) && s.picker.is_none());
                assert_eq!(s.library_search.value(c), "text.trim");
            });
            cx.simulate_keystrokes("ctrl-a backspace");
            cx.run_until_parked();
            for (keys, id) in [
                ("ctrl-pagedown", "system.log"),
                ("ctrl-pagedown", "file.checksum"),
                ("ctrl-pageup", "system.log"),
            ] {
                cx.simulate_keystrokes(keys);
                cx.run_until_parked();
                let row = cx
                    .debug_bounds(match id {
                        "system.log" => "library-system.log",
                        _ => "library-file.checksum",
                    })
                    .unwrap();
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let focus = &s.library_rows[&(id, 1)];
                    assert!(focus.is_focused(w) && focus.is_rendered(w));
                    let viewport = s.library_scroll.bounds();
                    assert!(viewport.contains(&row.center()));
                    assert!(s.library_search.value(c).is_empty() && s.picker.is_none());
                    let draft = s.document.editable().unwrap();
                    assert_eq!(
                        (draft.workflow_bytes(), draft.editor().history_state()),
                        original
                    );
                });
            }
        }
    }
}
