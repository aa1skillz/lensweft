//! A new value of the workflow, or another name for one, written where the
//! name stands in Data.
use super::*;
use crate::ui::parts::{Button, Density, Parts, State, Surface};
use gpui::{AccessibleAction, Modifiers};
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

const TYPE_ROW_HEIGHT: f32 = 28.;
const COMPACT_TYPE_ROWS: usize = 4;

/// The three focus groups are also the immediate children of the vertical scroller.
struct NewValueRows {
    scroll: ScrollHandle,
    groups: [FocusHandle; 3],
    _reveal: [Subscription; 3],
    _dismiss: Subscription,
    name_at_rest: Rc<Cell<bool>>,
    _name_preview: [Subscription; 2],
    type_focus: FocusHandle,
    menu_focus: FocusHandle,
    menu_scroll: ScrollHandle,
    cursor: Option<usize>,
}

impl NewValueRows {
    fn new(name: &FocusHandle, window: &mut Window, cx: &mut Context<Studio>) -> Self {
        let scroll = ScrollHandle::new();
        let groups = std::array::from_fn(|_| cx.focus_handle());
        let reveal = std::array::from_fn(|row| {
            let scroll = scroll.clone();
            cx.on_focus_in(&groups[row], window, move |_, w, _| {
                scroll.scroll_to_item(row);
                w.refresh();
            })
        });
        let menu_focus = cx.focus_handle();
        let dismiss = cx.on_focus_out(&menu_focus, window, |s, _, _, cx| {
            if let Some(rows) = s.new_value_rows_mut()
                && rows.cursor.take().is_some()
            {
                cx.notify();
            }
        });
        let name_at_rest = Rc::new(Cell::new(false));
        let focus_state = name_at_rest.clone();
        let focused = cx.on_focus_in(name, window, move |_, _, cx| {
            focus_state.set(false);
            cx.notify();
        });
        let focus_state = name_at_rest.clone();
        let blurred = cx.on_focus_out(name, window, move |_, _, _, cx| {
            focus_state.set(true);
            cx.notify();
        });
        Self {
            scroll,
            groups,
            _reveal: reveal,
            _dismiss: dismiss,
            name_at_rest,
            _name_preview: [focused, blurred],
            type_focus: cx.focus_handle().tab_stop(true),
            menu_focus,
            menu_scroll: ScrollHandle::new(),
            cursor: None,
        }
    }

    fn reveal_type_option(&self, index: usize) {
        // Keep the compact list aligned to whole rows as focus moves.
        self.menu_scroll
            .scroll_to_top_of_item(index.saturating_sub(COMPACT_TYPE_ROWS - 1));
    }
}

pub(super) struct Naming {
    pin: DraftPin,
    /// The one that gets another name, or none for a new one.
    old: Option<Id>,
    input: Entity<TextInput>,
    ty: Scalar,
    asked: bool,
    /// What was wrong with exactly this name.
    refused: Option<(String, Msg)>,
    asks: FocusHandle,
    keep: FocusHandle,
    leave: FocusHandle,
    more: FocusHandle,
    rows: Option<NewValueRows>,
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

    pub(super) fn for_bookmark(mut self) -> Self {
        if let Some(rows) = &mut self.rows {
            rows.cursor = None;
        }
        self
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
            let input = TextInput::new(theme, if old.is_some() { label } else { "" }, label, cx)
                .with_offered_value(&name)
                .for_a_form(12.);
            if old.is_none() {
                input.align_start_at_rest()
            } else {
                input
            }
        });
        let focus = input.focus_handle(cx);
        // A name that is there already is kept like the one of a step. The
        // line for a new one waits, because it has its own submit action.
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
        let rows = old.is_none().then(|| NewValueRows::new(&focus, window, cx));
        let stop = || cx.focus_handle().tab_stop(true);
        let naming = Naming {
            pin,
            old,
            input,
            ty: Scalar::Text,
            asked: false,
            refused: None,
            asks: stop(),
            keep: stop(),
            leave: stop(),
            more: stop(),
            rows,
            _watch: [left, typed],
        };
        if let Some(page) = &mut self.data.0 {
            page.naming = Some(naming);
        }
        cx.notify();
    }

    /// Escape closes the type choices first, then abandons the name.
    pub(super) fn leave_data_name(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.close_name_types(window, cx) {
            return true;
        }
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
        let input = naming.input.read(cx);
        let preview = naming
            .rows
            .as_ref()
            .is_some_and(|rows| rows.name_at_rest.get())
            && !input.is_composing()
            && !input.value().is_empty();
        let editor = div()
            .id("data-name-editor")
            .debug_selector(|| "data-name".into())
            .relative()
            .child(naming.input.clone())
            .when(preview, |editor| {
                // The native editor continues to own the unabridged value, AX
                // node, pointer input and selection. This layer only paints.
                editor.tooltip(commands::tip(theme, input.value())).child(
                    div()
                        .debug_selector(|| "data-name-preview".into())
                        .absolute()
                        .inset(px(1.))
                        .rounded(px(metrics::CONTROL_RADIUS - 1.))
                        .bg(rgb(theme.workspace))
                        .flex()
                        .items_center()
                        .px(px(12.))
                        .line_height(px(metrics::BODY_LINE))
                        .child(
                            div()
                                .debug_selector(|| "data-name-preview-text".into())
                                .min_w_0()
                                .truncate()
                                .child(input.value().to_owned()),
                        ),
                )
            });
        div()
            .flex_1()
            .min_w_0()
            .key_context("StepName")
            .on_action(cx.listener(|s, _: &Submit, w, c| s.keep_data_name(true, w, c)))
            .on_action(cx.listener(|s, _: &Dismiss, w, c| {
                s.leave_data_name(w, c);
            }))
            .child(editor)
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

    fn open_name_types(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(naming) = self.data.0.as_mut().and_then(|page| page.naming.as_mut()) else {
            return;
        };
        let Some(rows) = naming.rows.as_mut().filter(|rows| rows.cursor.is_none()) else {
            return;
        };
        let selected = KINDS
            .iter()
            .position(|&kind| kind == naming.ty)
            .unwrap_or(0);
        rows.cursor = Some(selected);
        rows.reveal_type_option(selected);
        rows.scroll.scroll_to_item(1);
        window.focus(&rows.menu_focus, cx);
        cx.notify();
    }

    fn new_value_rows_mut(&mut self) -> Option<&mut NewValueRows> {
        self.data.0.as_mut()?.naming.as_mut()?.rows.as_mut()
    }

    fn close_name_types(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(rows) = self.new_value_rows_mut() else {
            return false;
        };
        if rows.cursor.take().is_none() {
            return false;
        }
        window.focus(&rows.type_focus, cx);
        rows.scroll.scroll_to_item(1);
        cx.notify();
        true
    }

    fn choose_name_type(&mut self, kind: Scalar, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_name_types(window, cx) {
            self.change_naming(|naming| naming.ty = kind, cx);
        }
    }

    fn name_type_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers != Modifiers::default() {
            return;
        }
        let key = event.keystroke.key.as_str();
        let Some(rows) = self.new_value_rows_mut() else {
            return;
        };
        let Some(cursor) = rows.cursor else {
            if matches!(key, "up" | "down") {
                self.open_name_types(window, cx);
                cx.stop_propagation();
            }
            return;
        };
        let last = KINDS.len() - 1;
        match key {
            "enter" | "space" if !event.is_held => self.choose_name_type(KINDS[cursor], window, cx),
            "enter" | "space" => {}
            "escape" => {
                self.close_name_types(window, cx);
            }
            "up" | "down" | "home" | "end" | "pageup" | "pagedown" => {
                let next = match key {
                    "up" => cursor.saturating_sub(1),
                    "down" => (cursor + 1).min(last),
                    "home" | "pageup" => 0,
                    _ => last,
                };
                rows.cursor = Some(next);
                rows.reveal_type_option(next);
                cx.notify();
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn data_name_type(
        &self,
        naming: &Naming,
        rows: &NewValueRows,
        parts: Parts,
        compact: bool,
        cx: &Context<Self>,
    ) -> Div {
        let theme = parts.theme;
        let label = say(self.locale, "Type", "Loại");
        let value = view::type_words(naming.ty, self.locale);
        let visible_type = |kind| {
            if compact && kind == Scalar::List {
                say(self.locale, "List", "Danh sách")
            } else {
                view::type_words(kind, self.locale)
            }
        };
        let visible = visible_type(naming.ty);
        let expand = cx.entity().downgrade();
        let collapse = expand.clone();
        let trigger = parts
            .choice_field(
                "data-name-type-select",
                label,
                visible,
                rows.cursor.is_some(),
            )
            .debug_selector(|| "data-name-type-select".into())
            .aria_value(value)
            .track_focus(&rows.type_focus)
            .when(compact, |field| field.px_1())
            .when(visible != value, |field| {
                field.tooltip(commands::tip(theme, value))
            })
            .on_a11y_action(AccessibleAction::Expand, move |_, w, c| {
                let _ = expand.update(c, |s, c| s.open_name_types(w, c));
            })
            .on_a11y_action(AccessibleAction::Collapse, move |_, w, c| {
                let _ = collapse.update(c, |s, c| s.close_name_types(w, c));
            })
            .on_key_down(cx.listener(Self::name_type_key));
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().font_weight(FontWeight::MEDIUM).child(label))
            .child(in_memory_run::pressed(trigger, cx, Self::open_name_types))
            .when_some(rows.cursor, |field, cursor| {
                field.child(
                    parts
                        .surface("data-name-type-list", Surface::Menu, label)
                        .role(Role::ListBox)
                        .aria_size_of_set(KINDS.len())
                        .debug_selector(|| "data-name-type-list".into())
                        .track_focus(&rows.menu_focus)
                        .track_scroll(&rows.menu_scroll)
                        .when(compact, |list| {
                            list.max_h(px(TYPE_ROW_HEIGHT * COMPACT_TYPE_ROWS as f32))
                        })
                        .overflow_hidden()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .px_1()
                        .occlude()
                        .on_mouse_down_out(cx.listener(|s, _, w, c| {
                            s.close_name_types(w, c);
                            w.prevent_default();
                            c.stop_propagation();
                        }))
                        .capture_key_down(cx.listener(Self::name_type_key))
                        .on_action(cx.listener(|s, _: &Tab, w, c| {
                            s.close_name_types(w, c);
                            c.propagate();
                        }))
                        .on_action(cx.listener(|s, _: &BackTab, w, c| {
                            s.close_name_types(w, c);
                            c.propagate();
                        }))
                        .children(KINDS.into_iter().enumerate().map(|(index, kind)| {
                            let id = format!("data-kind-{index}");
                            let words = view::type_words(kind, self.locale);
                            let visible = visible_type(kind);
                            let selected = naming.ty == kind;
                            div()
                                .id(id.clone())
                                .debug_selector(move || id)
                                .role(Role::ListBoxOption)
                                .aria_label(words)
                                .aria_position_in_set(index)
                                .aria_selected(selected)
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap_1()
                                .px_1()
                                .h(px(TYPE_ROW_HEIGHT))
                                .rounded(px(metrics::CONTROL_RADIUS))
                                .when(index == cursor, |row| {
                                    row.aria_active_descendant().bg(rgb(theme.selection))
                                })
                                .hover(move |style| style.bg(rgb(theme.hover)))
                                .cursor_pointer()
                                .child(
                                    div()
                                        .w(px(16.))
                                        .flex_none()
                                        .child(library::check(theme, selected)),
                                )
                                .child(div().min_w_0().truncate().child(visible))
                                .when(visible != words, |option| {
                                    option.tooltip(commands::tip(theme, words))
                                })
                                .on_click(cx.listener(move |s, _, w, c| {
                                    s.choose_name_type(kind, w, c);
                                }))
                        })),
                )
            })
    }

    /// The form for a new value, between the search and the list.
    pub(super) fn data_new_line(
        &self,
        page: &Page,
        compact: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let naming = page.naming.as_ref()?;
        let rows = naming.rows.as_ref()?;
        let locale = self.locale;
        let parts = Parts::new(theme, Density::Compact);
        let title = say(locale, "New value", "Thêm giá trị");
        // Manage data saves the rendered opener as its return target.
        let mut return_focus = page.new.clone();
        return_focus.tab_stop = false;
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
                say(locale, "Use as input", "Làm đầu vào"),
                naming.asked,
            )
            .debug_selector(|| "data-name-asks".into())
            .track_focus(&naming.asks);
        let ask = in_memory_run::pressed(ask, cx, |s, _, c| {
            s.change_naming(|naming| naming.asked = !naming.asked, c);
        });
        let manage = say(locale, "Manage data…", "Quản lý dữ liệu…");
        let more = parts
            .action("data-name-more", Button::Quiet, manage)
            .debug_selector(|| "data-name-more".into())
            .max_w_full()
            .track_focus(&naming.more)
            .child(div().min_w_0().whitespace_normal().child(manage));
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
        let row = |id: &'static str, index: usize| {
            div()
                .id(id)
                .track_focus(&rows.groups[index])
                .flex_none()
                .max_w(px(556.))
                .px_2()
        };
        Some(
            div()
                .id("data-new-line")
                .debug_selector(|| "data-new-line".into())
                .flex()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(
                    div()
                        .id("data-new-fields")
                        .debug_selector(|| "data-new-fields".into())
                        .track_focus(&page.list_focus)
                        .track_scroll(&rows.scroll)
                        .flex()
                        .flex_1()
                        .flex_col()
                        .min_w_0()
                        .min_h_0()
                        .overflow_hidden()
                        .overflow_y_scroll()
                        .child(
                            row("data-new-name-row", 0)
                                .flex()
                                .flex_col()
                                .gap_1()
                                .pt_2()
                                .when(compact, |row| row.pt_1())
                                .child(
                                    Parts::new(theme, Density::Comfortable)
                                        .heading(title)
                                        .when(compact, |title| {
                                            title
                                                .text_size(px(metrics::TITLE))
                                                .line_height(px(metrics::TITLE_LINE))
                                        })
                                        .id("data-new-heading")
                                        .track_focus(&return_focus)
                                        .role(Role::Heading)
                                        .aria_level(2)
                                        .aria_label(title),
                                )
                                .child(
                                    div()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(say(locale, "Name", "Tên")),
                                )
                                .child(self.data_name_field(naming, theme, cx)),
                        )
                        .child(
                            row("data-new-kind-row", 1)
                                .py_1()
                                .child(self.data_name_type(naming, rows, parts, compact, cx)),
                        )
                        .child(
                            row("data-new-options-row", 2)
                                .flex()
                                .flex_col()
                                .items_start()
                                .gap_1()
                                .pb_2()
                                .child(ask)
                                .child(
                                    div()
                                        .flex()
                                        .w_full()
                                        .flex_wrap()
                                        .items_start()
                                        .justify_between()
                                        .gap_x_2()
                                        .gap_y_1()
                                        .child(actions)
                                        .child(more),
                                ),
                        ),
                ),
        )
    }
}
