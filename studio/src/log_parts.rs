//! A staged text editor keeps identifiers separate from typed words. Each chip
//! separates two literal slots, including empty slots between adjacent chips.
use super::*;
use lensweft_editor::{Binding, CatalogAction, MessagePart as Part, Scalar};
use std::{borrow::Cow, cell::RefCell};

pub(super) struct Editor {
    session: Rc<()>,
    port: Option<Id>,
    visit: Rc<RefCell<Rc<()>>>,
    words: Vec<String>,
    chips: Vec<Part>,
    active: usize,
    choices: Rc<[(Part, String)]>,
    open: bool,
    controls: Vec<FocusHandle>,
    suggestion: Option<usize>,
    suggestion_focus: Option<FocusHandle>,
    picker: Option<ChoicePicker>,
    reveal: Option<Rc<RefCell<Option<FocusHandle>>>>,
    _watch: gpui::Subscription,
}

struct ChoicePicker {
    controls: Vec<FocusHandle>,
    scroll: ScrollHandle,
}

impl ChoicePicker {
    fn new(count: usize, cx: &mut Context<Studio>) -> Self {
        Self {
            controls: (0..count)
                .map(|_| cx.focus_handle().tab_stop(true))
                .collect(),
            scroll: ScrollHandle::new(),
        }
    }
}

pub(super) fn saved(draft: &Draft) -> Option<&[Part]> {
    let Node::Action {
        action: Action::Catalog(action),
        ..
    } = draft.selected_node()?
    else {
        return None;
    };
    action.message_parts()
}

pub(super) fn editing_parts(draft: &Draft) -> Option<Cow<'_, [Part]>> {
    if let Some(parts) = saved(draft) {
        return Some(Cow::Borrowed(parts));
    }
    let Node::Action { action, .. } = draft.selected_node()? else {
        return None;
    };
    if (action.id(), action.version()) != (LOG.id, LOG.version) {
        return None;
    }
    let Action::Catalog(action) = action else {
        return None;
    };
    let lensweft_editor::Input::Variable(id) = action.bindings().inputs.get("message")? else {
        return None;
    };
    Some(Cow::Owned(vec![Part::Text(id.clone())]))
}

/// The message of the chosen step, however the file holds it.
fn all_parts(draft: &Draft) -> Option<Vec<Part>> {
    if let Some(parts) = editing_parts(draft) {
        return Some(parts.into_owned());
    }
    let Node::Action {
        action: Action::Catalog(action),
        ..
    } = draft.selected_node()?
    else {
        return None;
    };
    match action.bindings().inputs.get("message")? {
        lensweft_editor::Input::Text(words) => Some(vec![Part::Literal(words.clone())]),
        _ => None,
    }
}

fn name(draft: &Draft, part: &Part, locale: Locale) -> String {
    let Some((id, ty)) = part.reference() else {
        return String::new();
    };
    let vars = draft.document().variables();
    let Some(var) = vars.iter().find(|v| &v.id == id && v.ty == ty) else {
        return locale
            .label(Msg::Source("Missing source", "Thiếu nguồn"))
            .into();
    };
    source_label(
        var,
        vars.iter().any(|v| v.id != *id && v.name == var.name),
        locale,
    )
}

pub(super) fn source_label(
    var: &lensweft_editor::Variable,
    duplicate: bool,
    locale: Locale,
) -> String {
    let mut label = var.name.clone();
    if duplicate {
        label.push_str(&format!(" ({})", var.id.as_str()));
    }
    if var.ty == Scalar::DataTable {
        label.push_str(locale.label(Msg::Source(" › Row count", " › Số dòng")))
    }
    label
}

pub(super) fn summary(draft: &Draft, parts: &[Part], locale: Locale) -> String {
    parts
        .iter()
        .map(|p| match p {
            Part::Literal(s) => s.clone(),
            _ => format!("[{}]", name(draft, p, locale)),
        })
        .collect()
}

pub(super) fn normalized(parts: &[Part]) -> Vec<Part> {
    let mut result = Vec::new();
    for part in parts {
        match (result.last_mut(), part) {
            (_, Part::Literal(s)) if s.is_empty() => {}
            (Some(Part::Literal(prev)), Part::Literal(s)) => prev.push_str(s),
            _ => result.push(part.clone()),
        }
    }
    result
}

fn preview_value(
    part: &Part,
    report: Option<&lensweft_runtime::runtime_v1::RunReport>,
    raw: Option<&str>,
) -> Option<String> {
    use lensweft_runtime::runtime_v1::Value;
    if let Part::Literal(text) = part {
        return Some(text.clone());
    }
    let (id, ty) = part.reference()?;
    let output = report.and_then(|r| r.outputs.iter().find(|(key, _)| key == id).map(|(_, v)| v));
    let answer = raw.and_then(|s| in_memory_run::answered(ty, s).ok());
    match (part, output.or(answer.as_ref())) {
        (Part::RowCount(_), Some(Value::Table(t))) => Some(t.rows().len().to_string()),
        (Part::RowCount(_), _) => results::current_table(report?, id).map(|t| t.rows.to_string()),
        (Part::Text(_), Some(Value::Text(s))) => Some(s.clone()),
        (Part::Boolean(_), Some(Value::Boolean(v))) => Some(v.to_string()),
        (Part::Integer(_), Some(Value::Integer(v))) => Some(v.to_string()),
        (Part::Date(_), Some(Value::Date(v))) => Some(v.to_string()),
        _ => None,
    }
}

impl Editor {
    /// The words between the chips. The chips are in the field.
    pub(super) fn words(&self) -> &[String] {
        &self.words
    }

    pub(super) fn new(
        draft: &Draft,
        session: Rc<()>,
        input: &Entity<TextInput>,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let sources = draft
            .selected
            .as_ref()
            .and_then(|id| draft.editor().log_sources(id).ok())
            .unwrap_or_default();
        Self::from_parts(
            &editing_parts(draft).unwrap_or_default(),
            choices(draft, sources, locale),
            session,
            None,
            input,
            cx,
        )
    }

    pub(super) fn from_parts(
        parts: &[Part],
        choices: Rc<[(Part, String)]>,
        session: Rc<()>,
        port: Option<Id>,
        input: &Entity<TextInput>,
        cx: &mut Context<Studio>,
    ) -> Self {
        let mut words = vec![String::new()];
        let mut chips = vec![];
        for part in parts {
            if let Part::Literal(s) = part {
                words[chips.len()].push_str(s)
            } else {
                chips.push(part.clone());
                words.push(String::new())
            }
        }
        let visit = Rc::new(RefCell::new(Rc::new(())));
        let observed_visit = visit.clone();
        let observed_port = port.clone();
        let call = port.is_some();
        let slot_count = if call {
            chips.len()
        } else {
            lensweft_editor::MAX_MESSAGE_PARTS
        };
        let suggestion = call
            .then(|| Self::suggestion_index(&choices, &chips))
            .flatten();
        let focus = input.focus_handle(cx);
        let reveal = (!call).then(|| Rc::new(RefCell::new(Some(focus.clone()))));
        let observed_reveal = reveal.clone();
        let field = input.downgrade();
        Self {
            visit,
            active: chips.len(),
            words,
            chips,
            controls: (0..2 + 2 * slot_count)
                .map(|_| cx.focus_handle().tab_stop(true))
                .collect(),
            suggestion,
            suggestion_focus: (call && !choices.is_empty())
                .then(|| cx.focus_handle().tab_stop(true)),
            picker: (!call).then(|| ChoicePicker::new(choices.len(), cx)),
            choices,
            session,
            port,
            reveal,
            open: false,
            _watch: TextInput::observe_query_changes(input, cx, move |studio, cx| {
                observed_visit.replace(Rc::new(()));
                if let Some(reveal) = &observed_reveal {
                    reveal.replace(Some(focus.clone()));
                }
                if let (Some(port), Some(input)) = (&observed_port, field.upgrade()) {
                    studio.sync_call_text_picker(port, &input, cx);
                }
                cx.notify();
            }),
        }
    }

    pub(super) fn retire_query(&mut self, input: &Entity<TextInput>, cx: &mut App) {
        self.visit.replace(Rc::new(()));
        self.open = false;
        if self.port.is_some() {
            self.picker = None;
        }
        input.update(cx, |field, _| field.dismiss_query());
    }

    pub(super) fn has_query(&self, field: &TextInput) -> bool {
        self.open || field.typed_query().is_some()
    }

    pub(super) fn set_call_picker(&mut self, active: bool, cx: &mut Context<Studio>) {
        if active {
            self.picker
                .get_or_insert_with(|| ChoicePicker::new(self.choices.len(), cx));
        } else {
            self.picker = None;
        }
    }

    #[cfg(test)]
    pub(super) fn shares_choices(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.choices, &other.choices)
    }

    #[cfg(test)]
    pub(super) fn control_counts(&self) -> (usize, usize) {
        (
            self.controls.len() + usize::from(self.suggestion_focus.is_some()),
            self.picker
                .as_ref()
                .map_or(0, |picker| picker.controls.len()),
        )
    }

    pub(super) fn parts(&self, value: &str) -> Vec<Part> {
        let mut out = Vec::new();
        for (at, word) in self.words.iter().enumerate() {
            let word = if at == self.active { value } else { word };
            if !word.is_empty() {
                out.push(Part::Literal(word.to_owned()))
            }
            if let Some(chip) = self.chips.get(at) {
                out.push(chip.clone())
            }
        }
        out
    }

    pub(super) fn apply(
        &self,
        draft: &mut Draft,
        session: &Rc<()>,
        target: &BindingTarget,
        value: &str,
        locale: Locale,
    ) -> Result<bool, &'static str> {
        if !Rc::ptr_eq(&self.session, session) || draft.binding_target().as_ref() != Some(target) {
            return Err(locale.label(Msg::Source("Reopen this step.", "Hãy mở lại bước này.")));
        }
        if self.chips.is_empty() {
            return draft.set_message(target, value);
        }
        let parts = self.parts(value);
        if editing_parts(draft).is_some_and(|original| normalized(&original) == parts) {
            return Ok(false);
        }
        let action = structured_action(parts, locale)?;
        draft.set_binding(target, Binding::Catalog(action))
    }
}

fn choices(draft: &Draft, sources: Vec<&Id>, locale: Locale) -> Rc<[(Part, String)]> {
    sources
        .into_iter()
        .filter_map(|id| {
            let variable = draft.document().variables().iter().find(|v| &v.id == id)?;
            let part = source_part(variable)?;
            let label = name(draft, &part, locale);
            Some((part, label))
        })
        .collect()
}

fn structured_action(parts: Vec<Part>, locale: Locale) -> Result<Box<CatalogAction>, &'static str> {
    CatalogAction::log_parts(parts).map_err(|_| {
        locale.label(Msg::Source(
            "Shorten the message or remove some values.",
            "Hãy rút ngắn thông báo hoặc bỏ bớt giá trị.",
        ))
    })
}

/// The form of a new Log message step, or of a saved one.
pub(super) struct Insert {
    /// The saved step that the form changes.
    changes: Option<BindingTarget>,
    pub(super) input: Entity<TextInput>,
    pub(super) editor: Editor,
    pub(super) scroll: ScrollHandle,
}

impl Insert {
    pub(super) fn new(
        draft: &Draft,
        target: &Target,
        session: Rc<()>,
        (theme, locale): (Theme, Locale),
        cx: &mut Context<Studio>,
    ) -> Self {
        let input = cx.new(|cx| {
            let mut editor = TextInput::new(
                theme,
                locale.label(Msg::EnterMessage),
                locale.label(Msg::MessageRequired),
                cx,
            )
            .with_log_query();
            editor.stage_ink(crate::input::StageInk::Main);
            editor
        });
        let sources = draft
            .editor()
            .log_insert_sources(&target.slot)
            .unwrap_or_default();
        let editor = Editor::from_parts(
            &[],
            choices(draft, sources, locale),
            session,
            None,
            &input,
            cx,
        );
        Self {
            changes: None,
            input,
            editor,
            scroll: ScrollHandle::new(),
        }
    }

    /// The same form with the message of the chosen step. Nothing comes back
    /// when it would not hold all of the message.
    pub(super) fn of_step(
        draft: &Draft,
        session: Rc<()>,
        (theme, locale): (Theme, Locale),
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        let (changes, parts) = match draft.message_target() {
            Some((target, words)) => (target, vec![Part::Literal(words.to_owned())]),
            None => (draft.binding_target()?, all_parts(draft)?),
        };
        let parts = normalized(&parts);
        let tail = match parts.last() {
            Some(Part::Literal(words)) => words.clone(),
            _ => String::new(),
        };
        let input = cx.new(|cx| {
            let mut editor = TextInput::new(
                theme,
                locale.label(Msg::EnterMessage),
                locale.label(Msg::MessageRequired),
                cx,
            )
            .with_value(&tail)
            .with_log_query();
            editor.stage_ink(crate::input::StageInk::Main);
            editor
        });
        let sources = { draft.selected.as_ref() }
            .and_then(|id| draft.editor().log_sources(id).ok())
            .unwrap_or_default();
        let choices = choices(draft, sources, locale);
        let editor = Editor::from_parts(&parts, choices, session, None, &input, cx);
        let whole = editor.parts(input.read(cx).value()) == parts;
        whole.then(|| Self {
            changes: Some(changes),
            input,
            editor,
            scroll: ScrollHandle::new(),
        })
    }

    pub(super) fn changes_step(&self) -> bool {
        self.changes.is_some()
    }

    /// What the message is now, to tell whether somebody changed it.
    pub(super) fn answer(&self, cx: &App) -> String {
        format!("{:?}", self.editor.parts(self.input.read(cx).value()))
    }

    pub(super) fn apply(
        &self,
        entry: &Entry,
        draft: &mut Draft,
        target: &Target,
        session: &Rc<()>,
        locale: Locale,
        cx: &App,
    ) -> Result<(), &'static str> {
        if !Rc::ptr_eq(&self.editor.session, session) {
            return Err(locale.label(Msg::Source("Reopen this step.", "Hãy mở lại bước này.")));
        }
        let value = self.input.read(cx).value();
        if let Some(step) = &self.changes {
            let changed = self.editor.apply(draft, session, step, value, locale);
            return changed.map(|_| ());
        }
        if self.editor.chips.is_empty() {
            return draft.insert(target, entry, value);
        }
        let action = structured_action(self.editor.parts(value), locale)?;
        draft.insert_action(target, Action::Catalog(action))
    }
}

pub(super) fn source_part(variable: &lensweft_editor::Variable) -> Option<Part> {
    let id = variable.id.clone();
    Some(match variable.ty {
        Scalar::Text => Part::Text(id),
        Scalar::Boolean => Part::Boolean(id),
        Scalar::Date => Part::Date(id),
        Scalar::Integer => Part::Integer(id),
        Scalar::DataTable => Part::RowCount(id),
        _ => return None,
    })
}

#[derive(Clone, Copy)]
pub(super) enum Change {
    Pick(usize),
    Remove(usize),
    Focus(usize),
    Toggle,
    Dismiss,
}

impl Editor {
    pub(super) fn visit(&self) -> Rc<()> {
        self.visit.borrow().clone()
    }

    fn control(&self, change: Change) -> &FocusHandle {
        match change {
            Change::Toggle | Change::Dismiss => &self.controls[0],
            Change::Focus(i) => &self.controls[1 + 2 * i],
            Change::Remove(i) => &self.controls[2 + 2 * i],
            Change::Pick(i) => self.picker.as_ref().map_or_else(
                || {
                    self.suggestion_focus
                        .as_ref()
                        .expect("Call suggestion focus")
                },
                |picker| &picker.controls[i],
            ),
        }
    }

    fn visible_choices<'a>(
        &'a self,
        query: &'a Option<String>,
    ) -> impl Iterator<Item = (usize, &'a String)> {
        self.choices
            .iter()
            .enumerate()
            .filter_map(|(at, (_, label))| {
                query
                    .as_ref()
                    .is_none_or(|q| label.to_lowercase().contains(q))
                    .then_some((at, label))
            })
    }

    fn suggestion_index(choices: &[(Part, String)], chips: &[Part]) -> Option<usize> {
        // Choice IDs are unique. Only a tail of at most chips.len() + 1
        // candidates can be visited before the first unused choice.
        choices.iter().rposition(|(part, _)| !chips.contains(part))
    }

    fn suggestion(&self) -> Option<(usize, &String)> {
        self.suggestion.map(|at| (at, &self.choices[at].1))
    }

    pub(super) fn field_order(&self, input: &Entity<TextInput>, cx: &App) -> Vec<FocusHandle> {
        let mut order = Vec::new();
        for at in 0..self.words.len() {
            if at == self.active {
                order.push(input.focus_handle(cx));
            } else {
                order.push(self.control(Change::Focus(at)).clone());
            }
            if at < self.chips.len() {
                order.push(self.control(Change::Remove(at)).clone());
            }
        }
        let filter = input.read(cx).typed_query().map(|(_, q)| q.to_lowercase());
        if !self.choices.is_empty()
            || (self.port.is_some() && (!self.chips.is_empty() || filter.is_some()))
        {
            order.push(self.control(Change::Toggle).clone());
        }
        if self.picker.is_some() && (self.open || filter.is_some()) {
            order.extend(
                self.visible_choices(&filter)
                    .map(|(at, _)| self.control(Change::Pick(at)).clone()),
            );
        } else if let Some((at, _)) = self.suggestion() {
            order.push(self.control(Change::Pick(at)).clone());
        }
        order
    }

    pub(super) fn reveal_focus(&self, input: &Entity<TextInput>, window: &Window, cx: &App) {
        if let Some(reveal) = &self.reveal {
            reveal.replace(window.focused(cx));
        }
        let filter = input.read(cx).typed_query().map(|(_, q)| q.to_lowercase());
        if let Some(picker) = &self.picker
            && (self.open || filter.is_some())
            && let Some(index) = self
                .visible_choices(&filter)
                .position(|(at, _)| self.control(Change::Pick(at)).is_focused(window))
        {
            picker.scroll.scroll_to_item(index);
        }
    }

    fn request_reveal(&self, focus: &FocusHandle) {
        if let Some(reveal) = &self.reveal {
            reveal.replace(Some(focus.clone()));
        }
    }

    pub(super) fn scroll_reveal(
        &self,
        focus: &FocusHandle,
        input: &Entity<TextInput>,
        cx: &Context<Studio>,
    ) -> Option<AnyElement> {
        let requested = self.reveal.as_ref()?.clone();
        if requested.borrow().as_ref() != Some(focus) {
            return None;
        }
        let focus = focus.clone();
        let input = input.clone();
        let studio = cx.entity().downgrade();
        Some(
            gpui::canvas(
                move |target, window, _| {
                    if requested.borrow().as_ref() != Some(&focus) || !focus.is_focused(window) {
                        return;
                    }
                    requested.take();
                    // The absolute anchor can be inset by the control border.
                    // Leave room for that border and the focus outline.
                    let target = target.dilate(px(4.));
                    window.on_next_frame(move |window, cx| {
                        let _ = studio.update(cx, |this, _| {
                            if !focus.is_focused(window) || !focus.is_rendered(window) {
                                return;
                            }
                            if this
                                .property
                                .as_ref()
                                .is_some_and(|edit| edit.input == input)
                            {
                                this.scroll_properties_to(target, window);
                            } else if let Some(picker) = &this.picker
                                && let Phase::Configure(_, form) = &picker.phase
                                && form.input == input
                            {
                                Studio::scroll_to_control(&form.scroll, target, window);
                            }
                        });
                    });
                },
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0()
            .into_any_element(),
        )
    }

    // Some(None) consumes Enter when the query has no matching choice.
    pub(super) fn key_change(&self, accept: bool, field: &TextInput) -> Option<Option<Change>> {
        let filter = field.typed_query().map(|(_, s)| s.to_lowercase());
        if self.picker.is_none() || field.is_composing() || (!self.open && filter.is_none()) {
            return None;
        }
        Some(if accept {
            self.visible_choices(&filter)
                .next()
                .map(|(at, _)| Change::Pick(at))
        } else {
            Some(Change::Dismiss)
        })
    }

    pub(super) fn change(
        &mut self,
        change: Change,
        input: &Entity<TextInput>,
        visit: &Rc<()>,
        w: &mut Window,
        c: &mut Context<Studio>,
    ) -> Option<Result<(), Msg>> {
        let field = input.read(c);
        if !Rc::ptr_eq(visit, &self.visit()) || field.is_composing() {
            return None;
        }
        self.visit.replace(Rc::new(()));
        self.words[self.active] = field.value().to_owned();
        let mut position = None;
        let focus = input.focus_handle(c);
        match change {
            Change::Toggle | Change::Dismiss => {
                self.open =
                    matches!(change, Change::Toggle) && !self.open && field.typed_query().is_none();
                input.update(c, |f, _| f.dismiss_query());
                self.request_reveal(&focus);
                w.focus(&focus, c);
                return Some(Ok(()));
            }
            Change::Pick(at) => {
                let (part, _) = self.choices.get(at)?;
                if self.chips.len() >= lensweft_editor::MAX_MESSAGE_PARTS {
                    return Some(Err(Msg::Source(
                        "Remove a value before inserting another.",
                        "Hãy bỏ một giá trị trước khi chèn thêm.",
                    )));
                }
                let range = field.insertion_range();
                let caret = range.end;
                let start = field.typed_query().map_or(range.start, |(start, _)| start);
                position = Some(0);
                let tail = self.words[self.active].split_off(caret);
                self.words[self.active].truncate(start);
                self.chips.insert(self.active, part.clone());
                self.active += 1;
                self.words.insert(self.active, tail);
            }
            Change::Remove(at) if at < self.chips.len() => {
                self.chips.remove(at);
                let rest = self.words.remove(at + 1);
                position = Some(self.words[at].len());
                self.words[at].push_str(&rest);
                self.active = at;
            }
            Change::Focus(at) if at < self.words.len() => self.active = at,
            _ => return None,
        }
        self.open = false;
        if self.port.is_some() && !matches!(change, Change::Focus(_)) {
            self.suggestion = Self::suggestion_index(&self.choices, &self.chips);
        }
        if self.port.is_some() {
            let count = 2 + 2 * self.chips.len();
            self.controls.truncate(count);
            self.controls
                .resize_with(count, || c.focus_handle().tab_stop(true));
        }
        self.request_reveal(&focus);
        input.update(c, |field, c| {
            let word = &self.words[self.active];
            field.set_inline_slot(!self.chips.is_empty());
            field.restore_slot(word, position.unwrap_or(word.len()), w, c)
        });
        w.focus(&focus, c);
        Some(Ok(()))
    }
}

impl Studio {
    pub(super) fn log_picker_key(
        &mut self,
        accept: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (log, input, cancel) = if let Some(edit) = &self.property {
            let Some(log) = &edit.log else { return false };
            (log, &edit.input, &edit.cancel)
        } else if let Some(picker) = &self.picker
            && let Phase::Configure(_, form) = &picker.phase
        {
            (&form.editor, &form.input, &picker.cancel)
        } else {
            return false;
        };
        if cancel.is_focused(w) || (accept && !input.focus_handle(cx).is_focused(w)) {
            return false;
        }
        let Some(change) = log.key_change(accept, input.read(cx)) else {
            return false;
        };
        if let Some(change) = change {
            let input = input.clone();
            let visit = log.visit();
            self.change_text_parts(change, &input, &visit, w, cx);
        }
        true
    }

    fn change_text_parts(
        &mut self,
        change: Change,
        input: &Entity<TextInput>,
        visit: &Rc<()>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_busy {
            return;
        }
        if let Some(edit) = self.property.as_mut().filter(|edit| edit.input == *input)
            && let Some(log) = edit.log.as_mut()
        {
            if let Some(result) = log.change(change, input, visit, w, cx) {
                edit.error = result.err().map(|msg| self.locale.label(msg));
                cx.notify();
            }
        } else if let Some(picker) = &mut self.picker
            && let Phase::Configure(_, form) = &mut picker.phase
            && form.input == *input
        {
            if let Some(result) = form.editor.change(change, input, visit, w, cx) {
                picker.error = result.err().map(|msg| self.locale.label(msg));
                cx.notify();
            }
        } else {
            self.change_call_text(change, input, visit, w, cx);
        }
    }

    pub(super) fn log_insert_controls(
        &self,
        form: &Insert,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        self.text_parts_controls(
            &form.editor,
            &form.input,
            |part| {
                form.editor
                    .choices
                    .iter()
                    .find(|(choice, _)| choice == part)
                    .map(|(_, label)| label.clone())
                    .unwrap_or_default()
            },
            theme,
            cx,
        )
    }

    pub(super) fn log_controls(
        &self,
        edit: &MessageEdit,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let log = edit.log.as_ref()?;
        let panel = self.text_parts_controls(
            log,
            &edit.input,
            |part| name(draft, part, self.locale),
            theme,
            cx,
        );
        Some(self.log_preview(panel, log, edit.input.read(cx), draft, theme))
    }

    pub(super) fn text_parts_controls(
        &self,
        log: &Editor,
        input: &Entity<TextInput>,
        label_part: impl Fn(&Part) -> String,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let field = input.read(cx);
        let say = |en, vi| self.locale.label(Msg::Source(en, vi));
        let selector = |key: &str, at: usize| {
            log.port.as_ref().map_or_else(
                || format!("log-{key}-{at}"),
                |port| format!("call-text-{}-{key}-{at}", port.as_str()),
            )
        };
        let control = |key: &'static str, at: usize, change: Change| {
            let focus = log.control(change);
            let reveal = log.scroll_reveal(focus, input, cx);
            let input = input.clone();
            let keyboard = input.clone();
            let visit = log.visit();
            let key_visit = visit.clone();
            let selector = selector(key, at);
            button(theme, selector.clone())
                .track_focus(focus)
                .when_some(reveal, |button, reveal| button.relative().child(reveal))
                .key_context("ActivateChoice")
                .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| {
                    this.change_text_parts(change, &keyboard, &key_visit, w, c)
                }))
                .debug_selector(move || selector.clone())
                .px_2()
                .on_click(cx.listener(move |this, _, w, c| {
                    this.change_text_parts(change, &input, &visit, w, c)
                }))
        };
        let filter = field.typed_query().map(|(_, q)| q.to_lowercase());
        let active_log_picker = log.port.is_none() && (log.open || filter.is_some());
        let picker = active_log_picker.then(|| {
            let scroll = &log.picker.as_ref().expect("Log data picker").scroll;
            let mut list = div()
                .id("log-data-list")
                .debug_selector(|| "log-data-list".into())
                .max_w(px(248.))
                .max_h(px(3. * metrics::BUTTON + 10.))
                .overflow_y_scroll()
                .track_scroll(scroll)
                .flex()
                .flex_col()
                .p_1()
                .bg(rgb(theme.canvas))
                .border_1()
                .border_color(rgb(theme.control_outline))
                .rounded(px(metrics::CONTROL_RADIUS));
            let mut found = false;
            for (at, label) in log.visible_choices(&filter) {
                found = true;
                list = list.child(
                    control("choice", at, Change::Pick(at))
                        .flex_none()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .child(label.clone()),
                );
            }
            if !found {
                let label = if log.choices.is_empty() {
                    say("No data available here", "Không có dữ liệu tại đây")
                } else {
                    say("No matching data", "Không có dữ liệu phù hợp")
                };
                list = list.child(
                    div()
                        .id("log-data-empty")
                        .debug_selector(|| "log-data-empty".into())
                        .role(Role::Alert)
                        .aria_label(label)
                        .p_2()
                        .child(label),
                );
            }
            list
        });
        let field_view = if log.port.is_none() {
            // Reserve a row below the active slot so choices cannot cover
            // the form heading, chips or footer.
            div()
                .relative()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .debug_selector(|| "log-text-slot".into())
                        .relative()
                        .when(!log.choices.is_empty(), |d| {
                            d.pr(px(39.))
                                .rounded(px(metrics::CONTROL_RADIUS))
                                .bg(rgb(theme.panel))
                                .child(div().absolute().right(px(9.)).top(px(5.)).child(
                                    Studio::data_button(
                                        control("insert", 0, Change::Toggle),
                                        theme,
                                        self.locale,
                                    ),
                                ))
                        })
                        .child(input.clone()),
                )
                .children(picker)
                .children(log.scroll_reveal(&input.focus_handle(cx), input, cx))
                .into_any_element()
        } else {
            input.clone().into_any_element()
        };
        let mut panel = div().flex().flex_col().gap_1();
        if !log.chips.is_empty() {
            let slot_input = input.clone();
            let visit = log.visit();
            let active = log.active;
            let mut line = div()
                .id("mixed-log-field")
                .debug_selector(|| "mixed-log-field".into())
                .flex()
                .flex_wrap()
                .gap_1()
                .items_center()
                .p_1()
                .bg(rgb(theme.workspace))
                .rounded(px(metrics::CONTROL_RADIUS))
                .border_1()
                .border_color(rgb(theme.control_outline))
                .capture_action(cx.listener(move |this, _: &crate::input::Backspace, w, c| {
                    if active > 0
                        && slot_input.focus_handle(c).is_focused(w)
                        && !slot_input.read(c).is_composing()
                        && slot_input.read(c).insertion_range() == (0..0)
                    {
                        c.stop_propagation();
                        this.change_text_parts(
                            Change::Remove(active - 1),
                            &slot_input,
                            &visit,
                            w,
                            c,
                        );
                    }
                }));
            let mut field_view = Some(field_view);
            for (at, word) in log.words.iter().enumerate() {
                if at == log.active {
                    line = line.child(
                        div()
                            .when(active_log_picker, |slot| slot.w_full().flex_none())
                            .when(!active_log_picker, |slot| {
                                slot.min_w(px(if field.value().is_empty() { 14. } else { 98. }))
                                    .flex_1()
                            })
                            .child(field_view.take().expect("one active text slot")),
                    );
                } else {
                    let label = if word.is_empty() { "…" } else { word };
                    line = line.child(
                        control("word", at, Change::Focus(at))
                            .aria_label(word.clone())
                            .min_w_0()
                            .max_w_full()
                            .h_auto()
                            .min_h(px(metrics::BUTTON))
                            .child(
                                div()
                                    .debug_selector(move || format!("log-word-label-{at}"))
                                    .flex_1()
                                    .min_w_0()
                                    .whitespace_normal()
                                    .line_height(px(metrics::BODY_LINE))
                                    // Trailing newlines can survive text clamping.
                                    .max_h(px(3. * metrics::BODY_LINE))
                                    .overflow_hidden()
                                    .line_clamp(3)
                                    .text_ellipsis()
                                    .child(label.to_owned()),
                            ),
                    );
                }
                if let Some(part) = log.chips.get(at) {
                    let label = label_part(part);
                    let remove = format!("{} {label}", say("Remove", "Xóa"));
                    let label_id = selector("chip-label", at);
                    let remove_id = selector("chip-remove", at);
                    line = line.child(
                        control("chip", at, Change::Remove(at))
                            .min_w_0()
                            .max_w_full()
                            .gap_1()
                            .bg(rgb(theme.selection))
                            .aria_label(remove.clone())
                            .tooltip(super::commands::tip(theme, &remove))
                            .child(
                                div()
                                    .debug_selector(move || label_id.clone())
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(label),
                            )
                            .child(
                                div()
                                    .debug_selector(move || remove_id.clone())
                                    .flex_none()
                                    .child("×"),
                            ),
                    );
                }
            }
            panel = panel.child(line);
        } else {
            panel = panel.child(field_view);
        }
        if log.port.is_none() {
            return panel;
        }
        // Preserve the literal editor’s Tab → Cancel → Apply order without data.
        if log.choices.is_empty() && log.chips.is_empty() && filter.is_none() {
            return panel;
        }
        let mut tools = div().flex().flex_wrap().gap_1().child(Studio::data_button(
            control("insert", 0, Change::Toggle),
            theme,
            self.locale,
        ));
        if let Some(picker) = &log.picker
            && (log.open || filter.is_some())
        {
            let mut list = div()
                .id("text-part-choices")
                .max_h(px(168.))
                .overflow_y_scroll()
                .track_scroll(&picker.scroll)
                .flex()
                .flex_col();
            let mut found = false;
            for (at, label) in log.visible_choices(&filter) {
                found = true;
                list = list.child(
                    control("choice", at, Change::Pick(at))
                        .flex_none()
                        .child(label.clone()),
                );
            }
            if !found {
                list = list.child(say("No matching data", "Không có dữ liệu phù hợp"))
            }
            panel = panel.child(tools).child(list);
        } else {
            if let Some((at, label)) = log.suggestion() {
                tools = tools.child(
                    control("suggestion", at, Change::Pick(at))
                        .bg(rgb(theme.selection))
                        .child(label.clone()),
                );
            }
            panel = panel.child(tools).child(
                div()
                    .text_color(rgb(theme.muted))
                    .child(say("Type { to find data", "Gõ { để tìm dữ liệu")),
            );
        }
        panel
    }

    fn log_preview(
        &self,
        mut panel: Div,
        log: &Editor,
        field: &TextInput,
        draft: &Draft,
        theme: Theme,
    ) -> Div {
        let say = |en, vi| self.locale.label(Msg::Source(en, vi));
        // A query is still being composed. Keep that temporary text out of
        // the preview and give its choices room above Cancel and Apply.
        if !log.chips.is_empty() && !log.has_query(field) {
            let stamp = if self.last_run_is_old() {
                say("Last run · Out of date", "Lần chạy trước · Đã cũ")
            } else if self.last_run().is_none() {
                say("No run yet", "Chưa chạy")
            } else {
                say("Last run", "Lần chạy trước")
            };
            let mut preview = String::new();
            let run = self.last_run();
            let report = run.as_ref().map(|(r, _)| r.as_ref());
            for part in log.parts(field.value()) {
                let raw = part.reference().and_then(|(id, _)| self.last_answer(id));
                let text = preview_value(&part, report, raw)
                    .unwrap_or_else(|| format!("[{}]", name(draft, &part, self.locale)));
                if preview.len() + text.len() > lensweft_editor::SET_VARIABLE_TEXT_MAX_BYTES {
                    preview = say("Message too long", "Thông báo quá dài").to_owned();
                    break;
                }
                preview.push_str(&text);
            }
            panel = panel.child(
                div()
                    .bg(rgb(theme.canvas))
                    .p_2()
                    .child(format!("{} · {stamp}", say("Preview", "Xem trước")))
                    .child(div().child(preview)),
            );
        }
        panel
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn log_parts_preview_keeps_wire_types_and_normalizes_adjacent_literals() {
        let id = Id::new("test").unwrap();
        for (part, raw, want) in [
            (Part::Boolean(id.clone()), "false", "false"),
            (Part::Integer(id.clone()), "000", "0"),
            (Part::Date(id.clone()), "2026-12-27", "2026-12-27"),
            (Part::Text(id.clone()), "  ", "  "),
            (Part::Text(id.clone()), "", ""),
        ] {
            assert_eq!(preview_value(&part, None, Some(raw)).as_deref(), Some(want));
        }
        let count = Part::RowCount(id);
        assert_eq!(preview_value(&count, None, None), None);
        assert_eq!(
            normalized(&[
                Part::Literal("A".into()),
                Part::Literal("B".into()),
                count.clone(),
                Part::Literal(String::new())
            ]),
            vec![Part::Literal("AB".into()), count]
        );
    }
}

#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "log_parts_test.rs"]
mod mounted_tests;
