use super::*;
use gpui::{TestAppContext, VisualTestContext};

fn setup(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(bind_keys);
    let (s, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(1366.), px(768.)));
    cx.run_until_parked();
    (s, cx)
}

fn pos(x: f32) -> Point<Pixels> {
    point(px(x), px(200.))
}

#[gpui::test]
fn preview_cancel_and_commit(cx: &mut TestAppContext) {
    let (s, cx) = setup(cx);
    let path = s.read_with(cx, |s, _| s.preferences.as_ref().unwrap().dir.join(FILE));
    for cancel in 0..7 {
        cx.simulate_mouse_down(pos(324.), MouseButton::Left, Default::default());
        cx.simulate_mouse_move(pos(364.), MouseButton::Left, Default::default());
        assert_eq!(s.read_with(cx, |s, _| s.workbench.drag.unwrap().live), 288);
        assert!(!path.exists());
        match cancel {
            0 => cx.simulate_keystrokes("escape"),
            1 => cx.simulate_mouse_move(pos(365.), None, Default::default()),
            2 => cx.simulate_mouse_up(pos(-20.), MouseButton::Left, Default::default()),
            3 => cx.simulate_resize(size(px(1000.), px(768.))),
            4 => cx.update(|w, c| s.update(c, |s, c| s.toggle_focus(w, c))),
            5 => cx.simulate_event(gpui::MouseExitEvent {
                position: pos(364.),
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }),
            _ => break,
        }
        cx.run_until_parked();
        assert!(
            s.read_with(cx, |s, _| s.workbench.drag.is_none()),
            "{cancel}"
        );
        cx.simulate_mouse_up(pos(364.), MouseButton::Left, Default::default());
        if cancel == 4 {
            cx.simulate_keystrokes("escape");
        }
        cx.simulate_resize(size(px(1366.), px(768.)));
        cx.run_until_parked();
        assert!(!path.exists());
    }
    cx.simulate_mouse_up(pos(364.), MouseButton::Left, Default::default());
    assert_eq!(fs::read(&path).unwrap(), b"[1,[true,288],[true,310],null]");
    cx.update(|w, c| {
        let s = s.read(c);
        assert!(s.separators[0].is_focused(w));
        assert_eq!(s.preferences.as_ref().unwrap().writes, 1);
    });
    cx.simulate_keystrokes("tab");
    cx.update(|w, c| assert!(!s.read(c).separators[0].is_focused(w)));
    cx.simulate_keystrokes("shift-tab");
    cx.update(|w, c| assert!(s.read(c).separators[0].is_focused(w)));
    cx.simulate_keystrokes("right shift-left");
    assert_eq!(
        s.read_with(cx, |s, _| s.workbench.pref(Side::Left).size),
        264
    );
    cx.simulate_keystrokes("enter enter");
    cx.simulate_click(pos(1058.), Default::default());
    cx.simulate_keystrokes("shift-left");
    assert_eq!(
        s.read_with(cx, |s, _| s.workbench.pref(Side::Right).size),
        342
    );
    cx.simulate_event(gpui::MouseDownEvent {
        position: pos(1026.),
        button: MouseButton::Left,
        modifiers: Default::default(),
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_mouse_up(pos(1026.), MouseButton::Left, Default::default());
    s.read_with(cx, |s, _| {
        assert_eq!(s.workbench.prefs, State::default().prefs);
        assert_eq!(s.preferences.as_ref().unwrap().writes, 6);
    });
}

#[gpui::test]
fn deactivation_busy_and_drawers_never_publish(cx: &mut TestAppContext) {
    let (s, cx) = setup(cx);
    cx.update(|w, c| {
        w.activate_window();
        s.update(c, |s, _| s.file_busy = true);
    });
    cx.run_until_parked();
    cx.simulate_mouse_down(pos(324.), MouseButton::Left, Default::default());
    cx.update(|_, c| {
        s.update(c, |s, _| {
            assert!(s.workbench.drag.is_none());
            s.file_busy = false;
        })
    });
    cx.simulate_mouse_down(pos(324.), MouseButton::Left, Default::default());
    cx.simulate_mouse_move(pos(394.), MouseButton::Left, Default::default());
    assert!(s.read_with(cx, |s, _| s.workbench.drag.is_some()));
    cx.deactivate_window();
    assert!(s.read_with(cx, |s, _| s.workbench.drag.is_none()));
    cx.simulate_mouse_up(pos(394.), MouseButton::Left, Default::default());
    for width in [640., 911., 1366.] {
        cx.simulate_resize(size(px(width), px(512.)));
        cx.run_until_parked();
        cx.update(|w, c| {
            s.update(c, |s, c| {
                if width < 960. {
                    s.toggle_panel(Panel::Properties, w, c);
                    s.dismiss_layout(w, c);
                }
                s.toggle_focus(w, c);
                s.toggle_panel(Panel::Actions, w, c);
                s.dismiss_layout(w, c);
                s.toggle_focus(w, c);
                assert_eq!(s.workbench, State::default());
                assert!(!s.preferences.as_ref().unwrap().dir.exists());
            })
        });
    }
}

#[gpui::test]
fn restart_preserves_intent_and_apply_only(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("Lensweft");
    let (s, cx) = setup(cx);
    cx.update(|w, c| {
        s.update(c, |s, c| {
            s.attach_preferences(Store::load(dir.clone()), c);
            assert!(!dir.exists());
            s.toggle_panel(Panel::Properties, w, c);
            s.open_settings(w, c);
        })
    });
    cx.simulate_keystrokes("tab tab tab space tab tab space escape");
    assert_eq!(
        fs::read(dir.join(FILE)).unwrap(),
        b"[1,[true,248],[false,310],null]"
    );
    cx.update(|w, c| s.update(c, |s, c| s.open_settings(w, c)));
    cx.simulate_keystrokes("tab tab tab space tab tab space tab tab enter");
    assert_eq!(
        fs::read(dir.join(FILE)).unwrap(),
        b"[1,[true,248],[false,310],[true,true]]"
    );
    cx.update(|w, c| {
        assert_eq!(s.read(c).preferences.as_ref().unwrap().writes, 2);
        let restarted = c.new(|c| Studio::new(w, c));
        restarted.update(c, |s, c| {
            s.attach_preferences(Store::load(dir.clone()), c);
            assert!(s.dark && s.comfortable);
            assert!(!s.workbench.pref(Side::Right).open);
            assert_eq!(s.preferences.as_ref().unwrap().writes, 0);
            s.toggle_panel(Panel::Properties, w, c);
            assert_eq!(s.preferences.as_ref().unwrap().writes, 1);
            assert_eq!(
                fs::read(dir.join(FILE)).unwrap(),
                b"[1,[true,248],[true,310],[true,true]]"
            );
        });
    });
}

#[gpui::test]
fn unsupported_unreadable_and_corrupt_files_are_preserved(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let file = dir.join(FILE);
    let (s, cx) = setup(cx);
    for bytes in [
        b"[2,[false,230],[true,300],null]".to_vec(),
        b"[1,[true,199],[true,300],null]".to_vec(),
        b"[1,[false,230],[true,441],null]".to_vec(),
        b"[1,[false,230],[true,300],[true,1]]".to_vec(),
        b"[1,[true,200]".to_vec(),
        vec![0xff],
        vec![b' '; LIMIT as usize + 1],
    ] {
        fs::write(&file, &bytes).unwrap();
        cx.update(|_, c| {
            s.update(c, |s, c| {
                s.workbench = State::default();
                s.attach_preferences(Store::load(dir.into()), c);
                assert!(s.error && s.preferences.is_none());
                assert_eq!(s.workbench, State::default());
                s.accept_layout(s.workbench.key_resize(Side::Left, 1, false));
                assert!(s.error);
            })
        });
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }
    let valid = b"[1,[true,200],[false,440],null]";
    fs::write(&file, valid).unwrap();
    let original = file.metadata().unwrap().permissions();
    let mut permissions = original.clone();
    permissions.set_readonly(true);
    fs::set_permissions(&file, permissions).unwrap();
    assert!(Store::load(dir.into()).is_err());
    assert_eq!(fs::read(&file).unwrap(), valid);
    fs::set_permissions(&file, original).unwrap();
    assert!(Store::load(file).is_err());
}

#[test]
fn locked_stale_and_interrupted_writers_preserve_destination() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    let open = || Store::load(dir.path().into()).unwrap();
    let mut first = open();
    let mut stale = open();
    let state = State::default();
    first.save(&state).unwrap();
    let old = fs::read(&path).unwrap();
    let next = state.key_resize(Side::Left, 1, false);
    assert!(stale.save(&next).is_err());
    let lock = File::options()
        .write(true)
        .open(dir.path().join("ui-prefs.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    assert!(first.save(&next).is_err());
    drop(lock);
    let result = first.save_with(&next, |stage, bytes| {
        stage.write_all(&bytes[..3])?;
        Err(ErrorKind::Interrupted.into())
    });
    assert!(result.is_err());
    assert_eq!(first.writes, 1);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    assert_eq!(fs::read(&path).unwrap(), old);
    let mut competing = open();
    first.save(&next).unwrap();
    assert!(competing.save(&state).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"[1,[true,256],[true,310],null]");
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(first.save(&state).is_err());
    assert!(path.is_dir());
}

#[gpui::test]
fn both_orientations_preserve_document_and_history(cx: &mut TestAppContext) {
    let (s, cx) = setup(cx);
    cx.simulate_keystrokes("a enter x enter");
    for (key, orientation) in [
        ("alt-1", Orientation::Vertical),
        ("alt-2", Orientation::Horizontal),
    ] {
        cx.simulate_keystrokes(key);
        let snapshot = |cx: &VisualTestContext| {
            s.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                (
                    d.document().clone(),
                    d.editor().history_state(),
                    d.is_dirty(),
                    d.selected.clone(),
                    d.editor().orientation(),
                    d.document().revision(),
                    #[cfg(target_os = "linux")]
                    d.workflow_bytes(),
                )
            })
        };
        let before = snapshot(cx);
        assert_eq!(before.4, orientation);
        cx.simulate_click(pos(324.), Default::default());
        cx.simulate_keystrokes("right enter");
        cx.update(|w, c| {
            s.update(c, |s, c| {
                s.toggle_panel(Panel::Properties, w, c);
                s.toggle_panel(Panel::Properties, w, c);
            })
        });
        for width in [640., 911., 1366.] {
            cx.simulate_resize(size(px(width), px(512.)));
            cx.run_until_parked();
            cx.update(|w, c| {
                s.update(c, |s, _| {
                    for locale in [Locale::En, Locale::Vi] {
                        s.locale = locale;
                        for scale in [1., 2.25] {
                            let shell = s.measure_shell(w, scale, "");
                            assert!(shell.layout.canvas.w >= crate::workbench::m::CANVAS_MIN_W);
                            assert!(shell.layout.canvas.h >= crate::workbench::m::CANVAS_MIN_H);
                        }
                    }
                })
            });
        }
        assert_eq!(before, snapshot(cx));
    }
    assert_eq!(
        s.read_with(cx, |s, _| s.preferences.as_ref().unwrap().writes),
        8
    );
}

#[gpui::test]
fn forced_inspector_during_ime_keeps_closed_preference(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler;
    let (s, cx) = setup(cx);
    cx.simulate_keystrokes("a enter x enter");
    let input = cx.update(|w, c| {
        s.update(c, |s, c| {
            s.toggle_panel(Panel::Properties, w, c);
            s.edit_message(w, c);
            let input = s.property.as_ref().unwrap().input.clone();
            input.update(c, |edit, c| {
                edit.replace_and_mark_text_in_range(Some(0..1), "Đã", None, w, c)
            });
            input
        })
    });
    cx.run_until_parked();
    cx.simulate_mouse_down(pos(1058.), MouseButton::Left, Default::default());
    cx.simulate_mouse_move(pos(960.), MouseButton::Left, Default::default());
    cx.simulate_mouse_up(pos(960.), MouseButton::Left, Default::default());
    cx.simulate_resize(size(px(911.), px(512.)));
    cx.run_until_parked();
    cx.update(|w, c| {
        let s = s.read(c);
        assert!(input.focus_handle(c).is_focused(w));
        assert!(input.read(c).is_composing());
        assert_eq!(input.read(c).value(), "Đã");
        assert!(!s.workbench.pref(Side::Right).open);
        assert_eq!(s.preferences.as_ref().unwrap().writes, 1);
        assert_eq!(
            s.preferences.as_ref().unwrap().baseline.as_deref(),
            Some(b"[1,[true,248],[false,310],null]".as_slice())
        );
    });
}

#[gpui::test]
fn read_only_workflow_allows_only_local_resize_and_stale_writer_stops(cx: &mut TestAppContext) {
    let (s, cx) = setup(cx);
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../crates/lensweft-editor/tests/fixtures/future.lwflow");
    let original = fs::read(&source).unwrap();
    // Outlive the disabled writer so the competing file can be inspected.
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    cx.update(|w, c| {
        s.update(c, |s, c| {
            s.attach_preferences(Store::load(dir.into()), c);
            s.load_file(source.clone(), w, c);
        })
    });
    cx.run_until_parked();
    cx.simulate_click(pos(1058.), Default::default());
    cx.simulate_keystrokes("left");
    let file = dir.join(FILE);
    assert_eq!(fs::read(&file).unwrap(), b"[1,[true,248],[true,318],null]");
    let other = b"[1,[false,310],[true,290],null]";
    fs::write(&file, other).unwrap();
    cx.simulate_keystrokes("right right");
    s.read_with(cx, |s, _| {
        assert!(s.document.editable().is_none());
        assert!(s.error && s.preferences.is_none());
    });
    assert_eq!(fs::read(&file).unwrap(), other);
    assert_eq!(fs::read(source).unwrap(), original);
}
