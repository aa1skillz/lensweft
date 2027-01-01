//! The For each form: which list to repeat over and what to call its item.
//! A new loop asks for both. A saved loop changes one of them per edit, so
//! each Apply is one undo step. Editor decides which lists are offered.
use super::*;
use lensweft_editor::{Command, EditError, Scalar};

const LIST: Msg = Msg::Source("List", "Danh sách");
const TABLE: Msg = Msg::Source("Table", "Bảng");
const ROW_NUMBER: Msg = Msg::Source("Name of the row number", "Tên của số dòng");
const ITEM_NAME: Msg = Msg::Source("Item name", "Tên phần tử");
const DEFAULT_ITEM: Msg = Msg::Source("Item", "Phần tử");
const CHOOSE: Msg = Msg::Source(
    "Choose a list to repeat over.",
    "Hãy chọn danh sách cần lặp.",
);
const NAME_TAKEN: Msg = Msg::Source(
    "Enter an item name that is not already used in Data.",
    "Hãy nhập tên phần tử chưa được dùng trong Dữ liệu.",
);
const NO_LIST: Msg = Msg::Source(
    "No list is ready at this point. Add a step before it that makes a list, such as Split text, then add the loop.",
    "Chưa có danh sách nào sẵn sàng tại vị trí này. Hãy thêm phía trước một bước tạo danh sách, như Tách văn bản, rồi thêm vòng lặp.",
);

enum Mode {
    Insert,
    List(Id),
    Name(Id),
    /// Both of a saved loop, in the form that a new one has.
    Both(Id),
}

pub(super) struct LoopForm {
    pin: DraftPin,
    mode: Mode,
    lists: Vec<(Id, String, FocusHandle)>,
    selected: Option<Id>,
    name: Option<Entity<TextInput>>,
    /// Focus for the message shown when there is no list to choose.
    note: FocusHandle,
    scroll: ScrollHandle,
    /// What a saved loop holds now: its list, or the name of its item.
    held: (Option<Id>, Option<String>),
    /// Set while the Properties row, not the dialog, shows this form.
    inline: Option<Inline>,
}

struct Inline {
    scope: FocusHandle,
    _watch: Vec<gpui::Subscription>,
}

/// "Item in Parts": what a loop declares and the list or table it reads.
pub(super) fn caption<'a>(
    draft: &Draft,
    items: &Id,
    locals: impl Iterator<Item = &'a Id>,
    locale: Locale,
) -> String {
    let name = |id: &Id| draft.variable_name(id).unwrap_or(id.as_str()).to_owned();
    let (items, item) = (name(items), locals.map(name).collect::<Vec<_>>().join(", "));
    match locale {
        Locale::En => format!("{item} in {items}"),
        Locale::Vi => format!("{item} trong {items}"),
    }
}

impl LoopForm {
    pub(super) fn scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    pub(super) fn answers(&self, cx: &App) -> Vec<String> {
        let list = self.selected.as_ref().map(|id| id.as_str().to_owned());
        let name = self
            .name
            .as_ref()
            .map(|name| name.read(cx).value().to_owned());
        list.into_iter().chain(name).collect()
    }

    fn new(
        draft: &Draft,
        pin: DraftPin,
        mode: Mode,
        slot: &lensweft_editor::InsertionSlot,
        (theme, locale): (Theme, Locale),
        cx: &mut App,
    ) -> Option<Self> {
        let saved = |id: &Id| match draft.selected_node() {
            Some(Node::ForEach {
                id: found,
                items,
                item,
                ..
            }) if found == id => Some((items.clone(), item.clone())),
            _ => None,
        };
        let editor = draft.editor();
        let (sources, current, name) = match &mode {
            Mode::Insert => (
                editor.for_each_sources(slot).ok()?,
                None,
                Some(draft.free_name(locale.label(DEFAULT_ITEM), &[])),
            ),
            Mode::List(id) => (
                editor
                    .saved_for_each_sources(draft.document().id(), draft.document().revision(), id)
                    .ok()?,
                Some(saved(id)?.0),
                None,
            ),
            Mode::Name(id) => (
                Vec::new(),
                None,
                Some(draft.variable_name(&saved(id)?.1)?.to_owned()),
            ),
            Mode::Both(id) => {
                let (items, item) = saved(id)?;
                (
                    editor
                        .saved_for_each_sources(
                            draft.document().id(),
                            draft.document().revision(),
                            id,
                        )
                        .ok()?,
                    Some(items),
                    Some(draft.variable_name(&item)?.to_owned()),
                )
            }
        };
        let variables = draft.document().variables();
        let counts = file_form::name_counts(variables);
        let lists: Vec<_> = sources
            .into_iter()
            .filter_map(|id| {
                let variable = variables.iter().find(|v| &v.id == id)?;
                let label = file_form::variable_label(variable, &counts);
                Some((id.clone(), label, cx.focus_handle().tab_stop(true)))
            })
            .collect();
        let held = (current.clone(), name.clone());
        let selected = match lists.as_slice() {
            [(only, ..)] if current.is_none() => Some(only.clone()),
            _ => current,
        };
        // Without a list there is nothing to name yet.
        let name = name
            .filter(|_| !lists.is_empty() || matches!(mode, Mode::Name(_) | Mode::Both(_)))
            .map(|value| {
                cx.new(|cx| TextInput::single_line(theme, &value, locale.label(ITEM_NAME), cx))
            });
        Some(Self {
            pin,
            mode,
            lists,
            selected,
            name,
            note: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
            held,
            inline: None,
        })
    }

    pub(super) fn inline_field(&self) -> Option<(&FocusHandle, Option<&Entity<TextInput>>)> {
        Some((&self.inline.as_ref()?.scope, self.name.as_ref()))
    }

    pub(super) fn unchanged(&self, cx: &App) -> bool {
        let name = self.name.as_ref().map(|input| input.read(cx));
        self.selected == self.held.0
            && name.map(TextInput::value) == self.held.1.as_deref()
            && !self.is_composing(cx)
    }

    pub(super) fn choose_at(&mut self, at: usize) -> Option<FocusHandle> {
        let (id, _, focus) = self.lists.get(at)?;
        self.scroll.scroll_to_item(at);
        self.selected = Some(id.clone());
        Some(focus.clone())
    }

    pub(super) fn continue_in_dialog(&mut self, window: &mut Window, cx: &mut Context<Studio>) {
        if self.inline.take().is_none() {
            return;
        }
        if let Some(input) = &self.name {
            input.update(cx, |input, cx| input.fit_field_row(false, cx));
        }
        window.focus(&self.first_focus(cx), cx);
        cx.notify();
    }

    pub(super) fn editing(&self) -> bool {
        !matches!(self.mode, Mode::Insert)
    }

    /// False when there is no list, so nothing can be added.
    pub(super) fn ready(&self) -> bool {
        self.name.is_some() || !self.lists.is_empty()
    }

    pub(super) fn is_composing(&self, cx: &App) -> bool {
        self.name
            .as_ref()
            .is_some_and(|input| input.read(cx).is_composing())
    }

    pub(super) fn controls(&self, cx: &App) -> Vec<FocusHandle> {
        let mut controls: Vec<_> = self.lists.iter().map(|(.., focus)| focus.clone()).collect();
        controls.extend(self.name.iter().map(|input| input.focus_handle(cx)));
        if controls.is_empty() {
            controls.push(self.note.clone());
        }
        controls
    }

    /// The field still to fill in: an unanswered list choice, then the name.
    pub(super) fn first_focus(&self, cx: &App) -> FocusHandle {
        let list = self
            .lists
            .iter()
            .find(|(id, ..)| self.selected.as_ref().is_none_or(|chosen| chosen == id));
        match (list, &self.name) {
            (Some((.., focus)), _) if self.lists.len() > 1 || self.name.is_none() => focus.clone(),
            (_, Some(input)) => input.focus_handle(cx),
            _ => self.note.clone(),
        }
    }

    pub(super) fn reveal_focus(&self, window: &Window) {
        if let Some(row) = self
            .lists
            .iter()
            .position(|(.., focus)| focus.is_focused(window))
        {
            self.scroll.scroll_to_item(row);
        }
    }

    /// The form shows a saved loop as a whole.
    pub(super) fn of_step(&self) -> bool {
        matches!(self.mode, Mode::Both(_))
    }

    /// The name first: it is the one that can be refused.
    fn apply_both(&self, id: &Id, draft: &mut Draft, cx: &App) -> Result<bool, Msg> {
        let before = draft.document().revision();
        let workflow = draft.document().id().clone();
        let name = self.name.as_ref().map(|name| name.read(cx).value().trim());
        if let Some(name) = name.filter(|name| Some(*name) != self.held.1.as_deref()) {
            let command = Command::RenameForEachItem {
                workflow: workflow.clone(),
                revision: before,
                node_id: id.clone(),
                name: name.to_owned(),
            };
            Self::dispatch(command, draft)?;
        }
        if self.selected != self.held.0 {
            let command = Command::SetForEachItems {
                workflow,
                revision: draft.document().revision(),
                node_id: id.clone(),
                items: self.selected.clone().ok_or(CHOOSE)?,
            };
            Self::dispatch(command, draft)?;
        }
        Ok(draft.document().revision() != before)
    }

    fn dispatch(command: Command, draft: &mut Draft) -> Result<(), Msg> {
        let edited = draft.workflow_draft_mut().dispatch(command);
        edited.map_err(|error| match error {
            EditError::InvalidVariableName => NAME_TAKEN,
            _ => Msg::FormStale,
        })
    }

    fn apply(&self, draft: &mut Draft, target: &Target, cx: &App) -> Result<bool, Msg> {
        if let Mode::Both(id) = &self.mode {
            return self.apply_both(id, draft, cx);
        }
        let name = self
            .name
            .as_ref()
            .map(|input| input.read(cx).value().trim().to_owned());
        let chosen = || self.selected.clone().ok_or(CHOOSE);
        let before = draft.document().revision();
        let workflow = draft.document().id().clone();
        let revision = before;
        let mut inserted = None;
        let command = match (&self.mode, name) {
            (Mode::Insert, Some(name)) => {
                let items = chosen()?;
                let node_id = draft.fresh_authored_id("loop", revision);
                inserted = Some(node_id.clone());
                Command::InsertForEach {
                    slot: target.slot.clone(),
                    node_id,
                    items,
                    item: draft.local_variable(revision, &name, Scalar::Text),
                }
            }
            (Mode::List(node_id), _) => Command::SetForEachItems {
                workflow,
                revision,
                node_id: node_id.clone(),
                items: chosen()?,
            },
            (Mode::Name(node_id), Some(name)) => Command::RenameForEachItem {
                workflow,
                revision,
                node_id: node_id.clone(),
                name,
            },
            _ => return Err(NO_LIST),
        };
        Self::dispatch(command, draft)?;
        if let Some(id) = inserted {
            draft.selected = Some(id);
            draft.additional_steps.clear();
        }
        Ok(draft.document().revision() != before)
    }
}

impl Studio {
    /// Turn the open Search picker into the form for a new loop.
    pub(super) fn configure_loop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let returning = self.configuration_search_return(&crate::catalog::LOOP, window, cx);
        self.show_loop_form(Mode::Insert, window, cx);
        if let Some(picker) = self.picker.as_mut()
            && matches!(picker.phase, Phase::Loop(_))
        {
            picker.configuration_return = returning;
        }
    }

    fn show_loop_form(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        let theme = self.theme();
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        let (Some(draft), Some(picker)) = (self.document.editable(), self.picker.as_mut()) else {
            return;
        };
        if !picker.searching() || picker.is_composing(cx) {
            return;
        }
        let locale = picker.filter.locale;
        match LoopForm::new(draft, pin, mode, &picker.target.slot, (theme, locale), cx) {
            Some(form) => {
                picker.error = None;
                window.focus(&form.first_focus(cx), cx);
                form.reveal_focus(window);
                picker.phase = Phase::Loop(Box::new(form));
            }
            None => picker.error = Some(locale.label(Msg::FormStale)),
        }
        cx.notify();
    }

    /// The form of the chosen loop over a list.
    pub(super) fn open_loop_step(
        &mut self,
        card: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.document.editable() else {
            return;
        };
        let (Some(id), target) = (draft.selected.clone(), draft.target_after_selection()) else {
            return;
        };
        self.open_picker(target, Some(card), true, window, cx);
        self.show_loop_form(Mode::Both(id), window, cx);
        if self.picker.as_ref().is_some_and(Picker::searching) {
            self.close_picker(window, cx);
        }
    }

    fn edit_loop(
        &mut self,
        mode: Mode,
        painted: &DraftPin,
        restore: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) || !painted.matches(self) || !restore.is_rendered(window) {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        let target = draft.target_after_selection();
        self.open_picker(target, Some(restore.clone()), true, window, cx);
        if self.picker.is_some() {
            self.show_loop_form(mode, window, cx);
        }
        // Both fields fit in their own row, like any other Properties value.
        if let Some(Picker {
            phase: Phase::Loop(form),
            ..
        }) = &mut self.picker
            && form.ready()
        {
            let watch = Self::watch_inline(restore, form.name.as_ref(), window, cx);
            form.inline = Some(Inline {
                scope: restore.clone(),
                _watch: watch,
            });
            window.focus(&form.first_focus(cx), cx);
        }
    }

    /// The open editor of one loop field, in the place of its control.
    fn loop_inline_editor(
        &self,
        slot: usize,
        name: &'static str,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let Phase::Loop(form) = &self.picker.as_ref()?.phase else {
            return None;
        };
        if form.inline.as_ref()?.scope != self.loop_focus[slot] {
            return None;
        }
        let control = match &form.name {
            Some(input) => div().min_w_0().child(input.clone()),
            None => {
                let options = form
                    .lists
                    .iter()
                    .map(|(_, label, focus)| (label.clone().into(), focus.clone()))
                    .collect();
                let current = form
                    .lists
                    .iter()
                    .position(|(id, ..)| form.selected.as_ref() == Some(id));
                self.inline_choices(
                    (slot, name),
                    options,
                    current,
                    Some(&form.scroll),
                    theme,
                    cx,
                )
            }
        };
        self.inline_frame(slot, name, control, theme, cx)
    }

    pub(super) fn submit_loop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &self.picker else { return };
        let Phase::Loop(form) = &picker.phase else {
            return;
        };
        if form.is_composing(cx) {
            return;
        }
        let edit_point = (!form.editing())
            .then(|| self.capture_insert_edit_point(&picker.target, window))
            .flatten();
        let live = form.pin.matches(self);
        let locale = picker.filter.locale;
        let result = match self.document.editable_mut() {
            Some(draft) if live => form.apply(draft, &picker.target, cx),
            _ => Err(Msg::FormStale),
        };
        match result {
            Ok(changed) => {
                if changed {
                    let said = if form.editing() {
                        Msg::ActionUpdated
                    } else {
                        crate::model::STEP_ADDED
                    };
                    self.set_heard(said);
                }
                self.close_picker(window, cx);
                if let Some(anchor) = edit_point {
                    self.finish_insert_edit_point(anchor, window, cx);
                }
            }
            Err(message) => {
                let picker = self.picker.as_mut().expect("open loop form");
                picker.error = Some(locale.label(message));
                if let Phase::Loop(form) = &picker.phase
                    && form.inline.is_some()
                {
                    window.focus(&form.first_focus(cx), cx);
                    self.reveal_inline(window, cx);
                }
                cx.notify();
            }
        }
    }

    fn choose_loop_list(
        &mut self,
        id: &Id,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let Phase::Loop(form) = &mut picker.phase else {
            return;
        };
        if !painted.is_rendered(window) || !form.lists.iter().any(|(.., focus)| focus == painted) {
            return;
        }
        form.selected = Some(id.clone());
        picker.error = None;
        window.focus(painted, cx);
        cx.notify();
    }

    pub(super) fn loop_fields(
        &self,
        picker: &Picker,
        form: &LoopForm,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = picker.filter.locale;
        let heading = |label: Msg| {
            div()
                .font_weight(FontWeight::MEDIUM)
                .child(locale.label(label))
        };
        let mut body = div().flex().flex_col().min_h_0().gap_1().px_4().py_2();
        if !form.ready() {
            let list = lensweft_catalog::FieldType::List;
            let maker = file_form::needed_first::offer(&list);
            let message = file_form::needed_first::needs(&list, locale);
            let message = message.unwrap_or_else(|| locale.label(NO_LIST).to_owned());
            let note = div()
                .id("loop-no-list")
                .debug_selector(|| "loop-no-list".into())
                .when(maker.is_none(), |note| note.track_focus(&form.note))
                .role(Role::Status)
                .aria_label(message.clone())
                .text_color(rgb(theme.muted))
                .child(message);
            return body.items_start().gap_2().child(note).children(
                maker.map(|entry| self.add_first_button(0, entry, &form.note, (theme, locale), cx)),
            );
        }
        if !form.lists.is_empty() {
            let mut rows = div()
                .id("loop-lists")
                .role(Role::ListBox)
                .aria_label(locale.label(LIST))
                .flex()
                .flex_col()
                .gap_1()
                .min_h(px(32.))
                .max_h(px(180.))
                .overflow_y_scroll()
                .track_scroll(&form.scroll);
            for (row, (id, label, focus)) in form.lists.iter().enumerate() {
                let selected = form.selected.as_ref() == Some(id);
                let (key_id, key_focus) = (id.clone(), focus.clone());
                let (click_id, click_focus) = (id.clone(), focus.clone());
                rows = rows.child(
                    button(theme, ("loop-list", row))
                        .debug_selector(move || format!("loop-list-{row}"))
                        .key_context("ActivateChoice")
                        .track_focus(focus)
                        .role(Role::ListBoxOption)
                        .aria_label(label.clone())
                        .aria_selected(selected)
                        .flex_none()
                        .h(px(32.))
                        .px_2()
                        .when(selected, |row| {
                            row.bg(rgb(theme.selection)).border_color(rgb(theme.accent))
                        })
                        .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                        .when(selected, |row| row.child(Icon::Check.glyph(theme.accent)))
                        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                            s.choose_loop_list(&key_id, &key_focus, w, c)
                        }))
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.choose_loop_list(&click_id, &click_focus, w, c)
                        })),
                );
            }
            body = body.child(heading(LIST)).child(rows);
        }
        if let Some(input) = &form.name {
            body = body
                .child(heading(ITEM_NAME))
                .child(div().flex_none().child(input.clone()));
        }
        body
    }

    /// The list and the item name of the selected loop, each with its own edit.
    pub(super) fn loop_properties(
        &self,
        draft: &Draft,
        node: &Node,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Node::ForEach {
            id, items, item, ..
        } = node
        else {
            return gpui::Empty.into_any_element();
        };
        let locale = self.locale;
        let pin = DraftPin::for_draft(&self.document_session, draft);
        let mut fields = div().flex().flex_col().gap_2().min_w_0();
        let mut variables = draft.document().variables().iter();
        let over_rows = variables.any(|v| &v.id == items && v.ty == Scalar::DataTable);
        let labels = if over_rows {
            [TABLE, ROW_NUMBER]
        } else {
            [LIST, ITEM_NAME]
        };
        for (row, (label, variable)) in labels.into_iter().zip([items, item]).enumerate() {
            let label = locale.label(label);
            let value = draft
                .variable_name(variable)
                .unwrap_or(variable.as_str())
                .to_owned();
            let focus = self.loop_focus[row].clone();
            let edit = {
                let (id, pin, focus) = (id.clone(), pin.clone(), focus.clone());
                move |s: &mut Self, w: &mut Window, c: &mut Context<Self>| {
                    let mode = if row == 0 {
                        Mode::List(id.clone())
                    } else {
                        Mode::Name(id.clone())
                    };
                    s.edit_loop(mode, &pin, &focus, w, c);
                }
            };
            let key_edit = edit.clone();
            // The press that saved the other field has moved the revision, so the
            // painted pin is spent. The form checks the selected loop again.
            let follow = {
                let (id, focus) = (id.clone(), focus.clone());
                move |s: &mut Self, w: &mut Window, c: &mut Context<Self>| {
                    if let Some(pin) = DraftPin::current(s) {
                        let mode = [Mode::List, Mode::Name][row](id.clone());
                        s.edit_loop(mode, &pin, &focus, w, c);
                    }
                }
            };
            fields = fields.child(div().font_weight(FontWeight::MEDIUM).child(label));
            // The form knows lists only. It must not turn rows into a list.
            if row == 0 && over_rows {
                let open = {
                    let (id, pin, focus) = (id.clone(), pin.clone(), focus.clone());
                    move |s: &mut Self, w: &mut Window, c: &mut Context<Self>| {
                        if !s.reopen_row_loop_form(&pin, &id, focus.clone(), w, c) {
                            s.set_notice(tabular_authoring::saved::DEFINE, true);
                            c.notify();
                        }
                    }
                };
                let key_open = open.clone();
                let control = file_form::field_anatomy::named_property_control(theme, "loop-table")
                    .debug_selector(|| "loop-table".into())
                    .track_focus(&focus)
                    .key_context("ActivateChoice")
                    .aria_label(format!("{label} · {value}"))
                    .min_h(px(34.))
                    .min_w_0()
                    .px_2()
                    .child(div().flex_1().min_w_0().truncate().child(value))
                    .child(file_form::field_anatomy::value_mark(true, theme))
                    .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| key_open(s, w, c)))
                    .on_click(cx.listener(move |s, _, w, c| open(s, w, c)));
                fields = fields.child(control);
                continue;
            }
            if let Some(editor) = self.loop_inline_editor(row, label, theme, cx) {
                fields = fields.child(editor);
                continue;
            }
            let control =
                file_form::field_anatomy::named_property_control(theme, ("loop-property", row))
                    .debug_selector(move || ["loop-items", "loop-item-name"][row].into())
                    .track_focus(&focus)
                    .key_context("ActivateChoice")
                    .aria_label(format!("{label} · {value}"))
                    .min_h(px(34.))
                    .min_w_0()
                    .px_2()
                    .child(div().flex_1().min_w_0().truncate().child(value))
                    .child(file_form::field_anatomy::value_mark(row == 0, theme))
                    .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| key_edit(s, w, c)))
                    .on_click(cx.listener(move |s, _, w, c| edit(s, w, c)));
            fields = fields.child(self.follow_inline_press(control, follow, cx));
        }
        fields.into_any_element()
    }
}
