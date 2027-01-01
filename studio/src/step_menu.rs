//! What there is to know about the selected step beyond its own fields, behind
//! one button at its name in Properties: what the action does, and where its
//! data is used. It opens under the name and moves the form down. Nothing lies
//! over the form.
use super::*;
use crate::catalog::Msg;
use palette::Command as Cmd;

impl Studio {
    /// The form that holds every field of the selected step.
    pub(super) fn all_fields_form(draft: &Draft) -> Option<&'static Entry> {
        let Some(Node::Action {
            action: action @ Action::Catalog(_),
            ..
        }) = draft.selected_node()
        else {
            return None;
        };
        if action.id() == LOG.id
            || table_form::holds_read(action)
            || !draft.additional_steps.is_empty()
        {
            return None;
        }
        binding_entry(action).or_else(|| file_form::all_fields_entry(draft))
    }

    /// The panel shows every field of a step, so there is no second place for
    /// them. The tests of the sheet that several steps share still open it.
    fn has_the_old_sheet() -> bool {
        #[cfg(test)]
        return super::step_shown::one_field_at_a_time::is_on();
        #[cfg(not(test))]
        false
    }

    /// Only what does something for this step.
    pub(super) fn step_menu_entries(draft: &Draft) -> Vec<Cmd> {
        if !draft.additional_steps.is_empty() {
            return Vec::new();
        }
        let form = Self::all_fields_form(draft).map(|_| Cmd::AllFields);
        let form = form.filter(|_| Self::has_the_old_sheet());
        let uses = binding_lens::fields_with_uses(draft).map(Cmd::WhereUsed);
        let about = file_form::describes_action(draft).then_some(Cmd::AboutStep);
        form.into_iter().chain(uses).chain(about).collect()
    }

    pub(super) fn step_menu_words(&self, cmd: Cmd) -> Option<SharedString> {
        let words = match cmd {
            Cmd::AllFields => self.locale.label(Msg::FormEditAllMenu).into(),
            Cmd::AboutStep => self.locale.label(file_form::ABOUT_ACTION).into(),
            Cmd::WhereUsed(field) => {
                let used = self.locale.label(binding_lens::WHERE_USED);
                let name = self
                    .document
                    .editable()
                    .and_then(|draft| file_form::step_field_name(draft, field, self.locale));
                name.map_or_else(|| used.into(), |name| format!("{used}: {name}").into())
            }
            _ => return None,
        };
        Some(words)
    }

    pub(super) fn step_menu_button(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        if Self::step_menu_entries(draft).is_empty() {
            return None;
        }
        let menu = Self::has_the_old_sheet();
        let label = self.locale.label(match menu {
            true => Msg::Source("More for this step", "Thêm cho bước này"),
            false => file_form::ABOUT_ACTION,
        });
        let bounds = Rc::clone(&self.properties_menu_bounds);
        let open = move |this: &mut Self, w: &mut Window, c: &mut Context<Self>| match menu {
            true => this.open_menu(Menu::Step, w, c),
            false => this.toggle_step_details(w, c),
        };
        let shown = self.menu == Some(Menu::Step) || !menu && self.step_details_open();
        let button = button(theme, "properties-menu")
            .debug_selector(|| "properties-menu".into())
            .track_focus(&self.properties_menu)
            .key_context("ActivateChoice")
            .relative()
            .flex_none()
            .size(px(28.))
            .p_0()
            .justify_center()
            .aria_label(label)
            .aria_expanded(shown)
            .when(shown, |button| button.bg(rgb(theme.selection)))
            .when(!self.blocked(cx), |button| {
                button.tooltip(commands::tip(theme, label))
            })
            .child(
                // Where the menu opens, and what the keyboard brings into view.
                canvas(
                    move |current, _, _| bounds.set(Some(current.dilate(px(1.)))),
                    |_, (), _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(match menu {
                true => Icon::More.glyph(theme.ink),
                false => Icon::Info.glyph(theme.muted),
            })
            .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| open(this, w, c)))
            .on_action(cx.listener(|this, _: &Dismiss, w, c| {
                if this.properties_menu.is_focused(w) && this.close_step_details(c) {
                    c.stop_propagation();
                } else {
                    // The key is for what is around the button, like the panel.
                    c.propagate();
                }
            }))
            .on_click(cx.listener(move |this, event, w, c| {
                if !this.press_followed(event) {
                    open(this, w, c);
                }
            }));
        Some(self.follow_inline_press(button, open, cx))
    }

    pub(super) fn step_command(&mut self, cmd: Cmd, w: &mut Window, c: &mut Context<Self>) {
        let Some(draft) = self.document.editable() else {
            return;
        };
        if !Self::step_menu_entries(draft).contains(&cmd) {
            return;
        }
        match cmd {
            Cmd::AllFields => {
                if let Some(entry) = Self::all_fields_form(draft) {
                    self.edit_every_field(entry, self.properties_menu.clone(), w, c);
                }
            }
            Cmd::WhereUsed(field) => self.show_where_used(field, w, c),
            _ => self.toggle_step_details(w, c),
        }
    }
}

/// Presses for tests: what stood in Properties is one press further away.
#[cfg(test)]
pub(super) mod test_presses {
    use super::*;
    use gpui::{Modifiers, VisualTestContext};

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.simulate_next_frame(c);
            w.refresh();
            w.draw(c).clear(c);
        });
    }

    fn center(cx: &mut VisualTestContext, selector: &'static str) -> Point<Pixels> {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not there"))
            .center()
    }

    /// Opens the menu of the step. Where the entry is.
    pub(in crate::studio) fn open(
        cx: &mut VisualTestContext,
        entry: &'static str,
    ) -> Bounds<Pixels> {
        if entry == Cmd::AboutStep.id() && !Studio::has_the_old_sheet() {
            // The button itself.
            return cx.debug_bounds("properties-menu").unwrap();
        }
        let button = center(cx, "properties-menu");
        cx.simulate_click(button, Modifiers::default());
        draw(cx);
        cx.debug_bounds(entry)
            .unwrap_or_else(|| panic!("{entry} is not in the menu of the step"))
    }

    pub(in crate::studio) fn choose(cx: &mut VisualTestContext, entry: &'static str) {
        let at = open(cx, entry).center();
        cx.simulate_click(at, Modifiers::default());
        draw(cx);
    }

    /// The view of one variable, from the open menu of the step.
    pub(in crate::studio) fn field_lens(cx: &mut VisualTestContext, field: usize) {
        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.update(|w, c| {
            let studio = w.root::<Studio>().flatten().expect("the window of Studio");
            studio.update(c, |s, c| s.focus_where_used(field, w, c));
        });
    }

    pub(in crate::studio) fn offers_all_fields(cx: &mut VisualTestContext) -> bool {
        let offered = cx.update(|w, c| {
            let studio = w.root::<Studio>().flatten().expect("the window of Studio");
            let draft = studio.read(c).document.editable();
            draft.is_some_and(|draft| Studio::step_menu_entries(draft).contains(&Cmd::AllFields))
        });
        offered && cx.debug_bounds("properties-menu").is_some()
    }

    impl Studio {
        /// The keyboard is on this entry of the open menu.
        pub(in crate::studio) fn focus_step_menu_entry(
            &mut self,
            entry: Cmd,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            self.open_menu(Menu::Step, window, cx);
            let at = self
                .menu_entries(Menu::Step)
                .iter()
                .position(|cmd| *cmd == entry);
            let at = at.expect("the step offers this");
            window.focus(&self.menu_items[at], cx);
        }

        pub(in crate::studio) fn focus_where_used(
            &mut self,
            field: usize,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            window.focus(&self.properties_menu.clone(), cx);
            self.show_field_lens(field, window, cx);
        }

        pub(in crate::studio) fn focus_all_fields(
            &mut self,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            self.focus_step_menu_entry(Cmd::AllFields, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_presses::choose;
    use super::*;
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use serde_json::json;

    macro_rules! name {
        () => {
            "Incoming customer reference declarations for cross branch invoices"
        };
    }
    macro_rules! lines {
        () => {
            "Dear customer\nThank you for the order\nWarehouse\nSales"
        };
    }

    /// A step whose text is a variable with a long name and whose other field
    /// has several lines.
    fn open(
        cx: &mut TestAppContext,
        width: f32,
        height: f32,
    ) -> (Entity<Studio>, &mut VisualTestContext) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let mut wire: serde_json::Value =
            serde_json::from_slice(include_bytes!("../samples/repair-text.lwflow")).unwrap();
        wire["variables"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "source_long", "name": name!(), "scope": "input", "type": "Text"}));
        let mut replace = wire["body"][0]["else"][0].clone();
        replace["inputs"]["text"] = json!({"kind": "variable", "id": "source_long"});
        replace["inputs"]["from"]["value"]["value"] = json!(lines!());
        wire["body"] = json!([replace]);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("the sample can be edited");
        };
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(width), px(height)));
        studio.update_in(cx, |s, w, c| {
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("clean_label").unwrap());
            s.replace_document(Document::Editable(Box::new(draft)), "Synthetic", w, c);
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, c);
            }
            w.activate_window();
            c.notify();
        });
        settle(cx);
        (studio, cx)
    }

    fn settle(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.simulate_next_frame(c);
                w.refresh();
                w.draw(c).clear(c);
            });
        }
    }

    #[gpui::test]
    fn escape_goes_on_to_the_panel_once_the_menu_is_closed(cx: &mut TestAppContext) {
        let (studio, cx) = open(cx, 640., 430.);
        let button = cx.debug_bounds("properties-menu").unwrap().center();
        cx.simulate_click(button, Modifiers::default());
        settle(cx);
        assert!(studio.read_with(cx, |s, _| s.menu == Some(Menu::Step)));
        cx.simulate_keystrokes("escape");
        settle(cx);
        studio.update_in(cx, |s, w, _| {
            assert!(s.menu.is_none());
            assert!(s.properties_menu.is_focused(w));
            assert!(s.show_panel(Panel::Properties, w));
        });
        cx.simulate_keystrokes("escape");
        settle(cx);
        studio.update_in(cx, |s, w, _| {
            assert!(!s.show_panel(Panel::Properties, w), "the panel closes");
            assert!(s.properties_trigger.is_focused(w));
        });
        assert!(cx.debug_bounds("properties-head").is_none());
        assert!(cx.debug_bounds("designer-scroll").is_some());
    }

    #[gpui::test]
    fn the_same_choice_opens_and_closes_what_the_action_does(cx: &mut TestAppContext) {
        let (_, cx) = open(cx, 1440., 900.);
        choose(cx, "step.about");
        assert!(cx.debug_bounds("step-details").is_some());
        choose(cx, "step.about");
        assert!(cx.debug_bounds("step-details").is_none());
    }

    #[gpui::test]
    fn the_menu_goes_with_the_panel_when_the_window_gets_small(cx: &mut TestAppContext) {
        let (studio, cx) = open(cx, 1440., 900.);
        let button = cx.debug_bounds("properties-menu").unwrap().center();
        cx.simulate_click(button, Modifiers::default());
        settle(cx);
        studio.read_with(cx, |s, _| assert!(s.menu == Some(Menu::Step)));
        cx.simulate_resize(size(px(640.), px(430.)));
        settle(cx);
        studio.update_in(cx, |s, w, _| {
            assert!(!s.show_panel(Panel::Properties, w));
            assert!(s.menu.is_none());
            assert!(
                s.trigger(Side::Right, w).is_focused(w),
                "the keyboard works on"
            );
        });
    }

    #[gpui::test]
    fn a_long_name_and_a_text_of_several_lines_stay_inside_their_fields(cx: &mut TestAppContext) {
        let (_, cx) = open(cx, 640., 430.);
        // The guide that repairs a step opens one field at a time.
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        settle(cx);
        for (field, words) in [
            ("file-edit-0", concat!("field-words ", name!())),
            ("file-edit-1", concat!("field-words ", lines!())),
        ] {
            let field = cx.debug_bounds(field).unwrap();
            let words = cx.debug_bounds(words).unwrap();
            assert!(
                words.top() >= field.top() && words.bottom() <= field.bottom(),
                "{words:?} in {field:?}"
            );
        }
        assert_eq!(
            cx.debug_bounds("file-edit-1").unwrap().size.height,
            px(metrics::BUTTON)
        );
    }
}
