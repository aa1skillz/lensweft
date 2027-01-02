//! Copy a typed Wait target within one Browser read form visit.
use super::*;
use lensweft_editor::InsertionSlot;
use lensweft_editor::workflow::browser::{self, PriorWaitTarget, TargetReuseAt};

const COPY: Msg = Msg::Source("Copy target from Wait", "Sao chép đích từ bước Chờ");
const NO_CHOICES: Msg = Msg::Source(
    "No earlier Wait target is available for this browser session.",
    "Phiên trình duyệt này không có đích khả dụng từ bước Chờ trước đó.",
);
const CHOOSE_SESSION: Msg = Msg::Source(
    "Choose a browser session to find earlier Wait targets.",
    "Chọn phiên trình duyệt để tìm đích từ các bước Chờ trước đó.",
);
const STALE: Msg = Msg::Source(
    "This target choice is out of date. Your edits were kept.",
    "Lựa chọn đích này đã cũ. Các chỉnh sửa của bạn vẫn được giữ.",
);

pub(in crate::studio::file_form) fn supported(entry: &Entry) -> bool {
    matches!(
        (entry.id, entry.version),
        (browser::GET_TEXT_ID | browser::EXTRACT_TABLE_ID, 1)
    )
}

pub(super) struct Reuse {
    // A saved visit already holds its BindingTarget. Retain the original gap
    // independently of Picker::target for an insertion visit.
    slot: Option<InsertionSlot>,
    pub(super) trigger: FocusHandle,
    focus: FocusHandle,
    menu: RefCell<Option<Menu>>,
    scroll: ScrollHandle,
    stale: Cell<bool>,
    pub(super) visible: Cell<bool>,
}

struct Menu {
    offer: Option<Rc<Offer>>,
    cursor: usize,
    empty: Msg,
}

struct Offer {
    action: (&'static str, u32),
    session: Id,
    original: BrowserTargetHeld,
    choices: Vec<Choice>,
}

struct Choice {
    step: Id,
    number: usize,
    title: String,
    target: TargetRef,
}

impl Choice {
    fn label(&self, locale: Locale) -> String {
        let Self { number, title, .. } = self;
        match locale {
            Locale::En => format!("Step {number} · {title}"),
            Locale::Vi => format!("Bước {number} · {title}"),
        }
    }

    fn summary(&self, locale: Locale) -> String {
        let (kind, value) = match &self.target.locator {
            BrowserLocator::TestId(value) => (LocatorKind::TestId, value.clone()),
            BrowserLocator::Text(text) => (LocatorKind::Text, format!("“{text}”")),
            BrowserLocator::RoleName { role, name } => {
                (LocatorKind::RoleName, format!("“{name}” ({role})"))
            }
        };
        format!("{} · {value}", locale.label(kind.label()))
    }

    fn description(&self, locale: Locale, summary: &str) -> String {
        let target = &self.target;
        let scope = target.frame.as_ref().map_or_else(
            || locale.label(TOP_LEVEL).to_owned(),
            |frame| format!("{} {frame}", locale.label(FRAME_ID)),
        );
        format!(
            "{summary}. {}. {} {}. {scope}.",
            target.origin,
            locale.label(TAB),
            target.tab
        )
    }
}

impl Reuse {
    pub(super) fn new(slot: Option<InsertionSlot>, cx: &App) -> Self {
        Self {
            slot,
            trigger: cx.focus_handle().tab_stop(true),
            focus: cx.focus_handle(),
            menu: RefCell::default(),
            scroll: ScrollHandle::new(),
            stale: Cell::new(false),
            visible: Cell::new(true),
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.menu.borrow().is_some()
    }

    pub(super) fn active_focus(&self) -> &FocusHandle {
        if self.is_open() {
            &self.focus
        } else {
            &self.trigger
        }
    }

    pub(super) fn close(&self, window: &mut Window, cx: &mut App) -> bool {
        if self.menu.take().is_none() {
            return false;
        }
        if self.focus.is_focused(window) && self.trigger.is_rendered(window) {
            window.focus(&self.trigger, cx);
        }
        true
    }

    pub(super) fn reset(&self, window: &mut Window, cx: &mut App) {
        self.close(window, cx);
        self.stale.set(false);
    }

    fn context<'a>(
        &'a self,
        studio: &'a Studio,
        picker: &'a Picker,
        form: &'a BindingForm,
    ) -> Option<(&'a Draft, TargetReuseAt<'a>, &'a Id)> {
        let draft = studio.document.editable()?;
        let (pin, at) = if let Some(slot) = &self.slot {
            if form.editing() || &picker.target.slot != slot {
                return None;
            }
            (
                form.inert_insert_pin.as_deref()?,
                TargetReuseAt::Insert(slot),
            )
        } else {
            if draft.binding_target().as_ref() != form.edit.as_ref() || form.edit.is_none() {
                return None;
            }
            (
                form.saved_field_pin.as_ref()?,
                TargetReuseAt::Saved {
                    workflow: draft.document().id(),
                    revision: draft.document().revision(),
                    node: draft.selected.as_ref()?,
                },
            )
        };
        if !pin.matches_draft(&studio.document_session, draft) {
            return None;
        }
        let session = Self::session(form, draft)?;
        Some((draft, at, session))
    }

    fn session<'a>(form: &'a BindingForm, draft: &'a Draft) -> Option<&'a Id> {
        if let Some(row) = form
            .rows
            .iter()
            .find(|row| row.field.role == FieldRole::VariableInput && row.field.key == "session")
        {
            return row.selected().map(|(id, _)| id);
        }
        // Editing just the Target leaves the saved Browser session in place.
        let Node::Action {
            action: Action::Catalog(saved),
            ..
        } = draft.selected_node()?
        else {
            return None;
        };
        let Input::Variable(session) = saved.bindings().inputs.get("session")? else {
            return None;
        };
        Some(session)
    }

    fn offer(
        &self,
        studio: &Studio,
        picker: &Picker,
        form: &BindingForm,
        target: &BrowserTargetDraft,
        cx: &App,
    ) -> Option<Offer> {
        let (draft, at, session) = self.context(studio, picker, form)?;
        let action = (form.entry.id, form.entry.version);
        let choices = draft
            .editor()
            .prior_wait_targets(at, action.0, action.1, session)
            .ok()?
            .into_iter()
            .filter_map(|source| {
                Some(Choice {
                    step: source.node.clone(),
                    number: Studio::step_number(draft, source.node)?,
                    title: draft
                        .localized_title(draft.node(source.node)?, picker.filter.locale)
                        .to_owned(),
                    target: source.target.clone(),
                })
            })
            .collect();
        Some(Offer {
            action,
            session: session.clone(),
            original: target.held(cx),
            choices,
        })
    }

    pub(super) fn caption(
        &self,
        studio: &Studio,
        form: &BindingForm,
        target: &BrowserTargetDraft,
        locale: Locale,
        cx: &App,
    ) -> Option<String> {
        let offer = studio
            .picker
            .as_ref()
            .and_then(|p| self.offer(studio, p, form, target, cx));
        let choice = offer.as_ref().and_then(|o| o.choices.first());
        self.visible
            .set(choice.is_some() || self.is_open() || self.stale.get());
        self.visible.get().then(|| match choice {
            Some(Choice { number, .. }) => match locale {
                Locale::En => format!("Same place as in step {number} · Wait"),
                Locale::Vi => format!("Cùng vị trí ở bước {number} · Chờ"),
            },
            None => locale.label(COPY).to_owned(),
        })
    }

    pub(super) fn render(
        &self,
        caption: Option<String>,
        form: &BindingForm,
        index: usize,
        parts: Parts<'_>,
        locale: Locale,
        cx: &Context<Studio>,
    ) -> Div {
        const TRIGGER: &str = "browser-target-copy";
        let words = caption.unwrap_or_else(|| locale.label(COPY).to_owned());
        let menu = self.menu.borrow();
        let open = menu.is_some();
        let click = self.trigger.clone();
        let activate = click.clone();
        let keyboard = click.clone();
        let tab = click.clone();
        let backtab = click.clone();
        let outside = click.clone();
        let expand = click.clone();
        let collapse = click.clone();
        let studio = cx.entity().downgrade();
        let dismiss = studio.clone();
        let keyboard_offer = menu.as_ref().and_then(|menu| menu.offer.clone());
        let trigger = parts
            .disclosure(TRIGGER, words, open)
            .debug_selector(|| TRIGGER.into())
            .track_focus(&self.trigger)
            .on_click(cx.listener(move |s, _, w, c| {
                if open {
                    s.close_browser_reuse(index, &click, w, c);
                } else {
                    s.open_browser_reuse(index, &click, w, c);
                }
            }))
            .on_a11y_action(AccessibleAction::Expand, move |_, w, c| {
                let _ = studio.update(c, |s, c| s.open_browser_reuse(index, &expand, w, c));
            })
            .on_a11y_action(AccessibleAction::Collapse, move |_, w, c| {
                let _ = dismiss.update(c, |s, c| s.close_browser_reuse(index, &collapse, w, c));
            });
        div()
            .relative()
            .flex()
            .flex_col()
            .min_w_0()
            .children(form.control_reveal(self.active_focus(), None, px(4.)))
            .key_context("ActivateChoice")
            .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                c.stop_propagation();
                if open {
                    s.activate_browser_reuse(index, &activate, keyboard_offer.as_ref(), w, c);
                } else {
                    s.open_browser_reuse(index, &activate, w, c);
                }
            }))
            .capture_key_down(cx.listener(move |s, event, w, c| {
                s.browser_reuse_key(index, &keyboard, event, w, c);
            }))
            .on_action(cx.listener(move |s, _: &Tab, w, c| {
                s.close_browser_reuse(index, &tab, w, c);
                c.propagate();
            }))
            .on_action(cx.listener(move |s, _: &BackTab, w, c| {
                s.close_browser_reuse(index, &backtab, w, c);
                c.propagate();
            }))
            .child(trigger)
            .when_some(menu.as_ref(), |group, menu| {
                group
                    .child(self.options(index, menu, parts, locale, cx))
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(move |s, _, w, c| {
                            s.close_browser_reuse(index, &outside, w, c);
                        }),
                    )
            })
            .when(self.stale.get(), |group| {
                let words = locale.label(STALE);
                group.child(
                    parts
                        .caption(words)
                        .id("browser-target-copy-stale")
                        .debug_selector(|| "browser-target-copy-stale".into())
                        .role(Role::Alert)
                        .aria_label(words)
                        .text_color(rgb(parts.theme.danger)),
                )
            })
    }

    fn options(
        &self,
        index: usize,
        menu: &Menu,
        parts: Parts<'_>,
        locale: Locale,
        cx: &Context<Studio>,
    ) -> Stateful<Div> {
        let theme = parts.theme;
        let panel = parts
            .surface(
                "browser-target-copy-options",
                Surface::Menu,
                locale.label(COPY),
            )
            .debug_selector(|| "browser-target-copy-options".into())
            .track_focus(&self.focus)
            .border_1()
            .border_color(rgb(theme.border))
            .p_1();
        let Some(offer) = menu
            .offer
            .as_ref()
            .filter(|offer| !offer.choices.is_empty())
        else {
            return panel.child(parts.caption(locale.label(menu.empty)).px_2().py_1());
        };
        panel
            .role(Role::ListBox)
            .aria_size_of_set(offer.choices.len())
            .flex()
            .flex_col()
            .max_h(px(164.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(offer.choices.iter().enumerate().map(|(position, choice)| {
                let focus = self.trigger.clone();
                let offer = offer.clone();
                let label = choice.label(locale);
                let summary = choice.summary(locale);
                let description = choice.description(locale, &summary);
                let tooltip = format!("{label}\n{description}");
                div()
                    .id(("browser-target-copy-option", position))
                    .debug_selector(move || format!("browser-target-copy-option-{position}"))
                    .role(Role::ListBoxOption)
                    .aria_label(label.clone())
                    .aria_description(description)
                    .aria_position_in_set(position)
                    .aria_selected(false)
                    .flex()
                    .flex_col()
                    .flex_none()
                    .min_w_0()
                    .px_2()
                    .py_1()
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .line_clamp(2)
                            .text_ellipsis()
                            .child(label),
                    )
                    .child(parts.caption(summary).line_clamp(2).text_ellipsis())
                    .tooltip(commands::tip(theme, &tooltip))
                    .when(position == menu.cursor, |row| {
                        row.aria_active_descendant().bg(rgb(theme.selection))
                    })
                    .hover(move |style| style.bg(rgb(theme.hover)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |s, _, w, c| {
                        s.pick_browser_reuse(index, &focus, &offer, position, w, c);
                    }))
            }))
    }
}

impl Studio {
    fn current_browser_reuse(
        &self,
        index: usize,
        focus: &FocusHandle,
    ) -> Option<(&BindingForm, &BrowserTargetDraft, &Reuse)> {
        let (form, target) = self.current_browser_target(index)?;
        let reuse = target.reuse.as_ref()?;
        (reuse.trigger == *focus).then_some((form, target, reuse))
    }

    fn open_browser_reuse(
        &mut self,
        index: usize,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((form, target, reuse)) = self.current_browser_reuse(index, focus) else {
            return;
        };
        if !focus.is_rendered(window) || reuse.is_open() || form.composing(cx) {
            return;
        }
        let picker = self.picker.as_ref().unwrap();
        let offer = reuse.offer(self, picker, form, target, cx);
        let empty = if self
            .document
            .editable()
            .and_then(|draft| Reuse::session(form, draft))
            .is_some()
        {
            NO_CHOICES
        } else {
            CHOOSE_SESSION
        };
        target.close_strategy(window, cx);
        reuse.stale.set(false);
        reuse.menu.replace(Some(Menu {
            offer: offer.map(Rc::new),
            cursor: 0,
            empty,
        }));
        reuse.scroll.set_offset(point(px(0.), px(0.)));
        window.focus(&reuse.focus, cx);
        form.reveal_focus(window, cx);
        cx.notify();
    }

    fn close_browser_reuse(
        &mut self,
        index: usize,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((_, _, reuse)) = self.current_browser_reuse(index, focus)
            && reuse.close(window, cx)
        {
            cx.notify();
        }
    }

    fn activate_browser_reuse(
        &mut self,
        index: usize,
        focus: &FocusHandle,
        painted: Option<&Rc<Offer>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, _, reuse)) = self.current_browser_reuse(index, focus) else {
            return;
        };
        if focus.is_focused(window) {
            self.close_browser_reuse(index, focus, window, cx);
            return;
        }
        let cursor = reuse.menu.borrow().as_ref().map(|menu| menu.cursor);
        if let (Some(offer), Some(cursor)) = (painted, cursor) {
            self.pick_browser_reuse(index, focus, offer, cursor, window, cx);
        }
    }

    fn pick_browser_reuse(
        &mut self,
        index: usize,
        focus: &FocusHandle,
        offer: &Rc<Offer>,
        position: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((form, target, reuse)) = self.current_browser_reuse(index, focus) else {
            return;
        };
        if !reuse.focus.is_rendered(window)
            || form.composing(cx)
            || !reuse
                .menu
                .borrow()
                .as_ref()
                .and_then(|menu| menu.offer.as_ref())
                .is_some_and(|current| Rc::ptr_eq(current, offer))
        {
            return;
        }
        let Some(choice) = offer.choices.get(position) else {
            return;
        };
        let copied = reuse
            .context(self, self.picker.as_ref().unwrap(), form)
            .filter(|(_, _, session)| {
                (form.entry.id, form.entry.version) == offer.action
                    && **session == offer.session
                    && !target.differs(&offer.original, cx)
            })
            .and_then(|(draft, at, session)| {
                draft
                    .editor()
                    .recheck_prior_wait_target(
                        at,
                        offer.action.0,
                        offer.action.1,
                        session,
                        PriorWaitTarget {
                            node: &choice.step,
                            target: &choice.target,
                        },
                    )
                    .ok()
            });

        reuse.close(window, cx);
        if let Some(copied) = copied {
            target.restore(&BrowserTargetHeld::from_target(Some(&copied)), window, cx);
            if focus.is_rendered(window) {
                window.focus(focus, cx);
                form.reveal_focus(window, cx);
            }
        } else {
            reuse.stale.set(true);
        }
        cx.notify();
    }

    fn browser_reuse_key(
        &mut self,
        index: usize,
        focus: &FocusHandle,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, _, reuse)) = self.current_browser_reuse(index, focus) else {
            return;
        };
        if event.keystroke.modifiers != gpui::Modifiers::default() {
            return;
        }
        let key = event.keystroke.key.as_str();
        if !reuse.is_open() && focus.is_focused(window) && matches!(key, "up" | "down") {
            window.prevent_default();
            cx.stop_propagation();
            if !event.is_held {
                self.open_browser_reuse(index, focus, window, cx);
            }
            return;
        }
        if !reuse.focus.is_focused(window) || !matches!(key, "up" | "down" | "home" | "end") {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        let mut menu = reuse.menu.borrow_mut();
        if let Some(menu) = menu.as_mut()
            && let Some(offer) = &menu.offer
            && !offer.choices.is_empty()
        {
            let last = offer.choices.len() - 1;
            menu.cursor = match key {
                "home" => 0,
                "end" => last,
                "up" => menu.cursor.saturating_sub(1),
                _ => (menu.cursor + 1).min(last),
            };
            reuse.scroll.scroll_to_item(menu.cursor);
            cx.notify();
        }
    }
}

#[cfg(all(test, debug_assertions))]
#[path = "browser_target_reuse_test.rs"]
mod tests;
