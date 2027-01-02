//! Format text: a text put together from typed words and values, in their order.
//! The finished text exists only in a run, so the form shows where each value
//! goes and never makes one up.
use super::*;
use crate::{
    catalog::Msg,
    ui::parts::{Density, Parts},
};
use gpui::{HighlightStyle, StyledText};
use lensweft_editor::{
    Bindings, Input, PriorTextTarget,
    recipe::{DateStyle, MAX_BYTES, MAX_PIECES, Piece, Pieces, Problem as Limits},
    workflow::DraftEditError,
};
use std::ops::Range;
use view::{Choices, Pick, problem_line};

pub(super) const ID: &str = lensweft_catalog::TEXT_FORMAT_ID;
pub(super) const VERSION: u32 = lensweft_catalog::TEXT_FORMAT_PIECES_VERSION;
pub(super) use crate::catalog::COMPOSE_NAME as NAME;
pub(super) const GIVES: [Gives; 1] = [Gives {
    label: Msg::Source("Name for the text", "Tên của văn bản"),
    name: Msg::Source("text", "văn bản"),
}];
/// The letters that Properties shows of a long text.
const SHOWN: usize = 400;
const CHOOSE_VALUE: Msg = Msg::Source("Choose a value", "Chọn giá trị");
const GONE: Msg = Msg::Source("Data item not found", "Không tìm thấy mục dữ liệu");
const NOTHING: Msg = Msg::Source(
    "Type some text or add a value.",
    "Hãy nhập chữ hoặc thêm một giá trị.",
);
const NO_VALUES: Msg = Msg::Source(
    "No step before this one makes a text, whole number or date yet.",
    "Phía trước chưa có bước nào tạo ra văn bản, số nguyên hay ngày.",
);
const NOT_MADE: Msg = Msg::Source(
    "No step before this one always makes this value. Choose another one.",
    "Phía trước không có bước nào chắc chắn tạo ra giá trị này. Hãy chọn giá trị khác.",
);
const TOO_LONG: Msg = Msg::Source(
    "The typed text is too long for one step. Use two steps.",
    "Phần chữ đã nhập quá dài cho một bước. Hãy dùng hai bước.",
);
const TOO_LARGE: Msg = Msg::Source(
    "The workflow would be too large to save. Take out some steps first.",
    "Quy trình sẽ quá lớn để lưu. Hãy bớt vài bước trước.",
);
const OWN_RESULT: Msg = Msg::Source(
    "The text uses this data item. Choose another one for the result.",
    "Văn bản đang dùng mục dữ liệu này. Hãy chọn mục khác cho kết quả.",
);

enum What {
    Typed(ValueField),
    Value {
        variable: Option<(Id, Scalar)>,
        /// Only a date has one, and it stays while another value is tried.
        style: DateStyle,
    },
}

struct PartRow {
    /// Stays the same when other parts go, for the ids of the controls.
    key: usize,
    what: What,
    /// Move up, Remove, the value, how a date is written.
    focus: [FocusHandle; 4],
}

struct DragPiece(FocusHandle);
struct PieceLabel(String, Theme);
impl gpui::Render for PieceLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(rgb(self.1.panel))
            .text_color(rgb(self.1.ink))
            .rounded(px(metrics::CONTROL_RADIUS))
            .p_2()
            .child(self.0.clone())
    }
}
pub(super) struct Compose {
    parts: Vec<PartRow>,
    next_key: usize,
    /// One more text, one more value.
    focus: [FocusHandle; 2],
}

fn is_this(action: &Action) -> bool {
    (action.id(), action.version()) == (ID, VERSION)
}

fn style_words(style: DateStyle) -> &'static str {
    match style {
        DateStyle::YearFirst => "2026-12-31",
        DateStyle::DayFirst => "31/12/2026",
        DateStyle::MonthFirst => "12/31/2026",
    }
}

/// What the step has saved.
fn saved_pieces(node: &CatalogAction) -> Option<Pieces> {
    match node.bindings().inputs.get("pieces") {
        Some(Input::Json(setting)) => Pieces::from_setting(setting),
        _ => None,
    }
}

/// The text with a name in the place of each value, and where the names are.
fn sketch(
    pieces: impl Iterator<Item = Piece>,
    names: &[Variable],
    locale: Locale,
) -> (String, Vec<Range<usize>>) {
    let mut text = String::new();
    let mut places = Vec::new();
    for piece in pieces {
        let start = text.len();
        let Some((id, _)) = piece.variable() else {
            if let Piece::Typed(typed) = &piece {
                text.push_str(typed);
            }
            continue;
        };
        let variable = names.iter().find(|one| one.id == *id);
        text.push('[');
        text.push_str(variable.map_or(locale.label(GONE), |one| one.name.trim()));
        if let Piece::Date(_, style) = &piece {
            text.push_str(", ");
            text.push_str(style_words(*style));
        }
        text.push(']');
        places.push(start..text.len());
    }
    (text, places)
}

/// The names stand out, so nobody takes one for a typed word.
fn sketch_view((text, places): (String, Vec<Range<usize>>), theme: Theme) -> StyledText {
    let mark = HighlightStyle {
        color: Some(rgb(theme.ink).into()),
        background_color: Some(rgb(theme.selection).into()),
        font_weight: Some(FontWeight::MEDIUM),
        ..HighlightStyle::default()
    };
    StyledText::new(text).with_highlights(places.into_iter().map(|place| (place, mark)))
}

impl Compose {
    fn new(cx: &mut Context<Studio>) -> Self {
        Self {
            parts: Vec::new(),
            next_key: 0,
            focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
        }
    }

    fn add(&mut self, piece: Option<Piece>, locale: Locale, cx: &mut Context<Studio>) {
        let what = match piece {
            Some(Piece::Typed(text)) => {
                let name = locale.label(Msg::Source("Text", "Chữ"));
                let field = ValueField::lines(&text, name, name, cx);
                field.input.update(cx, |input, _| {
                    input.stage_ink(crate::input::StageInk::Main);
                    input.set_inline_slot(true);
                });
                What::Typed(field)
            }
            Some(piece) => What::Value {
                variable: piece.variable().map(|(id, kind)| (id.clone(), kind)),
                style: match piece {
                    Piece::Date(_, style) => style,
                    _ => usual_style(locale),
                },
            },
            None => What::Value {
                variable: None,
                style: usual_style(locale),
            },
        };
        self.parts.push(PartRow {
            key: self.next_key,
            what,
            focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
        });
        self.next_key += 1;
    }

    #[cfg(test)]
    pub(super) fn show_value(&mut self, id: Id) {
        if let Some(What::Value { variable, .. }) = self.parts.first_mut().map(|row| &mut row.what)
        {
            *variable = Some((id, Scalar::Text));
        }
    }

    pub(super) fn is_composing(&self, cx: &App) -> bool {
        self.parts.iter().any(|part| match &part.what {
            What::Typed(field) => field.input.read(cx).is_composing(),
            What::Value { .. } => false,
        })
    }

    /// Each part, then the ways to add one.
    pub(super) fn blocks(&self, cx: &App) -> Vec<Vec<FocusHandle>> {
        let parts = self.parts.iter().enumerate();
        let pieces: Vec<_> = parts
            .map(|(at, part)| {
                let [up, remove, value, style] = &part.focus;
                let mut stops = Vec::new();
                match &part.what {
                    What::Typed(field) => stops.push(field.input.focus_handle(cx)),
                    What::Value { variable, .. } => {
                        stops.push(value.clone());
                        if matches!(variable, Some((_, Scalar::Date))) {
                            stops.push(style.clone());
                        }
                    }
                }
                if at > 0 {
                    stops.push(up.clone());
                }
                stops.push(remove.clone());
                stops
            })
            .collect();
        vec![pieces.into_iter().flatten().collect(), self.focus.to_vec()]
    }

    pub(super) fn part_focus(&self, key: usize, part: Part) -> Option<FocusHandle> {
        let row = self.parts.iter().find(|row| row.key == key)?;
        match part {
            Part::Column => Some(row.focus[2].clone()),
            Part::Reading => Some(row.focus[3].clone()),
            _ => None,
        }
    }

    pub(super) fn wrong_part(&self, at: usize, cx: &App) -> Option<FocusHandle> {
        let Some(row) = self.parts.get(at) else {
            return Some(self.focus[0].clone());
        };
        Some(match &row.what {
            What::Typed(field) => field.input.focus_handle(cx),
            What::Value { .. } => row.focus[2].clone(),
        })
    }

    /// The parts that say something, with their places in the list.
    /// Something of the text is there already.
    pub(super) fn has_text(&self, cx: &App) -> bool {
        self.pieces(cx).any(|(_, piece)| piece.is_some())
    }

    pub(super) fn pieces(&self, cx: &App) -> impl Iterator<Item = (usize, Option<Piece>)> {
        let parts = self.parts.iter().enumerate();
        parts.filter_map(|(at, part)| match &part.what {
            What::Typed(field) => {
                let text = field.input.read(cx).value();
                (!text.is_empty()).then(|| (at, Some(Piece::Typed(text.to_owned()))))
            }
            What::Value { variable, style } => {
                let piece = variable.clone().map(|(id, kind)| match kind {
                    Scalar::Integer => Piece::Number(id),
                    Scalar::Date => Piece::Date(id, *style),
                    _ => Piece::Text(id),
                });
                Some((at, piece))
            }
        })
    }

    pub(super) fn config(&self, locale: Locale, cx: &App) -> Result<Pieces, Problem> {
        let mut pieces = Vec::with_capacity(self.parts.len());
        for (at, piece) in self.pieces(cx) {
            pieces.push(piece.ok_or(Problem {
                at: Spot::Item(at),
                words: locale.label(CHOOSE_VALUE),
            })?);
        }
        Pieces::new(pieces).map_err(|limit| match limit {
            Limits::Limit => Problem::form(TOO_LONG, locale),
            Limits::Invalid => Problem {
                at: match self.parts.is_empty() {
                    true => Spot::Form,
                    false => Spot::Item(0),
                },
                words: locale.label(NOTHING),
            },
        })
    }
}

/// The usual way to write a day in the language of the form.
fn usual_style(locale: Locale) -> DateStyle {
    match locale {
        Locale::En => DateStyle::YearFirst,
        Locale::Vi => DateStyle::DayFirst,
    }
}

/// Text variables that a step can write to.
pub(super) fn results(draft: &Draft) -> Vec<(Id, String)> {
    let Ok(entry) = lensweft_catalog::resolve(ID, Some(VERSION)) else {
        return Vec::new();
    };
    let lensweft_catalog::Kind::Action(action) = &entry.kind else {
        return Vec::new();
    };
    let mut fields = action.fields.iter();
    let Some(field) = fields.find(|field| field.role == lensweft_catalog::Role::Output) else {
        return Vec::new();
    };
    let variables = draft.document().variables();
    let names = file_form::name_counts(variables);
    let texts = draft
        .document()
        .destinations()
        .filter(|one| one.validate_reference(field).is_ok());
    texts
        .map(|one| (one.id.clone(), file_form::variable_label(one, &names)))
        .collect()
}

impl TableForm {
    pub(super) fn compose_mut(&mut self) -> Option<&mut Compose> {
        match &mut self.kind {
            Kind::Compose(compose) => Some(compose),
            _ => None,
        }
    }
}

impl Studio {
    /// Open the form for a new step at the place of the popup, or for the saved
    /// step that the popup was opened for.
    pub(in crate::studio) fn open_compose_form(
        &mut self,
        saved: Option<&CatalogAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(pin), Some(picker)) = (DraftPin::current(self), &self.picker) else {
            return;
        };
        let place = Place {
            pin,
            slot: picker.target.slot.clone(),
            locale: picker.filter.locale,
            known: None,
        };
        let locale = place.locale;
        let mut compose = Compose::new(cx);
        match saved {
            Some(node) => {
                let Some(pieces) = saved_pieces(node) else {
                    return;
                };
                for piece in pieces.pieces() {
                    compose.add(Some(piece.clone()), locale, cx);
                }
            }
            None => compose.add(Some(Piece::Typed(String::new())), locale, cx),
        }
        let kind = Kind::Compose(Box::new(compose));
        self.show_table_form(place, kind, saved, window, cx);
    }

    /// The saved step in a popup of its own, from Properties.
    pub(in crate::studio) fn reopen_compose_form(
        &mut self,
        pin: &DraftPin,
        step: &Id,
        restore: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) || !self.may_open_form(window) || !pin.matches(self) {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        let selected = draft.selected.as_ref() == Some(step) && draft.additional_steps.is_empty();
        let Some(Node::Action { action, .. }) = draft.selected_node().filter(|_| selected) else {
            return;
        };
        let Action::Catalog(node) = action.clone() else {
            return;
        };
        let target =
            lensweft_editor::workflow::column_identity::authoring_provider::SavedTableTarget {
                workflow: draft.document().id().clone(),
                revision: draft.document().revision(),
                node_id: step.clone(),
            };
        let after = draft.target_after_selection();
        self.open_picker(after, Some(restore), true, window, cx);
        if let Some(picker) = self.picker.as_mut() {
            picker.saved_table = Some(target);
            self.open_compose_form(Some(&node), window, cx);
        }
    }

    pub(super) fn edit_with_compose_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), Problem> {
        let picker = self.picker.as_ref().expect("the form is open");
        let form = picker.table_form.as_ref().expect("the form is open");
        let locale = form.place.locale;
        let stale = || Problem::form(STALE, locale);
        let Config::Text(pieces) = form.kind.config(locale, cx)? else {
            return Err(stale());
        };
        let (texts, mut declare) = self.table_form_results(form, cx)?;
        let [result] = &texts[..] else {
            return Err(stale());
        };
        if pieces.variables().any(|(id, _)| id == result) {
            return Err(Problem {
                at: Spot::Result(0),
                words: locale.label(OWN_RESULT),
            });
        }
        if let Some(problem) = self.not_made(form, cx) {
            return Err(problem);
        }
        let setting = pieces.setting().map_err(|_| stale())?;
        let bindings = Bindings {
            inputs: [("pieces".to_owned(), Input::Json(setting))].into(),
            outputs: [("text".to_owned(), result.clone())].into(),
        };
        let action = Action::catalog(ID, VERSION, bindings).map_err(|_| stale())?;
        let saved = picker.saved_table.is_some();
        let target = picker.target.clone();
        let anchor = (!saved)
            .then(|| self.capture_insert_edit_point(&target, window))
            .flatten();
        let draft = self.document.editable_mut().ok_or_else(stale)?;
        let refused = |error| match error {
            DraftEditError::WireTooLarge => Problem::form(TOO_LARGE, locale),
            DraftEditError::Edit(_) => stale(),
        };
        match (saved, declare.pop(), action) {
            (true, None, Action::Catalog(node)) => {
                let step = draft.binding_target().ok_or_else(stale)?;
                draft
                    .set_saved_step(&step, lensweft_editor::Binding::Catalog(node))
                    .map_err(|words| Problem::form(words, locale))?;
            }
            (false, text, action) => draft
                .insert_configured_with_diagnostic(&target.slot, action, text)
                .map_err(refused)?,
            (true, ..) => return Err(stale()),
        }
        self.close_picker(window, cx);
        if let Some(anchor) = anchor {
            self.finish_insert_edit_point(anchor, window, cx);
        }
        Ok(())
    }

    /// The blocks of the settings, one for each of `Compose::blocks`.
    pub(super) fn compose_settings(
        &self,
        form: &TableForm,
        compose: &Compose,
        parts: Parts<'static>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let locale = form.place.locale;
        let theme = parts.theme;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let values = self.values_for_text(form);
        let rows = compose.parts.iter().enumerate();
        let field = div()
            .flex()
            .flex_wrap()
            .items_center()
            .flex_none()
            .gap(px(3.))
            .px_2()
            .py_1()
            .rounded(px(metrics::CONTROL_RADIUS))
            .bg(rgb(theme.panel))
            .children(
                rows.map(|(at, row)| {
                    self.compose_part(form, (at, row), &values, parts, window, cx)
                }),
            )
            .child(
                div()
                    .id("compose-end")
                    .debug_selector(|| "compose-end".into())
                    .flex_1()
                    .h(px(32.))
                    .cursor_text()
                    .on_click(cx.listener(move |s, _, w, c| {
                        s.change_table_form(w, c, |form, w, c| {
                            let Some(compose) = form.compose_mut() else {
                                return;
                            };
                            if compose.is_composing(c) {
                                return;
                            }
                            if !matches!(
                                compose.parts.last().map(|p| &p.what),
                                Some(What::Typed(_))
                            ) && compose.parts.len() < MAX_PIECES
                            {
                                compose.add(Some(Piece::Typed(String::new())), locale, c);
                            }
                            if let Some(What::Typed(field)) = compose.parts.last().map(|p| &p.what)
                            {
                                w.focus(&field.input.focus_handle(c), c);
                                field.input.update(c, |input, c| {
                                    input.caret_to_end();
                                    c.notify();
                                });
                            }
                        });
                    })),
            );
        let problem = form
            .problem
            .as_ref()
            .and_then(|p| match p.at {
                Spot::Item(at) => Some((at, p.words)),
                _ => None,
            })
            .or_else(|| {
                compose.parts.iter().enumerate().find_map(|(at, row)| {
                    // Said before Apply, except for the result, which Apply explains.
                    let What::Value {
                        variable: Some((id, _)),
                        ..
                    } = &row.what
                    else {
                        return None;
                    };
                    let result = form.result.first().and_then(|one| one.variable.as_ref());
                    let there = Some(id) == result || values.iter().any(|(known, ..)| known == id);
                    (!there).then(|| (at, locale.label(NOT_MADE)))
                })
            })
            .map(
                |(at, words)| match compose.parts.get(at).map(|part| &part.what) {
                    Some(What::Value {
                        variable: Some((id, _)),
                        ..
                    }) => {
                        let name = self
                            .compose_variable_name(id)
                            .unwrap_or_else(|| format!("{} {}", say("Part", "Phần"), at + 1));
                        format!("{name} — {words}")
                    }
                    _ => words.to_owned(),
                },
            );
        let field = div()
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .gap_1()
            .child(field)
            .children(problem.map(|words| problem_line("compose-problem", words, theme).w_full()));
        let mut blocks = vec![field.into_any_element()];
        let full = (compose.parts.len() >= MAX_PIECES).then(|| {
            say(
                "One text has at most 64 parts.",
                "Một văn bản có tối đa 64 phần.",
            )
        });
        let none = full.or(values.is_empty().then(|| locale.label(NO_VALUES)));
        let add = |piece: fn() -> Option<Piece>| {
            move |form: &mut TableForm, window: &mut Window, cx: &mut Context<Self>| {
                let Some(compose) = form.compose_mut() else {
                    return;
                };
                compose.add(piece(), locale, cx);
                let at = compose.parts.len() - 1;
                if let Some(first) = compose.wrong_part(at, cx) {
                    window.focus(&first, cx);
                }
                form.scroll.scroll_to_item(0);
            }
        };
        let [text, value] = &compose.focus;
        let more = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_x_2()
            .gap_y_1()
            .child(self.add_button(
                "compose-add-text",
                say("Text", "Chữ"),
                full,
                text,
                add(|| Some(Piece::Typed(String::new()))),
                cx,
            ))
            .child(self.add_button(
                "compose-add-value",
                say("Value", "Giá trị"),
                none,
                value,
                add(|| None),
                cx,
            ));
        let preview = compose
            .has_text(cx)
            .then(|| self.composed_side(form, compose, theme, cx));
        blocks.push(
            div()
                .flex()
                .flex_none()
                .min_w_0()
                .flex_col()
                .gap_2()
                .child(more)
                .children(preview.map(|view| div().py(px(10.)).child(view)))
                .into_any_element(),
        );
        blocks
    }

    /// The variables that a text can hold, without the one it goes to.
    pub(super) fn values_for_text(&self, form: &TableForm) -> Vec<(Id, Scalar, String)> {
        let Some(draft) = self.document.editable() else {
            return Vec::new();
        };
        let result = form.result.first().and_then(|one| one.variable.as_ref());
        let saved = self.picker.as_ref().and_then(|p| p.saved_table.as_ref());
        let place = match saved {
            Some(step) => PriorTextTarget::Saved {
                workflow: &step.workflow,
                revision: step.revision,
                node: &step.node_id,
            },
            None => PriorTextTarget::Insert(&form.place.slot),
        };
        let made = draft.editor().text_piece_sources(place);
        let made = made.unwrap_or_default();
        let variables = draft.document().variables();
        let names = file_form::name_counts(variables);
        let fit = variables
            .iter()
            .filter(|one| made.contains(&&one.id) && Some(&one.id) != result);
        fit.map(|one| {
            let label = file_form::variable_label(one, &names);
            (one.id.clone(), one.ty, label)
        })
        .collect()
    }

    /// The first part with a value that is not there for certain when the step
    /// runs.
    fn not_made(&self, form: &TableForm, cx: &App) -> Option<Problem> {
        let Kind::Compose(compose) = &form.kind else {
            return None;
        };
        let values = self.values_for_text(form);
        let lost = |piece: &Piece| {
            let variable = piece.variable();
            variable.is_some_and(|(id, _)| !values.iter().any(|(known, ..)| known == id))
        };
        let mut pieces = compose.pieces(cx);
        let (at, _) = pieces.find(|(_, piece)| piece.as_ref().is_some_and(lost))?;
        Some(Problem {
            at: Spot::Item(at),
            words: form.place.locale.label(NOT_MADE),
        })
    }

    fn compose_variable_name(&self, id: &Id) -> Option<String> {
        let variables = self.document.editable()?.document().variables();
        let one = variables.iter().find(|one| &one.id == id)?;
        Some(file_form::variable_label(
            one,
            &file_form::name_counts(variables),
        ))
    }

    fn compose_part(
        &self,
        form: &TableForm,
        (at, row): (usize, &PartRow),
        values: &[(Id, Scalar, String)],
        parts: Parts<'static>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = form.place.locale;
        let theme = parts.theme;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let key = row.key;
        let kind = match row.what {
            What::Typed(_) => say("text", "chữ"),
            What::Value { .. } => say("value", "giá trị"),
        };
        let name = format!("{} {}, {kind}", say("Part", "Phần"), at + 1);
        let [up, remove, value, style] = &row.focus;
        let width;
        let field = match &row.what {
            What::Typed(field) => {
                let text = field.input.read(cx).value();
                let system = window.text_system();
                width = (text
                    .lines()
                    .map(|line| {
                        if line.len() > 512 {
                            return 254.;
                        }
                        let run = gpui::TextRun {
                            len: line.len(),
                            font: crate::style::interface_font(),
                            color: rgb(theme.ink).into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        f32::from(
                            system
                                .shape_line(
                                    line.to_owned().into(),
                                    px(metrics::TITLE),
                                    &[run],
                                    None,
                                )
                                .width,
                        )
                    })
                    .fold(0_f32, f32::max)
                    + 5.)
                    .clamp(26., 254.);
                let selector = format!("compose-{key}-text");
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .role(Role::Group)
                    .aria_label(name.clone())
                    .child(field.input.clone())
                    .into_any_element()
            }
            What::Value {
                variable,
                style: now,
            } => {
                let id = variable.as_ref().map(|(id, _)| id);
                let chosen = id.and_then(|id| values.iter().position(|(known, ..)| known == id));
                // A value that is not offered here keeps its name.
                let words = match (id, chosen) {
                    (None, _) => locale.label(CHOOSE_VALUE).to_owned(),
                    (_, Some(at)) => values[at].2.clone(),
                    (Some(id), None) => self
                        .compose_variable_name(id)
                        .unwrap_or_else(|| locale.label(GONE).to_owned()),
                };
                width = if matches!(variable, Some((_, Scalar::Date))) {
                    254.
                } else {
                    (words.chars().count() as f32 * 8. + 73.).clamp(82., 250.)
                };
                let choices = Choices {
                    place: Open::Rule(key, Part::Column),
                    id: format!("compose-{key}-value").into(),
                    label: name.clone().into(),
                    words: words.into(),
                    chosen,
                    items: values.iter().map(|one| one.2.clone().into()).collect(),
                };
                let known: Vec<_> = values.iter().map(|(id, ty, _)| (id.clone(), *ty)).collect();
                let pick: Pick = Rc::new(move |form, choice, _, _| {
                    let rows = form.compose_mut().map(|compose| &mut compose.parts);
                    let row = rows.and_then(|rows| rows.iter_mut().find(|row| row.key == key));
                    if let Some(What::Value { variable, .. }) = row.map(|row| &mut row.what) {
                        *variable = known.get(choice).cloned();
                    }
                });
                let list = self.choice(form, choices, value, parts, pick, cx);
                let dates = matches!(variable, Some((_, Scalar::Date))).then(|| {
                    let choices = Choices {
                        place: Open::Rule(key, Part::Reading),
                        id: format!("compose-{key}-style").into(),
                        label: format!("{name}, {}", say("how to write it", "cách viết")).into(),
                        words: style_words(*now).into(),
                        chosen: DateStyle::ALL.iter().position(|one| one == now),
                        items: DateStyle::ALL.map(|one| style_words(one).into()).to_vec(),
                    };
                    let pick: Pick = Rc::new(move |form, choice, _, _| {
                        let rows = form.compose_mut().map(|compose| &mut compose.parts);
                        let row = rows.and_then(|rows| rows.iter_mut().find(|row| row.key == key));
                        if let Some(What::Value { style, .. }) = row.map(|row| &mut row.what) {
                            *style = DateStyle::ALL[choice];
                        }
                    });
                    let list = self.choice(form, choices, style, parts, pick, cx);
                    div().w(px(124.)).flex_none().child(list)
                });
                div()
                    .flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(list))
                    .children(dates)
                    .into_any_element()
            }
        };
        let earlier = (at > 0).then(|| {
            self.item_button(
                format!("compose-{key}-earlier"),
                format!("{} {name}", say("Move up", "Chuyển lên")),
                Icon::More
                    .glyph(theme.muted)
                    .with_transformation(gpui::Transformation::rotate(gpui::percentage(0.25))),
                up,
                move |form, window, cx| {
                    let Some(compose) = form.compose_mut() else {
                        return;
                    };
                    let at = compose.parts.iter().position(|row| row.key == key);
                    let Some(at) = at.filter(|at| *at > 0) else {
                        return;
                    };
                    compose.parts.swap(at, at - 1);
                    // The first part has no such button any more.
                    let row = &compose.parts[at - 1];
                    window.focus(&row.focus[usize::from(at == 1)], cx);
                    form.scroll.scroll_to_item(0);
                },
                cx,
            )
        });
        let remove_focus = remove.clone();
        let accessible = name.clone();
        let remove = self.item_button(
            format!("compose-{key}-remove"),
            format!("{} {name}", say("Remove", "Bỏ")),
            Icon::Close.glyph(theme.ink),
            remove,
            move |form, window, cx| {
                let Some(compose) = form.compose_mut() else {
                    return;
                };
                let Some(at) = compose.parts.iter().position(|row| row.key == key) else {
                    return;
                };
                compose.parts.remove(at);
                // To the part that took its place, or the one before.
                let next = compose.parts.get(at).or(compose.parts.last());
                let next = next.map_or(&compose.focus[0], |row| &row.focus[1]);
                window.focus(next, cx);
            },
            cx,
        );
        let selector = format!("compose-{key}");
        let group = SharedString::from(format!("piece-{key}"));
        let grip = earlier
            .unwrap_or_else(|| {
                div()
                    .id(("compose-grip", key))
                    .text_color(rgb(theme.muted))
                    .child("⋮")
            })
            .cursor_pointer()
            .w(px(14.))
            .min_w(px(14.))
            .px_0()
            .opacity(0.)
            .group_hover(group.clone(), |d| d.opacity(1.))
            .focus_visible(|d| d.opacity(1.))
            .on_drag(DragPiece(remove_focus.clone()), move |_, _, _, c| {
                c.new(|_| PieceLabel(name.clone(), theme))
            });
        let remove = remove
            .w(px(17.))
            .min_w(px(17.))
            .opacity(0.)
            .group_hover(group.clone(), |d| d.opacity(1.))
            .focus_visible(|d| d.opacity(1.));
        let destination = remove_focus;
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .role(Role::Group)
            .aria_label(accessible)
            .group(group)
            .w(px(width))
            .flex()
            .flex_col()
            .flex_none()
            .min_w_0()
            .rounded(px(metrics::CONTROL_RADIUS))
            .bg(rgb(theme.panel))
            .drag_over::<DragPiece>(move |d, _drag, _, _| {
                d.bg(rgb(theme.tone(crate::style::Family::Text).fill))
            })
            .on_drop(cx.listener(move |s, drag: &DragPiece, w, c| {
                s.change_table_form(w, c, |form, w, c| {
                    let Some(compose) = form.compose_mut() else {
                        return;
                    };
                    let Some(from) = compose.parts.iter().position(|p| p.focus[1] == drag.0) else {
                        return;
                    };
                    let Some(to) = compose.parts.iter().position(|p| p.focus[1] == destination)
                    else {
                        return;
                    };
                    if from == to {
                        return;
                    }
                    let part = compose.parts.remove(from);
                    w.focus(&part.focus[1], c);
                    compose.parts.insert(to, part);
                    form.scroll.scroll_to_item(0);
                });
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .relative()
                    .child(div().flex_1().min_w_0().child(field))
                    .child(
                        grip.absolute()
                            .left(px(-5.))
                            .top(px(-5.))
                            .h(px(15.))
                            .bg(rgb(theme.panel)),
                    )
                    .child(
                        remove
                            .absolute()
                            .right(px(-4.))
                            .top(px(-5.))
                            .h(px(15.))
                            .bg(rgb(theme.panel)),
                    ),
            )
    }

    /// The text as it is now, beside the settings.
    pub(super) fn composed_side(
        &self,
        form: &TableForm,
        compose: &Compose,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = form.place.locale;
        let variables = self.document.editable().map(|d| d.document().variables());
        let pieces = compose.pieces(cx).filter_map(|(_, piece)| piece);
        let (text, places) = sketch(pieces, variables.unwrap_or_default(), locale);
        let empty = text.is_empty();
        let spoken = SharedString::from(text.clone());
        // Keep an earlier value recognisable, even when its display name
        // takes a line of its own. The full name stays in the accessible text.
        let mut line = div()
            .flex()
            .flex_wrap()
            .gap_y_1()
            .min_w_0()
            .w_full()
            .items_center()
            .text_size(px(metrics::HEADING))
            .line_height(px(24.))
            .font_weight(FontWeight::SEMIBOLD);
        let mut end = 0;
        let tone = theme.tone(crate::style::Family::Text);
        for range in places {
            if range.start > end {
                line = line.child(
                    div()
                        .max_w_full()
                        .whitespace_normal()
                        .child(text[end..range.start].to_owned()),
                );
            }
            end = range.end;
            line = line.child(
                div()
                    .min_w_0()
                    .max_w_full()
                    .text_size(px(metrics::TITLE))
                    .rounded(px(metrics::CHIP_RADIUS))
                    .px_1()
                    .bg(rgb(tone.fill))
                    .text_color(rgb(tone.ink))
                    .whitespace_normal()
                    .child(text[range.start + 1..range.end - 1].to_owned()),
            );
        }
        if end < text.len() {
            line = line.child(
                div()
                    .max_w_full()
                    .whitespace_normal()
                    .child(text[end..].to_owned()),
            );
        }
        div().min_w_0().flex_none().overflow_hidden().child(
            line.id("compose-sketch")
                .debug_selector(|| "compose-sketch".into())
                .role(Role::Note)
                .aria_label(if empty {
                    locale.label(NOTHING).into()
                } else {
                    spoken
                }),
        )
    }

    /// The text of the saved step, where it goes, and the way to the form.
    pub(in crate::studio) fn saved_text_properties(
        &self,
        draft: &Draft,
        action: &Action,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let Action::Catalog(node) = action else {
            return None;
        };
        if !is_this(action) {
            return None;
        }
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let pin = DraftPin::current(self)?;
        let step = draft.selected.clone()?;
        let variables = draft.document().variables();
        let pieces = saved_pieces(node)?;
        let (mut text, mut places) = sketch(pieces.pieces().iter().cloned(), variables, locale);
        if let Some((end, _)) = text.char_indices().nth(SHOWN) {
            places.retain(|place| place.end <= end);
            text.truncate(end);
            text.push('…');
        }
        let result = node.bindings().outputs.get("text");
        let result = variables.iter().find(|one| Some(&one.id) == result);
        let result = result.map_or(locale.label(GONE), |one| one.name.trim());
        let parts = Parts::new(theme, Density::Compact);
        let open = Rc::new(
            move |studio: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                let restore = studio.edit_all_focus.clone();
                studio.reopen_compose_form(&pin, &step, restore, window, cx);
            },
        );
        let panel = div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap_2()
            .child(
                div()
                    .id("saved-text")
                    .debug_selector(|| "saved-text".into())
                    .role(Role::Note)
                    .aria_label(SharedString::from(text.clone()))
                    .min_w_0()
                    .p_2()
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .border_1()
                    .border_color(rgb(theme.border))
                    .whitespace_normal()
                    .child(sketch_view((text, places), theme)),
            )
            .child(
                parts
                    .caption(format!("{} {result}", say("Result:", "Kết quả:")))
                    .whitespace_normal(),
            )
            .child(self.edit_step_button("saved-text-edit", open, theme, cx));
        Some(panel.into_any_element())
    }

    /// Whether Properties shows "Edit text" for this step.
    pub(in crate::studio) fn offers_text_edit(&self, action: &Action) -> bool {
        is_this(action)
    }
}

const _: () = assert!(MAX_BYTES >= SHOWN);

#[cfg(test)]
mod sketch_tests {
    use super::*;

    #[test]
    fn a_sketch_marks_each_value_and_keeps_the_typed_words() {
        let id = |name: &str| Id::new(name).unwrap();
        let names = [
            ("who", "Khách hàng", Scalar::Text),
            ("due", "Hạn", Scalar::Date),
        ]
        .map(|(at, name, ty)| Variable {
            id: id(at),
            name: name.into(),
            ty,
            scope: Scope::Local,
        });
        let pieces = [
            Piece::Typed("Chào ".into()),
            Piece::Text(id("who")),
            Piece::Typed(",\nhạn ".into()),
            Piece::Date(id("due"), DateStyle::DayFirst),
            Piece::Number(id("lost")),
        ];
        let (text, places) = sketch(pieces.into_iter(), &names, Locale::Vi);
        assert_eq!(
            text,
            "Chào [Khách hàng],\nhạn [Hạn, 31/12/2026][Không tìm thấy mục dữ liệu]"
        );
        let marked: Vec<_> = places.into_iter().map(|place| &text[place]).collect();
        assert_eq!(
            marked,
            [
                "[Khách hàng]",
                "[Hạn, 31/12/2026]",
                "[Không tìm thấy mục dữ liệu]"
            ]
        );
    }
}
