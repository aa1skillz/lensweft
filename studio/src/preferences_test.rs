use super::*;
use gpui::{TestAppContext, VisualTestContext};

fn setup(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(bind_keys);
    let (s, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(1366.), px(768.)));
    cx.run_until_parked();
    (s, cx)
}

fn snapshot(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn pos(x: f32) -> Point<Pixels> {
    point(px(x), px(200.))
}

fn splitter_bounds(cx: &mut VisualTestContext, side: Side) -> Bounds<Pixels> {
    let selector = match side {
        Side::Left => "left-splitter",
        Side::Right => "right-splitter",
        Side::Bottom => unreachable!("only side panels have splitters"),
    };
    cx.run_until_parked();
    cx.debug_bounds(selector).expect(selector)
}

#[gpui::test]
fn preview_cancel_and_commit(cx: &mut TestAppContext) {
    let (s, cx) = setup(cx);
    let path = s.read_with(cx, |s, _| s.preferences.as_ref().unwrap().dir.join(FILE));
    for cancel in 0..7 {
        cx.simulate_mouse_down(pos(260.), MouseButton::Left, Default::default());
        cx.simulate_mouse_move(pos(300.), MouseButton::Left, Default::default());
        assert_eq!(s.read_with(cx, |s, _| s.workbench.drag.unwrap().live), 288);
        assert!(!path.exists());
        match cancel {
            0 => cx.simulate_keystrokes("escape"),
            1 => cx.simulate_mouse_move(pos(301.), None, Default::default()),
            2 => cx.simulate_mouse_up(pos(-20.), MouseButton::Left, Default::default()),
            3 => cx.simulate_resize(size(px(1000.), px(768.))),
            4 => cx.update(|w, c| s.update(c, |s, c| s.toggle_focus(w, c))),
            5 => cx.simulate_event(gpui::MouseExitEvent {
                position: pos(300.),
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
        cx.simulate_mouse_up(pos(300.), MouseButton::Left, Default::default());
        if cancel == 4 {
            cx.simulate_keystrokes("escape");
        }
        cx.simulate_resize(size(px(1366.), px(768.)));
        cx.run_until_parked();
        assert!(!path.exists());
    }
    cx.simulate_mouse_up(pos(300.), MouseButton::Left, Default::default());
    assert_eq!(
        snapshot(&path),
        json!({"version":1,"docks":{"left":{"open":true,"size":288},"right":{"open":true,"size":340}}})
    );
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
    cx.simulate_keystrokes("home");
    assert_eq!(
        s.read_with(cx, |s, _| s.workbench.pref(Side::Left).size),
        248
    );
    cx.simulate_keystrokes("enter");
    let right = splitter_bounds(cx, Side::Right).center();
    cx.simulate_click(right, Default::default());
    cx.update(|w, c| assert!(s.read(c).separators[Side::Right as usize].is_focused(w)));
    cx.simulate_keystrokes("shift-left");
    assert_eq!(
        s.read_with(cx, |s, _| s.workbench.pref(Side::Right).size),
        392
    );
    let right = splitter_bounds(cx, Side::Right).center();
    cx.simulate_event(gpui::MouseDownEvent {
        position: right,
        button: MouseButton::Left,
        modifiers: Default::default(),
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_mouse_up(right, MouseButton::Left, Default::default());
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
    cx.simulate_mouse_down(pos(260.), MouseButton::Left, Default::default());
    cx.update(|_, c| {
        s.update(c, |s, _| {
            assert!(s.workbench.drag.is_none());
            s.file_busy = false;
        })
    });
    cx.simulate_mouse_down(pos(260.), MouseButton::Left, Default::default());
    cx.simulate_mouse_move(pos(330.), MouseButton::Left, Default::default());
    assert!(s.read_with(cx, |s, _| s.workbench.drag.is_some()));
    cx.deactivate_window();
    assert!(s.read_with(cx, |s, _| s.workbench.drag.is_none()));
    cx.simulate_mouse_up(pos(330.), MouseButton::Left, Default::default());
    cx.update(|w, _| w.activate_window());
    for width in [640., 911., 1366.] {
        cx.simulate_resize(size(px(width), px(512.)));
        cx.run_until_parked();
        if width < 960. {
            cx.simulate_keystrokes("ctrl-alt-b");
            cx.run_until_parked();
            assert!(cx.debug_bounds("properties-head").is_some());
            s.read_with(cx, |s, _| {
                assert_eq!(s.workbench.drawer, None);
                assert_eq!(s.workbench.persisted, 0);
                assert!(!s.preferences.as_ref().unwrap().dir.exists());
            });
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(cx.debug_bounds("properties-head").is_none());
        }
        cx.simulate_keystrokes("ctrl-alt-f ctrl-b");
        s.read_with(cx, |s, _| {
            assert!(s.workbench.focus);
            assert_eq!(s.workbench.drawer, Some(Side::Left));
        });
        cx.simulate_keystrokes("escape");
        s.read_with(cx, |s, _| {
            assert!(s.workbench.focus && s.workbench.drawer.is_none());
        });
        cx.simulate_keystrokes("escape");
        s.read_with(cx, |s, _| {
            assert_eq!(s.workbench, State::default());
            assert!(!s.preferences.as_ref().unwrap().dir.exists());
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
    cx.simulate_keystrokes("tab space tab tab space tab tab space escape");
    let path = dir.join(FILE);
    assert_eq!(
        snapshot(&path),
        json!({"version":1,"docks":{"left":{"open":true,"size":248},"right":{"open":false,"size":340}}})
    );
    assert_eq!(s.read_with(cx, |s, _| s.locale), Locale::En);
    cx.update(|w, c| s.update(c, |s, c| s.open_settings(w, c)));
    cx.simulate_keystrokes("tab space tab tab space tab tab space tab tab enter");
    assert_eq!(
        snapshot(&path),
        json!({"version":1,"docks":{"left":{"open":true,"size":248},"right":{"open":false,"size":340}},"locale":"vi","theme":"dark","density":"comfortable"})
    );
    cx.update(|w, c| {
        assert_eq!(s.read(c).preferences.as_ref().unwrap().writes, 2);
        let restarted = c.new(|c| Studio::new(w, c));
        restarted.update(c, |s, c| {
            s.attach_preferences(Store::load(dir.clone()), c);
            assert!(s.dark && s.comfortable);
            assert_eq!(s.locale, Locale::Vi);
            assert!(!s.workbench.pref(Side::Right).open);
            assert_eq!(s.preferences.as_ref().unwrap().writes, 0);
            s.toggle_panel(Panel::Properties, w, c);
            assert_eq!(s.preferences.as_ref().unwrap().writes, 1);
            assert_eq!(snapshot(&path)["docks"]["right"]["open"], true);
            assert_eq!(snapshot(&path)["locale"], "vi");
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
        br#"{"version":2,"leftWidth":250}"#.to_vec(),
        br#"{"version":1,"docks":{"left":{"size":250},"right":{"size":481}}}"#.to_vec(),
        br#"{"version":1,"docks":{"left":{"open":"false"}}}"#.to_vec(),
        br#"{"version":1,"locale":"zz"}"#.to_vec(),
        b"[2,[false,230],[true,300],null]".to_vec(),
        b"[1,[true,199],[true,300],null]".to_vec(),
        b"[1,[false,230],[true,481],null]".to_vec(),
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
                assert!(s.error && s.preference_access() != Access::Writable);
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
    cx.update(|_, c| {
        s.update(c, |s, c| {
            s.attach_preferences(Store::load(dir.into()), c);
            assert_eq!(s.preference_access(), Access::ReadOnly);
            assert_eq!(s.workbench.pref(Side::Left).size, 200);
            assert!(!s.workbench.pref(Side::Right).open);
            s.accept_layout(s.workbench.key_resize(Side::Left, 1, false));
        })
    });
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
    assert_eq!(snapshot(&path)["docks"]["left"]["size"], 256);
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(first.save(&state).is_err());
    assert!(path.is_dir());
}

#[gpui::test]
fn both_orientations_preserve_document_and_history(cx: &mut TestAppContext) {
    let (s, cx) = setup(cx);
    cx.simulate_keystrokes("a l o g enter x enter");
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
        cx.simulate_click(pos(260.), Default::default());
        cx.simulate_keystrokes("right enter");
        cx.simulate_keystrokes("ctrl-alt-b ctrl-alt-b");
        for width in [640., 911., 1366.] {
            cx.simulate_resize(size(px(width), px(512.)));
            cx.run_until_parked();
            let canvas = cx.debug_bounds("designer-scroll").unwrap();
            let tabs = cx.debug_bounds("properties-head").unwrap();
            // It goes on under the panel. What it has for the flow does not.
            assert_eq!(canvas.right(), px(width));
            let free = cx.update(|w, c| {
                s.read(c)
                    .measure_shell(w, c.text_scale_factor())
                    .layout
                    .canvas
            });
            // In a small window the form has the room of all of it.
            if !cx.update(|w, _| Studio::compact(w)) {
                assert!(px((free.x + free.w) as f32) <= tabs.left());
            }
            cx.update(|w, c| {
                s.update(c, |s, _| {
                    for locale in [Locale::En, Locale::Vi] {
                        s.locale = locale;
                        for scale in [1., 2.25] {
                            let shell = s.measure_shell(w, scale);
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
    cx.simulate_keystrokes("a l o g enter x enter");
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
    let right = splitter_bounds(cx, Side::Right).center();
    cx.simulate_mouse_down(right, MouseButton::Left, Default::default());
    cx.update(|w, c| {
        assert!(s.read(c).workbench.drag.is_none());
        assert!(input.focus_handle(c).is_focused(w));
    });
    let moved = right - point(px(98.), px(0.));
    cx.simulate_mouse_move(moved, MouseButton::Left, Default::default());
    cx.simulate_mouse_up(moved, MouseButton::Left, Default::default());
    cx.simulate_resize(size(px(911.), px(512.)));
    cx.run_until_parked();
    cx.update(|w, c| {
        let s = s.read(c);
        assert!(input.focus_handle(c).is_focused(w));
        assert!(input.focus_handle(c).is_rendered(w));
        assert!(input.read(c).is_composing());
        assert_eq!(input.read(c).value(), "Đã");
        assert!(!s.workbench.pref(Side::Right).open);
        assert_eq!(s.preferences.as_ref().unwrap().writes, 1);
        assert_eq!(
            snapshot(&s.preferences.as_ref().unwrap().dir.join(FILE))["docks"]["right"],
            json!({"open": false, "size": 340})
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
    let right = splitter_bounds(cx, Side::Right).center();
    cx.simulate_click(right, Default::default());
    cx.update(|w, c| {
        let s = s.read(c);
        assert!(s.document.editable().is_none());
        assert!(s.separators[Side::Right as usize].is_focused(w));
    });
    cx.simulate_keystrokes("left");
    let file = dir.join(FILE);
    assert_eq!(snapshot(&file)["docks"]["right"]["size"], 348);
    let other = b"[1,[false,310],[true,290],null]";
    fs::write(&file, other).unwrap();
    cx.simulate_keystrokes("right right");
    s.read_with(cx, |s, _| {
        assert!(s.document.editable().is_none());
        assert!(s.error && s.preference_access() == Access::Conflict);
        assert_eq!(s.workbench.pref(Side::Right).size, 352);
        assert_eq!(s.preferences.as_ref().unwrap().writes, 1);
    });
    assert_eq!(fs::read(&file).unwrap(), other);
    assert_eq!(fs::read(source).unwrap(), original);
}

#[gpui::test]
fn legacy_reads_without_migration_until_locale_only_apply(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(FILE);
    let tuple = b"[1,[false,270],[true,350],[true,false]]";
    fs::write(&path, tuple).unwrap();
    let (s, cx) = setup(cx);
    cx.update(|w, c| {
        s.update(c, |s, c| {
            s.attach_preferences(Store::load(temp.path().into()), c);
            assert!(s.dark && !s.comfortable);
            assert!(!s.workbench.pref(Side::Left).open);
            s.open_settings(w, c);
        })
    });
    cx.simulate_keystrokes("tab space escape");
    assert_eq!(fs::read(&path).unwrap(), tuple);
    cx.update(|w, c| s.update(c, |s, c| s.open_settings(w, c)));
    cx.simulate_keystrokes("tab space shift-tab shift-tab enter");
    assert_eq!(
        snapshot(&path),
        json!({"version":1,"locale":"vi","docks":{"left":{"open":false,"size":270},"right":{"open":true,"size":350}},"theme":"dark","density":"compact"})
    );
    assert_eq!(
        s.read_with(cx, |s, _| s.preferences.as_ref().unwrap().writes),
        1
    );
}

#[gpui::test]
fn close_only_placement_preserves_extensions(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(FILE);
    let old = json!({"version":1,"locale":"vi","plugin":{"options":[1,true,"value"]},"docks":{"left":{"future":42}},
        "window":{"x":10,"y":20,"width":800,"height":600,"extra":42}});
    fs::write(&path, old.to_string()).unwrap();
    let (s, cx) = setup(cx);
    cx.update(|w, c| {
        s.update(c, |s, c| {
            s.attach_preferences(Store::load(temp.path().into()), c);
            s.preferences.as_mut().unwrap().initial = Some(w.window_bounds());
            assert!(s.should_close(w, c));
        })
    });
    cx.simulate_resize(size(px(911.), px(512.)));
    cx.run_until_parked();
    assert_eq!(snapshot(&path), old);
    cx.update(|w, c| {
        s.update(c, |s, c| {
            s.accept_layout(s.workbench.key_resize(Side::Right, 1, false));
            assert_eq!(snapshot(&path)["window"], old["window"]);
            assert!(s.should_close(w, c));
            assert_eq!(s.preferences.as_ref().unwrap().writes, 2);
        })
    });
    let next = snapshot(&path);
    assert_eq!(next["window"]["width"].as_f64(), Some(911.));
    assert_eq!(next["window"]["height"].as_f64(), Some(512.));
    assert_eq!(next["window"]["extra"], 42);
    assert_eq!(next["plugin"], old["plugin"]);
    assert_eq!(next["docks"]["left"]["future"], 42);
    assert_eq!(next["locale"], "vi");
}

#[gpui::test]
fn corrupt_needs_explicit_recovery_and_preserves_original(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(FILE);
    let bad = b"{truncated";
    fs::write(&path, bad).unwrap();
    let (s, cx) = setup(cx);
    cx.update(|w, c| {
        s.update(c, |s, c| {
            s.attach_preferences(Store::load(temp.path().into()), c);
            assert_eq!(s.preference_access(), Access::Corrupt);
            s.set_status("Other message", false);
            s.accept_layout(s.workbench.key_resize(Side::Left, 1, false));
            assert!(!s.error);
            s.open_settings(w, c);
        })
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(fs::read(&path).unwrap(), bad);
    assert!(!temp.path().join(BACKUP).exists());
    cx.update(|w, c| s.update(c, |s, c| s.open_settings(w, c)));
    cx.simulate_keystrokes("shift-tab shift-tab shift-tab enter");
    assert_eq!(fs::read(temp.path().join(BACKUP)).unwrap(), bad);
    assert_eq!(snapshot(&path), json!({"version":1}));
    assert_eq!(
        s.read_with(cx, |s, _| s.preference_access()),
        Access::Writable
    );
    assert_eq!(
        s.read_with(cx, |s, _| s.workbench.prefs),
        State::default().prefs
    );
}

#[test]
fn no_reset_on_new_version_backup_collision_or_changed_baseline() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(FILE);
    let backup = temp.path().join(BACKUP);
    let open = || Store::load(temp.path().into()).unwrap();
    let newer = br#"{"version":7,"locale":"en"}"#;
    fs::write(&path, newer).unwrap();
    assert_eq!(open().reset(), Err(Access::Unsupported));
    assert_eq!(fs::read(&path).unwrap(), newer);
    fs::write(&path, b"bad").unwrap();
    let mut stale = open();
    fs::write(&path, b"another").unwrap();
    assert_eq!(stale.reset(), Err(Access::Conflict));
    assert!(!backup.exists());
    fs::write(&backup, b"reserved").unwrap();
    assert_eq!(open().reset(), Err(Access::BackupFailed));
    assert_eq!(fs::read(&backup).unwrap(), b"reserved");
    assert_eq!(fs::read(&path).unwrap(), b"another");
}

#[test]
fn ambiguous_and_invalid_snapshots_do_not_enable_writes() {
    for bytes in [
        br#"{"version":2,"version":1}"#.as_slice(),
        br#"{"version":1,"ext":{"x":true,"x":false}}"#,
    ] {
        assert_eq!(decode(bytes), Err(Access::Unsupported));
    }
    let valid = json!({"version":1,"extension":{"key:with:colon":"a quote \" and :"}});
    assert_eq!(decode(&serde_json::to_vec(&valid).unwrap()).unwrap(), valid);
    for bad in [
        json!({"version":1,"window":{"x":1,"y":0,"width":-1,"height":800}}),
        json!({"version":1,"window":true}),
        json!({"version":1,"docks":{"left":{"size":250.5}}}),
    ] {
        assert_eq!(
            decode(&serde_json::to_vec(&bad).unwrap()),
            Err(Access::Corrupt)
        );
    }
}

#[test]
fn too_large_after_edit_or_race_during_staging_preserves_file() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(FILE);
    let baseline = json!({"version":1,"extension":"x".repeat(LIMIT as usize-40)}).to_string();
    fs::write(&path, &baseline).unwrap();
    let mut store = Store::load(temp.path().into()).unwrap();
    assert_eq!(store.save(&State::default()), Err(Access::Failed));
    assert_eq!(fs::read_to_string(&path).unwrap(), baseline);
    fs::write(&path, b"{\"version\":1}").unwrap();
    let mut store = Store::load(temp.path().into()).unwrap();
    let other = b"{\"version\":2}";
    let result = store.save_with(&State::default(), |stage, bytes| {
        stage.write_all(bytes)?;
        fs::write(&path, other)
    });
    assert_eq!(result, Err(Access::Conflict));
    assert_eq!(fs::read(&path).unwrap(), other);
}

#[gpui::test]
fn splitter_has_nine_dip_hit_target_on_both_sides(cx: &mut TestAppContext) {
    let (s, cx) = setup(cx);
    for side in [Side::Left, Side::Right] {
        let bounds = splitter_bounds(cx, side);
        assert_eq!(bounds.size.width, px(9.), "{side:?}");
        for offset in -1..=9 {
            let p = point(bounds.left() + px(offset as f32 + 0.5), bounds.center().y);
            cx.simulate_mouse_down(p, MouseButton::Left, Default::default());
            let hit = s.read_with(cx, |s, _| s.workbench.drag.map(|d| d.side));
            assert_eq!(
                hit,
                (0..9).contains(&offset).then_some(side),
                "{side:?} offset {offset}"
            );
            cx.simulate_mouse_up(p, MouseButton::Left, Default::default());
        }
    }
    assert_eq!(
        s.read_with(cx, |s, _| s.preferences.as_ref().unwrap().writes),
        0
    );
}

#[gpui::test]
fn cancelled_close_and_busy_lock_leave_session_edits_intact(cx: &mut TestAppContext) {
    let (s, cx) = setup(cx);
    let dir = s.read_with(cx, |s, _| s.preferences.as_ref().unwrap().dir.clone());
    cx.simulate_keystrokes("alt-2");
    assert!(!cx.simulate_close());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(!dir.exists());
    fs::create_dir_all(&dir).unwrap();
    let lock = File::create(dir.join("ui-prefs.lock")).unwrap();
    lock.try_lock().unwrap();
    cx.update(|w, c| s.update(c, |s, c| s.open_settings(w, c)));
    cx.simulate_keystrokes("tab space shift-tab shift-tab enter");
    drop(lock);
    cx.update(|_, c| {
        s.update(c, |s, _| {
            assert_eq!(s.preference_access(), Access::Conflict);
            assert!(s.error && s.settings.is_none());
            assert_eq!(s.locale, Locale::Vi);
            s.set_status("Other message", false);
            s.accept_layout(s.workbench.key_resize(Side::Left, 1, false));
            assert!(!s.error);
        })
    });
    assert!(!dir.join(FILE).exists());
}

#[gpui::test]
fn language_commit_restart_and_cancel_are_presentation_only(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("Lensweft");
    let file = dir.join(FILE);
    fs::create_dir(&dir).unwrap();
    let initial = br#"{"version":1,"locale":"vi","extension":{"v":3}}"#;
    fs::write(&file, initial).unwrap();
    let (studio, cx) = setup(cx);
    let before = cx.update(|w, c| {
        studio.update(c, |s, c| {
            s.attach_preferences(Store::load(dir.clone()), c);
            assert_eq!(s.locale, Locale::Vi);
            assert_eq!(s.status_text().as_ref(), Locale::Vi.label(Msg::SampleHint));
            s.open_settings(w, c);
            s.document.editable().unwrap().document().clone()
        })
    });
    cx.simulate_keystrokes("shift-tab space escape");
    assert_eq!(fs::read(&file).unwrap(), initial);
    cx.update(|w, c| {
        studio.update(c, |s, c| {
            assert_eq!(s.locale, Locale::Vi);
            s.open_settings(w, c);
        })
    });
    cx.simulate_keystrokes("shift-tab space shift-tab enter");
    assert_eq!(snapshot(&file)["locale"], "en");
    assert_eq!(snapshot(&file)["extension"], json!({"v":3}));
    cx.update(|w, c| {
        let s = studio.read(c);
        assert_eq!(s.locale, Locale::En);
        assert_eq!(s.status_text().as_ref(), Locale::En.label(Msg::SampleHint));
        assert_eq!(&before, s.document.editable().unwrap().document());
        assert!(!s.document.editable().unwrap().editor().can_undo());
        let reopened = c.new(|c| Studio::new(w, c));
        reopened.update(c, |s, c| {
            s.locale = Locale::Vi;
            s.attach_preferences(Store::load(dir.clone()), c);
            assert_eq!(s.locale, Locale::En);
            assert_eq!(s.preferences.as_ref().unwrap().writes, 0);
        });
    });
}

#[gpui::test]
fn run_presentation_preview_is_localized_cancelable_and_never_launches_or_remembers(
    cx: &mut TestAppContext,
) {
    use super::super::run_presentation as run;

    cx.update(crate::input::bind_keys);
    let (studio, cx) = setup(cx);
    let (path, before) = studio.read_with(cx, |s, _| {
        (
            s.preferences.as_ref().unwrap().dir.join(FILE),
            s.document.editable().unwrap().workflow_bytes(),
        )
    });
    cx.simulate_resize(size(px(352.), px(320.)));
    cx.simulate_accessibility_activation();

    for (locale, dark) in [(Locale::En, false), (Locale::Vi, true)] {
        studio.update(cx, |s, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            c.notify();
        });
        cx.run_until_parked();
        // Use the real workflow menu: Settings and Help stand below
        // the run settings, so it is two up from the end.
        cx.update(|w, c| w.focus(&studio.read(c).file_trigger.clone(), c));
        cx.simulate_keystrokes("enter end up up enter");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let page = s.settings.as_ref().unwrap();
            assert_eq!(page.run.default, PresentationPreference::Ask);
            assert!(page.controls[0].is_focused(w));
        });

        // Stage a different default before previewing; its own changes must
        // neither alter the pending default nor write it to the store.
        cx.simulate_keystrokes("tab space tab tab enter");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let page = s.settings.as_ref().unwrap();
            let preview = page.run.preview.as_ref().unwrap();
            assert_eq!(page.run.default, PresentationPreference::Visible);
            assert_eq!(preview.mode, None);
            assert!(!preview.remember);
            assert!(page.controls[0].is_focused(w));
            let json: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let nodes = json["nodes"].as_object().unwrap();
            for (role, label) in [
                ("Dialog", locale.label(Msg::RunPresentationPreview)),
                (
                    "RadioButton",
                    locale.label(Msg::RunPresentationWithController),
                ),
                ("CheckBox", locale.label(Msg::RunPresentationRemember)),
            ] {
                assert!(
                    nodes
                        .values()
                        .any(|n| n["aria"]["role"] == role && n["aria"]["label"] == label),
                    "missing {locale:?} {role} {label}"
                );
            }
        });

        cx.simulate_keystrokes("space tab enter tab enter f5 ctrl-s ctrl-z");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let page = s.settings.as_ref().unwrap();
            let preview = page.run.preview.as_ref().unwrap();
            assert_eq!(preview.mode, Some(run::RunPresentation::Visible));
            assert!(preview.remember);
            assert!(page.controls[run::REMEMBER].is_focused(w));
            assert!(!s.file_busy && s.test_panel.is_none());
        });
        #[cfg(debug_assertions)]
        {
            let dialog = cx.debug_bounds("run-presentation-preview").unwrap();
            for id in [
                "run-preview-remember",
                "run-preview-cancel",
                "run-preview-unavailable",
            ] {
                let bounds = cx.debug_bounds(id).unwrap();
                assert!(
                    bounds.left() >= dialog.left() && bounds.right() <= dialog.right(),
                    "{id} overflows horizontally"
                );
                assert!(
                    bounds.top() >= dialog.top() && bounds.bottom() <= dialog.bottom(),
                    "{id} overflows vertically"
                );
            }
        }

        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let page = s.settings.as_ref().unwrap();
            assert!(page.run.preview.is_none());
            assert!(page.controls[run::PREVIEW].is_focused(w));
            assert_eq!(page.run.default, PresentationPreference::Visible);
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.settings.is_none() && s.file_trigger.is_focused(w));
            assert_eq!(s.run_presentation_preference(), PresentationPreference::Ask);
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        });
        assert!(!path.exists());
    }
}

#[gpui::test]
fn run_presentation_settings_restart_reset_and_conflict(cx: &mut TestAppContext) {
    cx.update(crate::input::bind_keys);
    let (studio, cx) = setup(cx);
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let path = dir.join(FILE);
    let initial = json!({"version":1,"theme":"dark","locale":"vi","future_extension":{"x":4}});
    fs::write(&path, initial.to_string()).unwrap();
    studio.update(cx, |s, c| s.attach_preferences(Store::load(dir.into()), c));
    let open = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("settings.execution");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    };

    open(cx);
    cx.simulate_keystrokes("tab tab space shift-tab shift-tab shift-tab enter");
    cx.run_until_parked();
    assert_eq!(
        snapshot(&path),
        json!({
            "version":1,"theme":"dark","locale":"vi","future_extension":{"x":4},"run_presentation":"hidden"
        })
    );
    studio.update(cx, |s, c| {
        s.attach_preferences(Store::load(dir.into()), c);
        assert_eq!(
            s.run_presentation_preference(),
            PresentationPreference::Hidden
        );
    });
    open(cx);
    cx.simulate_keystrokes("shift-tab shift-tab enter shift-tab enter");
    cx.run_until_parked();
    assert_eq!(snapshot(&path)["run_presentation"], "ask");
    let ask_bytes = fs::read(&path).unwrap();

    // External writer after the Settings snapshot. A deliberate Apply may
    // not overwrite it or leave an unsaved default active.
    open(cx);
    let external = br#"{"version":1,"locale":"en","run_presentation":"visible"}"#;
    fs::write(&path, external).unwrap();
    cx.simulate_keystrokes("tab tab enter shift-tab shift-tab shift-tab enter");
    cx.run_until_parked();
    assert_eq!(fs::read(&path).unwrap(), external);
    assert_ne!(ask_bytes, external);
    studio.read_with(cx, |s, _| {
        assert_eq!(s.run_presentation_preference(), PresentationPreference::Ask);
        assert_eq!(s.preference_access(), Access::Conflict);
        assert!(s.error);
        assert_eq!(
            s.status_text().as_ref(),
            Locale::Vi.label(Msg::PrefsConflict)
        );
    });
}

#[test]
fn run_presentation_unknown_value_does_not_mutate_preferences() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    let future = br#"{"version":1,"run_presentation":"future","extra":{"x":1}}"#;
    fs::write(&path, future).unwrap();
    let mut store = Store::load(dir.path().into()).unwrap();
    assert_eq!(store.run_presentation(), PresentationPreference::Ask);
    assert_eq!(
        store.save_run_presentation(PresentationPreference::Hidden),
        Err(Access::Unsupported)
    );
    assert_eq!(fs::read(&path).unwrap(), future);
}

#[test]
fn floating_placement_remembers_only_local_view_geometry_and_preserves_other_preferences() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(FILE);
    let original = json!({"version":1,"locale":"vi","theme":"dark","future":{"unrelated":true}});
    fs::write(&path, serde_json::to_vec(&original).unwrap()).unwrap();
    let mut store = Store::load(tmp.path().to_owned()).unwrap();
    let pin = crate::floating_controller::Remembered {
        monitor: "37b95fc8-f353-4fa0-8f18-c61f58af1832".into(),
        relative: [0.25, 0.75],
    };
    store.save_float(pin.clone()).unwrap();
    assert_eq!(
        Store::load(tmp.path().to_owned()).unwrap().saved_float(),
        Some(pin)
    );
    let result = snapshot(&path);
    for key in ["version", "locale", "theme", "future"] {
        assert_eq!(result[key], original[key]);
    }
    assert_eq!(result["floating_controller"].as_object().unwrap().len(), 3);
    let mut malformed = result;
    malformed["floating_controller"]["x"] = json!(-20.);
    fs::write(&path, serde_json::to_vec(&malformed).unwrap()).unwrap();
    assert!(
        Store::load(tmp.path().to_owned())
            .unwrap()
            .saved_float()
            .is_none()
    );
}

#[gpui::test]
fn the_theme_follows_the_system_until_a_person_chooses(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(FILE);
    let (s, cx) = setup(cx);
    let load = |s: &Entity<Studio>, cx: &mut VisualTestContext| {
        s.update(cx, |s, c| {
            s.attach_preferences(Store::load(temp.path().into()), c);
        });
    };
    load(&s, cx);
    // Nothing chosen: every change of the system is taken over, also under an
    // open Settings page, whose Apply then keeps following.
    cx.update(|w, c| s.update(c, |s, c| s.open_settings(w, c)));
    s.update(cx, |s, c| {
        s.system_theme_changed(true, c);
        assert!(s.dark && s.follows_system_theme);
    });
    cx.simulate_keystrokes("tab space shift-tab shift-tab enter");
    let saved = snapshot(&path);
    assert_eq!(
        (&saved["locale"], &saved["theme"], &saved["theme_source"]),
        (&json!("vi"), &json!("dark"), &json!("system"))
    );
    // The colours of the last session do not win over the system of today.
    s.update(cx, |s, c| {
        s.apply_theme(false, c);
        s.follows_system_theme = false;
    });
    load(&s, cx);
    s.read_with(cx, |s, _| assert!(!s.dark && s.follows_system_theme));
    // Pressing the colours that are already shown is a choice too, and a later
    // change of the system does not turn it round on the open page.
    cx.update(|w, c| s.update(c, |s, c| s.open_settings(w, c)));
    // The page starts at the language in use, Vietnamese; Light is next.
    cx.simulate_keystrokes("tab space");
    s.update(cx, |s, c| s.system_theme_changed(true, c));
    s.read_with(cx, |s, _| assert!(s.dark));
    s.update(cx, |s, c| s.system_theme_changed(false, c));
    cx.simulate_keystrokes("tab tab tab tab tab enter");
    s.read_with(cx, |s, _| {
        assert!(s.settings.is_none() && !s.dark && !s.follows_system_theme);
    });
    s.update(cx, |s, _| s.follows_system_theme = true);
    // A choice is kept, and its file is the one an older build writes.
    s.update(cx, |s, c| {
        s.follows_system_theme = false;
        s.save_preferences(true);
        s.system_theme_changed(true, c);
        assert!(!s.dark);
    });
    let saved = snapshot(&path);
    assert_eq!(saved["theme"], "light");
    assert_eq!(saved.get("theme_source"), None);
    load(&s, cx);
    s.read_with(cx, |s, _| assert!(!s.dark && !s.follows_system_theme));
    // A source this build does not know is left alone.
    let other = br#"{"version":1,"theme":"dark","theme_source":"sunset"}"#;
    fs::write(&path, other).unwrap();
    load(&s, cx);
    s.update(cx, |s, _| {
        assert_eq!(s.preference_access(), Access::Unsupported);
        s.save_preferences(true);
    });
    assert_eq!(fs::read(&path).unwrap(), other);
}

#[gpui::test]
fn an_open_field_takes_over_the_system_theme_and_keeps_its_text(cx: &mut TestAppContext) {
    let (s, cx) = setup(cx);
    cx.simulate_keystrokes("a");
    cx.simulate_input("log");
    cx.simulate_keystrokes("enter x enter");
    cx.update(|w, c| s.update(c, |s, c| s.edit_message(w, c)));
    cx.simulate_input("Half typed");
    let input = s.read_with(cx, |s, _| s.property.as_ref().unwrap().input.clone());
    let before = input.read_with(cx, |input, _| input.value().to_owned());
    assert!(before.contains("Half typed"));
    for dark in [true, false] {
        s.update(cx, |s, c| s.system_theme_changed(dark, c));
        cx.run_until_parked();
        cx.update(|w, c| {
            let (theme, input) = (s.read(c).theme(), input.read(c));
            assert_eq!(input.theme().canvas, theme.canvas);
            assert_eq!(input.value(), before);
            assert!(input.focus_handle(c).is_focused(w));
        });
    }
    cx.simulate_input("!");
    let after = input.read_with(cx, |input, _| input.value().to_owned());
    assert_eq!(after, before.replace("Half typed", "Half typed!"));
}

#[gpui::test]
fn fast_preferences_configure_the_first_window(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(FILE), br#"{"version":1,"locale":"vi","theme":"dark","window":{"x":80,"y":80,"width":720,"height":480,"maximized":true}}"#).unwrap();
    let read = app.update(|cx| {
        let mut options = gpui::WindowOptions::default();
        let read = StartupRead::new(Ok(dir.path().into()), &mut options, cx);
        assert!(matches!(read.source, PreferenceSource::Ready(Ok(_))));
        assert!(options.display_id.is_some());
        assert!(
            matches!(options.window_bounds, Some(gpui::WindowBounds::Maximized(bounds))
            if bounds.size == size(px(720.), px(480.)))
        );
        read
    });
    app.add_window_view(move |w, c| {
        let mut s = Studio::with_defaults(w, c);
        s.start_preferences(read, w, c);
        assert_eq!(s.locale, Locale::Vi);
        assert!(s.dark);
        assert!(!s.startup_prefs.loading);
        s
    });
}

#[gpui::test]
fn late_preferences_preserve_window_and_publish_session_edits_once(app: &mut TestAppContext) {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    let bytes = br#"{"version":1,"locale":"en","theme":"light","theme_source":"system","view":{"step_numbers":true,"one_line":true},"docks":{"left":{"size":272}},"window":{"x":80,"y":80,"width":720,"height":480,"maximized":true},"extension":7}"#;
    fs::write(&path, bytes).unwrap();
    let (studio, cx) = app.add_window_view(Studio::with_defaults);
    let before = cx.update(|w, _| w.window_bounds());
    studio.update_in(cx, |s, w, c| {
        s.fake_slow_disk = Duration::from_secs(1);
        let (send, answer) = futures_channel::oneshot::channel();
        let dir = dir.path().to_path_buf();
        let read = s.read_disk(&s.disk_readers.startup, c, move || Store::load(dir));
        c.background_spawn(async move {
            let _ = send.send(read.await.unwrap_or(Err(())));
        })
        .detach();
        s.start_preferences(
            StartupRead {
                dir: Err(()),
                source: PreferenceSource::Pending {
                    answer,
                    started: Instant::now(),
                },
            },
            w,
            c,
        );
        s.choose(|choices| choices.numbers = false);
        s.note_appearance_edit(true, true, true);
        s.locale = Locale::Vi;
        s.comfortable = true;
        s.follows_system_theme = false;
        s.apply_theme(true, c);
        s.save_preferences(true);
        s.accept_layout(s.workbench.key_resize(Side::Right, 1, false));
        s.save_run_presentation(PresentationPreference::Hidden);
    });
    cx.run_until_parked();
    assert_eq!(fs::read(&path).unwrap(), bytes);
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        assert_eq!(s.preference_access(), Access::Writable);
        assert_eq!(s.workbench.pref(Side::Left).size, 272);
        assert_eq!(s.locale, Locale::Vi);
        assert!(s.dark && s.comfortable);
        assert!(!s.choices.numbers);
        assert!(s.choices.one_line);
        assert_eq!(s.preferences.as_ref().unwrap().writes, 1);
    });
    assert_eq!(cx.update(|w, _| w.window_bounds()), before);
    let saved = snapshot(&path);
    assert_eq!(saved["locale"], "vi");
    assert_eq!(saved["theme"], "dark");
    assert_eq!(saved["theme_source"], Value::Null);
    assert_eq!(saved["density"], "comfortable");
    assert_eq!(saved["run_presentation"], "hidden");
    assert_eq!(saved["view"], json!({"step_numbers":false,"one_line":true}));
    assert_eq!(saved["docks"]["left"]["size"], 272);
    assert_eq!(
        saved["docks"]["right"]["size"],
        studio.read_with(cx, |s, _| s.workbench.pref(Side::Right).size)
    );
    assert_eq!(
        saved["window"],
        json!({"x":80,"y":80,"width":720,"height":480,"maximized":true})
    );
    assert_eq!(saved["extension"], 7);
}
