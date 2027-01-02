// One ephemeral field. No workflow handle, command dispatch or script runtime.
use crate::catalog::Msg;
use crate::{
    catalog::Locale,
    style::{Theme, metrics},
};
use gpui::{App, Entity, Focusable, Window, div, prelude::*, px, relative, rgb};
use gpui_component::{
    Sizable, Theme as KitTheme, ThemeMode,
    input::{Editor, EditorState, Enter, Escape, Input, InputEvent, InputState, Paste, RopeExt},
};
use std::{rc::Rc, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;

const HIGHLIGHT_BYTES: usize = 128 * 1024;
const SOURCE_BYTES: usize = 1024 * 1024;
const SOURCE_LINES: usize = 20_000;
const EXPRESSION_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    JavaScript,
    Python,
    Json,
}

impl Language {
    fn grammar(self, bytes: usize) -> &'static str {
        if bytes > HIGHLIGHT_BYTES {
            return "plain";
        }
        match self {
            Self::JavaScript => "javascript",
            Self::Python => "python",
            Self::Json => "json",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::JavaScript => "JavaScript",
            Self::Python => "Python",
            Self::Json => "JSON",
        }
    }
}

/// Form source only. Neither a ScriptRef nor a resolved expression/variable.
#[derive(Debug, PartialEq, Eq)]
pub enum Source {
    Code(Language, String),
    Expression(String),
}

impl Source {
    pub fn label(&self, locale: Locale) -> &'static str {
        match self {
            Self::Code(language, _) => language.label(),
            Self::Expression(_) => locale.label(Msg::Expression),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Size,
    Expression,
    Json { line: usize, column: usize },
    Composing,
}

impl Problem {
    pub fn message(self, locale: Locale) -> String {
        match self {
            Self::Size => locale.label(Msg::CodeLimit).into(),
            Self::Expression => locale.label(Msg::ExpressionLimit).into(),
            Self::Json { line, column } => {
                locale.format(crate::catalog::Pattern::JsonError { line, column })
            }
            Self::Composing => locale.label(Msg::FinishComposing).into(),
        }
    }
}

// serde_json reports a one-based byte column, except at EOF (the last
// consumed byte) or just after a literal LF (column zero on the next line).
// Report one-based grapheme columns, never a byte inside a visible character.
pub(crate) fn json_problem(text: &str, error: &serde_json::Error) -> Problem {
    let at_newline = error.column() == 0 && !error.is_eof();
    let line = error.line().saturating_sub(usize::from(at_newline)).max(1);
    let row = text.split('\n').nth(line - 1).unwrap_or_default();
    let column = if error.is_eof() || at_newline {
        row.graphemes(true).count() + 1
    } else {
        row.grapheme_indices(true)
            .take_while(|(i, _)| *i < error.column())
            .count()
            .max(1)
    };
    Problem::Json { line, column }
}

fn fits(bytes: usize, lines: usize) -> bool {
    bytes <= SOURCE_BYTES && lines <= SOURCE_LINES
}

fn expression_fits(text: &str) -> bool {
    text.len() <= EXPRESSION_BYTES && !text.contains(['\r', '\n', '\t'])
}

#[derive(Clone, Copy)]
pub enum Request {
    Apply,
    Cancel,
    Rejected(Problem),
}

#[derive(Clone)]
pub struct CodeDraft(Buffer);

#[derive(Clone)]
enum Buffer {
    Code(Language, Entity<EditorState>),
    Expression(Entity<InputState>),
}

impl CodeDraft {
    pub fn open(source: &Source, window: &mut Window, cx: &mut App) -> Result<Self, Problem> {
        Self::open_with_code_change(source, window, cx, None::<fn(&mut App)>)
    }

    // Only Kit's emitted code buffer changes, not selection or focus updates.
    pub(crate) fn open_with_code_change(
        source: &Source,
        window: &mut Window,
        cx: &mut App,
        mut changed: Option<impl FnMut(&mut App) + 'static>,
    ) -> Result<Self, Problem> {
        let buffer = match source {
            Source::Expression(text) => {
                // Kit normalizes tabs and line breaks in a single-line input.
                if !expression_fits(text) {
                    return Err(Problem::Expression);
                }
                Buffer::Expression(cx.new(|cx| {
                    InputState::new(window, cx)
                        .context_menu(false)
                        .validate(|s, _| expression_fits(s))
                        .default_value(text.clone())
                }))
            }
            Source::Code(language, text) => {
                if text.len() > SOURCE_BYTES || text.split('\n').count() > SOURCE_LINES {
                    return Err(Problem::Size);
                }
                let language = *language;
                Buffer::Code(
                    language,
                    cx.new(|cx| {
                        let editor = EditorState::new(window, cx)
                            .language(language.grammar(text.len()))
                            .line_number(true)
                            .match_brackets(false)
                            .searchable(false)
                            .context_menu(false)
                            .default_value(text.clone());
                        let mut previous = changed.as_ref().map(|_| editor.text().clone());
                        cx.subscribe_self(
                            move |state: &mut EditorState, event: &InputEvent, cx| {
                                if matches!(event, InputEvent::Change) {
                                    let name = language.grammar(state.text().len());
                                    if state.language_name().as_ref() != name {
                                        state.set_highlighter(name, cx);
                                    }
                                    if let Some(changed) = &mut changed
                                        && previous.as_ref() != Some(state.text())
                                    {
                                        previous = Some(state.text().clone());
                                        changed(cx);
                                    }
                                }
                            },
                        )
                        .detach();
                        editor
                    }),
                )
            }
        };
        Ok(Self(buffer))
    }

    pub(crate) fn focus_handle(&self, cx: &App) -> gpui::FocusHandle {
        match &self.0 {
            Buffer::Code(_, state) => state.focus_handle(cx),
            Buffer::Expression(state) => state.focus_handle(cx),
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle(cx), cx);
    }

    /// Called synchronously on failed Apply. Reveal the offending grapheme
    /// (or the insertion point at EOF) without selecting or replacing text.
    pub fn focus_problem(&self, problem: Problem, window: &mut Window, cx: &mut App) {
        if self.composing(cx) {
            return;
        }
        if let (Problem::Json { line, column }, Buffer::Code(Language::Json, state)) =
            (problem, &self.0)
        {
            state.update(cx, |editor, cx| {
                let text = editor.text();
                let row = line.saturating_sub(1);
                let value = text.slice_line(row).to_string();
                let offset = text.line_start_offset(row)
                    + value
                        .grapheme_indices(true)
                        .nth(column.saturating_sub(1))
                        .map_or(value.len(), |(i, _)| i);
                editor.set_selected_range(offset..offset, cx);
            });
        }
        self.focus(window, cx);
    }

    /// The text as it stands, finished or not.
    pub(crate) fn text(&self, cx: &App) -> String {
        match &self.0 {
            Buffer::Code(_, state) => state.read(cx).text().to_string(),
            Buffer::Expression(state) => state.read(cx).value().to_string(),
        }
    }

    /// Other text in place of all that is there, as pasted.
    #[cfg(test)]
    pub(crate) fn write(&self, text: &str, window: &mut Window, cx: &mut App) {
        use gpui::EntityInputHandler as _;
        let Buffer::Code(_, state) = &self.0 else {
            return;
        };
        state.update(cx, |editor, cx| {
            let all = 0..editor.text().len();
            editor.set_selected_range(all, cx);
            editor.replace_text_in_range(None, text, window, cx);
        });
    }

    #[cfg(test)]
    pub(crate) fn caret(&self, cx: &App) -> usize {
        match &self.0 {
            Buffer::Code(_, state) => state.read(cx).cursor(),
            Buffer::Expression(state) => state.read(cx).cursor(),
        }
    }

    /// Put the caret at the start of a line, counted from one.
    pub(crate) fn go_to_line(&self, line: u32, cx: &mut App) {
        if self.composing(cx) {
            return;
        }
        if let Buffer::Code(_, state) = &self.0 {
            state.update(cx, |editor, cx| {
                let last = editor.text().lines_len().saturating_sub(1);
                let row = (line.saturating_sub(1) as usize).min(last);
                let offset = editor.text().line_start_offset(row);
                editor.set_selected_range(offset..offset, cx);
            });
        }
    }

    pub fn composing(&self, cx: &App) -> bool {
        match &self.0 {
            Buffer::Code(_, state) => state.read(cx).is_composing(),
            Buffer::Expression(state) => state.read(cx).is_composing(),
        }
    }

    // Kit's programmatic replace is literal and atomic, but bypasses read-only
    // mode. Recheck eligibility and the live selections in the same update.
    fn paste(&self, text: String, window: &mut Window, cx: &mut App) -> Result<(), Problem> {
        if text.is_empty() || self.composing(cx) {
            return Ok(());
        }
        match &self.0 {
            Buffer::Expression(state) => state.update(cx, |input, cx| {
                if !input.is_editable() || !input.focus_handle(cx).is_focused(window) {
                    return Ok(());
                }
                let kept = input.text().len() - input.selected_range().len();
                if !expression_fits(&text) || text.len() > EXPRESSION_BYTES.saturating_sub(kept) {
                    return Err(Problem::Expression);
                }
                input.replace(text, window, cx);
                Ok(())
            }),
            Buffer::Code(_, state) => state.update(cx, |editor, cx| {
                if !editor.is_editable() || !editor.focus_handle(cx).is_focused(window) {
                    return Ok(());
                }
                if text.len() > SOURCE_BYTES {
                    return Err(Problem::Size);
                }
                let mut selections = editor.selections();
                let rope = editor.text();
                let (mut bytes, mut lines) = (rope.len(), rope.lines_len());
                // Kit merges overlaps before editing. Credit each removed byte
                // only once, but charge the full snapshot for every cursor.
                selections.sort_unstable_by_key(|(range, _)| range.start);
                let mut through = 0;
                for (range, _) in &selections {
                    let start = range.start.max(through);
                    if start < range.end {
                        bytes -= range.end - start;
                        lines -=
                            rope.offset_to_point(range.end).row - rope.offset_to_point(start).row;
                        through = range.end;
                    }
                }
                let count = selections.len();
                if !fits(
                    bytes.saturating_add(text.len().saturating_mul(count)),
                    lines.saturating_add(text.matches('\n').count().saturating_mul(count)),
                ) {
                    return Err(Problem::Size);
                }
                editor.replace(text, window, cx);
                Ok(())
            }),
        }
    }

    /// Read only on explicit Apply. Retain the original JSON spelling and
    /// whitespace. The owner keeps the draft on error and drops it on Cancel.
    pub fn apply(&self, cx: &App) -> Result<Source, Problem> {
        if self.composing(cx) {
            return Err(Problem::Composing);
        }
        match &self.0 {
            Buffer::Expression(state) => {
                let text = state.read(cx).text().to_string();
                if text.trim().is_empty() || !expression_fits(&text) {
                    return Err(Problem::Expression);
                }
                Ok(Source::Expression(text))
            }
            Buffer::Code(language, state) => {
                let text = state.read(cx).text();
                if !fits(text.len(), text.lines_len()) {
                    return Err(Problem::Size);
                }
                let text = text.to_string();
                if *language == Language::Json {
                    serde_json::from_str::<serde_json::Value>(&text)
                        .map_err(|error| json_problem(&text, &error))?;
                }
                Ok(Source::Code(*language, text))
            }
        }
    }

    pub fn view(
        &self,
        locale: Locale,
        height: f32,
        request: impl Fn(&Request, &mut Window, &mut App) + 'static,
    ) -> gpui::Div {
        self.view_with_clipboard(locale, height, request, |cx| {
            cx.read_from_clipboard().and_then(|item| item.text())
        })
    }

    fn view_with_clipboard(
        &self,
        locale: Locale,
        height: f32,
        request: impl Fn(&Request, &mut Window, &mut App) + 'static,
        read: impl Fn(&mut App) -> Option<String> + 'static,
    ) -> gpui::Div {
        let input = match &self.0 {
            Buffer::Code(language, state) => Editor::new(state)
                .appearance(*language != Language::Python)
                .bordered(*language != Language::Python)
                .aria_label(language.label())
                .with_size(px(height))
                .h(relative(1.))
                .into_any_element(),
            Buffer::Expression(state) => Input::new(state)
                .aria_label(locale.label(Msg::Expression))
                .with_size(px(height))
                .into_any_element(),
        };
        let request = Rc::new(request);
        let apply = request.clone();
        let cancel = request.clone();
        let enter = self.clone();
        let escape = self.clone();
        let draft = self.clone();
        div()
            .size_full()
            .child(input)
            .capture_action(move |action: &Enter, window, cx| {
                if enter.composing(cx) {
                    cx.stop_propagation();
                } else if action.secondary {
                    cx.stop_propagation();
                    apply(&Request::Apply, window, cx);
                }
            })
            // Let Kit collapse multiple selections before closing the form.
            .capture_action(move |_: &Escape, _, cx| {
                if escape.composing(cx) {
                    cx.stop_propagation();
                }
            })
            .on_action(move |_: &Escape, window, cx| cancel(&Request::Cancel, window, cx))
            .capture_action(move |_: &Paste, window, cx| {
                // Never delegate to Kit, even on an unavailable clipboard. Its
                // Paste action would read a second, unchecked snapshot.
                cx.stop_propagation();
                if let Some(text) = read(cx)
                    && let Err(problem) = draft.paste(text, window, cx)
                {
                    request(&Request::Rejected(problem), window, cx);
                }
            })
    }
}

pub fn project_theme(dark: bool, cx: &mut App) {
    let (mode, palette) = if dark {
        (ThemeMode::Dark, Theme::DARK)
    } else {
        (ThemeMode::Light, Theme::LIGHT)
    };
    KitTheme::change(mode, None, cx);
    KitTheme::update(cx, |theme| {
        theme.font_size = px(metrics::BODY);
        theme.mono_font_size = px(metrics::BODY);
        theme.radius = px(metrics::CONTROL_RADIUS);
        let editor = &mut Arc::make_mut(&mut theme.highlight_theme).style;
        editor.editor_background = Some(rgb(palette.canvas).into());
        editor.editor_foreground = Some(rgb(palette.ink).into());
        editor.editor_gutter_background = Some(rgb(palette.panel).into());
        editor.editor_active_line = Some(rgb(palette.hover).into());
        editor.editor_line_number = Some(rgb(palette.muted).into());
        editor.editor_active_line_number = Some(rgb(palette.ink).into());
        let colors = &mut theme.colors;
        colors.background = rgb(palette.canvas).into();
        colors.foreground = rgb(palette.ink).into();
        colors.input = rgb(palette.field_edge).into();
        colors.ring = rgb(palette.focus).into();
        colors.caret = rgb(palette.ink).into();
        colors.selection = rgb(palette.selection).into();
    });
}
