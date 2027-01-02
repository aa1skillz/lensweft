//! New Request Input v2 drafts only. Keep the canonical schema literal for
//! validation, leaving and insertion. Never reserialize a saved schema.
use super::{instrument::*, *};
use crate::input::StageInk;

pub(in crate::studio::file_form) struct Questions {
    schema: Entity<TextInput>,
    last: RefCell<String>,
    items: Vec<Question>,
    add_focus: FocusHandle,
    theme: Theme,
    locale: Locale,
}
struct Question {
    label: Entity<TextInput>,
    key: Entity<TextInput>,
    kind: FocusHandle,
    open: bool,
    more_open: bool,
    more_focus: FocusHandle,
    remove_focus: FocusHandle,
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
            add_focus: cx.focus_handle().tab_stop(true),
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
            more_open: false,
            more_focus: cx.focus_handle().tab_stop(true),
            remove_focus: cx.focus_handle().tab_stop(true),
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
    // The form cycles its own handles. Keep this in visual order and leave
    // collapsed keys and unavailable actions out of both directions.
    pub(in crate::studio::file_form) fn controls(&self, cx: &App) -> Vec<FocusHandle> {
        let mut stops = Vec::new();
        for q in &self.items {
            stops.extend([
                q.label.focus_handle(cx),
                q.kind.clone(),
                q.more_focus.clone(),
            ]);
            if self.items.len() > 1 {
                stops.push(q.remove_focus.clone());
            }
            if q.more {
                stops.push(q.key.focus_handle(cx));
            }
        }
        if self.items.len() < 16 {
            stops.push(self.add_focus.clone());
        }
        stops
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
                let focus = match id {
                    "question-remove" => &q.remove_focus,
                    _ => &self.add_focus,
                };
                button_base(ui.t, (id, i))
                    .track_focus(focus)
                    .aria_label(label)
                    .debug_selector(move || format!("{id}-{i}"))
                    .border_0()
                    .px_1()
                    .text_size(px(12.))
                    .min_w(px(24.))
                    .justify_center()
                    .child(label)
                    .on_click(ui.cx.listener(move |s, _, w, c| {
                        let Some(Phase::Bindings(f)) = s.picker.as_mut().map(|p| &mut p.phase)
                        else {
                            return;
                        };
                        let Some(list) = &mut f.questions else { return };
                        if !list.active(c) || i >= list.items.len() {
                            return;
                        }

                        match id {
                            "question-remove" if list.items.len() > 1 => {
                                list.items.remove(i);
                                let next = &list.items[i.min(list.items.len() - 1)];
                                w.focus(&next.label.focus_handle(c), c);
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
                .aria_label(format!(
                    "{} {}, {}, {}",
                    say("Question", "Câu hỏi"),
                    i + 1,
                    say("answer type", "kiểu trả lời"),
                    labels[usize::from(q.boolean)]
                ))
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
            let more = say("More", "Thêm");
            let trigger = button_base(ui.t, ("question-more", i))
                .track_focus(&q.more_focus)
                .aria_label(format!("{} {}, {more}", say("Question", "Câu hỏi"), i + 1))
                .debug_selector(move || format!("question-more-{i}"))
                .size(px(26.))
                .justify_center()
                .border_0()
                .tooltip(crate::studio::commands::tip(ui.t, more))
                .child("…")
                .on_click(|_, _, _| {});
            let items = [
                ("required", say("Required", "Bắt buộc"), q.required),
                ("key", say("Show key", "Hiện khóa"), q.more),
            ]
            .into_iter()
            .map(|(key, label, checked)| {
                Some(crate::ui::menu::Choice {
                    key: key.into(),
                    label: label.into(),
                    checked,
                })
            })
            .collect();
            let studio = ui.cx.entity().downgrade();
            let focus = q.more_focus.clone();
            let modify = move |open: bool, key: Option<&str>, w: &mut Window, c: &mut App| {
                let _ = studio.update(c, |s, c| {
                    let Some(Phase::Bindings(f)) = s.picker.as_mut().map(|p| &mut p.phase) else {
                        return;
                    };
                    let Some(list) = f.questions.as_mut().filter(|list| list.active(c)) else {
                        return;
                    };
                    let Some(q) = list.items.iter_mut().find(|q| q.more_focus == focus) else {
                        return;
                    };
                    q.more_open = open;
                    match key {
                        Some("required") => {
                            q.required = !q.required;
                            list.sync(w, c);
                        }
                        Some("key") => q.more = !q.more,
                        _ => {}
                    }
                    c.notify();
                });
            };
            let toggle = modify.clone();
            let menu = crate::ui::menu::toggles(
                format!("question-options-{i}"),
                (trigger, &q.more_focus),
                gpui::Anchor::TopRight,
                q.more_open,
                items,
                move |open, w, c| toggle(*open, None, w, c),
                move |key, w, c| modify(false, Some(key), w, c),
            );
            let mut details = line().gap(px(1.)).child(menu);
            if self.items.len() > 1 {
                details = details.child(
                    action("question-remove", "×")
                        .aria_label(format!(
                            "{} {}",
                            say("Remove question", "Xóa câu hỏi"),
                            i + 1
                        ))
                        .opacity(0.)
                        .group_hover("question", |d| d.opacity(1.))
                        .focus_visible(|d| d.opacity(1.)),
                );
            }

            let bar = line()
                .group("question")
                .gap(px(3.))
                .child(div().min_w_0().flex_1().child(q.label.clone()))
                .child(types)
                .when(!q.required, |bar| {
                    bar.child(
                        div()
                            .flex_none()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(ui.t.muted))
                            .mr(px(5.))
                            .debug_selector(move || format!("question-optional-{i}"))
                            .child(say("optional", "tùy chọn")),
                    )
                })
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

#[cfg(target_os = "linux")]
#[gpui::test]
fn ask_values_tab_order(app: &mut gpui::TestAppContext) {
    use crate::ui::form_controls::field::gallery::draw as settle;
    use gpui::size;
    let id = "system.request_input";
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(1366.), px(720.)));
    let mut data: serde_json::Value =
        serde_json::from_slice(include_bytes!("../../fixtures/order-check.lwflow")).unwrap();
    data["variables"][0]["name"] = "Customer name from the previous delivery".into();
    data["variables"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"id":"answers","name":"Answers","scope":"local","type":"Record"}));
    let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&data).unwrap()).unwrap()
    else {
        panic!()
    };
    studio.update_in(cx, |s, w, c| {
        s.home = None;
        s.locale = Locale::En;
        s.apply_theme(false, c);
        s.replace_document(Document::Editable(Box::new(Draft::new(flow))), "", w, c);
        s.workbench.prefs[Side::Right as usize].open = true;
        s.workbench.prefs[Side::Right as usize].size = 340;
        w.activate_window();
        w.focus(&s.focus, c);
        let draft = s.document.editable_mut().unwrap();
        draft.selected = Some(Id::new("b").unwrap());
        let target = draft.target_after_selection();
        let Some(entry) = [2, 1]
            .into_iter()
            .find_map(|v| crate::catalog::registered_entry(id, v))
        else {
            panic!("{id}")
        };
        s.open_picker(target, w.focused(c), true, w, c);
        s.choose_entry(entry, w, c);
        c.notify();
    });

    settle(cx);
    for name in ["question-add-0", "question-more-0"] {
        let at = cx.debug_bounds(name).unwrap().center();
        cx.simulate_click(at, Default::default());
        settle(cx);
    }
    assert!(cx.debug_bounds("dropdown-menu").is_some());
    cx.simulate_keystrokes("end enter");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    settle(cx);
    let order = cx.update(|w, c| {
        let Phase::Bindings(f) = &studio.read(c).picker.as_ref().unwrap().phase else {
            panic!()
        };
        let q = f.questions.as_ref().unwrap();
        let [a, b] = q.items.as_slice() else { panic!() };
        let mut expected = vec![
            a.label.focus_handle(c),
            a.kind.clone(),
            a.more_focus.clone(),
            a.remove_focus.clone(),
            a.key.focus_handle(c),
            b.label.focus_handle(c),
            b.kind.clone(),
            b.more_focus.clone(),
            b.remove_focus.clone(),
            q.add_focus.clone(),
        ];
        expected.push(f.controls(c)[expected.len()].clone());
        w.focus(&expected[0], c);
        expected
    });
    settle(cx);
    for (key, index) in (1..order.len())
        .map(|i| ("tab", i))
        .chain((0..order.len() - 1).rev().map(|i| ("shift-tab", i)))
    {
        cx.simulate_keystrokes(key);
        settle(cx);
        cx.update(|w, _| assert!(order[index].is_focused(w), "{key} at {index}"));
    }
    // Remove a middle row and then the first. Focus follows the next label.
    for (remove, next) in [("question-remove-1", 2), ("question-remove-0", 1)] {
        let add = cx.debug_bounds("question-add-1").unwrap().center();
        cx.simulate_click(add, Default::default());
        settle(cx);
        let expected = studio.read_with(cx, |s, c| {
            let Phase::Bindings(f) = &s.picker.as_ref().unwrap().phase else {
                panic!()
            };
            f.questions.as_ref().unwrap().items[next]
                .label
                .focus_handle(c)
        });
        let at = cx.debug_bounds(remove).unwrap().center();
        cx.simulate_click(at, Default::default());
        settle(cx);
        cx.update(|w, _| assert!(expected.is_focused(w), "{remove}"));
    }
    let first = studio.read_with(cx, |s, c| {
        let Phase::Bindings(f) = &s.picker.as_ref().unwrap().phase else {
            panic!()
        };
        f.questions.as_ref().unwrap().items[0].label.focus_handle(c)
    });
    let at = cx.debug_bounds("question-remove-1").unwrap().center();
    cx.simulate_click(at, Default::default());
    settle(cx);
    cx.update(|w, c| {
        let Phase::Bindings(f) = &studio.read(c).picker.as_ref().unwrap().phase else {
            panic!()
        };
        let q = f.questions.as_ref().unwrap();
        assert_eq!(q.controls(c).len(), 4);
        assert!(first.is_focused(w));
    });
}
