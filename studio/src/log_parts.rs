//! A staged Log keeps identifiers separate from typed words. Each chip
//! separates two literal slots, including empty slots between adjacent chips.
use super::*;
use lensweft_editor::{Binding, CatalogAction, MessagePart as Part, Scalar};

pub(super) struct Editor {
    session: Rc<()>,
    visit: Rc<()>,
    words: Vec<String>,
    chips: Vec<Part>,
    active: usize,
    choices: Vec<(Part, String)>,
    open: bool,
    controls: Vec<FocusHandle>,
    _watch: gpui::Subscription,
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
    let mut label = var.name.clone();
    if vars.iter().any(|v| v.id != *id && v.name == var.name) {
        label.push_str(&format!(" ({})", id.as_str()))
    }
    if ty == Scalar::DataTable {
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

fn normalized(parts: &[Part]) -> Vec<Part> {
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
    pub(super) fn new(
        draft: &Draft,
        session: Rc<()>,
        input: &Entity<TextInput>,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let mut words = vec![String::new()];
        let mut chips = vec![];
        for part in saved(draft).unwrap_or_default() {
            if let Part::Literal(s) = part {
                words[chips.len()].push_str(s)
            } else {
                chips.push(part.clone());
                words.push(String::new())
            }
        }
        let choices: Vec<_> = draft
            .selected
            .as_ref()
            .and_then(|id| draft.editor().log_sources(id).ok())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|id| {
                let v = draft.document().variables().iter().find(|v| &v.id == id)?;
                let part = match v.ty {
                    Scalar::Text => Part::Text(id.clone()),
                    Scalar::Boolean => Part::Boolean(id.clone()),
                    Scalar::Date => Part::Date(id.clone()),
                    Scalar::Integer => Part::Integer(id.clone()),
                    Scalar::DataTable => Part::RowCount(id.clone()),
                    _ => return None,
                };
                let label = name(draft, &part, locale);
                Some((part, label))
            })
            .collect();
        let watched_input = input.clone();
        Self {
            visit: Rc::new(()),
            active: chips.len(),
            words,
            chips,
            controls: (0..2 + 2 * lensweft_editor::MAX_MESSAGE_PARTS + choices.len())
                .map(|_| cx.focus_handle().tab_stop(true))
                .collect(),
            choices,
            session,
            open: false,
            _watch: TextInput::observe_query_changes(input, cx, move |studio, cx| {
                if let Some(edit) = studio
                    .property
                    .as_mut()
                    .filter(|edit| edit.input == watched_input)
                {
                    if let Some(log) = edit.log.as_mut() {
                        log.visit = Rc::new(());
                    }
                }
                cx.notify();
            }),
        }
    }

    pub(super) fn focus_order(&self, w: &Window) -> impl Iterator<Item = &FocusHandle> {
        self.controls.iter().filter(|f| f.is_rendered(w))
    }

    fn parts(&self, value: &str) -> Vec<Part> {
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
        if saved(draft).is_some_and(|original| normalized(original) == parts) {
            return Ok(false);
        }
        let action = CatalogAction::log_parts(parts).map_err(|_| {
            locale.label(Msg::Source(
                "Shorten the message or remove some values.",
                "Hãy rút ngắn thông báo hoặc bỏ bớt giá trị.",
            ))
        })?;
        draft.set_binding(target, Binding::Catalog(action))
    }
}

#[derive(Clone, Copy)]
enum Change {
    Pick(usize),
    Remove(usize),
    Focus(usize),
    Toggle,
}

impl Studio {
    pub(super) fn log_picker_key(
        &mut self,
        accept: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(edit) = self.property.as_mut() else {
            return false;
        };
        let Some(log) = edit.log.as_mut() else {
            return false;
        };
        let input = edit.input.clone();
        let field = input.read(cx);
        if edit.cancel.is_focused(w)
            || field.is_composing()
            || (accept && !input.focus_handle(cx).is_focused(w))
        {
            return false;
        }
        let filter = field.typed_query().map(|(_, s)| s.to_lowercase());
        if !log.open && filter.is_none() {
            return false;
        }
        if accept {
            if let Some(at) = log.choices.iter().position(|(_, name)| {
                filter
                    .as_ref()
                    .is_none_or(|q| name.to_lowercase().contains(q))
            }) {
                let visit = log.visit.clone();
                self.change_log(Change::Pick(at), &input, &visit, w, cx);
            }
        } else {
            log.visit = Rc::new(());
            log.open = false;
            input.update(cx, |f, _| f.dismiss_query());
            w.focus(&input.focus_handle(cx), cx);
            cx.notify();
        }
        true
    }

    fn change_log(
        &mut self,
        change: Change,
        input: &Entity<TextInput>,
        visit: &Rc<()>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(edit) = self.property.as_mut().filter(|edit| edit.input == *input) else {
            return;
        };
        let Some(log) = edit.log.as_mut() else { return };
        let field = input.read(c);
        if !Rc::ptr_eq(visit, &log.visit) || field.is_composing() || self.file_busy {
            return;
        }
        log.visit = Rc::new(());
        log.words[log.active] = field.value().to_owned();
        let mut position = None;
        match change {
            Change::Toggle => {
                log.open = !log.open && field.typed_query().is_none();
                input.update(c, |f, _| f.dismiss_query());
                w.focus(&input.focus_handle(c), c);
                c.notify();
                return;
            }
            Change::Pick(at) => {
                let Some((part, _)) = log.choices.get(at) else {
                    return;
                };
                if log.chips.len() >= lensweft_editor::MAX_MESSAGE_PARTS {
                    edit.error = Some(self.locale.label(Msg::Source(
                        "Remove a value before inserting another.",
                        "Hãy bỏ một giá trị trước khi chèn thêm.",
                    )));
                    c.notify();
                    return;
                }
                let range = field.insertion_range();
                let caret = range.end;
                let start = field.typed_query().map_or(range.start, |(start, _)| start);
                position = Some(0);
                let tail = log.words[log.active].split_off(caret);
                log.words[log.active].truncate(start);
                log.chips.insert(log.active, part.clone());
                log.active += 1;
                log.words.insert(log.active, tail);
            }
            Change::Remove(at) if at < log.chips.len() => {
                log.chips.remove(at);
                let rest = log.words.remove(at + 1);
                position = Some(log.words[at].len());
                log.words[at].push_str(&rest);
                log.active = at;
            }
            Change::Focus(at) if at < log.words.len() => log.active = at,
            _ => return,
        }
        log.open = false;
        edit.error = None;
        input.update(c, |field, c| {
            let word = &log.words[log.active];
            field.set_inline_slot(!log.chips.is_empty());
            field.restore_slot(word, position.unwrap_or(word.len()), w, c)
        });
        w.focus(&input.focus_handle(c), c);
        c.notify()
    }

    pub(super) fn log_controls(
        &self,
        edit: &MessageEdit,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let log = edit.log.as_ref()?;
        let field = edit.input.read(cx);
        let say = |en, vi| self.locale.label(Msg::Source(en, vi));
        let control = |key: &'static str, at: usize, label: String, change: Change| {
            let input = edit.input.clone();
            let keyboard = input.clone();
            let visit = log.visit.clone();
            let key_visit = visit.clone();
            let index = match change {
                Change::Toggle => 0,
                Change::Focus(i) => 1 + 2 * i,
                Change::Remove(i) => 2 + 2 * i,
                Change::Pick(i) => 2 + 2 * lensweft_editor::MAX_MESSAGE_PARTS + i,
            };
            button(theme, (key, at))
                .track_focus(&log.controls[index])
                .key_context("ActivateChoice")
                .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| {
                    this.change_log(change, &keyboard, &key_visit, w, c)
                }))
                .debug_selector(move || format!("{key}-{at}"))
                .px_2()
                .child(label)
                .on_click(
                    cx.listener(move |this, _, w, c| this.change_log(change, &input, &visit, w, c)),
                )
        };
        let mut panel = div().flex().flex_col().gap_1();
        if !log.chips.is_empty() {
            let input = edit.input.clone();
            let visit = log.visit.clone();
            let active = log.active;
            let mut line = div()
                .id("mixed-log-field")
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
                        && input.focus_handle(c).is_focused(w)
                        && !input.read(c).is_composing()
                        && input.read(c).insertion_range() == (0..0)
                    {
                        c.stop_propagation();
                        this.change_log(Change::Remove(active - 1), &input, &visit, w, c);
                    }
                }));
            for (at, word) in log.words.iter().enumerate() {
                if at == log.active {
                    line = line.child(
                        div()
                            .min_w(px(if field.value().is_empty() { 14. } else { 98. }))
                            .flex_1()
                            .child(edit.input.clone()),
                    );
                } else {
                    let label = if word.is_empty() {
                        "…".into()
                    } else {
                        word.chars().take(64).collect()
                    };
                    line = line.child(
                        control("log-word", at, label, Change::Focus(at))
                            .aria_label(word.clone())
                            .max_w_full()
                            .h_auto()
                            .min_h(px(metrics::BUTTON))
                            .whitespace_normal(),
                    );
                }
                if let Some(part) = log.chips.get(at) {
                    let label = name(draft, part, self.locale);
                    line = line.child(
                        control("log-chip", at, format!("{label} ×"), Change::Remove(at))
                            .max_w_full()
                            .h_auto()
                            .min_h(px(metrics::BUTTON))
                            .whitespace_normal()
                            .bg(rgb(theme.selection))
                            .aria_label(format!("{} {label}", say("Remove", "Xóa"))),
                    );
                }
            }
            panel = panel.child(line);
        } else {
            panel = panel.child(edit.input.clone());
        }
        let filter = field.typed_query().map(|(_, q)| q.to_lowercase());
        // Preserve the literal editor’s Tab → Cancel → Apply order without data.
        if log.choices.is_empty() && log.chips.is_empty() && filter.is_none() {
            return Some(panel);
        }
        let mut tools = div().flex().flex_wrap().gap_1().child(control(
            "log-insert",
            0,
            say("+ Insert data", "+ Chèn dữ liệu").into(),
            Change::Toggle,
        ));
        if log.open || filter.is_some() {
            let mut list = div()
                .id("log-choices")
                .max_h(px(168.))
                .overflow_y_scroll()
                .flex()
                .flex_col();
            let mut found = false;
            for (at, (_, label)) in log.choices.iter().enumerate() {
                if filter
                    .as_ref()
                    .is_none_or(|q| label.to_lowercase().contains(q))
                {
                    found = true;
                    list = list.child(
                        control("log-choice", at, label.clone(), Change::Pick(at)).flex_none(),
                    );
                }
            }
            if !found {
                list = list.child(say("No matching data", "Không có dữ liệu phù hợp"))
            }
            panel = panel.child(tools).child(list);
        } else {
            if let Some((at, (_, label))) = log
                .choices
                .iter()
                .enumerate()
                .rev()
                .find(|(_, (part, _))| !log.chips.contains(part))
            {
                tools = tools.child(
                    control("log-suggestion", at, label.clone(), Change::Pick(at))
                        .bg(rgb(theme.selection)),
                );
            }
            panel = panel.child(tools).child(
                div()
                    .text_color(rgb(theme.muted))
                    .child(say("Type { to find data", "Gõ { để tìm dữ liệu")),
            );
        }
        if !log.chips.is_empty() {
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
        Some(panel)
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
