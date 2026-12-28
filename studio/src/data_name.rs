//! A new value of the workflow, or another name for one, written where the
//! name stands in Data.
use super::*;
use crate::ui::parts::{Button, Density, Parts, State};
use lensweft_editor::workflow::DraftEditError;
use lensweft_editor::{Command as Edit, EditError};
use view::say;

/// The kinds with a place in the line. The Manage data dialog has them all.
const KINDS: [Scalar; 6] = [
    Scalar::Text,
    Scalar::Integer,
    Scalar::Boolean,
    Scalar::Date,
    Scalar::DataTable,
    Scalar::List,
];

pub(super) struct Naming {
    pin: DraftPin,
    /// The one that gets another name, or none for a new one.
    old: Option<Id>,
    input: Entity<TextInput>,
    ty: Scalar,
    asked: bool,
    /// What was wrong with exactly this name.
    refused: Option<(String, Msg)>,
    kinds: [FocusHandle; KINDS.len()],
    asks: FocusHandle,
    keep: FocusHandle,
    leave: FocusHandle,
    more: FocusHandle,
    _watch: [Subscription; 2],
}

impl Naming {
    fn refusal(&self, cx: &App) -> Option<Msg> {
        let (name, words) = self.refused.as_ref()?;
        (name == self.input.read(cx).value()).then_some(*words)
    }

    pub(super) fn is_of(&self, id: &Id) -> bool {
        self.old.as_ref() == Some(id)
    }

    pub(super) fn is_new(&self) -> bool {
        self.old.is_none()
    }

    pub(super) fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl Studio {
    pub(super) fn start_data_name(
        &mut self,
        old: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) || !self.data_open() || self.saved_value_holds(window, cx) {
            return;
        }
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        let name = match (&old, self.document.editable()) {
            (Some(id), Some(draft)) => {
                let mut all = draft.document().variables().iter();
                match all.find(|one| one.id == *id) {
                    Some(one) => one.name.clone(),
                    None => return,
                }
            }
            (None, Some(_)) => String::new(),
            _ => return,
        };
        let theme = self.theme();
        let label = if old.is_some() {
            self.locale.label(Msg::VariableName)
        } else {
            say(self.locale, "Name", "Tên")
        };
        let input = cx.new(|cx| {
            TextInput::new(theme, if old.is_some() { label } else { "" }, label, cx)
                .with_offered_value(&name)
                .for_a_form(12.)
        });
        let focus = input.focus_handle(cx);
        // A name that is there already is kept like the one of a step. The
        // line for a new one waits, because its kind is chosen beside it.
        let left = cx.on_focus_out(&focus, window, |s, _, w, c| {
            let renames = { s.data.0.as_ref() }
                .and_then(|page| page.naming.as_ref())
                .is_some_and(|naming| naming.old.is_some());
            if renames {
                s.keep_data_name(false, w, c);
            }
        });
        let typed = cx.observe(&input, |_, _, cx| cx.notify());
        window.focus(&focus, cx);
        let stop = || cx.focus_handle().tab_stop(true);
        let naming = Naming {
            pin,
            old,
            input,
            ty: Scalar::Text,
            asked: false,
            refused: None,
            kinds: std::array::from_fn(|_| stop()),
            asks: stop(),
            keep: stop(),
            leave: stop(),
            more: stop(),
            _watch: [left, typed],
        };
        if let Some(page) = &mut self.data.0 {
            page.naming = Some(naming);
        }
        cx.notify();
    }

    /// Escape: nothing gets a name.
    pub(super) fn leave_data_name(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(page) = &mut self.data.0 else {
            return false;
        };
        let Some(naming) = page.naming.take() else {
            return false;
        };
        match naming.old {
            Some(id) => self.focus_data_item(&id, window, cx),
            None => window.focus(&page.new, cx),
        }
        cx.notify();
        true
    }

    /// With `stay`, a name that cannot be is said below the field.
    fn keep_data_name(&mut self, stay: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(naming) = self.data.0.as_ref().and_then(|page| page.naming.as_ref()) else {
            return;
        };
        let input = naming.input.read(cx);
        if input.is_composing() || self.blocked(cx) {
            return;
        }
        if !naming.pin.same_steps(self) {
            self.leave_data_name(window, cx);
            self.report_stale_document_action();
            return;
        }
        let typed = input.value().to_owned();
        let name = typed.trim().to_owned();
        let (old, ty, asked) = (naming.old.clone(), naming.ty, naming.asked);
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        let document = draft.document();
        let (workflow, revision) = (document.id().clone(), document.revision());
        let done = match &old {
            Some(id) => draft
                .workflow_draft_mut()
                .dispatch_with_diagnostic(Edit::RenameVariable {
                    workflow,
                    revision,
                    variable: id.clone(),
                    name: name.clone(),
                }),
            None => draft.declare(workflow, revision, &name, ty, asked),
        };
        let refused = match done {
            Ok(()) => {
                self.data_was_named(old, &name, revision, stay, window, cx);
                return;
            }
            Err(DraftEditError::Edit(EditError::InvalidVariableName)) if name.is_empty() => {
                Msg::VariableNameRequired
            }
            Err(DraftEditError::Edit(EditError::InvalidVariableName)) => Msg::VariableNameUnique,
            Err(DraftEditError::WireTooLarge) => variables::TOO_LARGE,
            Err(DraftEditError::Edit(_)) => Msg::VariableFailed,
        };
        let Some(page) = &mut self.data.0 else { return };
        if !stay {
            page.naming = None;
        } else if let Some(naming) = &mut page.naming {
            naming.refused = Some((typed, refused));
            window.focus(&naming.input.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn data_was_named(
        &mut self,
        old: Option<Id>,
        name: &str,
        revision: u64,
        stay: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.document.editable() else {
            return;
        };
        let changed = draft.document().revision() != revision;
        let mut all = draft.document().variables().iter().rev();
        let named = all.find(|one| one.name == name);
        let id = named.map(|one| one.id.clone());
        let renamed = old.is_some();
        if let Some(page) = &mut self.data.0 {
            page.naming = None;
        }
        if changed {
            let words = match renamed {
                true => Msg::Source(
                    "Renamed · Ctrl+Z to undo",
                    "Đã đổi tên · Ctrl+Z để hoàn tác",
                ),
                false if named.is_some_and(|one| one.scope == Scope::Input) => {
                    Msg::VariableInputAdded
                }
                false => Msg::VariableAdded,
            };
            self.set_notice(words, false);
        }
        if !renamed
            && stay
            && let Some(id) = &id
        {
            self.reveal_created_data(id, window, cx);
            return;
        }
        self.fill_data(window, cx);
        if let Some(id) = id.filter(|_| stay) {
            self.choose_data(&id, window, cx);
        }
        cx.notify();
    }

    fn change_naming(&mut self, change: impl FnOnce(&mut Naming), cx: &mut Context<Self>) {
        let naming = self.data.0.as_mut().and_then(|page| page.naming.as_mut());
        if let Some(naming) = naming {
            change(naming);
            // Only a new one has a kind, and a list is never asked for.
            naming.asked &= naming.ty != Scalar::List;
            cx.notify();
        }
    }

    /// The field with Enter and Escape, and below it what was wrong.
    fn data_name_field(&self, naming: &Naming, theme: Theme, cx: &Context<Self>) -> Div {
        let wrong = naming.refusal(cx).map(|words| self.locale.label(words));
        div()
            .flex_1()
            .min_w_0()
            .key_context("StepName")
            .on_action(cx.listener(|s, _: &Submit, w, c| s.keep_data_name(true, w, c)))
            .on_action(cx.listener(|s, _: &Dismiss, w, c| {
                s.leave_data_name(w, c);
            }))
            .child(
                div()
                    .debug_selector(|| "data-name".into())
                    .child(naming.input.clone()),
            )
            .children(wrong.map(|words| {
                div()
                    .id("data-name-wrong")
                    .debug_selector(|| "data-name-wrong".into())
                    .role(Role::Alert)
                    .aria_label(words)
                    .pt_1()
                    .whitespace_normal()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.danger))
                    .child(words)
            }))
    }

    /// The title of the chosen one while its name is written.
    pub(super) fn data_rename(
        &self,
        page: &Page,
        id: &Id,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let naming = page.naming.as_ref().filter(|naming| naming.is_of(id))?;
        Some(self.data_name_field(naming, theme, cx))
    }

    /// The line for a new one, between the search and the list.
    pub(super) fn data_new_line(
        &self,
        page: &Page,
        stacked: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let naming = page.naming.as_ref().filter(|naming| naming.old.is_none())?;
        let locale = self.locale;
        let parts = Parts::new(theme, Density::Compact);
        let action = |id: &'static str, kind, words, focus: &FocusHandle| {
            parts
                .button(id, kind, words, None)
                .debug_selector(move || id.into())
                .flex_none()
                .track_focus(focus)
        };
        let keep = action(
            "data-name-keep",
            Button::Primary,
            say(locale, "Add", "Thêm"),
            &naming.keep,
        );
        let leave = action(
            "data-name-leave",
            Button::Quiet,
            say(locale, "Cancel", "Hủy"),
            &naming.leave,
        );
        let kinds = KINDS.into_iter().enumerate().map(|(at, ty)| {
            let id = SharedString::from(format!("data-kind-{at}"));
            let on = naming.ty == ty;
            let kind = parts
                .segment(id.clone(), view::type_words(ty, locale), on)
                .debug_selector(move || id.to_string())
                .flex_none()
                .track_focus(&naming.kinds[at]);
            in_memory_run::pressed(kind, cx, move |s, _, c| {
                s.change_naming(|naming| naming.ty = ty, c);
            })
        });
        let can_ask = naming.ty != Scalar::List;
        let state = match can_ask {
            true => State::Rest,
            false => State::Disabled(say(
                locale,
                "A list is filled by a step.",
                "Danh sách do một bước điền.",
            )),
        };
        let ask = parts
            .state(state)
            .check(
                "data-name-asks",
                say(locale, "I provide it", "Tôi nhập"),
                naming.asked,
            )
            .debug_selector(|| "data-name-asks".into())
            .track_focus(&naming.asks);
        let ask = in_memory_run::pressed(ask, cx, |s, _, c| {
            s.change_naming(|naming| naming.asked = !naming.asked, c);
        });
        let more = parts
            .button(
                "data-name-more",
                Button::Quiet,
                say(locale, "Manage data…", "Quản lý dữ liệu…"),
                None,
            )
            .debug_selector(|| "data-name-more".into())
            .flex_none()
            .track_focus(&naming.more);
        let more = in_memory_run::pressed(more, cx, |s, w, c| {
            s.leave_data_name(w, c);
            s.open_variables(w, c);
        });
        let actions = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .child(in_memory_run::pressed(keep, cx, |s, w, c| {
                s.keep_data_name(true, w, c);
            }))
            .child(in_memory_run::pressed(leave, cx, |s, w, c| {
                s.leave_data_name(w, c);
            }));
        Some(
            div()
                .id("data-new-line")
                .debug_selector(|| "data-new-line".into())
                .role(Role::Group)
                .aria_label(say(
                    locale,
                    "New table or data item",
                    "Bảng hoặc mục dữ liệu mới",
                ))
                .flex()
                .flex_none()
                .flex_col()
                .gap_2()
                .min_w_0()
                .w_full()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(say(locale, "Name", "Tên")),
                )
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .when(stacked, |row| row.flex_col().items_stretch())
                        .child(self.data_name_field(naming, theme, cx))
                        .child(actions),
                )
                .child(
                    parts
                        .segments("data-kinds", say(locale, "Kind", "Loại"))
                        .flex_wrap()
                        .h_auto()
                        .children(kinds),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .child(ask)
                        .child(more),
                ),
        )
    }
}
