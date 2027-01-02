// SPDX-License-Identifier: Apache-2.0
// Adapted from Zed Industries' GPUI 0.3.0 examples/input.rs
// (531fd5df2f7fb9c6f8406f885c5254dfa5755ba9).
// Changes: Studio literal and single-line input, Windows bindings and a scrolling caret.
use std::{borrow::Cow, ops::Range, rc::Rc};

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, GlobalElementId, KeyBinding, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, Role, ShapedLine,
    SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill,
    point, prelude::*, px, relative, rgb, size,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::style::{Theme, metrics};

actions!(
    text_input,
    [
        UndoStageEdit,
        NewLine,
        AcceptTextPart,
        PreviousLine,
        NextLine,
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        DocumentStart,
        DocumentEnd,
        Paste,
        Cut,
        Copy,
    ]
);

// Both committed insertion and marked/composing insertion use the same
// single-line policy. Only newly inserted controls are replaced; stored Text
// and multiline input remain exact. Unicode controls are one UTF-16 unit,
// so replacing each with one ASCII space preserves the platform selection.
fn inserted_text(text: &str, multiline: bool) -> Cow<'_, str> {
    if multiline || !text.chars().any(char::is_control) {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(
            text.chars()
                .map(|ch| if ch.is_control() { ' ' } else { ch })
                .collect(),
        )
    }
}

/// The marked ranges are derived from the current draft, never stored in it.
pub(crate) enum StageInk {
    Plain,
    WebAddress,
    PageName,
    Main,
    Trim,
    Pattern(gpui::WeakEntity<TextInput>),
    Filename,
    Integer(crate::catalog::Locale),
}

pub(crate) fn grouped(n: i64, locale: crate::catalog::Locale) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = if n < 0 {
        String::from("−")
    } else {
        String::new()
    };
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(match locale {
                crate::catalog::Locale::En => ',',
                crate::catalog::Locale::Vi => '.',
            });
        }
        out.push(c);
    }
    out
}

impl StageInk {
    fn spans(&self, text: &str, cx: &App) -> Vec<Range<usize>> {
        if text.len() > lensweft_runtime::portable_text::MAX_TEXT_BYTES {
            return vec![];
        }
        match self {
            Self::Trim => {
                let start = text.len() - text.trim_start().len();
                vec![0..start, start + text.trim().len()..text.len()]
            }
            Self::Pattern(other) => {
                let Some(other) = other.upgrade() else {
                    return vec![];
                };
                let part = other.read(cx);
                if part.is_composing() || part.value().is_empty() {
                    return vec![];
                }
                text.match_indices(part.value())
                    .map(|(i, m)| i..i + m.len())
                    .collect()
            }
            Self::Filename => text
                .char_indices()
                .filter(|(_, c)| c.is_control() || r#"<>:"/\|?*"#.contains(*c))
                .map(|(i, c)| i..i + c.len_utf8())
                .collect(),
            _ => vec![],
        }
    }
}

type EditGuard = Box<dyn FnMut(&str, Range<usize>, &str) -> Option<(String, usize)>>;

pub struct TextInput {
    theme: Theme,
    focus_handle: FocusHandle,
    content: SharedString,
    caret_epoch: Option<Rc<()>>,
    placeholder: SharedString,
    label: &'static str,
    accessible_name: Option<SharedString>,
    path_focus: Option<[gpui::Subscription; 2]>,
    /// A file: its name stands first while nobody types here.
    names_file: bool,
    accept_edit: Option<EditGuard>,
    refused_edit: bool,
    selected_range: Range<usize>,
    typed_brace: Option<Range<usize>>,
    log_query: bool,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    multiline: bool,
    logical_line_navigation: bool,
    // Up to three lines, as tall as the text. Other hosts always show three.
    fit_lines: bool,
    /// One line that grows with the text, up to four.
    grows: bool,
    inline_slot: bool,
    navigation_focus: bool,
    stage_number: Option<f32>,
    result_name: Option<crate::style::Family>,
    stage: Option<StageInk>,
    history: Vec<(SharedString, Range<usize>, bool)>,
    // The input is the whole white field, with this much room at its right.
    field: Option<f32>,
    lead: f32,
    align_start_at_rest: bool,
    last_layout: Vec<LineLayout>,
    is_selecting: bool,
}

pub fn bind_keys(cx: &mut App) {
    let context = Some("PickerInput");
    cx.bind_keys([
        KeyBinding::new("shift-enter", NewLine, Some("MultilineInput")),
        KeyBinding::new("enter", AcceptTextPart, Some("CallText > PickerInput")),
        KeyBinding::new("up", PreviousLine, Some("MultilineInput")),
        KeyBinding::new("down", NextLine, Some("MultilineInput")),
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new("left", Left, context),
        KeyBinding::new("right", Right, context),
        KeyBinding::new("shift-left", SelectLeft, context),
        KeyBinding::new("shift-right", SelectRight, context),
        KeyBinding::new("ctrl-z", UndoStageEdit, Some("StageInput")),
        KeyBinding::new("ctrl-a", SelectAll, context),
        KeyBinding::new("ctrl-v", Paste, context),
        KeyBinding::new("ctrl-c", Copy, context),
        KeyBinding::new("ctrl-x", Cut, context),
        KeyBinding::new("home", Home, context),
        KeyBinding::new("end", End, context),
        KeyBinding::new("ctrl-home", DocumentStart, Some("LogicalLineTextInput")),
        KeyBinding::new("ctrl-end", DocumentEnd, Some("LogicalLineTextInput")),
    ]);
}

impl TextInput {
    pub fn new(
        theme: Theme,
        placeholder: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            theme,
            focus_handle: cx.focus_handle().tab_stop(true),
            content: "".into(),
            caret_epoch: None,
            placeholder: placeholder.into(),
            label,
            accessible_name: None,
            path_focus: None,
            names_file: false,
            accept_edit: None,
            refused_edit: false,
            selected_range: 0..0,
            typed_brace: None,
            log_query: false,
            selection_reversed: false,
            marked_range: None,
            multiline: false,
            logical_line_navigation: false,
            fit_lines: false,
            grows: false,
            inline_slot: false,
            navigation_focus: false,
            stage_number: None,
            result_name: None,
            stage: None,
            history: Vec::new(),
            field: None,
            lead: 12.,
            align_start_at_rest: false,
            last_layout: Vec::new(),
            is_selecting: false,
        }
    }

    pub fn single_line(
        theme: Theme,
        value: &str,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = Self::new(theme, label, label, cx);
        input.content = value.to_owned().into();
        input.selected_range = value.len()..value.len();
        input
    }

    /// Look like the other fields of a form and leave this much room at the
    /// right, for a button.
    pub(crate) fn for_a_form(mut self, room: f32) -> Self {
        self.field = Some(room);
        self
    }

    /// Align the native hit map with a host's leading preview while blurred.
    pub(crate) fn align_start_at_rest(mut self) -> Self {
        self.align_start_at_rest = true;
        self
    }

    /// The same field with room at the left, for the picture of a search.
    pub(crate) fn for_a_search(mut self, lead: f32) -> Self {
        self.lead = lead;
        self.for_a_form(12.)
    }

    /// Filter a proposed edit before it can be displayed or read aloud.
    pub(crate) fn guarded(mut self, check: EditGuard) -> Self {
        self.accept_edit = Some(check);
        self
    }

    pub(crate) fn refused_edit(&self) -> bool {
        self.refused_edit
    }

    fn accepts(
        &mut self,
        range: Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(check) = &mut self.accept_edit else {
            return true;
        };
        let next = [
            &self.content[..range.start],
            text,
            &self.content[range.end..],
        ]
        .concat();
        let safe = check(&self.content, range, text);
        self.refused_edit = safe.is_none();
        let Some((safe, caret)) = safe else {
            cx.notify();
            return false;
        };
        if safe == next {
            return true;
        }
        // Install only the sanitized document. The proposed bytes never
        // reach the rendered text, selection, history or accessibility tree.
        self.remember_stage_edit();
        self.selected_range = caret..caret;
        self.selection_reversed = false;
        self.marked_range = None;
        self.content = safe.into();
        self.retire_diagnostic_caret();
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
        false
    }

    pub(crate) fn with_value(mut self, value: &str) -> Self {
        self.content = value.to_owned().into();
        self.selected_range = value.len()..value.len();
        self
    }

    /// Start with a value that the next typed letter replaces.
    pub(crate) fn with_offered_value(self, value: &str) -> Self {
        let mut input = self.with_value(value);
        input.selected_range = 0..value.len();
        input
    }

    /// Edit the exact path on focus and show its file name first at rest.
    pub(crate) fn file_path(
        theme: Theme,
        value: &str,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input =
            Self::multiline(theme, value, label, label, cx).with_initial_caret(value.len());
        input.names_file(window, cx);
        input
    }

    /// The same for a field of a form.
    pub(crate) fn for_a_file(mut self) -> Self {
        self.names_file = true;
        self
    }

    fn names_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = &self.focus_handle;
        self.path_focus = Some([
            cx.on_focus_in(focus, window, |_, _, cx| cx.notify()),
            cx.on_focus_out(focus, window, |this, _, _, cx| {
                this.last_layout.clear();
                cx.notify();
            }),
        ]);
    }

    pub fn multiline(
        theme: Theme,
        value: &str,
        placeholder: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = Self::new(theme, placeholder, label, cx);
        input.multiline = true;
        input.content = value.to_owned().into();
        input
    }

    pub(super) fn with_log_query(mut self) -> Self {
        self.log_query = true;
        self
    }

    /// The value of a field that nobody typed in yet.
    pub(crate) fn start_with(&mut self, value: &'static str) {
        self.content = value.into();
        self.selected_range = value.len()..value.len();
    }

    /// The same for a field that is there already.
    pub(crate) fn leave_room(&mut self, room: f32) {
        self.field = Some(room);
    }

    #[cfg(test)]
    pub(crate) fn placeholder(&self) -> &str {
        &self.placeholder
    }

    /// What the field is called, and what an empty one shows.
    pub(crate) fn say(&mut self, label: &'static str, example: &'static str) {
        self.label = label;
        self.placeholder = example.into();
    }

    /// Tell apart inputs that share one visible label.
    pub(crate) fn with_accessible_name(mut self, name: String) -> Self {
        self.accessible_name = Some(name.into());
        self
    }

    pub(super) fn enable_logical_line_navigation(&mut self) {
        self.logical_line_navigation = self.multiline;
    }

    /// Take the place of a one-line field control: its height while the text is
    /// one line, and the caret after the text. False gives back its own height.
    pub(crate) fn fit_field_row(&mut self, fit: bool, cx: &mut Context<Self>) {
        self.fit_lines = fit;
        if fit {
            self.selected_range = self.content.len()..self.content.len();
            self.selection_reversed = false;
        }
        cx.notify();
    }

    /// A field of a form is as high as the text in it.
    pub(crate) fn grow_with_text(&mut self) {
        self.grows = true;
    }

    fn visible_lines(&self) -> usize {
        if self.accept_edit.is_some() {
            return 5;
        }
        if self.path_focus.is_some() {
            return 1;
        }
        if self.multiline && self.grows && !self.fit_lines {
            return self.content.split('\n').take(4).count();
        }
        match (self.multiline, self.fit_lines) {
            (false, _) => 1,
            (true, false) => 3,
            (true, true) => self.content.split('\n').take(3).count(),
        }
    }

    /// Initialize the caret for a freshly opened, exact text buffer.
    pub(crate) fn with_initial_caret(mut self, byte_offset: usize) -> Self {
        if self.marked_range.is_none() && self.content.is_char_boundary(byte_offset) {
            self.selected_range = byte_offset..byte_offset;
            self.selection_reversed = false;
        }
        self
    }

    pub(crate) fn with_diagnostic_caret(mut self) -> Self {
        self.caret_epoch = Some(Rc::new(()));
        self
    }

    pub(crate) fn caret_epoch(&self) -> Option<Rc<()>> {
        self.caret_epoch.clone()
    }

    fn retire_diagnostic_caret(&mut self) {
        if let Some(epoch) = &mut self.caret_epoch {
            *epoch = Rc::new(());
        }
    }

    /// Move only within the exact multiline buffer that painted this action.
    /// Cursor movement is not a content edit and never retires the epoch.
    pub(crate) fn focus_diagnostic_caret(
        &mut self,
        painted: &Rc<()>,
        offset: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.multiline
            || self.is_composing()
            || !self
                .caret_epoch
                .as_ref()
                .is_some_and(|current| Rc::ptr_eq(painted, current))
            || !self.content.is_char_boundary(offset)
        {
            return false;
        }
        self.move_to(offset, window, cx);
        true
    }

    fn new_line(&mut self, _: &NewLine, window: &mut Window, cx: &mut Context<Self>) {
        if self.multiline && !self.is_composing() {
            self.replace_text_in_range(None, "\n", window, cx);
        }
    }

    fn move_line(&mut self, down: bool, window: &Window, cx: &mut Context<Self>) {
        if self.is_composing() {
            return;
        }
        let cursor = self.cursor_offset();
        let start = self.content[..cursor].rfind('\n').map_or(0, |i| i + 1);
        let column = self.content[start..cursor].graphemes(true).count();
        let row = if down {
            let Some(end) = self.content[cursor..].find('\n') else {
                return;
            };
            cursor + end + 1
        } else {
            if start == 0 {
                return;
            }
            self.content[..start - 1].rfind('\n').map_or(0, |i| i + 1)
        };
        let line = self.content[row..]
            .split('\n')
            .next()
            .unwrap()
            .trim_end_matches('\r');
        let offset = line
            .grapheme_indices(true)
            .nth(column)
            .map_or(line.len(), |(i, _)| i);
        self.move_to(row + offset, window, cx);
    }

    #[cfg(test)]
    pub fn theme(&self) -> Theme {
        self.theme
    }

    pub fn value(&self) -> &str {
        &self.content
    }

    /// Observe committed buffer changes, not caret notifications or IME previews.
    /// Compare a shared buffer handle internally; the observer receives no text.
    pub(super) fn observe_committed_changes<T: 'static>(
        field: &Entity<Self>,
        cx: &mut Context<T>,
        mut on_change: impl FnMut(&mut T, &mut Context<T>) + 'static,
    ) -> gpui::Subscription {
        let mut prior = field.read(cx).content.clone();
        cx.observe(field, move |host, field, cx| {
            let input = field.read(cx);
            if input.is_composing() || input.content == prior {
                return;
            }
            prior = input.content.clone();
            on_change(host, cx);
        })
    }

    pub(super) fn observe_query_changes<T: 'static>(
        field: &Entity<Self>,
        cx: &mut Context<T>,
        mut on_change: impl FnMut(&mut T, &mut Context<T>) + 'static,
    ) -> gpui::Subscription {
        let mut prior_content = field.read(cx).content.clone();
        let mut prior_query = field
            .read(cx)
            .typed_query()
            .map(|(start, query)| (start, query.to_owned()));
        cx.observe(field, move |host, field, cx| {
            let input = field.read(cx);
            if input.is_composing() {
                return;
            }
            let query = input
                .typed_query()
                .map(|(start, query)| (start, query.to_owned()));
            if input.content == prior_content && query == prior_query {
                return;
            }
            prior_content = input.content.clone();
            prior_query = query;
            on_change(host, cx);
        })
    }

    pub fn is_composing(&self) -> bool {
        self.marked_range.is_some()
    }

    /// Put back exact text this buffer already held; no newline is rewritten.
    pub(crate) fn restore_value(
        &mut self,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_composing()
            || !self.accepts(0..self.content.len(), value, window, cx)
            || self.value() == value
        {
            return;
        }
        self.history.clear();
        self.content = value.to_owned().into();
        self.retire_diagnostic_caret();
        self.selected_range = value.len()..value.len();
        self.selection_reversed = false;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    /// Who goes on with a saved text writes after it.
    pub(crate) fn caret_to_end(&mut self) {
        self.selected_range = self.content.len()..self.content.len();
        self.selection_reversed = false;
    }

    pub(crate) fn clear_if_current(
        &mut self,
        expected: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.is_composing() || expected.is_empty() || self.value() != expected {
            return false;
        }
        self.replace_text_in_range(Some(0..expected.encode_utf16().count()), "", window, cx);
        true
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        self.navigation_focus = true;
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), window, cx);
        } else {
            self.move_to(self.selected_range.start, window, cx)
        }
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        self.navigation_focus = true;
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), window, cx);
        } else {
            self.move_to(self.selected_range.end, window, cx)
        }
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx)
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        let offset = if self.logical_line_navigation {
            if self.is_composing() {
                return;
            }
            logical_line(&self.content, self.cursor_offset()).start
        } else {
            0
        };
        self.move_to(offset, window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        let offset = if self.logical_line_navigation {
            if self.is_composing() {
                return;
            }
            logical_line(&self.content, self.cursor_offset()).end
        } else {
            self.content.len()
        };
        self.move_to(offset, window, cx);
    }

    fn document_start(&mut self, _: &DocumentStart, window: &mut Window, cx: &mut Context<Self>) {
        if self.logical_line_navigation && !self.is_composing() {
            self.move_to(0, window, cx);
        }
    }

    fn document_end(&mut self, _: &DocumentEnd, window: &mut Window, cx: &mut Context<Self>) {
        if self.logical_line_navigation && !self.is_composing() {
            self.move_to(self.content.len(), window, cx);
        }
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let caret = self.cursor_offset();
            let prev = self.previous_boundary(caret);
            if caret == prev {
                window.play_system_bell();
                return;
            }
            if self.log_query && self.typed_query().is_some() {
                // Delete directly so select_to does not dismiss the Log query.
                self.put_text(prev..caret, "", window, cx);
                return;
            }
            self.select_to(prev, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            if self.cursor_offset() == next {
                window.play_system_bell();
                return;
            }
            self.select_to(next, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigation_focus = false;
        self.is_selecting = true;

        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), window, cx)
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text, window, cx);
            if self.log_query {
                self.dismiss_query();
            }
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }
    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx)
        }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.dismiss_query();
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    pub(crate) fn insertion_range(&self) -> Range<usize> {
        self.selected_range.clone()
    }

    pub(crate) fn typed_query(&self) -> Option<(usize, &str)> {
        let range = self.typed_brace.as_ref()?;
        if self.caret() != range.end {
            return None;
        }
        let start = range.start;
        if self.is_composing() || !self.selected_range.is_empty() {
            return None;
        }
        let q = self.value().get(start..self.caret())?.strip_prefix('{')?;
        (!q.contains(['}', '{', '\n'])).then_some((start, q))
    }

    pub(crate) fn dismiss_query(&mut self) {
        self.typed_brace = None;
    }

    pub(crate) fn navigated(&mut self, cx: &mut Context<Self>) {
        self.navigation_focus = true;
        cx.notify();
    }

    pub(crate) fn set_stage_number(&mut self, size: f32) {
        self.stage_number = Some(size);
    }

    fn remember_stage_edit(&mut self) {
        if self.stage.is_none() || self.is_composing() {
            return;
        }
        if self.content.len() > lensweft_runtime::portable_text::MAX_TEXT_BYTES {
            self.history.clear();
            return;
        }
        if self.history.len() == 32 {
            self.history.remove(0);
        }
        self.history.push((
            self.content.clone(),
            self.selected_range.clone(),
            self.selection_reversed,
        ));
    }
    fn undo_stage_edit(&mut self, _: &UndoStageEdit, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing() {
            return;
        }
        if let Some((text, selection, reversed)) = self.history.pop() {
            self.content = text;
            self.selected_range = selection;
            self.selection_reversed = reversed;
            self.typed_brace = None;
            self.retire_diagnostic_caret();
            window.notify_text_input_changed(&self.focus_handle);
            cx.notify();
        }
    }

    pub(crate) fn stage_ink(&mut self, ink: StageInk) {
        self.stage = Some(ink);
    }

    pub(crate) fn set_result_name(&mut self, family: crate::style::Family) {
        self.result_name = Some(family);
        self.leave_room(8.);
    }
    pub(crate) fn result_name(mut self, family: crate::style::Family) -> Self {
        self.result_name = Some(family);
        self
    }

    pub(crate) fn set_inline_slot(&mut self, inline: bool) {
        self.inline_slot = inline;
        self.fit_lines = inline;
    }

    pub(crate) fn restore_slot(
        &mut self,
        value: &str,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_query();
        self.restore_value(value, window, cx);
        self.selected_range = at..at;
        self.selection_reversed = false;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    /// Where the next letter goes, in bytes.
    pub(crate) fn caret(&self) -> usize {
        self.cursor_offset()
    }

    /// Write this in the place of a part of the text, as one edit by the user.
    pub(crate) fn put_text(
        &mut self,
        range: Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.range_to_utf16(&range);
        self.replace_text_in_range(Some(range), text, window, cx);
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }

        let Some(row) = self
            .last_layout
            .iter()
            .find(|row| position.y < row.bounds.bottom())
        else {
            return self.content.len();
        };
        if !row.current(&self.content) {
            return self.cursor_offset();
        }
        if position.y < row.bounds.top() {
            return row.start;
        }
        row.start + row.line.closest_index_for_x(position.x - row.bounds.left())
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.dismiss_query();
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;

        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }

        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;

        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }

        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (idx < offset).then_some(idx))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }
}

// Work in original UTF-8 byte offsets. A terminal CR is a literal byte;
// only CR directly before the line's LF belongs to its CRLF separator.
fn logical_line(text: &str, cursor: usize) -> Range<usize> {
    let start = text[..cursor].rfind('\n').map_or(0, |index| index + 1);
    let end = text[cursor..].find('\n').map_or(text.len(), |index| {
        let lf = cursor + index;
        lf - usize::from(lf > start && text.as_bytes()[lf - 1] == b'\r')
    });
    start..end
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_query();
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.retire_diagnostic_caret();
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        let new_text = inserted_text(new_text, self.multiline);
        if !self.accepts(range.clone(), &new_text, window, cx) {
            return;
        }
        let starts_query = if self.log_query {
            self.marked_range.is_none()
                && new_text
                    .strip_prefix('{')
                    .is_some_and(|query| !query.contains(['{', '}', '\n']))
        } else {
            new_text == "{"
        };
        self.typed_brace = if starts_query {
            Some(range.start..range.start + new_text.len())
        } else {
            self.typed_brace.take().and_then(|query| {
                (range.end == query.end
                    && range.start > query.start
                    && !new_text.contains(['{', '}', '\n']))
                .then_some(query.start..range.start + new_text.len())
            })
        };
        self.remember_stage_edit();
        self.content = (self.content[0..range.start].to_owned()
            + new_text.as_ref()
            + &self.content[range.end..])
            .into();
        self.retire_diagnostic_caret();
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
        self.selection_reversed = false;
        self.marked_range.take();
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_query();
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        let new_text = inserted_text(new_text, self.multiline);
        if !self.accepts(range.clone(), &new_text, window, cx) {
            return;
        }
        self.remember_stage_edit();
        self.content = (self.content[0..range.start].to_owned()
            + new_text.as_ref()
            + &self.content[range.end..])
            .into();
        self.retire_diagnostic_caret();
        if !new_text.is_empty() {
            self.marked_range = Some(range.start..range.start + new_text.len());
        } else {
            self.marked_range = None;
        }
        let insertion_start_utf16 = self.offset_to_utf16(range.start);
        let inserted_length_utf16 = new_text.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|selected| {
                self.range_from_utf16(
                    &(insertion_start_utf16 + selected.start.min(inserted_length_utf16)
                        ..insertion_start_utf16 + selected.end.min(inserted_length_utf16)),
                )
            })
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.selection_reversed = false;

        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range_utf16);
        self.last_layout
            .iter()
            .find_map(|row| row.range_bounds(&self.content, &range))
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range_utf16);
        self.last_layout
            .iter()
            .filter_map(|row| row.range_bounds(&self.content, &range))
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let row = self
            .last_layout
            .iter()
            .find(|row| row.bounds.contains(&point))?;
        if !row.current(&self.content) {
            return None;
        }
        Some(self.offset_to_utf16(self.index_for_mouse_position(point)))
    }
}

struct LineLayout {
    start: usize,
    bounds: Bounds<Pixels>,
    line: ShapedLine,
}

impl LineLayout {
    fn current(&self, content: &str) -> bool {
        content.get(self.start..self.start + self.line.text.len()) == Some(self.line.text.as_ref())
    }

    fn range_bounds(&self, content: &str, range: &Range<usize>) -> Option<Bounds<Pixels>> {
        let end = self.start + self.line.text.len();
        if !self.current(content) || range.start > end || range.end < self.start {
            return None;
        }
        let x = |index: usize| {
            self.bounds.left()
                + self
                    .line
                    .x_for_index(index.clamp(self.start, end) - self.start)
        };
        Some(Bounds::from_corners(
            point(x(range.start), self.bounds.top()),
            point(x(range.end), self.bounds.bottom()),
        ))
    }
}

struct TextElement {
    input: Entity<TextInput>,
}

struct PrepaintState {
    layout: LineLayout,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = Vec<PrepaintState>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height =
            (window.line_height() * self.input.read(cx).visible_lines() as f32).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let style = window.text_style();
        let keep_caret_visible = !input.align_start_at_rest
            || input.focus_handle.is_focused(window)
            || input.is_composing();
        let cursor = input.cursor_offset();
        let content = input.content.as_ref();
        let highlights = input
            .stage
            .as_ref()
            .filter(|_| !input.is_composing())
            .map(|ink| ink.spans(content, cx))
            .unwrap_or_default();
        // Keep byte offsets in the original literal, including CRLF. Shape
        // only the visible rows and scroll them with the caret.
        let wrap = input.accept_edit.is_some();
        let (first, lines) = if wrap {
            // Monospace sample. Keep original byte offsets for selection and IME.
            let width = (f32::from(bounds.size.width) / 7.5).floor().max(1.) as usize;
            let mut starts = vec![0];
            let mut col = 0;
            for (at, g) in content.grapheme_indices(true) {
                if g.ends_with('\n') {
                    starts.push(at + g.len());
                    col = 0;
                    continue;
                }
                let cells = if g.is_ascii() { 1 } else { 2 };
                if col > 0 && col + cells > width {
                    starts.push(at);
                    col = 0;
                }
                col += cells;
            }
            let active = starts.partition_point(|&p| p <= cursor).saturating_sub(1);
            let first = active.saturating_sub(input.visible_lines() - 1);
            let lines = starts
                .iter()
                .enumerate()
                .skip(first)
                .take(input.visible_lines())
                .map(|(n, &at)| {
                    let end = starts.get(n + 1).copied().unwrap_or(content.len());
                    (
                        at,
                        content[at..end]
                            .strip_suffix('\n')
                            .unwrap_or(&content[at..end]),
                    )
                })
                .collect::<Vec<_>>();
            (starts[first], lines)
        } else {
            let first = if input.multiline {
                content[..cursor]
                    .rmatch_indices('\n')
                    .nth(input.visible_lines() - 1)
                    .map_or(0, |(i, _)| i + 1)
            } else {
                0
            };
            (first, Vec::new())
        };
        let mut offset = first;
        let ordinary = content[first..]
            .split('\n')
            .take(if wrap { 0 } else { input.visible_lines() })
            .map(|line| {
                let start = offset;
                offset += line.len() + 1;
                (start, line)
            });
        let mut rows = Vec::new();
        for (index, (start, raw)) in lines.into_iter().chain(ordinary).enumerate() {
            let text = raw.strip_suffix('\r').unwrap_or(raw);
            let end = start + text.len();
            let local = |offset: usize| offset.clamp(start, end) - start;
            let selected_range = local(input.selected_range.start)..local(input.selected_range.end);
            let active = (start..=start + raw.len()).contains(&cursor)
                && (!wrap
                    || cursor != start + raw.len()
                    || cursor == content.len()
                    || content.as_bytes().get(cursor) == Some(&b'\n'));
            let marked = input
                .marked_range
                .as_ref()
                .map(|r| local(r.start)..local(r.end))
                .filter(|r| !r.is_empty());
            let height = window.line_height();
            let top = bounds.top() + height * index as f32;
            let (display_text, text_color) = if content.is_empty() && !input.inline_slot {
                (input.placeholder.clone(), rgb(input.theme.muted).into())
            } else {
                (SharedString::from(text.to_owned()), style.color)
            };

            let run = TextRun {
                len: display_text.len(),
                font: style.font(),
                color: text_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let runs = if let Some(marked_range) = marked.as_ref() {
                vec![
                    TextRun {
                        len: marked_range.start,
                        ..run.clone()
                    },
                    TextRun {
                        len: marked_range.end - marked_range.start,
                        underline: Some(UnderlineStyle {
                            color: Some(run.color),
                            thickness: px(1.0),
                            wavy: false,
                        }),
                        ..run.clone()
                    },
                    TextRun {
                        len: display_text.len() - marked_range.end,
                        ..run
                    },
                ]
                .into_iter()
                .filter(|run| run.len > 0)
                .collect()
            } else if !highlights.is_empty() && !content.is_empty() {
                let tone = input.theme.tone(crate::style::Family::File);
                let mut runs = Vec::new();
                let mut last = 0;
                for range in &highlights {
                    let a = local(range.start);
                    let b = local(range.end);
                    if a >= b {
                        continue;
                    }
                    if a > last {
                        runs.push(TextRun {
                            len: a - last,
                            ..run.clone()
                        });
                    }
                    runs.push(TextRun {
                        len: b - a,
                        color: rgb(tone.ink).into(),
                        background_color: Some(rgb(tone.fill).into()),
                        ..run.clone()
                    });
                    last = b;
                }
                if last < display_text.len() {
                    runs.push(TextRun {
                        len: display_text.len() - last,
                        ..run
                    });
                }
                runs
            } else {
                vec![run]
            };

            let font_size = style.font_size.to_pixels(window.rem_size());
            let line = window
                .text_system()
                .shape_line(display_text, font_size, &runs, None);

            let cursor_pos = line.x_for_index(local(cursor));
            let x = if matches!(input.stage, Some(StageInk::Integer(_)))
                && line.width < bounds.size.width
            {
                bounds.right() - line.width
            } else if input.stage_number.is_some() && line.width + px(4.) < bounds.size.width {
                bounds.left() + (bounds.size.width - line.width) * 0.5
            } else if active && keep_caret_visible {
                bounds.left() - (cursor_pos + px(3.) - bounds.size.width).max(px(0.))
            } else {
                bounds.left()
            };
            let selection = (!selected_range.is_empty()).then(|| {
                fill(
                    Bounds::from_corners(
                        point(x + line.x_for_index(selected_range.start), top),
                        point(x + line.x_for_index(selected_range.end), top + height),
                    ),
                    rgb(input.theme.selection),
                )
            });
            let caret = (active && input.selected_range.is_empty()).then(|| {
                let gap = if content.is_empty()
                    && matches!(input.stage, Some(StageInk::WebAddress | StageInk::PageName))
                {
                    px(4.)
                } else {
                    px(0.)
                };
                fill(
                    Bounds::new(point(x + cursor_pos - gap, top), size(px(2.), height)),
                    rgb(input.theme.accent),
                )
            });
            rows.push(PrepaintState {
                layout: LineLayout {
                    start,
                    line,
                    bounds: Bounds::new(point(x, top), size(bounds.right() - x, height)),
                },
                cursor: caret,
                selection,
            });
        }
        rows
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        let mut layout = Vec::with_capacity(prepaint.len());
        // What is longer than the field ends before the button in it.
        let whole = self.input.read(cx).field.is_none();
        let edge = Bounds::new(
            point(bounds.left() - px(2.), bounds.top() - px(8.)),
            size(bounds.size.width + px(4.), bounds.size.height + px(16.)),
        );
        let mask = (!whole).then_some(gpui::ContentMask { bounds: edge });
        window.with_content_mask(mask, |window| {
            for row in prepaint.drain(..) {
                // ShapedLine paints its backgrounds separately. Selection stays on top.
                row.layout
                    .line
                    .paint_background(
                        row.layout.bounds.origin,
                        window.line_height(),
                        gpui::TextAlign::Left,
                        None,
                        window,
                        cx,
                    )
                    .unwrap();
                if focus_handle.is_focused(window)
                    && let Some(selection) = row.selection
                {
                    window.paint_quad(selection);
                }
                row.layout
                    .line
                    .paint(
                        row.layout.bounds.origin,
                        window.line_height(),
                        gpui::TextAlign::Left,
                        None,
                        window,
                        cx,
                    )
                    .unwrap();
                if focus_handle.is_focused(window)
                    && let Some(cursor) = row.cursor
                {
                    window.paint_quad(cursor);
                }
                layout.push(row.layout);
            }
        });
        self.input.update(cx, |input, _| input.last_layout = layout);
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The system can change its colours while someone is typing here.
        self.theme = crate::ui::shown_theme(cx).unwrap_or(self.theme);
        let theme = self.theme;
        let web = matches!(self.stage, Some(StageInk::WebAddress));
        if (self.names_file || web) && self.path_focus.is_none() {
            self.names_file(window, cx);
        }
        let address = web.then(|| address_parts(&self.content)).flatten();
        // Keep the footer stationary between pointer down (blur) and click.
        let has_address = address.is_some();
        let address =
            address.filter(|_| !self.focus_handle.is_focused(window) && !self.is_composing());
        let show_address = address.is_some();
        let summary = (self.names_file
            && self.path_focus.is_some()
            && !self.focus_handle.is_focused(window)
            && !self.content.is_empty())
        .then(|| path_summary(&self.content));
        let integer = matches!(self.stage, Some(StageInk::Integer(_)));
        let summary = summary.or_else(|| {
            if let Some(StageInk::Integer(locale)) = &self.stage
                && !self.focus_handle.is_focused(window)
                && !self.is_composing()
            {
                let n = self.content.parse::<i64>().ok()?;
                if n.to_string() == self.content.as_ref() {
                    return Some(grouped(n, *locale));
                }
            }
            None
        });
        div()
            .id("picker-input")
            .role(Role::TextInput)
            .aria_label(
                self.accessible_name
                    .clone()
                    .unwrap_or_else(|| self.label.into()),
            )
            .aria_value(self.content.clone())
            .flex()
            .items_center()
            .h(px(
                match (self.fit_lines, self.multiline, self.path_focus.is_some()) {
                    (false, true, false) if self.grows => {
                        36. + 20. * (self.visible_lines() - 1) as f32
                    }
                    (true, _, _) => metrics::BUTTON + 20. * (self.visible_lines() - 1) as f32,
                    (false, true, false) => 76.,
                    _ => 36.,
                },
            ))
            .w_full()
            .px_2()
            .overflow_hidden()
            .key_context(if self.stage.is_some() && self.logical_line_navigation {
                "PickerInput StageInput MultilineInput LogicalLineTextInput"
            } else if self.stage.is_some() && self.multiline {
                "PickerInput StageInput MultilineInput"
            } else if self.stage.is_some() {
                "PickerInput StageInput"
            } else if self.logical_line_navigation {
                "PickerInput MultilineInput LogicalLineTextInput"
            } else if self.multiline {
                "PickerInput MultilineInput"
            } else {
                "PickerInput"
            })
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::undo_stage_edit))
            .on_action(cx.listener(Self::new_line))
            .on_action(
                cx.listener(|this, _: &PreviousLine, window, cx| this.move_line(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &NextLine, window, cx| this.move_line(true, window, cx)),
            )
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::document_start))
            .on_action(cx.listener(Self::document_end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .border_1()
            .rounded(px(metrics::CONTROL_RADIUS))
            // Its edge is what says that one can type here.
            .border_color(rgb(theme.field_edge))
            .bg(rgb(theme.workspace))
            .when_some(self.field, |input, room| {
                input
                    .pl(px(self.lead))
                    .pr(px(room))
                    .hover(move |style| style.border_color(rgb(theme.ink)))
            })
            .when_else(
                self.inline_slot,
                |el| el.border_0().px_0(),
                |el| {
                    el.when(
                        self.result_name.is_none()
                            && self.stage.is_none()
                            && self.stage_number.is_none(),
                        |el| el.focus(move |style| theme.typing(style)),
                    )
                },
            )
            .when(self.accept_edit.is_some(), |el| {
                el.p(px(10.))
                    .font_family(if cfg!(windows) {
                        "Consolas"
                    } else {
                        "DejaVu Sans Mono"
                    })
                    .text_size(px(metrics::CAPTION))
                    .h(px(112.))
                    .bg(rgb(theme.panel))
                    .border_color(gpui::transparent_black())
            })
            .when_some(self.stage.as_ref(), |el, ink| {
                el.bg(rgb(theme.panel))
                    .border_color(gpui::transparent_black())
                    .when(
                        !matches!(ink, StageInk::Plain | StageInk::WebAddress),
                        |el| el.text_size(px(metrics::TITLE)),
                    )
                    .when(
                        matches!(ink, StageInk::PageName) && !self.content.is_empty(),
                        |el| {
                            el.text_size(px(metrics::HEADING))
                                .line_height(px(25.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                        },
                    )
                    .when(
                        self.navigation_focus
                            && self.focus_handle.is_focused(window)
                            && window.last_input_was_keyboard(),
                        |el| el.border_color(rgb(theme.focus)),
                    )
            })
            .when_some(self.result_name, |el, family| {
                let tone = theme.tone(family);
                el.h(px(28.))
                    .bg(rgb(tone.fill))
                    .text_color(rgb(tone.ink))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .border_color(gpui::transparent_black())
                    .when(
                        self.navigation_focus
                            && self.focus_handle.is_focused(window)
                            && window.last_input_was_keyboard(),
                        |el| el.border_color(rgb(theme.focus)),
                    )
            })
            .line_height(px(if self.accept_edit.is_some() { 18. } else { 20. }))
            .when_some(self.stage_number, |el, size| {
                let digits = self.content.chars().count().max(1) as f32;
                let font = (130. / digits).clamp(15., size);
                el.h(px(size + 18.))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_size(px(font))
                    .line_height(px(font + 6.))
                    .border_color(gpui::transparent_black())
                    .bg(rgb(theme.panel))
                    .when(
                        self.navigation_focus
                            && self.focus_handle.is_focused(window)
                            && window.last_input_was_keyboard(),
                        |el| el.border_color(rgb(theme.focus)),
                    )
            })
            .when(has_address, |input| input.h(px(68.)))
            .when_some(address, |input, (host, path)| {
                input.debug_selector(|| "web-address-summary".into()).child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .truncate()
                                .text_ellipsis_middle()
                                .text_color(rgb(theme.muted))
                                .child(host),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_ellipsis_middle()
                                .text_size(px(metrics::HEADING))
                                .line_height(px(26.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(path),
                        ),
                )
            })
            .when_else(
                summary.is_some(),
                |input| {
                    input.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .truncate()
                            .when(integer, |d| d.text_right())
                            .child(summary.unwrap_or_default()),
                    )
                },
                |input| {
                    input.when(!show_address, |el| {
                        el.child(TextElement { input: cx.entity() })
                    })
                },
            )
    }
}

/// Display only. Never normalize, parse into bindings or replace the address buffer.
fn address_parts(text: &str) -> Option<(String, String)> {
    let (scheme, rest) = text.split_once("://")?;
    let at = rest.find(['/', '?', '#'])?;
    if scheme.is_empty() || at == 0 {
        return None;
    }
    let (host, path) = text.split_at(text.len() - rest.len() + at);
    Some((host.to_owned(), path.to_owned()))
}

/// Display a native or authored Windows path without letting its folder hide the file.
pub(crate) fn path_summary(path: &str) -> String {
    let text = match path.rsplit_once(['/', '\\']) {
        Some((folder, file)) if !file.is_empty() => {
            let folder = if folder.is_empty() {
                &path[..1]
            } else {
                folder
            };
            format!("{file} · {folder}")
        }
        _ => path.to_owned(),
    };
    text.replace(['\r', '\n', '\t'], " ")
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[cfg(test)]
mod insertion_policy_tests {
    use super::*;

    #[test]
    fn logical_line_navigates_original_utf8_crlf_without_eating_data() {
        let text = "A\r\n🧪e\u{301}\r\n\nZ\r";
        assert_eq!(&text[logical_line(text, 0)], "A");
        assert_eq!(&text[logical_line(text, 2)], "A");
        assert_eq!(&text[logical_line(text, 7)], "🧪e\u{301}");
        assert_eq!(
            &text[logical_line(text, text.find("\n\n").unwrap() + 1)],
            ""
        );
        assert_eq!(&text[logical_line(text, text.len())], "Z\r");
        assert_eq!(logical_line("", 0), 0..0);
        assert_eq!(logical_line("a\n", 2), 2..2);
    }

    #[test]
    fn single_line_maps_only_controls_preserving_utf16_selection_width() {
        let inserted = "\r\n\t\u{85}🎨e\u{301} 0007";
        let normalized = inserted_text(inserted, false);
        assert_eq!(&*normalized, "    🎨e\u{301} 0007");
        assert_eq!(
            normalized.encode_utf16().count(),
            inserted.encode_utf16().count()
        );
        assert!(matches!(inserted_text(inserted, true), Cow::Borrowed(s) if s == inserted));
        let ordinary = " 0007 🎨e\u{301} ";
        assert!(matches!(inserted_text(ordinary, false), Cow::Borrowed(s) if s == ordinary));
    }

    #[gpui::test]
    fn single_line_home_end_keep_buffer_edges_without_scoped_document_jumps(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(bind_keys);
        let raw = "first\r\nlast 🧪";
        let (input, cx) =
            cx.add_window_view(move |_, cx| TextInput::single_line(Theme::DARK, raw, "Input", cx));
        cx.update(|window, cx| window.focus(&input.focus_handle(cx), cx));
        cx.run_until_parked();

        for (keys, expected) in [
            ("home", 0),
            ("ctrl-end", 0),
            ("end", raw.len()),
            ("ctrl-home", raw.len()),
        ] {
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
            input.read_with(cx, |input, _| {
                assert_eq!(input.value(), raw);
                assert_eq!(input.cursor_offset(), expected, "{keys}");
            });
        }
    }

    #[gpui::test]
    fn single_line_marked_and_committed_input_match_in_a_mounted_window(
        cx: &mut gpui::TestAppContext,
    ) {
        let (input, cx) = cx
            .add_window_view(|_, cx| TextInput::single_line(Theme::DARK, "🧪/ 0007 ", "Input", cx));
        cx.update(|window, cx| {
            window.focus(&input.focus_handle(cx), cx);
            input.update(cx, |input, cx| {
                let payload = "\u{85}🎨\t";
                let expected = "🧪/  🎨 0007 ";
                input.set_selected_text_range(4..4, window, cx);
                input.replace_and_mark_text_in_range(None, payload, Some(1..3), window, cx);

                assert_eq!(input.value(), expected);
                assert_eq!(input.marked_text_range(window, cx), Some(4..8));
                assert_eq!(
                    input.selected_text_range(false, window, cx).unwrap().range,
                    5..7
                );

                input.unmark_text(window, cx);
                assert_eq!(input.value(), expected);
                assert_eq!(input.marked_text_range(window, cx), None);

                input.replace_text_in_range(Some(4..8), payload, window, cx);
                assert_eq!(input.value(), expected);
                assert_eq!(
                    input.selected_text_range(false, window, cx).unwrap().range,
                    8..8
                );
            });
        });
    }

    #[gpui::test]
    fn marked_input_preserves_multiline_bytes_and_prefilled_single_line_text(
        cx: &mut gpui::TestAppContext,
    ) {
        let (multiline, cx) = cx.add_window_view(|_, cx| {
            TextInput::multiline(Theme::DARK, "🧪/0007 ", "Input", "Input", cx)
        });
        cx.update(|window, cx| {
            multiline.update(cx, |input, cx| {
                let payload = "\r\n\t\u{85}🎨e\u{301}";
                input.set_selected_text_range(3..3, window, cx);
                input.replace_and_mark_text_in_range(None, payload, None, window, cx);
                assert_eq!(input.value(), "🧪/\r\n\t\u{85}🎨e\u{301}0007 ");
                assert_eq!(input.marked_text_range(window, cx), Some(3..11));

                input.unmark_text(window, cx);
                assert_eq!(input.value(), "🧪/\r\n\t\u{85}🎨e\u{301}0007 ");
                assert_eq!(input.marked_text_range(window, cx), None);
            });
        });

        cx.update(|window, cx| {
            let single = cx.new(|cx| TextInput::single_line(Theme::LIGHT, "\t0007 ", "Input", cx));
            single.update(cx, |input, cx| {
                input.replace_and_mark_text_in_range(None, "\t", None, window, cx);
                input.unmark_text(window, cx);
                assert_eq!(input.value(), "\t0007  ");
            });
        });
    }
}
