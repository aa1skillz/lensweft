//! HO-1 regression tests for the integration guide (Duet, 2026-12-13).
//! Each test names the finding it guards. Synthetic inputs only.
use super::*;

#[test]
fn right_overlay_navigation_reserves_space_inside_the_drawer_gap() {
    let mut state = State {
        drawer: Some(Side::Right),
        ..State::default()
    };
    state.prefs[Side::Right as usize].size = Side::Right.range().1;
    for (width, expected_rail) in [
        (479, 0),
        (480, m::RIGHT_NAV_W),
        (519, m::RIGHT_NAV_W),
        (520, 0),
    ] {
        let layout = state.solve_r4(width, 512);
        let (column, navigation) = layout.right_panel_widths();
        assert_eq!(layout.drawer, Some(Side::Right));
        assert_eq!(navigation, expected_rail, "{width}");
        assert_eq!(
            column - navigation,
            layout.panel(Side::Right).size,
            "{width}"
        );
        assert!(column <= width - m::DRAWER_GAP, "{width}");
        assert_eq!(layout.canvas.w, width - 2 * m::GUTTER, "{width}");
    }
}

#[test]
fn ht01_closing_a_docked_panel_is_persisted_once() {
    // HO1-F1
    let s = State::default();
    let closed = s.toggle_panel(Side::Right, 1366, 768);
    assert!(!closed.pref(Side::Right).open);
    assert_eq!(closed.persisted, 1);
    let reopened = closed.toggle_panel(Side::Right, 1366, 768);
    assert!(reopened.pref(Side::Right).open);
    assert_eq!(reopened.persisted, 2);
}

#[test]
fn ht02_drag_is_cancelled_when_its_panel_undocks_during_resize() {
    // HO1-F2
    let s = State::default().begin_drag(Side::Left).drag_to(100);
    let s = s.on_viewport(1366, 1000, 700);
    assert!(s.drag.is_none());
    let after = s.end_drag();
    assert_eq!(after.pref(Side::Left).size, 248);
    assert_eq!(after.persisted, 0);
}

#[test]
fn ht03_drag_survives_resize_while_still_docked() {
    // HO1-F2 (no over-cancel)
    let s = State::default().begin_drag(Side::Left).drag_to(40);
    let s = s.on_viewport(1366, 1300, 768);
    let after = s.end_drag();
    assert_eq!(after.pref(Side::Left).size, 288);
    assert_eq!(after.persisted, 1);
}

#[test]
fn ht04_drawer_dropped_on_band_change_but_kept_in_focus() {
    // HO1-F3
    let mut s = State::default();
    s.prefs[0].open = false;
    let d = s.toggle_panel(Side::Left, 1000, 700);
    assert_eq!(d.drawer, Some(Side::Left));
    assert_eq!(d.on_viewport(1000, 1366, 768).drawer, None);
    assert_eq!(d.on_viewport(1000, 1010, 700).drawer, Some(Side::Left)); // same band
    let f = State::default()
        .toggle_focus()
        .toggle_panel(Side::Right, 1366, 768);
    assert_eq!(f.on_viewport(1366, 900, 700).drawer, Some(Side::Right));
}

#[test]
fn ht05_geometry_is_total_for_any_window() {
    // HO1-F4
    let s = State::default();
    for w in [0, 1, 100, 300, 640, 799, 800, 960, 1080, 1200, 3840] {
        for h in [0, 1, 104, 120, 430, 460, 599, 600, 2160] {
            let l = s.solve(w, h);
            assert!(l.canvas.w >= 0 && l.canvas.h >= 0, "{w}x{h} {:?}", l.canvas);
        }
    }
}

#[test]
fn ht06_studio_min_window_640x430_meets_canvas_minimum() {
    // HO1-F4 context
    let l = State::default().solve(640, 430);
    assert!(
        l.canvas.w >= m::CANVAS_MIN_W && l.canvas.h >= m::CANVAS_MIN_H,
        "{:?}",
        l.canvas
    );
    println!("HT06 640x430 band={} canvas={:?}", l.band.name(), l.canvas);
}

#[test]
fn ht07_r31_stress_samples() {
    // R3.1 §3 samples
    for (w, h) in [
        (800, 460),
        (854, 480),
        (911, 512),
        (1280, 720),
        (1366, 768),
        (1920, 1080),
    ] {
        let l = State::default().solve(w, h);
        println!(
            "HT07 {w}x{h} band={} rail={} toolbar={} left={} right={} canvas={:?}",
            l.band.name(),
            l.rail,
            l.toolbar,
            l.panel(Side::Left).mode.name(),
            l.panel(Side::Right).mode.name(),
            l.canvas
        );
        assert!(l.canvas.w >= m::CANVAS_MIN_W && l.canvas.h >= m::CANVAS_MIN_H);
    }
}

#[test]
fn ht08_rapid_resize_never_writes_prefs() {
    // AT-04 under on_viewport
    let mut s = State::default();
    s.prefs[2].open = true;
    let mut seed: u64 = 7;
    let mut w = 1366;
    for _ in 0..20000 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let nw = 640 + (seed >> 33) as i32 % 1900;
        let nh = 430 + (seed >> 17) as i32 % 900;
        let next = s.on_viewport(w, nw, nh);
        assert_eq!(next.prefs, s.prefs);
        assert_eq!(next.persisted, s.persisted);
        let _ = next.solve(nw, nh);
        s = next;
        w = nw;
    }
}

#[test]
fn ht09_focus_hides_panels_and_escape_restores_without_write() {
    // AT-09
    let s = State::default();
    let f = s.toggle_focus();
    let l = f.solve(1366, 768);
    assert!(l.panels.iter().all(|p| p.mode == Mode::Hidden));
    let (back, what) = f.escape();
    assert_eq!(what, Some("focus"));
    assert_eq!(back.solve(1366, 768), s.solve(1366, 768));
    assert_eq!(back.persisted, 0);
}

#[test]
fn measured_chrome_drives_overflow_independently_of_band() {
    let s = State::default();
    let chrome = Chrome {
        tabs: 51,
        toolbar: 53,
        subflow: 47,
        status: 42,
    };
    let solve = |full, overflow| s.solve_measured(911, 512, chrome, full, overflow);
    assert_eq!(solve(863, 650).toolbar, "full");
    assert_eq!(solve(864, 650).toolbar, "overflow");
    let icons = solve(1050, 864);
    assert_eq!(icons.toolbar, "icons");
    assert_eq!(
        icons.canvas,
        Rect {
            x: 48,
            y: 104,
            w: 863,
            h: 366
        }
    );
    assert_eq!(
        s.solve_measured(1366, 768, chrome, 1400, 1300).canvas.h,
        575
    );
    let drawer = s.toggle_panel(Side::Left, 640, 430);
    for tiny in [i32::MIN, -1, 0, 32] {
        let layout = drawer.solve(tiny, tiny);
        assert_eq!(layout.canvas.w, 0);
        assert_eq!(layout.canvas.h, 0);
        assert_eq!(layout.panel(Side::Left).size, 0);
    }
}

#[test]
fn narrow_outline_uses_free_dock_only_without_properties() {
    let state = State::default();
    // Actual toggle semantics: the user dismisses Properties; no automatic
    // preference write is involved in the subsequent paint.
    let closed = state.toggle_panel(Side::Right, 960, 640);
    assert_eq!(closed.persisted, 1);
    assert!(!closed.pref(Side::Right).open);

    let chrome = Chrome {
        tabs: 51,
        toolbar: 53,
        subflow: 47,
        status: 42,
    };
    let solved = closed.solve_measured(960, 640, chrome, 1050, 650);
    assert_eq!(solved.band, Band::Narrow);
    assert_eq!(solved.panel(Side::Left).mode, Mode::Docked);
    assert_eq!(solved.panel(Side::Left).size, 248);
    assert_eq!(solved.panel(Side::Right).mode, Mode::Closed);
    assert_eq!(solved.drawer, None);
    assert_eq!(
        solved.canvas,
        Rect {
            x: 326,
            y: 151,
            w: 634,
            h: 447,
        }
    );
    assert_eq!(closed.persisted, 1);

    let reopened = closed.toggle_panel(Side::Right, 960, 640);
    let both = reopened.solve_measured(960, 640, chrome, 1050, 650);
    assert_eq!(both.panel(Side::Left).mode, Mode::Collapsed);
    assert_eq!(both.panel(Side::Right).mode, Mode::Docked);
    assert!(reopened.pref(Side::Left).open);
    assert_eq!(reopened.persisted, 2);
}

#[test]
fn narrow_outline_resize_preserves_panel_preferences() {
    let mut state = State::default().toggle_panel(Side::Right, 960, 640);
    state.prefs[Side::Left.idx()].size = Side::Left.range().1;
    let mut old_width = 1200;
    let prefs = state.prefs;
    let persisted = state.persisted;
    for (width, expected, canvas_width) in [
        (1080, Mode::Docked, 642),
        (1079, Mode::Docked, 641),
        (960, Mode::Docked, 522),
        (959, Mode::Collapsed, 911),
        (960, Mode::Docked, 522),
    ] {
        state = state.on_viewport(old_width, width, 640);
        let layout = state.solve(width, 640);
        assert_eq!(layout.panel(Side::Left).mode, expected, "width {width}");
        assert_eq!(layout.panel(Side::Right).mode, Mode::Closed);
        assert_eq!(layout.canvas.w, canvas_width);
        assert_eq!(layout.drawer, None);
        assert_eq!(state.prefs, prefs);
        assert_eq!(state.persisted, persisted);
        old_width = width;
    }

    let focus = state.toggle_focus();
    let hidden = focus.solve(960, 640);
    assert_eq!(hidden.panel(Side::Left).mode, Mode::Hidden);
    assert_eq!(hidden.canvas.w, 960);
    assert_eq!(focus.prefs, prefs);
    assert_eq!(focus.persisted, persisted);
}
