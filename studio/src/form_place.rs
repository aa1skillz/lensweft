//! The one place where a step is filled in: the right panel, at full height. A
//! step that is added, read or changed has its fields there, and nothing lies on
//! top of anything else. The canvas keeps the rest of the window.
use super::*;
use crate::parts::{Button, Density, Parts};

/// The button that puts the step into the workflow.
pub(super) const ADD: Msg = Msg::Source("Add", "Thêm");
/// The fields of a step. They keep this width when the place grows for rows or
/// code, and stay where they are: it grows to the left.
pub(super) const FIELDS: f32 = 340.;
/// Rows or code beside the fields.
const LEAST_BESIDE: f32 = 400.;
const SHARE: f32 = 0.46;
/// The key of a comparison and one column of both tables, read at one look.
const PAIRS_BESIDE: f32 = 580.;

impl Studio {
    /// The form of a step. Not the search for an action, and not one field that
    /// is changed where the panel shows it.
    pub(super) fn form_is_open(&self) -> bool {
        !self.editing_inline()
            && self.picker.as_ref().is_some_and(|picker| {
                picker.table_form.is_some()
                    || !picker.searching()
                    || picker.action_preview.is_some()
            })
    }

    /// A step that is added, or changes that are not applied yet. A form that
    /// only shows a step holds nothing up.
    pub(super) fn form_holds(&self, cx: &App) -> bool {
        self.form_is_open() && self.form_waits(cx) && { self.picker.as_ref() }
            .is_some_and(|picker| picker.adds() || picker.changed(cx))
    }

    /// Where the form stands, from the corner that [`Self::below_bar`] gives.
    pub(super) fn form_bounds(&self, window: &Window) -> Bounds<Pixels> {
        let room = window_frame::dialog_size(window);
        let edge = metrics::SPACE_8;
        let compact = Self::compact(window);
        let bar = match self.own_frame {
            true => 0.,
            false => self.bar_height.get(),
        };
        // The messages of the workbench and Results stay free, as they do beside
        // the panel that the form lies in.
        let above = self.conflict_height.get();
        let below = self.recheck_height.get() + self.results_below(window);
        let top = above + if compact { bar + edge } else { bar };
        let height = (f32::from(room.height) - edge - top - below).max(0.);
        let most = (f32::from(room.width) - edge * 2.).max(0.);
        let width = if compact {
            most
        } else if self.form_shows_more() {
            let share = f32::from(room.width) * SHARE;
            let least = share.max(FIELDS + LEAST_BESIDE);
            let pairs = self.table_form().is_some_and(|form| form.compares_two());
            let pairs = pairs.then_some(most - edge - adaptive::FORM_CANVAS as f32);
            pairs
                .map_or(least, |room| least.max(room.min(FIELDS + PAIRS_BESIDE)))
                .min(most)
        } else {
            self.fields_width(window).min(most)
        };
        let left = f32::from(room.width) - edge - width;
        Bounds::new(point(px(left), px(top)), size(px(width), px(height)))
    }

    /// What the open Results, or their closed bar, take under the panel.
    fn results_below(&self, window: &Window) -> f32 {
        let (width, height) = adaptive::viewport(window);
        let notices = self.conflict_height.get() + self.recheck_height.get();
        let height = height - notices.ceil() as i32;
        let layout = self.presentation().solve_r4(width, height);
        if layout.panel(Side::Right).mode == Mode::Docked {
            return 0.;
        }
        match layout.results.h {
            0 => 0.,
            results => (results + layout.gutter) as f32,
        }
    }

    /// What was pressed belongs to a form that is on the screen. The one of a
    /// step that is only looked at has no buttons.
    pub(super) fn form_is_drawn(&self, picker: &Picker, window: &Window) -> bool {
        self.shows_step_form() || picker.cancel.is_rendered(window)
    }

    /// Rows or code to show beside the fields. Before that there is nothing to
    /// make room for.
    pub(super) fn form_shows_more(&self) -> bool {
        self.step_form_entered() && self.table_form().is_some_and(|form| form.shows_more())
    }

    /// Before a frame: what the form has to show, and the step beside it stays
    /// in view when the form takes more room.
    pub(super) fn settle_form_room(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.table_form() {
            form.settle_room(cx);
        }
        self.settle_rows_offer(window, cx);
        let wide = self.form_is_open() && self.form_shows_more();
        if !std::mem::replace(&mut self.form_was_wide, wide) && wide {
            match self.ghost_place().is_some() {
                true => self.show_ghost(window, cx),
                false => self.keep_chosen_step_in_sight(window, cx),
            }
        }
    }

    /// The fields take the width of the panel that they lie on, so nothing
    /// moves when a form comes or goes.
    pub(super) fn fields_width(&self, window: &Window) -> f32 {
        let (width, height) = adaptive::viewport(window);
        let layout = self.presentation().solve_r4(width, height);
        let panel = layout.panel(Side::Right);
        match panel.mode {
            Mode::Docked => (panel.size as f32).min(FIELDS),
            _ => FIELDS,
        }
    }

    /// Where the canvas ends beside an open form. None where the form lies over
    /// the workflow.
    pub(super) fn beside_form(&self, window: &Window) -> Option<i32> {
        // The form of the chosen step lies exactly on its panel.
        let on_panel = self.shows_step_form() && !self.form_shows_more();
        self.form_start(window).filter(|_| !on_panel)
    }

    /// Where a form begins that leaves the workflow in view beside it.
    pub(super) fn form_start(&self, window: &Window) -> Option<i32> {
        if !self.form_is_open() || Self::compact(window) {
            return None;
        }
        let start = f32::from(self.form_bounds(window).left()) - metrics::SPACE_8;
        (start >= adaptive::FORM_CANVAS as f32).then_some(start as i32)
    }

    /// The head of every form: the icon and the name of the step on one line,
    /// at the same place as in the panel that shows a step. Where the step goes
    /// is what the canvas shows, so it is only said to a screen reader.
    pub(super) fn form_head(
        &self,
        icon: Div,
        (title, place): (String, String),
        again: Option<Stateful<Div>>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let close = self
            .locale
            .label(Msg::Source("Close without changes", "Đóng, không thay đổi"));
        let hint = format!("{title}. {place}");
        div()
            .debug_selector(|| "form-head".into())
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .h(px(adaptive::PANEL_HEAD))
            .pl_4()
            .pr(px(adaptive::TOGGLE_INSET))
            .child(
                div()
                    .id("form-title")
                    .debug_selector(|| "form-title".into())
                    .role(Role::Heading)
                    .aria_level(2)
                    .aria_label(title.clone())
                    .aria_description(place)
                    .tooltip(commands::tip(theme, &hint))
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(icon.debug_selector(|| "form-icon".into()))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(metrics::TITLE))
                            .line_height(px(metrics::TITLE_LINE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    ),
            )
            .children(again)
            .children(self.new_form_menu(theme, cx))
            .child(
                Parts::new(theme, Density::Compact)
                    .button("form-close", Button::Icon, close, Some(Icon::Close))
                    .debug_selector(|| "form-close".into())
                    // Escape and Cancel do the same.
                    .tab_stop(false)
                    .tooltip(commands::tip(theme, close))
                    .on_click(
                        cx.listener(|studio, _, window, cx| studio.cancel_picker(window, cx)),
                    ),
            )
    }

    // A draft has no step ID. Offer only the actions of its own footer.
    fn new_form_menu(&self, t: Theme, cx: &Context<Self>) -> Option<Div> {
        use crate::ui::menu::{self, Choice};
        let picker = self.picker.as_ref()?;
        if self.shows_step_form()
            || picker.searching()
            || !ui::studio_kit_ready(cx)
            || !picker.adds()
            || !picker.offers_commit()
        {
            return None;
        }
        let focus = picker.form_menu.clone();
        let opened = focus.clone();
        let studio = cx.entity().downgrade();
        let owner = studio.clone();
        let name = self
            .locale
            .label(Msg::Source("More for this step", "Thêm cho bước này"));
        let close = self
            .locale
            .label(Msg::Source("Close without changes", "Đóng, không thay đổi"));
        let trigger = button(t, "draft-menu")
            .debug_selector(|| "draft-menu".into())
            .aria_label(name)
            .track_focus(&focus)
            .size(px(28.))
            .p_0()
            .justify_center()
            .border_0()
            .tooltip(commands::tip(t, name))
            .child(Icon::More.glyph(t.ink))
            .on_click(|_, _, _| {});
        let items = [("add", self.locale.label(ADD)), ("cancel", close)]
            .map(|(key, label)| {
                Some(Choice {
                    key: key.into(),
                    label: label.into(),
                    checked: false,
                })
            })
            .into();
        Some(div().key_context(ui::KIT_SURFACE).child(menu::choices(
            "draft-actions",
            (trigger, &picker.form_menu),
            gpui::Anchor::TopRight,
            picker.form_menu_open,
            items,
            move |open, _, c| {
                let _ = owner.update(c, |s, c| {
                    if let Some(p) = s.picker.as_mut().filter(|p| p.form_menu == opened) {
                        p.form_menu_open = *open;
                        c.notify();
                    }
                });
            },
            move |key, w, c| {
                let apply = key == "add";
                let focus = focus.clone();
                let studio = studio.clone();
                w.defer(c, move |w, c| {
                    let _ = studio.update(c, |s, c| {
                        if let Some(p) = s
                            .picker
                            .as_mut()
                            .filter(|p| p.form_menu == focus && !p.is_composing(c))
                        {
                            p.form_menu_open = false;
                            if apply {
                                s.submit(w, c);
                            } else {
                                s.cancel_picker(w, c);
                            }
                        }
                    });
                });
            },
        )))
    }

    /// The chosen step keeps the head that the panel has for every step.
    pub(super) fn head_of_form(
        &self,
        icon: Div,
        words: (String, String),
        again: Option<Stateful<Div>>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let draft = self.document.editable().filter(|_| self.shows_step_form());
        let Some(draft) = draft else {
            let head = self.form_head(icon, words, again, theme, cx);
            return head.into_any_element();
        };
        div()
            .flex_none()
            .child(self.properties_head(self.step_title(draft, theme, cx), theme, cx))
            .children(self.step_details(draft, theme, cx))
            .children(self.called_subflow(draft, theme, cx))
            .children(self.ways_back(draft, theme, cx))
            .into_any_element()
    }

    /// What the chosen step runs, and the way into it.
    fn called_subflow(&self, draft: &Draft, theme: Theme, cx: &Context<Self>) -> Option<Div> {
        let node = draft.selected_node()?;
        matches!(node, Node::Call { .. }).then(|| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .px_4()
                .pb_2()
                .child(
                    div()
                        .debug_selector(|| "subflow-size".into())
                        .text_color(rgb(theme.muted))
                        .child(self.count_words(crate::model::called_steps(draft, node))),
                )
                .child(self.open_subflow_button(draft, node, cx))
        })
    }

    /// Back to where somebody came from when they went to this step.
    fn ways_back(&self, draft: &Draft, theme: Theme, cx: &Context<Self>) -> Option<Div> {
        let data = match &self.picker.as_ref()?.phase {
            Phase::Bindings(form) => {
                self.declaration_return_button(draft, form.entry(), None, theme, cx)
            }
            _ => None,
        };
        let inspected = self.use_return_button(theme, cx);
        (data.is_some() || inspected.is_some()).then(|| {
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap_1()
                .px_4()
                .pb_2()
                .children(inspected)
                .children(data)
        })
    }

    /// What the head of the form in the picker says: the step that is changed
    /// by its own name, any other by the name of its action.
    pub(super) fn picker_head(&self, picker: &Picker, theme: Theme) -> (Div, String) {
        let locale = picker.filter.locale;
        let of = |entry: &'static Entry| {
            let name = locale.label(entry.title).to_owned();
            if entry.id.starts_with("browser.") || entry.http_get() {
                let tone = theme.tone(crate::style::Family::File);
                return (
                    library::tile_ground()
                        .bg(rgb(tone.fill))
                        .child(Icon::Globe.glyph(tone.ink)),
                    name,
                );
            }
            (
                self.comparison_tile(entry, theme)
                    .unwrap_or_else(|| library::entry_tile(entry, theme)),
                name,
            )
        };
        match &picker.phase {
            Phase::Bindings(form) if picker.action_preview.is_none() => {
                let (icon, name) = of(form.entry());
                let own = self
                    .document
                    .editable()
                    .and_then(|draft| form.own_name(draft, locale));
                (icon, own.unwrap_or(name))
            }
            Phase::Loop(_) => of(&crate::catalog::LOOP),
            Phase::Configure(..) => of(&LOG),
            Phase::Call(form) => (
                library::tile_ground().child(Icon::Workflow.glyph(theme.muted)),
                form.title().to_owned(),
            ),
            _ => {
                let entry = picker.action_preview.as_ref().map(|shown| shown.entry());
                entry.map_or_else(
                    || {
                        (
                            library::tile_ground().child(Icon::Actions.glyph(theme.muted)),
                            locale.label(Msg::AddAction).to_owned(),
                        )
                    },
                    of,
                )
            }
        }
    }

    /// The end of every form. It follows the last field, and stays at the bottom
    /// of the panel when the fields have to scroll, so Add is never out of sight.
    /// A step that is only looked at has none.
    pub(super) fn form_foot(
        &self,
        picker: &Picker,
        buttons: Div,
        theme: Theme,
        cx: &App,
    ) -> Option<Div> {
        if self.shows_step_form() && !self.form_waits(cx) {
            return None;
        }
        let scroll = match (&picker.table_form, &picker.phase) {
            (Some(form), _) => Some(form.scroll()),
            (None, Phase::Bindings(form)) => Some(&form.scroll),
            (None, Phase::Configure(_, form)) => Some(&form.scroll),
            (None, Phase::Call(form)) => Some(form.scroll()),
            (None, Phase::Loop(form)) => Some(form.scroll()),
            (None, Phase::Search(_)) => None,
        };
        let more = scroll.is_some_and(|scroll| scroll.max_offset().y >= px(1.));
        let foot = div()
            .debug_selector(|| "form-foot".into())
            .flex()
            .flex_col()
            .flex_none()
            .gap_2()
            .px_4()
            .py_3()
            .when(
                more && !matches!(picker.phase, Phase::Bindings(_)),
                |foot| foot.border_t_1().border_color(rgb(theme.border)),
            )
            .children(self.leave_form_question(picker))
            .children(self.blocked_note(picker))
            .child(buttons);
        Some(foot)
    }
}
