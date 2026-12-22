//! Read-only authored field schema for one exact typed Picker result.
use super::*;
use crate::catalog::binding_label;
use lensweft_catalog::Role as FieldRole;
use std::cell::OnceCell;

fn preview_role(role: &FieldRole) -> Option<Msg> {
    match role {
        FieldRole::Input => Some(Msg::Source("Input", "Đầu vào")),
        FieldRole::Output => Some(Msg::Source("Output", "Đầu ra")),
        // No credential or authority-dependent variation in this preview.
        FieldRole::VariableInput | FieldRole::CredentialInput => None,
    }
}

struct FieldReading {
    focus: Vec<FocusHandle>,
    selected: Cell<usize>,
    scroll: ScrollHandle,
}

impl FieldReading {
    fn active(&self, window: &Window) -> Option<usize> {
        self.focus.iter().position(|focus| focus.is_focused(window))
    }
}

struct LibraryFieldsOrigin {
    search: FocusHandle,
    query: String,
    authorable_only: bool,
}

pub(super) struct ActionPreview {
    entry: &'static Entry,
    draft: DraftPin,
    target: Target,
    input: FocusHandle,
    caller: FocusHandle,
    library_search: Option<LibraryFieldsOrigin>,
    query: String,
    group: Option<crate::catalog::Group>,
    authorable_only: bool,
    locale: Locale,
    reading: OnceCell<FieldReading>,
}

impl ActionPreview {
    pub(super) fn supports(entry: &Entry) -> bool {
        entry.can_insert()
            && entry.uses_binding_form()
            && entry.fields().next().is_some()
            && entry
                .fields()
                .all(|field| preview_role(&field.role).is_some() && binding_label(field).is_some())
    }

    pub(super) fn offer(
        studio: &Studio,
        picker: &Picker,
        entry: &'static Entry,
        cx: &App,
    ) -> Option<Rc<Self>> {
        Self::offer_for(studio, picker, entry, None, cx)
    }

    fn offer_for(
        studio: &Studio,
        picker: &Picker,
        entry: &'static Entry,
        library_caller: Option<FocusHandle>,
        cx: &App,
    ) -> Option<Rc<Self>> {
        let Phase::Search(input) = &picker.phase else {
            return None;
        };
        if !Self::supports(entry) || picker.family_menu_open || picker.action_preview.is_some() {
            return None;
        }
        Some(Rc::new(Self {
            entry,
            draft: DraftPin::current(studio)?,
            target: picker.target.clone(),
            input: input.focus_handle(cx),
            library_search: library_caller.as_ref().map(|_| LibraryFieldsOrigin {
                search: studio.library_search.focus_handle(cx),
                query: studio.library_search.value(cx).to_owned(),
                authorable_only: studio.library_authorable_only,
            }),
            caller: library_caller.unwrap_or_else(|| picker.result_focus(entry).clone()),
            query: input.value(cx).to_owned(),
            group: picker.filter.group,
            authorable_only: picker.authorable_only,
            locale: picker.filter.locale,
            reading: OnceCell::new(),
        }))
    }

    pub(super) fn reading_tab_stop(&self, window: &Window) -> Option<&FocusHandle> {
        let reading = self.reading.get()?;
        let index = reading.active(window).unwrap_or(reading.selected.get());
        reading
            .focus
            .get(index)
            .filter(|focus| focus.is_rendered(window))
    }

    pub(super) fn fields_return_focus(&self) -> Option<FocusHandle> {
        let reading = self.reading.get()?;
        let index = reading.selected.get();
        reading.scroll.scroll_to_item(index);
        reading.focus.get(index).cloned()
    }

    pub(super) fn reveal_reading_focus(&self, window: &Window) -> bool {
        let Some(reading) = self.reading.get() else {
            return false;
        };
        let Some(index) = reading.active(window) else {
            return false;
        };
        reading.selected.set(index);
        reading.scroll.scroll_to_item(index);
        true
    }

    fn current(&self, studio: &Studio, window: &Window, cx: &App) -> bool {
        window.is_window_active()
            && !studio.file_busy
            && self.draft.matches(studio)
            && studio.picker.as_ref().is_some_and(|picker| {
                matches!(&picker.phase, Phase::Search(input)
                    if !input.is_composing(cx)
                        && input.focus_handle(cx) == self.input
                        && input.value(cx) == self.query.as_str())
                    && !picker.family_menu_open
                    && picker.target.slot == self.target.slot
                    && picker.filter.group == self.group
                    && picker.filter.locale == self.locale
                    && picker.authorable_only == self.authorable_only
                    && picker.search_results(cx).iter().any(|entry| {
                        (entry.id, entry.version) == (self.entry.id, self.entry.version)
                            && entry.can_insert()
                    })
            })
    }
}

impl Studio {
    pub(super) fn open_picker_preview_from_library(
        &mut self,
        entry: &'static Entry,
        target: Target,
        caller: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.picker.is_some() {
            return;
        }
        let position = self.insertion_position(&target);
        self.open_picker(target, position, Some(caller.clone()), true, window, cx);
        let offer = self
            .picker
            .as_ref()
            .and_then(|picker| ActionPreview::offer_for(self, picker, entry, Some(caller), cx));
        if !offer.is_some_and(|offer| self.open_picker_action_preview(&offer, window, cx)) {
            self.close_picker(window, cx);
        }
    }

    pub(super) fn open_picker_action_preview(
        &mut self,
        offer: &Rc<ActionPreview>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !offer.current(self, window, cx) || !offer.caller.is_rendered(window) {
            return false;
        }
        let picker = self.picker.as_mut().unwrap();
        if picker.action_preview.is_some() {
            return false;
        }
        offer.reading.get_or_init(|| FieldReading {
            focus: offer.entry.fields().map(|_| cx.focus_handle()).collect(),
            selected: Cell::new(0),
            scroll: ScrollHandle::new(),
        });
        picker.action_preview = Some(offer.clone());
        window.focus(&picker.cancel, cx);
        cx.notify();
        true
    }

    pub(super) fn dismiss_picker_action_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let current = self
            .picker
            .as_ref()
            .and_then(|p| p.action_preview.as_ref())
            .is_some_and(|offer| offer.current(self, window, cx));
        let Some(offer) = self.picker.as_mut().and_then(|p| p.action_preview.take()) else {
            return false;
        };
        if offer.library_search.is_some() {
            self.return_to_library_fields_origin(offer, current, false, window, cx);
            return true;
        }
        let picker = self.picker.as_ref().unwrap();
        let current = offer.current(self, window, cx);
        // The result is about to be painted again; the captured stable
        // handle identifies the exact row, not a transient DOM position.
        let focus = if current {
            offer.caller.clone()
        } else {
            picker.phase.focus_handle(cx)
        };
        window.focus(&focus, cx);
        cx.notify();
        true
    }

    fn library_field_caller_current(&self, offer: &ActionPreview, cx: &App) -> bool {
        let Some(origin) = &offer.library_search else {
            return false;
        };
        if !offer.draft.matches(self)
            || self.locale != offer.locale
            || self.outline
            || self.library_search.focus_handle(cx) != origin.search
            || self.library_search.is_composing(cx)
            || self.library_search.value(cx) != origin.query.as_str()
            || self.library_authorable_only != origin.authorable_only
            || self
                .document
                .editable()
                .is_none_or(|draft| draft.target_after_selection().slot != offer.target.slot)
        {
            return false;
        }
        let results = self.library_results(cx);
        if offer.caller == origin.search {
            // The header Fields control owns only its exact single result.
            matches!(results.as_slice(), [entry] if std::ptr::eq(*entry, offer.entry))
        } else {
            // A multi-result preview owns an exact Library row, not its
            // old list index. A change to the query cannot rebase this visit.
            self.library_rows
                .get(&(offer.entry.id, offer.entry.version))
                == Some(&offer.caller)
                && results
                    .iter()
                    .any(|entry| std::ptr::eq(*entry, offer.entry))
        }
    }

    fn return_to_library_fields_origin(
        &mut self,
        offer: Rc<ActionPreview>,
        preview_current: bool,
        edit_search: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let origin = offer.library_search.as_ref().unwrap();
        let focus = if edit_search {
            &origin.search
        } else {
            &offer.caller
        }
        .clone();
        let current = preview_current && self.library_field_caller_current(&offer, cx);
        let visible = self.show_panel(Panel::Actions, window);
        let collapsed = current
            && self
                .picker
                .as_ref()
                .is_some_and(|p| p.cancel.is_rendered(window))
            && Self::compact(window)
            && self.workbench.drawer.is_none()
            && !self.workbench.focus
            && !visible
            && !focus.is_rendered(window);
        if edit_search && current && visible && focus.is_rendered(window) {
            self.picker.as_mut().unwrap().restore_focus = Some(focus.clone());
        }
        self.close_picker(window, cx);
        if collapsed && !self.blocked(cx) {
            self.workbench.drawer = Some(Side::Left);
            window.focus(&self.library_trigger, cx);
            cx.on_next_frame(window, move |s, w, c| {
                s.finish_library_fields_reflow_return(offer, focus, true, w, c);
            });
            cx.notify();
        }
    }

    fn finish_library_fields_reflow_return(
        &mut self,
        offer: Rc<ActionPreview>,
        focus: FocusHandle,
        retry: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_window_active()
            || !self.library_trigger.is_focused(window)
            || self.blocked(cx)
            || self.variables.is_some()
            || self.binding_lens.is_some()
            || self.debugger.is_some()
            || self.test_panel.is_some()
            || self.live_presentation.is_some()
            || self.workbench.drawer != Some(Side::Left)
            || !self.show_panel(Panel::Actions, window)
            || !self.library_field_caller_current(&offer, cx)
        {
            return;
        }
        if focus.is_rendered(window) {
            window.focus(&focus, cx);
            self.reveal_library_focus(window, cx);
            cx.notify();
        } else if retry {
            cx.on_next_frame(window, move |s, w, c| {
                s.finish_library_fields_reflow_return(offer, focus, false, w, c);
            });
        }
    }

    pub(super) fn picker_preview_edit_search(
        &self,
        picker: &Picker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let label = picker
            .filter
            .locale
            .label(Msg::Source("Edit search", "Sửa tìm kiếm"));
        let painted = picker.action_preview.clone();
        let keyboard = painted.clone();
        button(theme, "picker-preview-edit-search")
            .debug_selector(|| "picker-preview-edit-search".into())
            .track_focus(&picker.preview_edit_search)
            .key_context("ActivateChoice")
            .px_2()
            .aria_label(label)
            .child(label)
            .on_action(cx.listener(move |studio, _: &ActivateChoice, window, cx| {
                if let Some(offer) = &keyboard {
                    studio.resume_picker_search(offer, window, cx);
                }
            }))
            .on_click(cx.listener(move |studio, _, window, cx| {
                if let Some(offer) = &painted {
                    studio.resume_picker_search(offer, window, cx);
                }
            }))
    }

    fn resume_picker_search(
        &mut self,
        offer: &Rc<ActionPreview>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Neither a retired preview nor a press from its old paint can
        // change focus or dismiss a newer preview.
        if !offer.current(self, window, cx)
            || !self.picker.as_ref().is_some_and(|picker| {
                picker.preview_edit_search.is_rendered(window)
                    && picker
                        .action_preview
                        .as_ref()
                        .is_some_and(|active| Rc::ptr_eq(active, offer))
            })
        {
            return;
        }
        if offer.library_search.is_some() {
            self.return_to_library_fields_origin(offer.clone(), true, true, window, cx);
            return;
        }
        self.picker.as_mut().unwrap().action_preview = None;
        // Input state was never replaced. Its handle is painted again by the
        // unchanged Search phase, preserving both the selection and the query.
        window.focus(&offer.input, cx);
        cx.notify();
    }

    pub(super) fn configure_picker_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(offer) = self.picker.as_ref().and_then(|p| p.action_preview.clone()) else {
            return false;
        };
        if !offer.current(self, window, cx) {
            self.dismiss_picker_action_preview(window, cx);
            return true;
        }
        let returning = self.configuration_fields_return(offer.entry, offer.clone(), cx);
        self.picker.as_mut().unwrap().action_preview = None;
        self.choose_entry(offer.entry, window, cx);
        if let Some(returning) = returning
            && let Some(picker) = self.picker.as_mut()
            && matches!(&picker.phase, Phase::Bindings(form) if !form.editing())
        {
            picker.configuration_return = Some(returning);
        }
        true
    }

    fn move_preview_reading(
        &mut self,
        preview: &Rc<ActionPreview>,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let configure = event.keystroke.key == "enter"
            && event.keystroke.modifiers == gpui::Modifiers::control();
        if (!configure && event.keystroke.modifiers.modified())
            || self
                .picker
                .as_ref()
                .and_then(|p| p.action_preview.as_ref())
                .is_none_or(|current| !Rc::ptr_eq(current, preview))
            || !preview.current(self, window, cx)
        {
            return;
        }
        let Some(reading) = preview.reading.get() else {
            return;
        };
        let Some(active) = reading
            .focus
            .iter()
            .position(|f| f.is_focused(window) && f.is_rendered(window))
        else {
            return;
        };
        if configure {
            // Open the action configuration, not a field edit. Using a
            // modified chord keeps a held key from becoming Add when the
            // ordinary configuration input gains focus.
            window.prevent_default();
            cx.stop_propagation();
            if !event.is_held {
                self.configure_picker_preview(window, cx);
            }
            return;
        }
        let next = match event.keystroke.key.as_str() {
            "up" => active.saturating_sub(1),
            "down" => (active + 1).min(reading.focus.len() - 1),
            "home" => 0,
            "end" => reading.focus.len() - 1,
            _ => return,
        };
        let to = &reading.focus[next];
        if !to.is_rendered(window) {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        window.focus(to, cx);
        preview.reveal_reading_focus(window);
        cx.notify();
    }

    pub(super) fn picker_action_schema(
        &self,
        preview: &Rc<ActionPreview>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = preview.locale;
        let title = locale.label(preview.entry.title);
        let base = div()
            .id("picker-action-schema")
            .debug_selector(|| "picker-action-schema".into())
            .min_h_0()
            .px_3()
            .py_2()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .id("picker-schema-title")
                    .role(Role::Heading)
                    .aria_label(title)
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            );
        let Some(reading) = preview.reading.get() else {
            return base;
        };
        let count = reading.focus.len();
        let visit = preview.clone();
        base.child(
            div()
                .id("picker-schema-fields")
                .debug_selector(|| "picker-schema-fields".into())
                .role(Role::List)
                .aria_label(locale.label(Msg::Source("Action fields", "Trường hành động")))
                .aria_description(locale.label(Msg::Source(
                    "Use Up, Down, Home or End to read fields. Ctrl+Enter opens action configuration.",
                    "Dùng Mũi tên lên, Mũi tên xuống, Home hoặc End để đọc các trường. Ctrl+Enter mở cấu hình hành động.",
                )))
                .aria_keyshortcuts("Up Down Home End Control+Enter")
                .flex()
                .flex_col()
                .min_h_0()
                .overflow_y_scroll()
                .gap_2()
                .track_scroll(&reading.scroll)
                .on_key_down(cx.listener(move |studio, event: &KeyDownEvent, w, c| {
                    studio.move_preview_reading(&visit, event, w, c);
                }))
                .children(
                    preview
                        .entry
                        .fields()
                        .zip(&reading.focus)
                        .enumerate()
                        .filter_map(|(index, (field, focus))| {
                            let label = locale.label(binding_label(field)?);
                            let role = locale.label(preview_role(&field.role)?);
                            let presence = locale.label(if field.required {
                                Msg::Required
                            } else {
                                Msg::Source("Optional", "Không bắt buộc")
                            });
                            let detail = format!("{role}: {label} · {:?} · {presence}", field.ty);
                            Some(
                                div()
                                    .id((field.key, usize::from(field.role == FieldRole::Output)))
                                    .debug_selector(move || format!("picker-schema-field-{index}"))
                                    .role(Role::ListItem)
                                    .aria_label(detail.clone())
                                    .aria_position_in_set(index + 1)
                                    .aria_size_of_set(count)
                                    .track_focus(focus)
                                    .focus_visible(move |style| theme.focus_ring(style))
                                    .text_size(px(metrics::CAPTION))
                                    .flex_none()
                                    .text_color(rgb(theme.ink))
                                    .child(detail),
                            )
                        }),
                ),
        )
    }
}

#[cfg(all(test, debug_assertions, target_os = "linux"))]
mod tests {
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

    #[gpui::test]
    fn library_fields_keyboard_configure_retains_exact_inspection_and_search(
        cx: &mut TestAppContext,
    ) {
        library_configure_roundtrip(cx, true);
    }

    #[gpui::test]
    fn library_configuration_back_restores_selected_fields_after_reflow(cx: &mut TestAppContext) {
        library_configure_roundtrip(cx, false);
    }

    fn library_configure_roundtrip(cx: &mut TestAppContext, keyboard: bool) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height) in [(Locale::En, 1280., 720.), (Locale::Vi, 352., 420.)] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/test-portable-text.lwflow")).unwrap()
            else {
                panic!("editable Order Code fixture");
            };
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.activate_window();
                w.focus(&s.library_trigger, c);
                c.notify();
            });
            cx.simulate_accessibility_activation();
            settle(cx);
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                press(cx, "enter");
            }
            press(cx, "enter");
            cx.simulate_input("text.trim");
            cx.simulate_keystrokes("home shift-right");
            settle(cx);
            let (search, selection, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                assert!(search.is_focused(w));
                let selection = s.library_search.selection(c);
                assert_eq!(selection, Some((0, 1)));
                let d = s.document.editable().unwrap();
                (
                    search,
                    selection,
                    d.target_after_selection().slot,
                    d.workflow_bytes(),
                )
            });
            let click = |cx: &mut VisualTestContext, selector| {
                let bounds = cx.debug_bounds(selector).unwrap();
                cx.simulate_click(bounds.center(), gpui::Modifiers::none());
                settle(cx);
            };
            click(cx, "library-query-fields");
            cx.update(|_, c| {
                let s = studio.read(c);
                let picker = s.picker.as_ref().unwrap();
                assert_eq!(
                    picker.action_preview.as_ref().unwrap().entry.id,
                    "text.trim"
                );
                assert_eq!(picker.target.slot, slot);
            });

            for _ in 0..7 {
                if cx.update(|w, c| {
                    studio
                        .read(c)
                        .picker
                        .as_ref()
                        .unwrap()
                        .action_preview
                        .as_ref()
                        .unwrap()
                        .reading
                        .get()
                        .unwrap()
                        .active(w)
                        .is_some()
                }) {
                    break;
                }
                press(cx, "tab");
            }
            press(cx, "home");
            press(cx, "down");
            let field = cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let reading = p.action_preview.as_ref().unwrap().reading.get().unwrap();
                assert_eq!(reading.active(w), Some(1));
                reading.focus[1].clone()
            });
            if keyboard {
                press(cx, "ctrl-enter");
            } else {
                click(cx, "commit-insert");
            }
            studio.read_with(cx, |s, _| {
                assert!(
                    matches!(s.picker.as_ref().unwrap().phase, Phase::Bindings(_)),
                    "FIELDS_KEYBOARD_CONFIGURE_MISSING",
                );
                assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
            });
            cx.simulate_input("unadded");
            cx.simulate_resize(if width > 1000. {
                size(px(352.), px(420.))
            } else {
                size(px(1280.), px(720.))
            });
            settle(cx);
            assert!(
                cx.debug_bounds("picker-configuration-back").is_some(),
                "LIBRARY_CONFIG_BACK_FIELDS_MISSING"
            );
            click(cx, "picker-configuration-back");
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let reading = p.action_preview.as_ref().unwrap().reading.get().unwrap();
                assert_eq!(reading.active(w), Some(1));
                assert!(field.is_focused(w));
                assert_eq!(p.target.slot, slot);
                assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
            });
            cx.simulate_resize(size(px(width), px(height)));
            settle(cx);
            click(cx, "cancel-insert");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.picker.is_none());
                assert!(search.is_focused(w));
                assert_eq!(s.library_search.value(c), "text.trim");
                assert_eq!(s.library_search.selection(c), selection);
                assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
            });
        }
    }

    #[gpui::test]
    fn library_fields_configure_and_add_restores_exact_search_selection(cx: &mut TestAppContext) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height) in [(Locale::En, 1280., 720.), (Locale::Vi, 352., 420.)] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/test-portable-text.lwflow")).unwrap()
            else {
                panic!("editable Order Code fixture");
            };
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.activate_window();
                w.focus(&s.library_trigger, c);
                c.notify();
            });
            cx.simulate_accessibility_activation();
            settle(cx);
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                press(cx, "enter");
            }
            press(cx, "enter");
            cx.simulate_input("text.trim");
            cx.simulate_keystrokes("home shift-right");
            settle(cx);
            let (search, selection, slot, before, undo) = cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                assert!(search.is_focused(w));
                let selection = s.library_search.selection(c);
                assert_eq!(selection, Some((0, 1)));
                let d = s.document.editable().unwrap();
                (
                    search,
                    selection,
                    d.target_after_selection().slot,
                    d.workflow_bytes(),
                    d.editor().undo_depth(),
                )
            });
            let click = |cx: &mut VisualTestContext, selector| {
                let bounds = cx.debug_bounds(selector).unwrap();
                cx.simulate_click(bounds.center(), gpui::Modifiers::none());
                settle(cx);
            };
            click(cx, "library-query-fields");
            cx.update(|_, c| {
                let s = studio.read(c);
                let picker = s.picker.as_ref().unwrap();
                assert_eq!(
                    picker.action_preview.as_ref().unwrap().entry.id,
                    "text.trim"
                );
                assert_eq!(picker.target.slot, slot);
            });
            click(cx, "commit-insert");
            let output = cx.update(|w, c| {
                let s = studio.read(c);
                let picker = s.picker.as_ref().unwrap();
                assert!(picker.action_preview.is_none());
                assert_eq!(picker.target.slot, slot);
                let Phase::Bindings(form) = &picker.phase else {
                    panic!("typed configuration");
                };
                let controls = form.controls(c);
                assert!(controls[0].is_focused(w));
                controls.last().unwrap().clone()
            });
            cx.simulate_input("  Mã 2026  ");
            for _ in 0..4 {
                if cx.update(|w, _| output.is_focused(w)) {
                    break;
                }
                press(cx, "tab");
            }
            cx.update(|w, _| assert!(output.is_focused(w)));
            press(cx, "space");
            studio.read_with(cx, |s, _| {
                assert_eq!(s.document.editable().unwrap().workflow_bytes(), before)
            });
            click(cx, "commit-insert");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.picker.is_none());
                assert!(search.is_focused(w) && search.is_rendered(w));
                assert_eq!(s.library_search.focus_handle(c), search);
                assert_eq!(s.library_search.value(c), "text.trim");
                assert_eq!(s.library_search.selection(c), selection);
                let d = s.document.editable().unwrap();
                assert_eq!(d.editor().undo_depth(), undo + 1);
                let value: serde_json::Value = serde_json::from_slice(&d.workflow_bytes()).unwrap();
                let node = value["body"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|n| n["action"] == "text.trim")
                    .unwrap();
                assert_eq!(node["inputs"]["text"]["value"]["value"], "  Mã 2026  ");
                assert_eq!(node["outputs"]["text"], "clean_code");
            });
        }
    }

    #[gpui::test]
    fn editing_search_from_library_row_fields_returns_to_the_live_input(cx: &mut TestAppContext) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height) in [(Locale::En, 1320., 820.), (Locale::Vi, 352., 320.)] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(width), px(height)));
            cx.simulate_accessibility_activation();
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                w.activate_window();
                c.notify();
            });
            settle(cx);
            let toggle = |cx: &mut VisualTestContext| {
                press(cx, "ctrl-k");
                cx.simulate_input("view.actions");
                press(cx, "enter");
            };
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                toggle(cx);
            }
            toggle(cx);
            cx.simulate_input("text");
            settle(cx);
            let (row, search, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                assert!(search.is_focused(w) && search.is_rendered(w));
                assert!(s.library_results(c).len() > 1);
                let d = s.document.editable().unwrap();
                (
                    s.library_rows[&("text.trim", 1)].clone(),
                    search,
                    (
                        d.workflow_bytes(),
                        d.editor().history_state(),
                        d.selected.clone(),
                    ),
                )
            });
            for _ in 0..cx.update(|_, c| studio.read(c).library_results(c).len()) {
                if cx.update(|w, _| row.is_focused(w)) {
                    break;
                }
                press(cx, "down");
            }
            cx.update(|w, _| assert!(row.is_focused(w) && row.is_rendered(w)));
            let selection = cx.update(|_, c| studio.read(c).library_search.selection(c));
            press(cx, "ctrl-enter");
            assert!(cx.debug_bounds("picker-action-schema").is_some());
            let edit_search = cx
                .debug_bounds("picker-preview-edit-search")
                .expect("the mounted Fields keyboard/pointer control");
            cx.simulate_click(edit_search.center(), gpui::Modifiers::none());
            settle(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.picker.is_none());
                assert!(
                    search.is_focused(w) && search.is_rendered(w),
                    "R3_LIBRARY_EDIT_SEARCH_RETURNED_TO_ROW"
                );
                assert_eq!(s.library_search.focus_handle(c), search);
                assert_eq!(s.library_search.value(c), "text");
                assert_eq!(s.library_search.selection(c), selection);
            });
            press(cx, "ctrl-a");
            cx.simulate_input("text.replace");
            settle(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(search.is_focused(w) && s.picker.is_none());
                assert_eq!(s.library_search.value(c), "text.replace");
                let d = s.document.editable().unwrap();
                assert_eq!(
                    (
                        d.workflow_bytes(),
                        d.editor().history_state(),
                        d.selected.clone()
                    ),
                    before
                );
            });
        }
    }

    #[gpui::test]
    fn library_multi_match_fields_return_through_compact_reflow_and_undo(cx: &mut TestAppContext) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, edit_search) in [(Locale::En, false), (Locale::Vi, true)] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/test-portable-text.lwflow")).unwrap()
            else {
                panic!("SETUP: canonical Order Code workflow");
            };
            cx.simulate_resize(size(px(1320.), px(820.)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.activate_window();
                w.focus(&s.library_trigger, c);
                c.notify();
            });
            cx.simulate_accessibility_activation();
            settle(cx);
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                press(cx, "enter");
            }
            press(cx, "enter");
            cx.simulate_input("text");
            press(cx, "home");
            press(cx, "shift-right");
            let (search, row, selection, target, original, undo) = cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                let d = s.document.editable().unwrap();
                assert!(search.is_focused(w) && s.library_results(c).len() > 1);
                assert_eq!(s.library_search.selection(c), Some((0, 1)));
                (
                    search,
                    s.library_rows[&("text.trim", 1)].clone(),
                    s.library_search.selection(c),
                    d.target_after_selection().slot,
                    d.workflow_bytes(),
                    d.editor().undo_depth(),
                )
            });
            let focus_row = |cx: &mut VisualTestContext| {
                for _ in 0..cx.update(|_, c| studio.read(c).library_results(c).len()) {
                    if cx.update(|w, _| row.is_focused(w)) {
                        break;
                    }
                    press(cx, "down");
                }
                cx.update(|w, _| assert!(row.is_focused(w) && row.is_rendered(w)));
            };
            let click = |cx: &mut VisualTestContext, name| {
                let target = cx.debug_bounds(name).expect("actual mounted interaction");
                cx.simulate_click(target.center(), gpui::Modifiers::none());
                settle(cx);
            };
            focus_row(cx);
            press(cx, "ctrl-enter");
            click(cx, "commit-insert");
            cx.simulate_input("discard this temporary value");
            click(cx, "picker-configuration-back");
            cx.simulate_resize(size(px(352.), px(420.)));
            settle(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                assert!(p.action_preview.is_some() && p.target.slot == target);
                assert!(!s.show_panel(Panel::Actions, w) && s.workbench.drawer.is_none());
                assert!(!row.is_rendered(w) && !search.is_rendered(w));
            });
            if edit_search {
                click(cx, "picker-preview-edit-search");
            } else {
                press(cx, "escape");
            }
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(
                    s.picker.is_none()
                        && s.workbench.drawer == Some(Side::Left)
                        && s.show_panel(Panel::Actions, w),
                    "R3_MULTI_MATCH_FIELDS_REOPEN_LIBRARY_MISSING"
                );
                let origin = if edit_search { &search } else { &row };
                assert!(origin.is_rendered(w) && origin.is_focused(w));
                assert_eq!(s.library_search.focus_handle(c), search);
                assert_eq!(s.library_search.value(c), "text");
                assert_eq!(s.library_search.selection(c), selection);
                assert_eq!(s.document.editable().unwrap().workflow_bytes(), original);
            });

            focus_row(cx);
            press(cx, "ctrl-enter");
            click(cx, "commit-insert");
            let output = cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert!(p.action_preview.is_none() && p.target.slot == target);
                let Phase::Bindings(form) = &p.phase else {
                    panic!("the restored result configures through the typed provider");
                };
                let controls = form.controls(c);
                assert!(controls[0].is_focused(w));
                controls.last().unwrap().clone()
            });
            cx.simulate_input("  Mã 2026  ");
            for _ in 0..4 {
                if cx.update(|w, _| output.is_focused(w)) {
                    break;
                }
                press(cx, "tab");
            }
            cx.update(|w, _| assert!(output.is_focused(w)));
            press(cx, "space");
            cx.update(|_, c| {
                assert_eq!(
                    studio.read(c).document.editable().unwrap().workflow_bytes(),
                    original
                );
            });
            click(cx, "commit-insert");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.picker.is_none() && row.is_focused(w));
                let d = s.document.editable().unwrap();
                assert_eq!(d.editor().undo_depth(), undo + 1);
                let value: serde_json::Value = serde_json::from_slice(&d.workflow_bytes()).unwrap();
                let node = value["body"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|node| node["action"] == "text.trim")
                    .unwrap();
                assert_eq!(node["inputs"]["text"]["value"]["value"], "  Mã 2026  ");
                assert_eq!(node["outputs"]["text"], "clean_code");
            });
            press(cx, "ctrl-z");
            cx.update(|_, c| {
                let d = studio.read(c).document.editable().unwrap();
                let before: serde_json::Value = serde_json::from_slice(&original).unwrap();
                let after: serde_json::Value = serde_json::from_slice(&d.workflow_bytes()).unwrap();
                assert_eq!(d.editor().undo_depth(), undo);
                assert_eq!(after["body"], before["body"]);
                assert_eq!(after["variables"], before["variables"]);
            });
        }
    }

    #[gpui::test]
    fn action_configuration_backs_to_its_exact_fields_and_keeps_cancel_origin(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height, library) in [
            (Locale::En, 1280., 720., true),
            (Locale::Vi, 352., 320., false),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/typed-provenance.lwflow")).unwrap()
            else {
                panic!("SETUP: editable typed-provenance workflow");
            };
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(!library, c);
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.activate_window();
                w.focus(
                    if library {
                        &s.library_trigger
                    } else {
                        &s.focus
                    },
                    c,
                );
                c.notify();
            });
            cx.simulate_accessibility_activation();
            settle(cx);
            let click = |cx: &mut VisualTestContext, selector| {
                let bounds = cx
                    .debug_bounds(selector)
                    .expect("actual painted Picker control");
                cx.simulate_click(bounds.center(), Default::default());
                settle(cx);
            };
            if library {
                if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                    press(cx, "enter");
                }
                press(cx, "enter");
                cx.simulate_input("text.replace");
                settle(cx);
                click(cx, "library-query-fields");
            } else {
                press(cx, "a");
                cx.simulate_input("text.replace");
                settle(cx);
                press(cx, "tab");
                press(cx, "tab");
                press(cx, "tab");
                press(cx, "f1");
            }
            let (visit, caller, target, input, query, fields, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let preview = p.action_preview.as_ref().expect("actual Action Fields");
                assert_eq!(preview.entry.id, "text.replace");
                assert!(p.cancel.is_focused(w));
                let d = s.document.editable().unwrap();
                (
                    p.cancel.clone(),
                    p.restore_focus.clone(),
                    p.target.slot.clone(),
                    p.phase.focus_handle(c),
                    p.value(c).to_owned(),
                    preview.clone(),
                    (d.workflow_bytes(), d.editor().history_state()),
                )
            });
            press(cx, "tab");
            press(cx, "tab");
            press(cx, "end");
            let inspected = cx.update(|w, _| {
                let reading = fields.reading.get().unwrap();
                assert!(reading.focus.len() >= 4);
                let last = reading.focus.last().unwrap();
                assert!(last.is_focused(w), "SETUP: last real field was inspected");
                last.clone()
            });
            click(cx, "commit-insert");
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert!(matches!(&p.phase, Phase::Bindings(form)
                    if !form.editing() && form.controls(c)[0].is_focused(w)));
                assert!(p.action_preview.is_none() && p.cancel == visit);
            });

            let back = cx
                .debug_bounds("picker-configuration-back")
                .expect("R3_CONFIGURATION_FIELDS_RETURN_MISSING");
            assert!(
                back.size.width > px(0.)
                    && back.size.height > px(0.)
                    && back.right() <= px(width)
                    && back.bottom() <= px(height)
            );
            cx.update(|w, _| {
                let label = locale.label(Msg::Source("Back to fields", "Về các trường"));
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Button" && node["aria"]["label"] == label
                }));
            });
            // A failed staged configuration (required fields empty) must not
            // turn the earlier field review or the document into a new visit.
            click(cx, "commit-insert");
            let back_focus = cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.picker.as_ref().unwrap().error.is_some());
                s.configuration_back_focus(w, c).unwrap()
            });
            if library {
                click(cx, "picker-configuration-back");
            } else {
                for _ in 0..32 {
                    if cx.update(|w, _| back_focus.is_focused(w)) {
                        break;
                    }
                    press(cx, "tab");
                }
                cx.update(|w, _| assert!(back_focus.is_focused(w)));
                press(cx, "enter");
            }
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let d = s.document.editable().unwrap();
                assert!(
                    p.action_preview
                        .as_ref()
                        .is_some_and(|preview| Rc::ptr_eq(preview, &fields))
                );
                assert!(p.cancel == visit && p.error.is_none());
                assert_eq!(p.target.slot, target);
                assert_eq!(p.phase.focus_handle(c), input);
                assert_eq!(p.value(c), query);
                assert!(inspected.is_focused(w) && inspected.is_rendered(w));
                let reading = fields.reading.get().unwrap();
                let mut bounds = reading
                    .scroll
                    .bounds_for_item(reading.focus.len() - 1)
                    .unwrap();
                bounds.origin += reading.scroll.offset();
                assert!(bounds.intersects(&reading.scroll.bounds()));
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
            click(cx, "commit-insert");
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                assert!(matches!(&p.phase, Phase::Bindings(form) if !form.editing()));
                assert!(p.error.is_none());
                assert_ne!(s.configuration_back_focus(w, c), Some(back_focus));
            });
            press(cx, "escape");
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert!(s.picker.is_none());
                assert!(caller.is_some_and(|focus| focus.is_focused(w)));
                if library {
                    assert_eq!(s.library_search.value(c), "text.replace");
                }
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }

    #[gpui::test]
    fn library_single_search_result_opens_fields_and_returns_to_exact_search_after_cancel(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height, compact) in [
            (Locale::En, 1280., 720., false),
            (Locale::Vi, 352., 320., true),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/typed-provenance.lwflow")).unwrap()
            else {
                panic!("SETUP: editable typed-provenance sample");
            };
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(compact, c);
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.activate_window();
                w.focus(&s.library_trigger, c);
                c.notify();
            });
            settle(cx);
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                press(cx, "enter");
            }
            press(cx, "enter");
            assert!(cx.debug_bounds("library-query-fields").is_none());
            cx.simulate_input("text.replace");
            settle(cx);
            press(cx, "home");
            let (search, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                assert!(search.is_focused(w) && search.is_rendered(w));
                assert_eq!(s.library_search.value(c), "text.replace");
                let rows = s.library_results(c);
                assert!(matches!(rows.as_slice(), [entry] if (entry.id, entry.version) == ("text.replace", 1)
                    && entry.can_insert()));
                let d = s.document.editable().unwrap();
                (search, d.target_after_selection().slot, (d.workflow_bytes(), d.editor().history_state()))
            });
            for action in [
                "cancel-insert",
                "picker-preview-edit-search",
                "commit-insert",
            ] {
                let control = cx.debug_bounds("library-query-fields").expect(
                    "a uniquely matching authorable Library result must offer Fields from Search",
                );
                assert!(control.size.width > px(0.) && control.size.height > px(0.));
                assert!(control.origin.x >= px(0.) && control.origin.y >= px(0.));
                assert!(control.origin.x + control.size.width <= px(width));
                assert!(control.origin.y + control.size.height <= px(height));
                if compact {
                    cx.simulate_click(control.center(), gpui::Modifiers::none());
                    settle(cx);
                } else {
                    press(cx, "tab");
                    press(cx, "enter");
                }
                cx.update(|_, c| {
                    let s = studio.read(c);
                    let picker = s.picker.as_ref().expect("the existing contextual Picker");
                    let offer = picker
                        .action_preview
                        .as_ref()
                        .expect("actual read-only Action Fields");
                    assert_eq!((offer.entry.id, offer.entry.version), ("text.replace", 1));
                    assert_eq!(picker.target.slot, slot);
                    let d = s.document.editable().unwrap();
                    assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
                });
                let bounds = cx
                    .debug_bounds(action)
                    .expect("actual Fields footer control");
                cx.simulate_click(bounds.center(), gpui::Modifiers::none());
                settle(cx);
                if action == "commit-insert" {
                    cx.update(|_, c| {
                        let s = studio.read(c);
                        let picker = s.picker.as_ref().unwrap();
                        assert!(matches!(&picker.phase, Phase::Bindings(form) if !form.editing()));
                        assert_eq!(picker.target.slot, slot);
                        let d = s.document.editable().unwrap();
                        assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
                    });
                    press(cx, "escape");
                }
                cx.update(|w, c| {
                    let s = studio.read(c);
                    assert!(s.picker.is_none());
                    assert!(search.is_focused(w) && search.is_rendered(w));
                    assert_eq!(s.library_search.focus_handle(c), search);
                    assert_eq!(s.library_search.value(c), "text.replace");
                    let d = s.document.editable().unwrap();
                    assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
                });
            }
            cx.simulate_input("!");
            settle(cx);
            cx.update(|_, c| {
                let s = studio.read(c);
                assert_eq!(s.library_search.value(c), "!text.replace");
            });
            assert!(cx.debug_bounds("library-query-fields").is_none());
        }
    }

    #[gpui::test]
    fn library_family_heading_focuses_first_filtered_action_without_staging_or_losing_search(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height, compact) in [
            (Locale::En, 1280., 720., false),
            (Locale::Vi, 352., 320., true),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/typed-provenance.lwflow")).unwrap()
            else {
                panic!("SETUP: editable typed-provenance sample");
            };
            cx.simulate_accessibility_activation();
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(compact, c);
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.activate_window();
                w.focus(&s.library_trigger, c);
                c.notify();
            });
            settle(cx);
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                press(cx, "enter");
            }
            press(cx, "enter");
            let filter = cx
                .debug_bounds("library-can-add")
                .expect("actual Can add filter");
            cx.simulate_click(filter.center(), gpui::Modifiers::none());
            settle(cx);
            press(cx, "tab");
            cx.simulate_input("text.");
            settle(cx);
            let (search, selection, first, before, target) = cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                assert!(search.is_focused(w) && s.library_authorable_only);
                assert_eq!(s.library_search.value(c), "text.");
                let entries = s.library_results(c);
                assert!(entries.len() > 1);
                assert!(
                    entries
                        .iter()
                        .all(|e| e.can_insert() && e.group == crate::catalog::Group::Text)
                );
                assert_eq!((entries[0].id, entries[0].version), ("text.replace", 1));
                let draft = s.document.editable().unwrap();
                (
                    search,
                    s.library_search.selection(c),
                    s.library_rows[&("text.replace", 1)].clone(),
                    (draft.workflow_bytes(), draft.editor().history_state()),
                    draft.target_after_selection().slot,
                )
            });
            if !compact {
                press(cx, "tab");
                press(cx, "tab");
                cx.update(|w, c| {
                    let s = studio.read(c);
                    assert!(s.library_rows[&("text.sanitize_filename", 1)].is_focused(w));
                });
            }
            let heading = cx
                .debug_bounds("library-family-browse-Text")
                .expect("an actionable filtered Library family needs a visible first-action heading control");
            cx.update(|w, _| {
                let verb = locale.label(Msg::Source(
                    "Focus the first action in",
                    "Đưa tiêu điểm tới hành động đầu tiên trong",
                ));
                let title = locale.label(crate::catalog::Group::Text.labels());
                let name = format!("{verb} {title}");
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Button" && node["aria"]["label"] == name
                }));
            });
            let viewport = cx.update(|_, c| studio.read(c).library_scroll.bounds());
            assert!(heading.size.width > px(0.) && heading.size.height > px(0.));
            assert!(heading.top() >= viewport.top() && heading.bottom() <= viewport.bottom());
            cx.simulate_click(heading.center(), gpui::Modifiers::none());
            settle(cx);
            let row = cx
                .debug_bounds("library-text.replace")
                .expect("the actual first row");
            cx.update(|w, c| {
                let s = studio.read(c);
                let viewport = s.library_scroll.bounds();
                assert!(first.is_focused(w) && first.is_rendered(w));
                assert!(row.top() >= viewport.top() && row.bottom() <= viewport.bottom());
                assert!(s.picker.is_none() && s.library_authorable_only);
                assert_eq!(s.library_search.value(c), "text.");
                assert_eq!(s.library_search.focus_handle(c), search);
                assert_eq!(s.library_search.selection(c), selection);
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.target_after_selection().slot, target);
                assert_eq!(
                    (draft.workflow_bytes(), draft.editor().history_state()),
                    before
                );
            });
            press(cx, "enter");
            cx.update(|_, c| {
                let s = studio.read(c);
                let picker = s.picker.as_ref().unwrap();
                assert!(matches!(&picker.phase, Phase::Bindings(form) if !form.editing()));
                assert_eq!(picker.target.slot, target);
            });
            press(cx, "escape");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(first.is_focused(w) && s.picker.is_none());
                let draft = s.document.editable().unwrap();
                assert_eq!(
                    (draft.workflow_bytes(), draft.editor().history_state()),
                    before
                );
            });
            press(cx, "ctrl-up");
            cx.update(|w, _| assert!(search.is_focused(w)));
            let filter = cx.debug_bounds("library-can-add").unwrap();
            cx.simulate_click(filter.center(), gpui::Modifiers::none());
            settle(cx);
            press(cx, "tab");
            press(cx, "ctrl-a");
            cx.simulate_input("browser.reload");
            settle(cx);
            cx.update(|_, c| {
                let s = studio.read(c);
                assert!(!s.library_authorable_only);
                let entries = s.library_results(c);
                assert!(matches!(entries.as_slice(), [entry]
                    if entry.id == "browser.reload" && !entry.can_insert()));
            });
            assert!(cx.debug_bounds("library-family-browse-Browser").is_none());
        }
    }

    #[gpui::test]
    fn filtered_library_lookup_refusal_retains_the_exact_action_then_returns_to_caller(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height, compact, query, guidance) in [
            (
                Locale::En,
                1280.,
                720.,
                false,
                "Lookup value",
                "Table: add a DataTable in Variables → Workflow input (Esc to close).",
            ),
            (
                Locale::Vi,
                352.,
                320.,
                true,
                "Tra cứu giá trị",
                "Bảng: thêm DataTable trong Biến → Đầu vào quy trình (Esc để đóng).",
            ),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/route-request.lwflow")).unwrap()
            else {
                panic!("SETUP: signed synthetic request sample must be editable");
            };
            cx.simulate_resize(size(px(width), px(height)));
            cx.simulate_accessibility_activation();
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(compact, c);
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.activate_window();
                w.focus(&s.library_trigger, c);
                c.notify();
            });
            settle(cx);
            if cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                press(cx, "enter");
            }
            press(cx, "enter");
            let can_add = cx
                .debug_bounds("library-can-add")
                .expect("actual Can add filter");
            cx.simulate_click(can_add.center(), gpui::Modifiers::none());
            settle(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.library_authorable_only && s.library_authorable_focus.is_focused(w));
            });
            press(cx, "tab");
            cx.simulate_input(query);
            settle(cx);
            let (source, row, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let input = s.library_search.focus_handle(c);
                assert!(input.is_focused(w) && input.is_rendered(w));
                assert_eq!(s.library_search.value(c), query);
                let entries = s.library_results(c);
                assert!(matches!(entries.as_slice(), [entry]
                    if (entry.id, entry.version) == ("data.lookup", 1) && entry.can_insert()));
                let draft = s.document.editable().unwrap();
                assert!(draft.document().variables().is_empty());
                (
                    input,
                    s.library_rows[&("data.lookup", 1)].clone(),
                    draft.target_after_selection().slot,
                    (draft.workflow_bytes(), draft.editor().history_state()),
                )
            });
            if compact {
                let bounds = cx
                    .debug_bounds("library-data.lookup")
                    .expect("exact editable Lookup row");
                cx.simulate_click(bounds.center(), gpui::Modifiers::none());
                settle(cx);
            } else {
                press(cx, "enter");
            }
            for retry in [false, true] {
                if retry {
                    press(cx, "enter");
                }
                cx.update(|w, c| {
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    let alert_id = format!("{:?}", gpui::ElementId::from("picker-error"));
                    assert!(
                        tree["nodes"].as_object().unwrap().values().any(|node| {
                            node["element_id"].as_str() == Some(alert_id.as_str())
                                && node["aria"]["role"] == "Alert"
                                && node["aria"]["label"] == guidance
                        }),
                        "the exact Lookup refusal is mounted for {locale:?}, retry={retry}"
                    );
                    let s = studio.read(c);
                    let picker = s.picker.as_ref().expect("canonical contextual refusal");
                    let Phase::Search(search) = &picker.phase else {
                        panic!("the unavailable Lookup cannot stage another action form");
                    };
                    assert_eq!(picker.error, Some(guidance));
                    assert_eq!(picker.target.slot, slot);
                    let focus = search.focus_handle(c);
                    assert!(focus.is_focused(w) && focus.is_rendered(w));
                    let draft = s.document.editable().unwrap();
                    assert_eq!((draft.workflow_bytes(), draft.editor().history_state()), before);
                    assert_eq!(
                        search.value(c),
                        "data.lookup",
                        "Lookup refusal must retain the exact attempted action instead of opening the unfiltered Picker"
                    );
                    let results = picker.search_results(c);
                    assert!(matches!(results.as_slice(), [entry]
                        if (entry.id, entry.version) == ("data.lookup", 1)));
                });
            }
            cx.update(|w, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let label = locale.label(Msg::Source("Back to Library", "Về thư viện"));
                let control = format!("{:?}", gpui::ElementId::from("cancel-insert"));
                assert!(
                    tree["nodes"].as_object().unwrap().values().any(|node| {
                        node["element_id"].as_str() == Some(control.as_str())
                            && node["aria"]["label"] == label
                    }),
                    "LIBRARY_REFUSAL_MISSING_EXPLICIT_RETURN"
                );
            });
            if compact {
                let back = cx.debug_bounds("cancel-insert").unwrap();
                cx.simulate_click(back.center(), gpui::Modifiers::none());
                settle(cx);
            } else {
                press(cx, "escape");
            }
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.picker.is_none() && s.library_authorable_only);
                assert_eq!(s.library_search.value(c), query);
                assert_eq!(s.library_search.focus_handle(c), source);
                let caller = if compact { &row } else { &source };
                assert!(caller.is_focused(w) && caller.is_rendered(w));
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.target_after_selection().slot, slot);
                assert_eq!(
                    (draft.workflow_bytes(), draft.editor().history_state()),
                    before
                );
            });
        }
    }

    #[test]
    fn schema_preview_refuses_credential_and_variable_input_roles() {
        assert!(preview_role(&FieldRole::CredentialInput).is_none());
        assert!(preview_role(&FieldRole::VariableInput).is_none());
        assert!(preview_role(&FieldRole::Input).is_some());
        assert!(preview_role(&FieldRole::Output).is_some());
    }

    #[gpui::test]
    fn picker_action_fields_support_keyboard_reading_then_explicit_configuration(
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
                panic!("SETUP: exact typed workflow");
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
            press(cx, "a");
            cx.simulate_input("text.replace");
            press(cx, "home");
            press(cx, "shift-right");
            let (input, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("SETUP: exact Picker Search");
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
            for _ in 0..3 {
                press(cx, "tab");
            }
            press(cx, "f1");
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert!(p.cancel.is_focused(w));
                assert_eq!(p.action_preview.as_ref().unwrap().entry.id, "text.replace");
            });
            press(cx, "tab");
            cx.update(|w, c| assert!(studio.read(c).picker.as_ref().unwrap().submit.is_focused(w)));
            press(cx, "tab");
            let active = |cx: &mut VisualTestContext, expected| {
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let p = s.picker.as_ref().unwrap();
                    let preview = p.action_preview.as_ref().unwrap();
                    let reading = preview.reading.get().unwrap();
                    let count = reading.focus.len();
                    let index = reading
                        .active(w)
                        .expect("real field focus, not the footer or Search");
                    assert_eq!(index, expected);
                    assert!(reading.focus[index].is_rendered(w));
                    assert_eq!(p.target.slot, slot);
                    assert_eq!(p.phase.focus_handle(c), input);
                    let access: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    let node = &access["nodes"][access["gpui_focus"].as_str().unwrap()]["aria"];
                    assert_eq!(node["role"], "ListItem");
                    assert_eq!(node["position_in_set"].as_u64(), Some(index as u64 + 1));
                    assert_eq!(node["size_of_set"].as_u64(), Some(count as u64));
                    let d = s.document.editable().unwrap();
                    assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
                    let mut field = reading.scroll.bounds_for_item(index).unwrap();
                    field.origin += reading.scroll.offset();
                    let viewport = reading.scroll.bounds();
                    assert!(field.intersects(&viewport));
                    assert!(viewport.right() <= px(width) && viewport.bottom() <= px(height));
                    count
                })
            };
            let count = active(cx, 0);
            assert!(count >= 4);
            press(cx, "ctrl-down");
            active(cx, 0);
            press(cx, "down");
            active(cx, 1);
            press(cx, "end");
            active(cx, count - 1);
            press(cx, "down");
            active(cx, count - 1);
            press(cx, "home");
            active(cx, 0);

            press(cx, "tab");
            cx.update(|w, c| {
                assert!(
                    studio
                        .read(c)
                        .picker
                        .as_ref()
                        .unwrap()
                        .preview_edit_search
                        .is_focused(w)
                );
            });
            press(cx, "enter");
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let Phase::Search(search) = &p.phase else {
                    panic!("reading returns to the exact existing Search");
                };
                assert!(p.action_preview.is_none() && input.is_focused(w) && input.is_rendered(w));
                assert_eq!(search.focus_handle(c), input);
                assert_eq!(search.value(c), "text.replace");
                assert_eq!(search.selection(c), Some((0, 1)));
            });
            press(cx, "enter");
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let Phase::Bindings(form) = &p.phase else {
                    panic!("only explicit selection stages canonical Replace");
                };
                assert!(form.controls(c)[0].is_focused(w) && !form.editing());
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
    fn picker_four_authorable_results_stay_reachable_without_moving_search_or_footer(
        cx: &mut TestAppContext,
    ) {
        const QUERY: &str = "system.";
        // Retain the historical selector name for the results ledger. The live
        // System query now has nine authorable descriptors, none pruned.
        const EXPECTED: [(&str, u32); 9] = [
            ("system.log", 1),
            ("system.confirm", 2),
            ("system.request_input", 2),
            ("system.wait", 2),
            ("system.session", 1),
            ("system.choose_file", 1),
            ("system.choose_folder", 1),
            ("system.environment", 1),
            ("system.notify", 1),
        ];
        const ROW_KEYS: [&str; 9] = [
            "picker-system.log",
            "picker-system.confirm",
            "picker-system.request_input",
            "picker-system.wait",
            "picker-system.session",
            "picker-system.choose_file",
            "picker-system.choose_folder",
            "picker-system.environment",
            "picker-system.notify",
        ];
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height, compact) in [
            (Locale::En, 1280., 720., false),
            (Locale::Vi, 1440., 826., false),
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
                panic!("SETUP: stock typed provenance must open for editing");
            };
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(compact, c);
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
            });
            cx.simulate_accessibility_activation();
            settle(cx);
            press(cx, "a");
            cx.simulate_input(QUERY);
            settle(cx);

            let (origin, visit, slot, document, offset) = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Search(search) = &p.phase else {
                    panic!("SETUP: contextual Picker Search");
                };
                let origin = search.focus_handle(c);
                assert!(origin.is_rendered(w) && origin.is_focused(w));
                let ids: Vec<_> = p
                    .search_results(c)
                    .into_iter()
                    .map(|entry| {
                        assert!(entry.can_insert(), "SETUP: every result is authorable");
                        (entry.id, entry.version)
                    })
                    .collect();
                assert_eq!(
                    ids, EXPECTED,
                    "SETUP: exact canonical System authoring results"
                );
                let d = s.document.editable().unwrap();
                (
                    origin,
                    p.cancel.clone(),
                    p.target.slot.clone(),
                    (d.workflow_bytes(), d.editor().history_state()),
                    p.results_scroll.offset(),
                )
            });
            // Search is the fixed first child between the padded search body
            // top and the unchanged family controls in this actual dialog.
            let fixed = |cx: &mut VisualTestContext| {
                let search = cx.debug_bounds("picker-search-body").expect("search body");
                (
                    search.origin,
                    search.size.width,
                    cx.debug_bounds("picker-search-controls")
                        .expect("family controls"),
                    cx.debug_bounds("cancel-insert").expect("painted Cancel"),
                )
            };
            let before = fixed(cx);
            // Search → family → language → first authorable result. Tab must
            // then reach every real row; GPUI reveals one focused row at a time.
            for _ in 0..2 {
                press(cx, "tab");
            }
            for ((id, version), key) in EXPECTED.into_iter().zip(ROW_KEYS) {
                press(cx, "tab");
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let p = s.picker.as_ref().unwrap();
                    let current = p.search_results(c);
                    let entry = current
                        .into_iter()
                        .find(|entry| (entry.id, entry.version) == (id, version))
                        .expect("exact authorable row still listed");
                    let selected = p.result_focus(entry);
                    assert!(
                        selected.is_rendered(w) && selected.is_focused(w),
                        "{id}@{version}"
                    );
                    assert!(origin.is_rendered(w) && p.cancel.is_rendered(w));
                    assert_eq!(p.phase.focus_handle(c), origin);
                    assert_eq!(p.value(c), QUERY);
                    assert!(p.cancel == visit && p.target.slot == slot);
                    let d = s.document.editable().unwrap();
                    assert_eq!((d.workflow_bytes(), d.editor().history_state()), document);
                });
                let after = fixed(cx);
                assert_eq!(before, after, "Search or Cancel moved at {id}@{version}");
                let available = cx
                    .debug_bounds("picker-search-aperture")
                    .expect("results aperture");
                let row = cx.debug_bounds(key).expect("painted result");
                let dialog = cx
                    .debug_bounds("insert-picker")
                    .expect("painted Picker dialog");
                assert!(
                    row.origin.y + px(1.) >= available.origin.y
                        && row.size.height >= px(45.)
                        && row.bottom() <= available.bottom() + px(1.)
                        && available.bottom() <= after.3.origin.y + px(1.)
                        && after.3.bottom() <= dialog.bottom() + px(1.),
                    "the focused real result and Cancel must remain in separate apertures: locale={locale:?} compact={compact}, {id}@{version}, row={row:?} list={available:?} cancel={:?} dialog={dialog:?}",
                    after.3
                );
            }
            let (last, caller, scrolled) = cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let notify = crate::catalog::registered_entry("system.notify", 1).unwrap();
                let last = p.result_focus(notify).clone();
                assert!(last.is_rendered(w) && last.is_focused(w));
                (last, p.restore_focus.clone(), p.results_scroll.offset())
            });
            // The >4-row cap applies even at wide sizes, so first and last
            // are each checked at their own focus, not required simultaneously.
            assert!(
                scrolled.y < offset.y,
                "{locale:?} compact={compact}: {offset:?} -> {scrolled:?}"
            );
            // Only stage the focused form, never Apply or call the Notify action.
            press(cx, "enter");
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Bindings(form) = &p.phase else {
                    panic!("the focused Notify must stage its canonical insertion form");
                };
                assert!(!form.editing() && !last.is_focused(w));
                assert!(
                    form.controls(c)[0].is_focused(w) && p.cancel == visit && p.target.slot == slot
                );
                let d = s.document.editable().unwrap();
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), document);
            });
            press(cx, "escape");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.picker.is_none());
                assert!(caller.as_ref().unwrap_or(&s.focus).is_focused(w));
                let d = s.document.editable().unwrap();
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), document);
            });
        }
    }

    #[gpui::test]
    fn picker_typed_fields_preview_roundtrips_to_exact_search_and_trim_form(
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
            press(cx, "a");
            cx.simulate_input("text.trim");
            press(cx, "home");
            press(cx, "shift-right");
            let (input, target, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("SETUP: Search");
                };
                assert!(input.focus_handle(c).is_focused(w));
                let d = s.document.editable().unwrap();
                (
                    input.focus_handle(c),
                    p.target.slot.clone(),
                    (d.workflow_bytes(), d.editor().history_state()),
                )
            });
            press(cx, "tab");
            press(cx, "tab");
            press(cx, "tab");
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert!(p.results[&("text.trim", 1)].is_focused(w));
            });
            if dark {
                let fields = cx
                    .debug_bounds("picker-fields-text.trim")
                    .expect("real compact Inspector entry");
                cx.simulate_click(fields.center(), Default::default());
                settle(cx);
            } else {
                press(cx, "f1");
            }
            let schema = cx
                .debug_bounds("picker-action-schema")
                .expect("actual mounted schema");
            assert!(
                schema.size.height > px(0.)
                    && schema.right() <= px(width)
                    && schema.bottom() <= px(height)
            );
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                assert!(p.searching() && p.cancel.is_focused(w) && p.action_preview.is_some());
                assert_eq!(p.target.slot, target);
                let nodes: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = nodes["nodes"].as_object().unwrap();
                let role = if dark {
                    ["Đầu vào:", "Đầu ra:"]
                } else {
                    ["Input:", "Output:"]
                };
                for prefix in role {
                    assert!(nodes.values().any(|node| {
                        node["aria"]["label"].as_str().is_some_and(|label| {
                            label.starts_with(prefix) && label.contains("Text")
                        })
                    }));
                }
                let d = s.document.editable().unwrap();
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
            press(cx, "escape");
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let Phase::Search(search) = &p.phase else {
                    panic!("same Picker must return");
                };
                assert!(p.action_preview.is_none() && p.results[&("text.trim", 1)].is_focused(w));
                assert_eq!(search.focus_handle(c), input);
                assert_eq!(search.value(c), "text.trim");
                assert_eq!(search.selection(c), Some((0, 1)));
                assert_eq!(p.target.slot, target);
            });
            press(cx, "f1");
            press(cx, "tab");
            press(cx, "enter");
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let Phase::Bindings(bindings) = &p.phase else {
                    panic!("only Configure opens canonical bindings");
                };
                assert!(!bindings.editing() && bindings.controls(c)[0].is_focused(w));
                assert_eq!(p.target.slot, target);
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
mod edit_search_tests {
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
    fn picker_typed_preview_edits_same_search_then_configures_different_action(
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
            cx.simulate_input("text.trim");
            key(cx, "home");
            key(cx, "shift-right");
            let (search, slot, before) = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("SETUP: exact Search");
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
            key(cx, "tab");
            key(cx, "tab");
            key(cx, "tab");
            key(cx, "f1");
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert!(p.action_preview.is_some() && p.cancel.is_focused(w));
            });
            let edit = cx
                .debug_bounds("picker-preview-edit-search")
                .expect("mounted Edit search");
            let dialog = cx.debug_bounds("insert-picker").unwrap();
            assert!(edit.size.width > px(0.) && edit.size.height > px(0.));
            assert!(edit.left() >= dialog.left() && edit.right() <= dialog.right());
            assert!(edit.top() >= dialog.top() && edit.bottom() <= dialog.bottom());
            if dark {
                cx.simulate_click(edit.center(), Default::default());
                settle(cx);
            } else {
                key(cx, "shift-tab");
                cx.update(|w, c| {
                    assert!(
                        studio
                            .read(c)
                            .picker
                            .as_ref()
                            .unwrap()
                            .preview_edit_search
                            .is_focused(w)
                    )
                });
                key(cx, "enter");
            }
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.picker.as_ref().unwrap();
                let Phase::Search(input) = &p.phase else {
                    panic!("Edit search cannot stage an action");
                };
                assert!(
                    p.action_preview.is_none() && search.is_focused(w) && search.is_rendered(w)
                );
                assert_eq!(input.focus_handle(c), search);
                assert_eq!(input.value(c), "text.trim");
                assert_eq!(input.selection(c), Some((0, 1)));
                assert_eq!(p.target.slot, slot);
                let d = s.document.editable().unwrap();
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
            assert!(cx.debug_bounds("picker-preview-edit-search").is_none());
            key(cx, "ctrl-a");
            cx.simulate_input("text.replace");
            settle(cx);
            cx.update(|_, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                assert_eq!(p.available(c).map(|entry| entry.id), Some("text.replace"));
                assert_eq!(p.target.slot, slot);
            });
            key(cx, "enter");
            cx.update(|w, c| {
                let p = studio.read(c).picker.as_ref().unwrap();
                let Phase::Bindings(form) = &p.phase else {
                    panic!("explicit canonical Replace Configure");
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

    #[gpui::test]
    fn picker_same_visit_trim_retires_refused_lookup_but_preserves_apply_error(
        cx: &mut TestAppContext,
    ) {
        const LOOKUP_REFUSAL: &str =
            "Table: add a DataTable in Variables → Workflow input (Esc to close).";
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut fixture: serde_json::Value =
            serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
        fixture["body"].as_array_mut().unwrap().truncate(1);
        fixture["body"][0]["outputs"]["text"] = serde_json::json!("local");
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
        else {
            panic!("SETUP: memory-only workflow with Text declarations");
        };
        cx.simulate_resize(size(px(1320.), px(820.)));
        let caller = studio.update_in(cx, |s, w, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = Locale::En;
            s.apply_theme(false, c);
            w.activate_window();
            w.focus(&s.focus, c);
            c.notify();
            s.focus.clone()
        });
        cx.simulate_accessibility_activation();
        settle(cx);
        let snapshot = |cx: &mut VisualTestContext| {
            cx.update(|_, c| {
                let draft = studio.read(c).document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                    draft.is_dirty(),
                )
            })
        };
        let before = snapshot(cx);
        let alert = |cx: &mut VisualTestContext, label: &str| {
            cx.update(|w, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                tree["nodes"].as_object().unwrap().values().any(|node| {
                    let aria = &node["aria"];
                    aria["role"] == "Alert" && aria["label"] == label
                })
            })
        };

        key(cx, "a");
        cx.simulate_input("data/lookup");
        settle(cx);
        let (search_focus, visit, slot, pin) = cx.update(|w, c| {
            let s = studio.read(c);
            let p = s.picker.as_ref().unwrap();
            let Phase::Search(input) = &p.phase else {
                panic!("SETUP: contextual Picker Search");
            };
            let focus = input.focus_handle(c);
            assert!(focus.is_rendered(w) && focus.is_focused(w));
            assert_eq!(
                p.available(c).map(|entry| (entry.id, entry.version)),
                Some(("data.lookup", 1))
            );
            assert_eq!(p.error, None);
            (
                focus,
                p.cancel.clone(),
                p.target.slot.clone(),
                DraftPin::current(s).unwrap(),
            )
        });
        key(cx, "enter");
        cx.update(|w, c| {
            let s = studio.read(c);
            let p = s.picker.as_ref().unwrap();
            assert!(
                matches!(&p.phase, Phase::Search(input) if input.focus_handle(c) == search_focus)
            );
            assert!(search_focus.is_rendered(w) && search_focus.is_focused(w));
            assert!(p.cancel == visit && p.target.slot == slot && pin.matches(s));
            assert_eq!(p.error, Some(LOOKUP_REFUSAL));
        });
        assert!(alert(cx, LOOKUP_REFUSAL));
        assert_eq!(snapshot(cx), before);

        key(cx, "ctrl-a");
        cx.simulate_input("text.trim");
        settle(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let p = s.picker.as_ref().unwrap();
            assert!(matches!(&p.phase, Phase::Search(input)
                if input.focus_handle(c) == search_focus && input.value(c) == "text.trim"));
            assert!(search_focus.is_focused(w) && p.cancel == visit && p.target.slot == slot);
            assert_eq!(
                p.available(c).map(|entry| (entry.id, entry.version)),
                Some(("text.trim", 1))
            );
            assert_eq!(p.error, Some(LOOKUP_REFUSAL));
        });
        key(cx, "enter");
        let after_transition = cx.update(|w, c| {
            let s = studio.read(c);
            let p = s.picker.as_ref().unwrap();
            let Phase::Bindings(form) = &p.phase else {
                panic!("valid Trim must stage the existing insertion form");
            };
            let source = &form.controls(c)[0];
            assert!(!form.editing() && source.is_rendered(w) && source.is_focused(w));
            assert!(p.cancel == visit && p.target.slot == slot && pin.matches(s));
            p.error
        });
        let stale_alert_painted = alert(cx, LOOKUP_REFUSAL);
        assert_eq!(snapshot(cx), before);

        let apply = cx
            .debug_bounds("commit-insert")
            .expect("mounted Add action");
        cx.simulate_click(apply.center(), Default::default());
        settle(cx);
        let trim_refusal = Locale::En.label(Msg::SourceRequired);
        cx.update(|w, c| {
            let s = studio.read(c);
            let p = s.picker.as_ref().unwrap();
            let Phase::Bindings(form) = &p.phase else {
                panic!("blank Trim must leave the current form open");
            };
            let source = &form.controls(c)[0];
            assert!(source.is_rendered(w) && source.is_focused(w));
            assert!(p.cancel == visit && p.target.slot == slot && pin.matches(s));
            assert_eq!(p.error, Some(trim_refusal));
        });
        assert!(alert(cx, trim_refusal));
        assert!(!alert(cx, LOOKUP_REFUSAL));
        assert_eq!(snapshot(cx), before);

        key(cx, "escape");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.picker.is_none() && caller.is_focused(w));
            assert!(pin.matches(s));
        });
        assert_eq!(snapshot(cx), before);

        // Compare last: exact stock must first prove the same refusal, form,
        // independent blank-source error, and harmless cancellation.
        assert_eq!(
            (after_transition, stale_alert_painted),
            (None, false),
            "B66: the successful same-visit Trim transition must retire only the prior Lookup alert"
        );
    }
}
