use super::*;
use crate::catalog::fold_search;
use crate::studio::binding_lens_query::{FoundUses, find_lens_uses};

const QUERY_LIMIT: usize = 96;
const RESULT_ROW_HEIGHT: f32 = 36.;

pub(super) struct UseFinder {
    input: ActionSearch,
    query: RefCell<Option<(String, Locale, Rc<FoundUses>)>>,
    // Searching all uses is provisional; the underlying field Lens and its
    // exact scoped row stay in place unless a widened result is chosen.
    wider_scope: Option<Lens>,
    list: FocusHandle,
    clear: FocusHandle,
    empty_return: FocusHandle,
    widen: FocusHandle,
    back: FocusHandle,
    restore: FocusHandle,
    // The ordinal belongs to this exact bounded, localized projection,
    // not to any later results occupying the same focus/list.
    selection: Option<(std::rc::Weak<FoundUses>, usize)>,
    scroll: ScrollHandle,
}

impl UseFinder {
    fn scope<'a>(&'a self, origin: &'a Lens) -> &'a Lens {
        self.wider_scope.as_ref().unwrap_or(origin)
    }

    fn selected_in(&self, results: &Rc<FoundUses>) -> usize {
        self.selection
            .as_ref()
            .filter(|(previous, _)| previous.as_ptr() == Rc::as_ptr(results))
            .map_or(0, |(_, index)| *index)
    }

    fn select(&mut self, results: &Rc<FoundUses>, index: usize) {
        self.selection = Some((Rc::downgrade(results), index));
        self.scroll.scroll_to_item(index);
    }
}

pub(super) struct ParkedFind {
    query: String,
    locale: Locale,
    index: usize,
    row: FocusHandle,
}

fn search_needle(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().take(QUERY_LIMIT + 1).count() > QUERY_LIMIT {
        return None;
    }
    let folded = fold_search(value);
    (!folded.is_empty()).then_some(folded)
}

impl Studio {
    pub(super) fn begin_lens_find(
        &mut self,
        clicked: Option<&FocusHandle>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(panel) = self.binding_lens.as_ref().filter(|panel| {
            panel.finder.is_none()
                && panel.table.is_none()
                && matches!(&panel.lens.origin, Origin::Field { .. })
                && w.is_window_active()
                && panel.lens.total > 0
                && self.binding_lens_current(panel)
                && clicked
                    .is_none_or(|handle| panel.find_button == *handle && handle.is_rendered(w))
        }) else {
            return;
        };
        let restore = w
            .focused(c)
            .filter(|handle| handle.is_rendered(w))
            .unwrap_or_else(|| panel.close.clone());
        let input = ActionSearch::new(c);
        w.focus(&input.focus_handle(c), c);
        self.binding_lens.as_mut().unwrap().finder = Some(UseFinder {
            input,
            query: RefCell::new(None),
            wider_scope: None,
            list: c.focus_handle(),
            clear: c.focus_handle(),
            empty_return: c.focus_handle(),
            widen: c.focus_handle(),
            back: c.focus_handle(),
            restore,
            selection: None,
            scroll: ScrollHandle::new(),
        });
        c.notify();
    }

    fn live_find_results(
        &self,
        panel: &Panel,
        finder: &UseFinder,
        cx: &App,
    ) -> Option<Rc<FoundUses>> {
        if !self.binding_lens_current(panel) || finder.input.is_composing(cx) {
            return None;
        }
        let mut cached = finder.query.borrow_mut();
        let Some(needle) = search_needle(finder.input.value(cx)) else {
            *cached = None;
            return None;
        };
        if let Some((prior, locale, results)) = cached.as_ref()
            && prior == &needle
            && *locale == self.locale
        {
            return Some(results.clone());
        }
        let matches = Rc::new(find_lens_uses(
            self.document.editable()?,
            finder.scope(&panel.lens),
            &needle,
            self.locale,
        )?);
        *cached = Some((needle, self.locale, matches.clone()));
        Some(matches)
    }

    fn clear_lens_find(&mut self, painted: &FocusHandle, w: &mut Window, c: &mut Context<Self>) {
        let Some(finder) = self
            .binding_lens
            .as_mut()
            .and_then(|panel| panel.finder.as_mut())
            .filter(|finder| {
                finder.clear == *painted && painted.is_rendered(w) && !finder.input.is_composing(c)
            })
        else {
            return;
        };
        finder.input = ActionSearch::new(c);
        *finder.query.get_mut() = None;
        finder.selection = None;
        finder.scroll.set_offset(Point::default());
        w.focus(&finder.input.focus_handle(c), c);
        c.notify();
    }

    fn end_lens_find(&mut self, painted: &FocusHandle, w: &mut Window, c: &mut Context<Self>) {
        let current = self
            .binding_lens
            .as_ref()
            .is_some_and(|panel| self.binding_lens_current(panel));
        let Some(panel) = self.binding_lens.as_mut().filter(|panel| {
            panel
                .finder
                .as_ref()
                .is_some_and(|finder| finder.back == *painted && painted.is_rendered(w))
        }) else {
            return;
        };
        let finder = panel.finder.take().unwrap();
        let restore = if current {
            &finder.restore
        } else {
            &panel.close
        };
        w.focus(restore, c);
        c.notify();
    }

    fn return_from_empty_lens_find(
        &mut self,
        from: &FocusHandle,
        painted: &Rc<FoundUses>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some((panel, finder)) = self
            .binding_lens
            .as_ref()
            .and_then(|panel| panel.finder.as_ref().map(|finder| (panel, finder)))
        else {
            return;
        };
        if finder.empty_return != *from
            || !from.is_rendered(w)
            || !w.is_window_active()
            || !self
                .live_find_results(panel, finder, c)
                .is_some_and(|current| current.total == 0 && Rc::ptr_eq(&current, painted))
        {
            return;
        }
        let back = finder.back.clone();
        self.end_lens_find(&back, w, c);
    }

    fn widen_empty_lens_find(
        &mut self,
        from: &FocusHandle,
        painted: &Rc<FoundUses>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some((panel, finder)) = self
            .binding_lens
            .as_ref()
            .and_then(|panel| panel.finder.as_ref().map(|finder| (panel, finder)))
        else {
            return;
        };
        if finder.widen != *from
            || !from.is_rendered(w)
            || !w.is_window_active()
            || !finder.scope(&panel.lens).branch_only()
            || !self
                .live_find_results(panel, finder, c)
                .is_some_and(|current| current.total == 0 && Rc::ptr_eq(&current, painted))
        {
            return;
        }
        let Some(scope) = self
            .document
            .editable()
            .and_then(|draft| inspect_in_origin_branch(draft, &panel.lens, false))
        else {
            return;
        };
        let finder = self.binding_lens.as_mut().unwrap().finder.as_mut().unwrap();
        finder.wider_scope = Some(scope);
        *finder.query.get_mut() = None;
        finder.selection = None;
        finder.scroll.set_offset(Point::default());
        w.focus(&finder.input.focus_handle(c), c);
        c.notify();
    }

    fn select_lens_found_use(
        &mut self,
        index: usize,
        painted: &Rc<FoundUses>,
        from: &FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some((panel, finder)) = self
            .binding_lens
            .as_ref()
            .and_then(|panel| panel.finder.as_ref().map(|finder| (panel, finder)))
        else {
            return;
        };
        if !w.is_window_active() || finder.list != *from || !from.is_rendered(w) {
            return;
        }
        let Some(current) = self
            .live_find_results(panel, finder, c)
            .filter(|current| Rc::ptr_eq(current, painted))
        else {
            return;
        };
        let Some(occurrence) = current.rows.get(index) else {
            return;
        };
        let Some(lens) = self
            .document
            .editable()
            .and_then(|draft| inspect_lens_page(draft, finder.scope(&panel.lens), occurrence.page))
        else {
            return;
        };
        if !lens
            .uses
            .get(occurrence.row)
            .is_some_and(|usage| occurrence.matches(usage))
        {
            return;
        }
        let query = finder.input.value(c).to_owned();
        let visit = panel.field_visit.as_ref().map(|visit| {
            if finder.wider_scope.is_some() {
                let mut widened = visit.on_scope_change(
                    &panel.lens,
                    panel.selected,
                    self.paired_field_for_panel(panel).is_some(),
                );
                widened.find_origin_branch = panel.lens.bookmark_field_use(panel.selected);
                widened
            } else {
                visit.clone()
            }
        });
        let previous = finder.list.clone();
        self.show_binding_lens_at(lens, occurrence.row, visit, w, c);
        if let Some(panel) = self.binding_lens.as_mut()
            && panel
                .finder
                .as_ref()
                .is_none_or(|finder| finder.list != previous)
            && let Some(row) = panel.rows.get(panel.selected).cloned()
            && panel
                .lens
                .uses
                .get(panel.selected)
                .is_some_and(|usage| occurrence.matches(usage))
        {
            panel.parked_find = Some(ParkedFind {
                query,
                locale: self.locale,
                index,
                row,
            });
            c.notify();
        }
    }

    pub(super) fn can_resume_lens_find(&self, panel: &Panel) -> bool {
        panel.finder.is_none()
            && panel.table.is_none()
            && panel.declaration_details.is_none()
            && self.binding_lens_current(panel)
            && panel.parked_find.as_ref().is_some_and(|ticket| {
                ticket.locale == self.locale && panel.rows.get(panel.selected) == Some(&ticket.row)
            })
    }

    pub(super) fn resume_lens_find(
        &mut self,
        painted: &FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(panel) = self.binding_lens.as_ref().filter(|panel| {
            panel.resume_find == *painted
                && painted.is_rendered(w)
                && w.is_window_active()
                && self.can_resume_lens_find(panel)
        }) else {
            return;
        };
        let ticket = panel.parked_find.as_ref().unwrap();
        let Some(needle) = search_needle(&ticket.query) else {
            return;
        };
        let Some(matches) = self
            .document
            .editable()
            .and_then(|draft| find_lens_uses(draft, &panel.lens, &needle, self.locale))
        else {
            return;
        };
        if !matches
            .rows
            .get(ticket.index)
            .zip(panel.lens.uses.get(panel.selected))
            .is_some_and(|(found, use_row)| found.matches(use_row))
        {
            return;
        }
        let input = ActionSearch::new(c);
        if !input.replace_if_current("", &ticket.query, c) {
            return;
        }
        let list = c.focus_handle();
        let scroll = ScrollHandle::new();
        scroll.scroll_to_item(ticket.index);
        let matches = Rc::new(matches);
        let finder = UseFinder {
            input,
            selection: Some((Rc::downgrade(&matches), ticket.index)),
            query: RefCell::new(Some((needle, self.locale, matches))),
            wider_scope: None,
            list: list.clone(),
            clear: c.focus_handle(),
            empty_return: c.focus_handle(),
            widen: c.focus_handle(),
            back: c.focus_handle(),
            restore: ticket.row.clone(),
            scroll,
        };
        let panel = self.binding_lens.as_mut().unwrap();
        panel.parked_find = None;
        panel.finder = Some(finder);
        w.focus(&list, c);
        c.notify();
    }

    fn lens_find_key(&mut self, event: &KeyDownEvent, w: &mut Window, c: &mut Context<Self>) {
        let Some((panel, finder)) = self
            .binding_lens
            .as_ref()
            .and_then(|panel| panel.finder.as_ref().map(|finder| (panel, finder)))
        else {
            return;
        };
        if finder.input.is_composing(c) {
            return;
        }
        let input = finder.input.focus_handle(c);
        let results = self.live_find_results(panel, finder, c);
        let count = results.as_ref().map_or(0, |results| results.rows.len());
        let empty = results.as_ref().filter(|results| results.total == 0);
        let plain = event.keystroke.modifiers == Modifiers::default();
        match event.keystroke.key.as_str() {
            "escape" if plain && !event.is_held => {
                let from = finder.back.clone();
                self.end_lens_find(&from, w, c);
            }
            "tab" if plain || event.keystroke.modifiers == Modifiers::shift() => {
                let mut controls = vec![&input];
                if count > 0 {
                    controls.push(&finder.list);
                }
                if !finder.input.value(c).is_empty() {
                    controls.push(&finder.clear);
                }
                if empty.is_some() {
                    controls.push(&finder.empty_return);
                    if finder.scope(&panel.lens).branch_only() {
                        controls.push(&finder.widen);
                    }
                }
                controls.push(&finder.back);
                let current = controls
                    .iter()
                    .position(|handle| handle.is_focused(w))
                    .unwrap_or(0);
                let next = if plain {
                    current + 1
                } else {
                    current + controls.len() - 1
                };
                let next = controls[next % controls.len()];
                if next == &finder.list
                    && let Some(results) = &results
                {
                    finder.scroll.scroll_to_item(finder.selected_in(results));
                }
                w.focus(next, c);
            }
            "down" if plain && input.is_focused(w) && count > 0 => {
                let finder = self.binding_lens.as_mut().unwrap().finder.as_mut().unwrap();
                finder.select(results.as_ref().unwrap(), 0);
                w.focus(&finder.list, c);
            }
            "up" | "down" | "home" | "end" | "pageup" | "pagedown"
                if plain && finder.list.is_focused(w) && count > 0 =>
            {
                let finder = self.binding_lens.as_mut().unwrap().finder.as_mut().unwrap();
                let visible_rows = (f32::from(finder.scroll.bounds().size.height)
                    / RESULT_ROW_HEIGHT)
                    .floor() as usize;
                let stride = visible_rows.max(1);
                let results = results.as_ref().unwrap();
                let current = finder.selected_in(results);
                let next = match event.keystroke.key.as_str() {
                    "home" => 0,
                    "end" => count - 1,
                    "up" => current.saturating_sub(1),
                    "pageup" => current.saturating_sub(stride),
                    "pagedown" => current.saturating_add(stride).min(count - 1),
                    _ => (current + 1).min(count - 1),
                };
                finder.select(results, next);
            }
            "enter" | "space" if plain && !event.is_held && finder.clear.is_focused(w) => {
                let from = finder.clear.clone();
                self.clear_lens_find(&from, w, c);
            }
            "enter" | "space" if plain && !event.is_held && finder.empty_return.is_focused(w) => {
                if let Some(painted) = empty {
                    let from = finder.empty_return.clone();
                    let painted = painted.clone();
                    self.return_from_empty_lens_find(&from, &painted, w, c);
                }
            }
            "enter" | "space" if plain && !event.is_held && finder.widen.is_focused(w) => {
                if let Some(painted) = empty {
                    let from = finder.widen.clone();
                    let painted = painted.clone();
                    self.widen_empty_lens_find(&from, &painted, w, c);
                }
            }
            "enter" | "space" if plain && !event.is_held && finder.back.is_focused(w) => {
                let from = finder.back.clone();
                self.end_lens_find(&from, w, c);
            }
            "enter"
                if plain
                    && !event.is_held
                    && count > 0
                    && (input.is_focused(w) || finder.list.is_focused(w)) =>
            {
                let from = finder.list.clone();
                let results = results.as_ref().unwrap();
                let index = if input.is_focused(w) {
                    0
                } else {
                    finder.selected_in(results)
                };
                self.select_lens_found_use(index, results, &from, w, c);
            }
            _ => return,
        }
        w.prevent_default();
        c.stop_propagation();
        c.notify();
    }

    pub(super) fn lens_find_view(
        &self,
        panel: &Panel,
        finder: &UseFinder,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = self.locale;
        let title = locale.label(Msg::Source("Find where used", "Tìm nơi sử dụng"));
        let status = if !self.binding_lens_current(panel) {
            locale.label(Msg::Dv21ProvenanceUnavailable)
        } else if finder.input.is_composing(cx) {
            locale.label(Msg::Source("Finish editing to search", "Nhập xong để tìm"))
        } else if finder
            .input
            .value(cx)
            .trim()
            .chars()
            .take(QUERY_LIMIT + 1)
            .count()
            > QUERY_LIMIT
        {
            locale.label(Msg::Source(
                "Use at most 96 characters",
                "Dùng tối đa 96 ký tự",
            ))
        } else if search_needle(finder.input.value(cx)).is_none() {
            locale.label(Msg::Source(
                "Enter an action or field name",
                "Nhập tên hành động hoặc trường",
            ))
        } else if finder.wider_scope.is_some() {
            locale.label(Msg::Source(
                "Matches across all uses",
                "Kết quả trong mọi nơi sử dụng",
            ))
        } else {
            locale.label(Msg::Source(
                "Matches in this view",
                "Kết quả trong chế độ xem này",
            ))
        };
        let results = self.live_find_results(panel, finder, cx);
        let empty = results.as_ref().filter(|matches| matches.total == 0);
        let count = if empty.is_some() {
            locale
                .label(Msg::Source(
                    "No matching authored uses in this scope",
                    "Không tìm thấy nơi sử dụng trong phạm vi này",
                ))
                .to_owned()
        } else if let Some(matches) = &results {
            format!("{status} · {}/{}", matches.rows.len(), matches.total)
        } else {
            status.to_owned()
        };
        let clear = finder.clear.clone();
        let back = finder.back.clone();
        let list = finder.list.clone();
        let available = results.as_ref().map_or(0, |matches| matches.rows.len());
        let selected = results
            .as_ref()
            .map_or(0, |results| finder.selected_in(results));
        let rows = results.as_ref().into_iter().flat_map(|matches| {
            let list = list.clone();
            matches.rows.iter().enumerate().map(move |(index, found)| {
                let matches = matches.clone();
                let from = list.clone();
                let field = found
                    .entry
                    .fields()
                    .nth(found.field_index)
                    .expect("canonical field");
                let direction = locale.label(if field.role == FieldRole::Output {
                    Msg::Source("Target", "Đích")
                } else {
                    Msg::Source("Source", "Nguồn")
                });
                let field =
                    locale.label(crate::catalog::binding_label(field).expect("authoring field"));
                let action = locale.label(found.entry.title);
                let label = format!("#{} · {action} · {direction}: {field}", found.ordinal);
                // A press belongs to this rendered result set, not just a
                // screen index reused by a later query.
                let key = ElementId::from((
                    ElementId::from(&list),
                    format!("lens-find-row-{:p}-{index}", Rc::as_ptr(&matches)),
                ));
                // Keep focus on the listbox owner: a focusable option would
                // also become its own active descendant during mouse-down.
                // The click still resolves the exact rendered result.
                div()
                    .id(key)
                    .debug_selector(move || format!("binding-lens-find-result-{index}"))
                    .role(Role::ListBoxOption)
                    .flex()
                    .items_center()
                    .flex_none()
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .cursor_pointer()
                    .hover(move |style| style.bg(rgb(theme.hover)))
                    .aria_label(label.clone())
                    .aria_position_in_set(index)
                    .aria_selected(selected == index)
                    .min_w_0()
                    .w_full()
                    .h(px(RESULT_ROW_HEIGHT))
                    .px_2()
                    .when(selected == index, |row| {
                        row.aria_active_descendant().bg(rgb(theme.selection))
                    })
                    .child(div().min_w_0().truncate().child(label))
                    .on_click(cx.listener(move |this, _, w, c| {
                        this.select_lens_found_use(index, &matches, &from, w, c);
                    }))
            })
        });
        let clear_label = locale.label(Msg::Source("Clear search", "Xóa tìm kiếm"));
        let back_label = locale.label(Msg::Back);
        div()
            .id("binding-lens-find-dialog")
            .debug_selector(|| "binding-lens-find-dialog".into())
            .role(Role::Dialog)
            .aria_label(title)
            .flex()
            .flex_col()
            .gap_2()
            .w(px(440.))
            .max_w_full()
            .max_h_full()
            .p_3()
            .bg(rgb(theme.workspace))
            .border_1()
            .border_color(rgb(theme.control_outline))
            .rounded(px(metrics::DIALOG_RADIUS))
            .shadow_lg()
            .on_key_down(cx.listener(Self::lens_find_key))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(finder.input.labeled_field(title, "binding-lens-find-input"))
            .child(
                div()
                    .id("binding-lens-find-count")
                    .debug_selector(|| "binding-lens-find-count".into())
                    .role(Role::Status)
                    .aria_label(count.clone())
                    .text_size(px(metrics::CAPTION))
                    .child(count),
            )
            .child(
                div()
                    .id("binding-lens-find-results")
                    .role(Role::ListBox)
                    .aria_size_of_set(available)
                    .aria_label(
                        locale.label(Msg::Source("Matching occurrences", "Các nơi dùng phù hợp")),
                    )
                    .aria_keyshortcuts("Up Down Home End PageUp PageDown Enter")
                    .track_focus(&finder.list)
                    .track_scroll(&finder.scroll)
                    .min_h_0()
                    .max_h(px(240.))
                    .overflow_y_scroll()
                    .children(rows),
            )
            .when_some(empty, |modal, painted| {
                let painted = painted.clone();
                let from = finder.empty_return.clone();
                let label = locale.label(Msg::Source(
                    "Back to current use list",
                    "Về danh sách sử dụng hiện tại",
                ));
                let widen_result = painted.clone();
                let widen = finder.widen.clone();
                let all = locale.label(Msg::Source("Search all uses", "Tìm trong mọi nơi sử dụng"));
                modal.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            button(theme, &finder.empty_return)
                                .debug_selector(|| "binding-lens-find-empty-return".into())
                                .track_focus(&finder.empty_return)
                                .aria_label(label)
                                .px_2()
                                .child(label)
                                .on_click(cx.listener(move |this, _, w, c| {
                                    this.return_from_empty_lens_find(&from, &painted, w, c);
                                })),
                        )
                        .when(finder.scope(&panel.lens).branch_only(), |actions| {
                            actions.child(
                                button(theme, &finder.widen)
                                    .debug_selector(|| "binding-lens-find-widen".into())
                                    .track_focus(&finder.widen)
                                    .aria_label(all)
                                    .px_2()
                                    .child(all)
                                    .on_click(cx.listener(move |this, _, w, c| {
                                        this.widen_empty_lens_find(&widen, &widen_result, w, c);
                                    })),
                            )
                        }),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap_2()
                    .when(!finder.input.value(cx).is_empty(), |footer| {
                        footer.child(
                            button(theme, &finder.clear)
                                .debug_selector(|| "binding-lens-find-clear".into())
                                .track_focus(&finder.clear)
                                .px_2()
                                .aria_label(clear_label)
                                .child(clear_label)
                                .on_click(cx.listener(move |this, _, w, c| {
                                    this.clear_lens_find(&clear, w, c)
                                })),
                        )
                    })
                    .child(
                        button(theme, &finder.back)
                            .debug_selector(|| "binding-lens-find-back".into())
                            .track_focus(&finder.back)
                            .px_2()
                            .aria_label(back_label)
                            .child(back_label)
                            .on_click(
                                cx.listener(move |this, _, w, c| this.end_lens_find(&back, w, c)),
                            ),
                    ),
            )
    }
}
