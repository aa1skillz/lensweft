use super::*;
use crate::Fixture;
use gpui::{ClipboardItem, EntityInputHandler, TestAppContext, VisualTestContext};
use gpui_component::highlighter::LanguageRegistry;

fn fixture(app: &mut TestAppContext) -> (Entity<Fixture>, &mut VisualTestContext) {
    app.update(|cx| {
        gpui_component::init(cx);
        project_theme(false, cx);
    });
    let (host, cx) = app.add_window_view(Fixture::new);
    draw(cx);
    assert!(host.read_with(cx, |f, _| f.editing.is_none()));
    (host, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
}

fn editor(host: &Entity<Fixture>, cx: &mut VisualTestContext) -> Entity<EditorState> {
    host.read_with(cx, |f, _| match &f.editing.as_ref().unwrap().1.0 {
        Buffer::Code(_, e) => e.clone(),
        _ => panic!("expected code"),
    })
}

#[test]
fn only_three_grammars_and_explicit_apply() {
    let mut app = TestAppContext::single();
    let (host, cx) = fixture(&mut app);
    let registry = LanguageRegistry::singleton();
    assert_eq!(
        registry
            .languages()
            .iter()
            .filter(|s| registry.language(s).unwrap().has_grammar())
            .count(),
        3
    );
    for (index, (name, input)) in [
        ("javascript", "throw new Error('inert');"),
        ("python", "raise Exception('inert')"),
        ("json", " { \"n\": 1.00 } "),
    ]
    .into_iter()
    .enumerate()
    {
        assert!(registry.language(name).unwrap().has_grammar());
        cx.simulate_keystrokes(&format!("ctrl-{}", index + 1));
        draw(cx);
        let state = editor(&host, cx);
        assert_eq!(state.read_with(cx, |e, _| e.language_name()).as_ref(), name);
        let original = state.read_with(cx, |e, _| e.value());
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(input);
        cx.simulate_keystrokes("ctrl-4 f6 f7 f8");
        draw(cx);
        host.read_with(cx, |f, cx| {
            assert_eq!(f.editing.as_ref().unwrap().0, index);
            assert!(matches!(&f.fields[index],Source::Code(_,s) if s == original.as_ref()));
            if index == 0 {
                assert_eq!(f.fields[3].label(f.locale), "Biểu thức");
                assert!(!f.comfortable);
                assert_eq!(
                    KitTheme::global(cx).highlight_theme.style.editor_background,
                    Some(rgb(Theme::DARK.canvas).into())
                );
                assert_eq!(
                    KitTheme::global(cx).colors.caret,
                    rgb(Theme::DARK.ink).into()
                );
            }
        });
        cx.simulate_keystrokes("ctrl-enter");
        draw(cx);
        host.read_with(cx, |f, _| {
            assert!(f.editing.is_none());
            assert!(matches!(&f.fields[index],Source::Code(l,s) if l.grammar(0)==name && s==input));
        });
    }
}

#[test]
fn newline_local_undo_invalid_json_and_cancel() {
    let mut app = TestAppContext::single();
    let (host, cx) = fixture(&mut app);
    cx.simulate_keystrokes("ctrl-3");
    draw(cx);
    let state = editor(&host, cx);
    let original = state.read_with(cx, |e, _| e.value());
    cx.simulate_keystrokes("ctrl-end enter");
    assert!(state.read_with(cx, |e, _| e.value().ends_with('\n')));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(state.read_with(cx, |e, _| e.value()), original);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("broken");
    cx.simulate_keystrokes("ctrl-enter");
    host.read_with(cx, |f, _| {
        assert!(matches!(f.error, Some(Problem::Json { line: 1, .. })));
        assert!(f.editing.is_some());
    });
    cx.simulate_keystrokes("escape");
    draw(cx);
    cx.simulate_keystrokes("ctrl-3");
    draw(cx);
    assert_eq!(editor(&host, cx).read_with(cx, |e, _| e.value()), original);
}

#[test]
fn json_locations_count_graphemes_and_report_the_insertion_point_at_eof() {
    for (text, line, column) in [
        ("{\r\n\"ế👩‍💻e\u{301}\": ?\r\n}", 2, 8),
        ("{\"a\": ố}", 1, 7),
        ("{\"a\": 1,}", 1, 9),
        ("{\"x\":\"à\n\"}", 1, 8),
        ("", 1, 1),
        ("[1,\n", 2, 1),
        ("\n{\"ảnh\": ", 2, 9),
    ] {
        let error = serde_json::from_str::<serde_json::Value>(text).unwrap_err();
        assert_eq!(
            json_problem(text, &error),
            Problem::Json { line, column },
            "{text:?}"
        );
    }
}

#[test]
fn failed_apply_focuses_json_error_without_editing_or_losing_local_undo() {
    let mut app = TestAppContext::single();
    let (host, cx) = fixture(&mut app);
    cx.simulate_keystrokes("ctrl-3");
    draw(cx);
    let state = editor(&host, cx);
    let original = state.read_with(cx, |e, _| e.value());
    let invalid = "{\n\"ế👩‍💻e\u{301}\": ?\n}";
    let at = invalid.find('?').unwrap();
    cx.write_to_clipboard(ClipboardItem::new_string(invalid.into()));
    cx.simulate_keystrokes("ctrl-a ctrl-v ctrl-home f6 ctrl-enter");
    draw(cx);
    cx.update(|window, cx| assert!(state.focus_handle(cx).is_focused(window)));
    state.read_with(cx, |e, _| {
        assert_eq!(e.value().as_ref(), invalid);
        assert_eq!(e.selected_range(), at..at);
    });
    host.read_with(cx, |f, _| {
        assert_eq!(
            f.error.unwrap().message(f.locale),
            "JSON không hợp lệ ở dòng 2, cột 8."
        );
        assert!(matches!(&f.fields[2], Source::Code(Language::Json, s) if s == original.as_ref()));
    });
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(state.read_with(cx, |e, _| e.value()), original);
    cx.simulate_keystrokes("ctrl-a ctrl-v ctrl-enter delete");
    cx.simulate_input("0");
    cx.simulate_keystrokes("ctrl-enter");
    host.read_with(cx, |f, _| {
        assert!(f.editing.is_none() && f.error.is_none());
        assert_eq!(
            f.fields[2],
            Source::Code(Language::Json, invalid.replace('?', "0"))
        );
    });
}

#[test]
fn ime_owns_enter_escape_and_commit_or_cancel() {
    let mut app = TestAppContext::single();
    let (host, cx) = fixture(&mut app);
    cx.simulate_keystrokes("ctrl-1");
    draw(cx);
    let state = editor(&host, cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.update(|w, cx| {
        state.update(cx, |e, cx| {
            e.replace_and_mark_text_in_range(None, "Viê", None, w, cx)
        })
    });
    cx.write_to_clipboard(ClipboardItem::new_string("do not commit".into()));
    cx.simulate_keystrokes("ctrl-v enter ctrl-enter escape");
    host.read_with(cx, |f, cx| {
        assert!(f.editing.as_ref().unwrap().1.composing(cx));
        assert_eq!(
            f.editing.as_ref().unwrap().1.apply(cx),
            Err(Problem::Composing)
        );
    });
    cx.update(|w, cx| {
        state.update(cx, |e, cx| {
            e.replace_text_in_range(None, "Việt", w, cx);
            e.replace_and_mark_text_in_range(None, "x", None, w, cx);
            let marked = e.marked_text_range(w, cx);
            assert_eq!(marked, Some(4..5));
            e.replace_text_in_range(marked, "", w, cx);
        })
    });
    cx.simulate_keystrokes("ctrl-enter");
    assert!(host.read_with(cx, |f, _| f.fields[0]
        == Source::Code(Language::JavaScript, "Việt".into())));
}

#[test]
fn expression_stays_single_line_and_typed() {
    let mut app = TestAppContext::single();
    let (host, cx) = fixture(&mut app);
    cx.simulate_keystrokes("ctrl-4");
    draw(cx);
    cx.simulate_keystrokes("ctrl-a");
    let expression = host.read_with(cx, |f, _| match &f.editing.as_ref().unwrap().1.0 {
        Buffer::Expression(input) => input.clone(),
        _ => panic!("expected expression"),
    });
    cx.update(|w, cx| {
        expression.update(cx, |e, cx| {
            e.replace_and_mark_text_in_range(None, "gia", None, w, cx)
        })
    });
    cx.write_to_clipboard(ClipboardItem::new_string("do not commit".into()));
    cx.simulate_keystrokes("ctrl-v ctrl-enter escape");
    cx.update(|w, cx| {
        expression.update(cx, |e, cx| {
            assert!(e.is_composing());
            e.replace_text_in_range(None, "giá", w, cx);
        })
    });
    cx.simulate_input(" + 1");
    cx.write_to_clipboard(ClipboardItem::new_string("x\ny".into()));
    cx.simulate_keystrokes("ctrl-v enter");
    host.read_with(cx, |f, cx| {
        assert_eq!(f.error, Some(Problem::Expression));
        assert_eq!(
            f.editing.as_ref().unwrap().1.apply(cx),
            Ok(Source::Expression("giá + 1".into()))
        );
    });
    cx.simulate_keystrokes("ctrl-enter");
    host.read_with(cx, |f, _| {
        assert_eq!(f.fields[3], Source::Expression("giá + 1".into()))
    });
}

#[test]
fn bounds_at_open_paste_typing_and_apply() {
    let mut app = TestAppContext::single();
    let (host, cx) = fixture(&mut app);
    for source in [
        Source::Code(Language::Python, "a".repeat(SOURCE_BYTES + 1)),
        Source::Code(Language::Json, "\n".repeat(SOURCE_LINES)),
        Source::Expression("a\tb".into()),
        Source::Expression("ệ".repeat(EXPRESSION_BYTES / 3 + 1)),
    ] {
        cx.update(|w, cx| assert!(CodeDraft::open(&source, w, cx).is_err()));
    }
    host.update(cx, |f, _| {
        f.fields[1] = Source::Code(
            Language::Python,
            "# 1234567890123\n".repeat(HIGHLIGHT_BYTES / 16),
        )
    });
    cx.simulate_keystrokes("ctrl-2");
    draw(cx);
    let state = editor(&host, cx);
    let language = |cx: &mut VisualTestContext| state.read_with(cx, |e, _| e.language_name());
    assert_eq!(language(cx).as_ref(), "python");
    assert!(
        !LanguageRegistry::singleton()
            .language("plain")
            .unwrap()
            .has_grammar()
    );
    cx.simulate_input("a");
    assert_eq!(language(cx).as_ref(), "plain");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(language(cx).as_ref(), "python");
    cx.write_to_clipboard(ClipboardItem::new_string("a".repeat(SOURCE_BYTES)));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(state.read_with(cx, |e, _| e.text().len()), HIGHLIGHT_BYTES);
    cx.update(|w, cx| {
        state.update(cx, |e, cx| {
            e.replace_text_in_range(None, &"\n".repeat(SOURCE_LINES), w, cx)
        })
    });
    cx.simulate_keystrokes("ctrl-enter");
    host.read_with(cx, |f, _| {
        assert!(f.editing.is_some());
        assert_eq!(f.error, Some(Problem::Size));
    });
}

#[test]
fn only_explicit_text_command_changes_history_and_rejects_stale_target() {
    use lensweft_editor::{Action, Binding, Command, EditorSession, Id, Node, WorkflowDocument};

    // A synthetic Text field containing JSON. This exercises the existing
    // command boundary without treating a ScriptRef or Expression as Text.
    let workflow = Id::new("example").unwrap();
    let node_id = Id::new("message").unwrap();
    let body = vec![Node::Action {
        id: node_id.clone(),
        action: Action::Log {
            message: "{}".into(),
        },
    }];
    let mut session =
        EditorSession::new(WorkflowDocument::new(workflow.clone(), 7, body.clone()).unwrap());
    let mut app = TestAppContext::single();
    let (host, cx) = fixture(&mut app);
    host.update(cx, |f, _| {
        f.fields[2] = Source::Code(Language::Json, "{}".into())
    });
    cx.simulate_keystrokes("ctrl-3");
    draw(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("[1, 2]");
    cx.simulate_keystrokes("ctrl-enter");
    let command = host.read_with(cx, |f, _| {
        let Source::Code(Language::Json, text) = &f.fields[2] else {
            panic!("expected JSON")
        };
        assert_eq!(text, "[1, 2]");
        Command::SetBinding {
            workflow,
            revision: 7,
            node_id,
            binding: Binding::LogMessage(text.clone()),
        }
    });
    assert_eq!(session.undo_depth(), 0);
    assert_eq!(session.document().body(), body);
    session.dispatch(command.clone()).unwrap();
    assert_eq!(session.undo_depth(), 1);
    session.dispatch(Command::Undo).unwrap();
    assert!(matches!(
        session.dispatch(command),
        Err(lensweft_editor::EditError::StaleRevision { .. })
    ));
    assert_eq!(session.document().body(), body);
    assert_eq!(session.undo_depth(), 0);
}

#[test]
fn hero_shortcut_and_text_remain_independent() {
    use gpui::{Context, KeyBinding};
    use herogpui_components::{Input as HeroInput, InputState as HeroState};

    gpui::actions!(authoring, [SearchCommands]);
    struct Host {
        hero: Entity<HeroState>,
        draft: CodeDraft,
        searches: usize,
    }
    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .key_context("Studio")
                .on_action(cx.listener(|this, _: &SearchCommands, _, _| this.searches += 1))
                .child(HeroInput::new(&self.hero).full_width())
                .child(
                    self.draft
                        .view(Locale::En, metrics::ROW_COMPACT, |_, _, _| {
                            panic!("unexpected field request")
                        }),
                )
        }
    }
    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_component::init(cx);
        herogpui_theme::ThemeProvider::init(cx);
        cx.bind_keys([KeyBinding::new("ctrl-k", SearchCommands, Some("Studio"))]);
    });
    let initial = Source::Code(Language::JavaScript, "one".into());
    let (host, cx) = app.add_window_view(|w, cx| {
        let hero = cx.new(|cx| HeroState::new(cx));
        let draft = CodeDraft::open(&initial, w, cx).unwrap();
        draft.focus(w, cx);
        Host {
            hero,
            draft,
            searches: 0,
        }
    });
    draw(cx);
    cx.simulate_keystrokes("ctrl-k");
    cx.update(|w, cx| w.focus(&host.read(cx).hero.focus_handle(cx), cx));
    draw(cx);
    cx.simulate_input("abc");
    cx.simulate_keystrokes("backspace ctrl-k");
    host.read_with(cx, |f, cx| {
        assert_eq!(f.searches, 2);
        assert_eq!(f.hero.read(cx).value(), "ab");
        assert_eq!(f.draft.apply(cx), Ok(initial));
    });
}

#[test]
fn paste_consumes_one_snapshot_even_if_clipboard_changes_or_read_fails() {
    use std::cell::Cell;

    struct Host {
        draft: CodeDraft,
        reads: Rc<Cell<usize>>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let reads = self.reads.clone();
            self.draft.view_with_clipboard(
                Locale::En,
                metrics::ROW_COMFORTABLE,
                |_, _, _| panic!("unexpected form request"),
                move |cx| {
                    reads.set(reads.get() + 1);
                    let snapshot = cx.read_from_clipboard().and_then(|item| item.text());
                    // Any propagation to Kit would paste this later value.
                    cx.write_to_clipboard(ClipboardItem::new_string("second".into()));
                    snapshot
                },
            )
        }
    }

    let mut app = TestAppContext::single();
    app.update(gpui_component::init);
    let reads = Rc::new(Cell::new(0));
    let (host, cx) = app.add_window_view(|w, cx| {
        let draft =
            CodeDraft::open(&Source::Code(Language::JavaScript, String::new()), w, cx).unwrap();
        draft.focus(w, cx);
        Host {
            draft,
            reads: reads.clone(),
        }
    });
    draw(cx);
    let value =
        |cx: &mut VisualTestContext| host.read_with(cx, |host, cx| host.draft.apply(cx).unwrap());
    cx.simulate_input("a");
    assert!(cx.read_from_clipboard().is_none());
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(reads.get(), 1);
    assert_eq!(value(cx), Source::Code(Language::JavaScript, "a".into()));
    cx.write_to_clipboard(ClipboardItem::new_string("(".into()));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(reads.get(), 2);
    assert_eq!(value(cx), Source::Code(Language::JavaScript, "a(".into()));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(value(cx), Source::Code(Language::JavaScript, "a".into()));
}

#[test]
fn paste_multicursor_charges_all_replacements_and_undo_is_atomic() {
    let mut app = TestAppContext::single();
    let (host, cx) = fixture(&mut app);
    host.update(cx, |f, _| {
        f.fields[0] = Source::Code(Language::JavaScript, "á!b".into())
    });
    cx.simulate_keystrokes("ctrl-1");
    draw(cx);
    let state = editor(&host, cx);
    state.update(cx, |e, cx| {
        e.set_selections(vec![(3..4, false), (0..2, false)], cx)
    });
    let before = state.read_with(cx, |e, _| e.selections());
    assert_eq!(before.len(), 2);
    for text in [
        "x".repeat(SOURCE_BYTES / 2),
        "\n".repeat(SOURCE_LINES / 2),
        String::new(),
    ] {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        cx.simulate_keystrokes("ctrl-v");
        state.read_with(cx, |e, _| {
            assert_eq!(e.value().as_ref(), "á!b");
            assert_eq!(e.selections(), before);
        });
    }
    cx.write_to_clipboard(ClipboardItem::new_string("ộ".into()));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(state.read_with(cx, |e, _| e.value()).as_ref(), "ộ!ộ");
    cx.simulate_keystrokes("ctrl-z");
    state.read_with(cx, |e, _| {
        assert_eq!(e.value().as_ref(), "á!b");
        assert_eq!(e.selections(), before);
    });
    cx.update(|w, cx| assert!(state.focus_handle(cx).is_focused(w)));
    cx.write_to_clipboard(ClipboardItem::new_string("x\ny".into()));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(state.read_with(cx, |e, _| e.value()).as_ref(), "x\ny!x\ny");
}

#[test]
fn paste_refuses_readonly_or_unfocused_input() {
    let mut app = TestAppContext::single();
    let (host, cx) = fixture(&mut app);
    for key in ["ctrl-1", "ctrl-4"] {
        cx.simulate_keystrokes(key);
        draw(cx);
        let draft = host.read_with(cx, |f, _| f.editing.as_ref().unwrap().1.clone());
        cx.update(|w, cx| {
            let original = draft.apply(cx).unwrap();
            let form = host.read(cx).focus.clone();
            w.focus(&form, cx);
            draft.paste("test".into(), w, cx).unwrap();
            assert_eq!(draft.apply(cx).unwrap(), original);
            draft.focus(w, cx);
            match &draft.0 {
                Buffer::Code(_, e) => e.update(cx, |e, cx| e.set_readonly(true, cx)),
                Buffer::Expression(e) => e.update(cx, |e, cx| e.set_readonly(true, cx)),
            }
            draft.paste("test".into(), w, cx).unwrap();
            assert_eq!(draft.apply(cx).unwrap(), original);
        });
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(host.read_with(cx, |f, _| f.editing.is_none()));
    }
}

#[test]
fn paste_expression_respects_selection_byte_limit_and_undo() {
    let mut app = TestAppContext::single();
    let (host, cx) = fixture(&mut app);
    cx.simulate_keystrokes("ctrl-4");
    draw(cx);
    let value = |cx: &mut VisualTestContext| {
        host.read_with(cx, |f, cx| f.editing.as_ref().unwrap().1.apply(cx).unwrap())
    };
    let original = value(cx);
    cx.simulate_keystrokes("ctrl-a");
    let limit = "á".repeat(EXPRESSION_BYTES / 2);
    cx.write_to_clipboard(ClipboardItem::new_string(limit.clone()));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(value(cx), Source::Expression(limit.clone()));
    cx.write_to_clipboard(ClipboardItem::new_string("a".into()));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(value(cx), Source::Expression(limit));
    assert_eq!(
        host.read_with(cx, |f, _| f.error),
        Some(Problem::Expression)
    );
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(value(cx), original);
}
