//! Actual mounted Workbench resize and collapse using canonical Studio controls.
use super::*;
use gpui::{TestAppContext, VisualTestContext};

fn draw(test: &mut VisualTestContext) {
    test.run_until_parked();
    test.update(|w, c| {
        w.refresh();
        w.draw(c).clear(c);
    });
}

#[gpui::test]
fn focus_properties_splitter_resizes_the_dock_and_preserves_workspace_visibility(
    app: &mut TestAppContext,
) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for open in [false, true] {
        let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(1440.), px(900.)));
        studio.update_in(test, |s, w, c| {
            w.activate_window();
            w.focus(&s.focus, c);
            if !open {
                s.toggle_panel(Panel::Properties, w, c);
            }
            assert_eq!(s.workbench.pref(Side::Right).open, open);
            s.toggle_focus(w, c);
            // A completed run reveals this dock even in Focus Mode.
            s.workbench.right_dock_in_focus = true;
            s.open_results(w, c);
        });
        draw(test);
        let properties = test.debug_bounds("right-properties-tab").unwrap();
        test.simulate_click(properties.center(), Default::default());
        draw(test);
        let (before, canvas) = test.update(|w, c| {
            let s = studio.read(c);
            let splitter = s.separators[Side::Right as usize].clone();
            assert!(s.workbench.focus && s.lower_tab().is_none());
            assert!(splitter.is_rendered(w));
            let before = (s.workbench.clone(), s.clear_view().size.width);
            w.focus(&splitter, c);
            before
        });
        test.simulate_keystrokes("left");
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let width = before.pref(Side::Right).size + crate::workbench::m::KEY_STEP;
            let layout = s.measure_shell(w, c.text_scale_factor()).layout;
            assert_eq!(layout.panel(Side::Right).mode, Mode::Docked);
            assert_eq!(layout.panel(Side::Right).size, width);
            assert!(s.clear_view().size.width < canvas);
            assert!(s.separators[Side::Right as usize].is_focused(w));
            let mut expected = before;
            expected.prefs[Side::Right as usize].size = width;
            expected.persisted += 1;
            assert_eq!(s.workbench, expected);
        });
        test.simulate_keystrokes("ctrl-alt-f");
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(!s.workbench.focus);
            assert_eq!(s.show_panel(Panel::Properties, w), open);
        });
    }
}

#[gpui::test]
fn compressed_docked_splitter_keys_reclaim_canvas_before_collapse_and_restore(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    test.simulate_resize(size(px(1440.), px(800.)));
    studio.update_in(test, |s, w, c| {
        s.locale = Locale::Vi;
        s.apply_theme(true, c);
        w.activate_window();
        w.focus(&s.focus, c);
        c.notify();
    });
    draw(test);
    test.simulate_keystrokes("alt-3");
    draw(test);
    // Establish both old preferences via the actual mounted splitters.
    test.update(|w, c| w.focus(&studio.read(c).separators[Side::Left as usize].clone(), c));
    test.simulate_keystrokes("shift-right shift-right shift-right");
    draw(test);
    test.update(|w, c| w.focus(&studio.read(c).separators[Side::Right as usize].clone(), c));
    test.simulate_keystrokes("shift-left shift-left shift-left shift-left shift-left");
    draw(test);
    studio.read_with(test, |s, _| {
        assert_eq!(s.workbench.pref(Side::Left).size, 344);
        assert_eq!(s.workbench.pref(Side::Right).size, 440);
    });

    test.simulate_resize(size(px(1080.), px(700.)));
    draw(test);
    let (before, aperture, wire, layout) = test.update(|w, c| {
        let s = studio.read(c);
        let state = s.workbench.clone();
        let layout = s.measure_shell(w, c.text_scale_factor()).layout;
        assert_eq!(layout.panel(Side::Left).mode, Mode::Docked);
        assert_eq!(layout.panel(Side::Left).size, 248);
        assert_eq!(layout.panel(Side::Right).mode, Mode::Docked);
        assert_eq!(layout.panel(Side::Right).size, 440);
        assert_eq!(layout.canvas.w, 360);
        assert!(s.separators[Side::Left as usize].is_rendered(w));
        assert!(s.document.editable().unwrap().view == View::Steps);
        let wire = s.document.editable().unwrap().workflow_bytes();
        let aperture = s.scroll.bounds().size.width;
        assert!(aperture > px(0.));
        let splitter = s.separators[Side::Left as usize].clone();
        w.focus(&splitter, c);
        (state, aperture, wire, layout)
    });
    test.simulate_keystrokes("right");
    draw(test);
    let blocked = studio.read_with(test, |s, _| s.workbench.clone());
    test.simulate_keystrokes("left");
    draw(test);

    let shrunken_aperture = test.update(|w, c| {
        let s = studio.read(c);
        let solved = s.measure_shell(w, c.text_scale_factor()).layout;
        let after = s.scroll.bounds().size.width;
        eprintln!(
            "A96 left {} -> {}; canvas {} -> {}; actual {aperture:?} -> {after:?}",
            layout.panel(Side::Left).size,
            solved.panel(Side::Left).size,
            layout.canvas.w,
            solved.canvas.w
        );
        assert!(
            solved.canvas.w > layout.canvas.w && after > aperture,
            "A96_INTENDED_STOCK_RED: ArrowLeft changed only the hidden preference, not the painted splitter or canvas"
        );
        assert_eq!(solved.panel(Side::Left).size, 240);
        assert_eq!(solved.panel(Side::Right), layout.panel(Side::Right));
        assert_eq!(s.workbench.pref(Side::Left).size, 240);
        assert_eq!(s.workbench.persisted, before.persisted + 1);
        assert_eq!(blocked, before, "blocked growth cannot write a hidden future size");
        assert!(s.separators[Side::Left as usize].is_focused(w));
        let library = s.library_trigger.clone();
        w.focus(&library, c);
        after
    });
    test.simulate_keystrokes("enter");
    draw(test);
    test.update(|w, c| {
        let s = studio.read(c);
        let closed = s.measure_shell(w, c.text_scale_factor()).layout;
        assert_eq!(closed.panel(Side::Left).mode, Mode::Closed);
        assert_eq!(closed.panel(Side::Right), layout.panel(Side::Right));
        // Only the ground around the sheets is left of the canvas.
        let ground = crate::workbench::m::GUTTER;
        assert_eq!(closed.side_strip_width(Side::Left), ground);
        assert_eq!(closed.canvas.w, 624 - ground);
        assert!(s.scroll.bounds().size.width > shrunken_aperture);
        assert!(s.trigger(Side::Left, w).is_focused(w));
    });
    test.simulate_keystrokes("enter");
    draw(test);
    test.update(|w, c| {
        let s = studio.read(c);
        let reopened = s.measure_shell(w, c.text_scale_factor()).layout;
        assert_eq!(reopened.panel(Side::Left).mode, Mode::Docked);
        assert_eq!(reopened.panel(Side::Left).size, 240);
        assert_eq!(reopened.panel(Side::Right), layout.panel(Side::Right));
        assert_eq!(s.scroll.bounds().size.width, shrunken_aperture);
        assert!(s.library_search.focus_handle(c).is_focused(w));
        let d = s.document.editable().unwrap();
        assert_eq!(d.workflow_bytes(), wire);
        assert!(!d.editor().can_undo());
    });
}
