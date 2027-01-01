//! New Request Input v2 drafts only. Keep the canonical schema literal for
//! validation, leaving and insertion. Never reserialize a saved schema.
use super::{instrument::*, *};
use crate::input::StageInk;

pub(in crate::studio::file_form) struct Questions {
    schema: Entity<TextInput>,
    last: RefCell<String>,
    items: Vec<Question>,
    theme: Theme,
    locale: Locale,
}
struct Question {
    label: Entity<TextInput>,
    key: Entity<TextInput>,
    kind: FocusHandle,
    open: bool,
    boolean: bool,
    required: bool,
    more: bool,
    _watch: [gpui::Subscription; 2],
}

fn default_key(label: &str, index: usize) -> String {
    let words = label
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("_")
        .to_ascii_lowercase();
    let stem = if words.is_empty() {
        "answer".to_owned()
    } else if words.as_bytes()[0].is_ascii_digit() {
        format!("q_{words}")
    } else {
        words
    };
    let mut stem = stem;
    stem.truncate(58);
    format!("{stem}_{}", index + 1)
}

impl Questions {
    pub(in crate::studio::file_form) fn mount(
        form: &BindingForm,
        t: Theme,
        locale: Locale,
        w: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        if !one_field::lists()
            || !form.entry.request_input_insert()
            || form.edit.is_some()
            || form.changes.is_some()
            || form.batch.is_some()
        {
            return None;
        }
        let schema = form.rows.first()?.literal()?.clone();
        if !schema.read(cx).value().is_empty() || form.rows[0].field.key != "schema" {
            return None;
        }
        let mut this = Self {
            schema,
            last: RefCell::new(String::new()),
            items: vec![],
            theme: t,
            locale,
        };
        this.add(w, cx);
        Some(this)
    }
    fn add(&mut self, w: &mut Window, cx: &mut Context<Studio>) {
        if self.items.len() >= 16 {
            return;
        }
        let mut editor = |msg, ink| {
            let input = cx.new(|c| {
                let mut text = TextInput::single_line(self.theme, "", self.locale.label(msg), c)
                    .for_a_form(0.);
                text.stage_ink(ink);
                text
            });
            let watch = cx.observe_in(&input, w, |studio, input, w, c| {
                if input.read(c).is_composing() {
                    return;
                }
                if let Some(Phase::Bindings(form)) = studio.picker.as_ref().map(|p| &p.phase)
                    && let Some(questions) = &form.questions
                {
                    questions.sync(w, c);
                }
            });
            (input, watch)
        };
        let (label, a) = editor(Msg::Source("Question", "Câu hỏi"), StageInk::Main);
        let (key, b) = editor(Msg::Source("Key", "Khóa"), StageInk::Plain);
        self.items.push(Question {
            label,
            key,
            kind: cx.focus_handle().tab_stop(true),
            open: false,
            boolean: false,
            required: true,
            more: false,
            _watch: [a, b],
        });
    }
    pub(in crate::studio::file_form) fn active(&self, c: &App) -> bool {
        self.schema.read(c).value() == self.last.borrow().as_str()
    }
    pub(in crate::studio::file_form) fn inputs(&self) -> impl Iterator<Item = &Entity<TextInput>> {
        self.items
            .iter()
            .flat_map(|q| std::iter::once(&q.label).chain(q.more.then_some(&q.key)))
    }
    fn sync(&self, w: &mut Window, c: &mut Context<Studio>) {
        if !self.active(c) || self.inputs().any(|i| i.read(c).is_composing()) {
            return;
        }
        let fields = self
            .items
            .iter()
            .enumerate()
            .map(|(i, q)| {
                let label = q.label.read(c).value();
                let key = q.key.read(c).value();
                let key = if key.is_empty() {
                    default_key(label, i)
                } else {
                    key.to_owned()
                };
                let ty = if q.boolean { "Boolean" } else { "Text" };
                serde_json::json!({"key":key, "label":label, "type":ty, "required":q.required})
            })
            .collect::<Vec<_>>();
        let raw = if fields.len() == 1
            && fields[0]["label"] == ""
            && !self.items[0].boolean
            && self.items[0].required
            && self.items[0].key.read(c).value().is_empty()
        {
            String::new()
        } else {
            serde_json::json!({"schema_version":1,"fields":fields}).to_string()
        };
        self.schema
            .update(c, |input, c| input.restore_value(&raw, w, c));
        self.last.replace(raw);
        c.notify();
    }
    pub(super) fn view(&self, ui: &Instrument<'_, '_>) -> Option<AnyElement> {
        if !self.active(ui.cx) {
            return None;
        }
        let say = |en, vi| ui.locale.label(Msg::Source(en, vi));
        let mut body = column().debug_selector(|| "ask-stage".into());
        for (i, q) in self.items.iter().enumerate() {
            let action = |id: &'static str, label: &'static str| {
                button_base(ui.t, (id, i))
                    .aria_label(label)
                    .debug_selector(move || format!("{id}-{i}"))
                    .border_0()
                    .px_1()
                    .text_size(px(12.))
                    .when(id != "question-required", |d| d.child(label))
                    .on_click(ui.cx.listener(move |s, _, w, c| {
                        let Some(Phase::Bindings(f)) = s.picker.as_mut().map(|p| &mut p.phase)
                        else {
                            return;
                        };
                        let Some(list) = &mut f.questions else { return };
                        if !list.active(c) || i >= list.items.len() {
                            return;
                        }
                        let q = &mut list.items[i];
                        match id {
                            "question-required" => q.required = !q.required,
                            "question-more" => q.more = !q.more,
                            "question-remove" if list.items.len() > 1 => {
                                list.items.remove(i);
                            }
                            "question-add" if list.items.len() < 16 => {
                                list.add(w, c);
                                w.focus(&list.items.last().unwrap().label.focus_handle(c), c);
                            }
                            _ => return,
                        }
                        list.sync(w, c);
                    }))
            };

            let labels = [say("Text", "Chữ"), say("Yes / No", "Có / Không")];
            let options = labels
                .iter()
                .enumerate()
                .map(|(at, word)| {
                    Some(crate::ui::menu::Choice {
                        key: at.to_string().into(),
                        label: (*word).into(),
                        checked: at == usize::from(q.boolean),
                    })
                })
                .collect();
            let studio = ui.cx.entity().downgrade();
            let focus = q.kind.clone();
            let change = move |open: bool, value: Option<bool>, w: &mut Window, c: &mut App| {
                let _ = studio.update(c, |s, c| {
                    let Some(Phase::Bindings(f)) = s.picker.as_mut().map(|p| &mut p.phase) else {
                        return;
                    };
                    let Some(list) = &mut f.questions else {
                        return;
                    };
                    if !list.active(c) {
                        return;
                    }
                    let Some(q) = list.items.iter_mut().find(|q| q.kind == focus) else {
                        return;
                    };
                    q.open = open;
                    if let Some(b) = value {
                        q.boolean = b;
                        list.sync(w, c);
                    }
                    c.notify();
                });
            };
            let toggle = change.clone();
            let trigger = button_base(ui.t, ("question-kind", i))
                .track_focus(&q.kind)
                .aria_label(say("Answer type", "Kiểu trả lời"))
                .debug_selector(move || format!("question-kind-{i}"))
                .border_0()
                .px_1()
                .gap_1()
                .text_size(px(12.))
                .child(labels[usize::from(q.boolean)])
                .child("⌄")
                .on_click(|_, _, _| {});
            let types = crate::ui::menu::choices(
                format!("answer-kind-{i}"),
                (trigger, &q.kind),
                gpui::Anchor::TopLeft,
                q.open,
                options,
                move |open, w, c| toggle(*open, None, w, c),
                move |k, w, c| change(false, Some(k == "1"), w, c),
            );
            let switch = div()
                .flex()
                .items_center()
                .w(px(26.))
                .h(px(15.))
                .rounded_full()
                .p(px(2.))
                .bg(rgb(if q.required { ui.t.accent } else { ui.t.muted }))
                .when(q.required, |d| d.justify_end())
                .child(div().size(px(11.)).rounded_full().bg(rgb(ui.t.workspace)));
            let mut details = line().gap(px(1.)).child(
                action("question-more", "…")
                    .aria_label(say("More", "Thêm"))
                    .tooltip(crate::studio::commands::tip(ui.t, say("More", "Thêm"))),
            );
            if self.items.len() > 1 {
                details = details.child(
                    action("question-remove", "×")
                        .aria_label(say("Remove", "Xóa"))
                        .opacity(0.)
                        .group_hover("question", |d| d.opacity(1.))
                        .focus_visible(|d| d.opacity(1.)),
                );
            }
            let required = say("Required", "Bắt buộc");
            let bar = line()
                .group("question")
                .gap(px(3.))
                .child(div().min_w_0().flex_1().child(q.label.clone()))
                .child(types)
                .child(
                    action("question-required", required)
                        .tooltip(crate::studio::commands::tip(ui.t, required))
                        .child(switch),
                )
                .child(details);
            let mut card = column().gap(px(7.)).child(bar);
            if q.more {
                card = card.child(
                    line()
                        .child(say("Key", "Khóa"))
                        .child(div().flex_1().child(q.key.clone())),
                );
                if q.key.read(ui.cx).value().is_empty() {
                    card = card.child(
                        div()
                            .truncate()
                            .text_color(rgb(ui.t.muted))
                            .child(default_key(q.label.read(ui.cx).value(), i)),
                    );
                }
            }
            body = body.child(card);
            if i + 1 == self.items.len() && self.items.len() < 16 {
                body = body.child(action(
                    "question-add",
                    say("+ Add question", "+ Thêm câu hỏi"),
                ));
            }
        }
        Some(body.children(ui.errors.at("schema")).into_any_element())
    }
}

#[test]
fn wave_keys_are_bounded() {
    assert_eq!(default_key("Gift wrap?", 1), "gift_wrap_2");
    assert_eq!(default_key("?", 0), "answer_1");
    assert!(default_key(&"a".repeat(200), 15).len() <= 64);
}
