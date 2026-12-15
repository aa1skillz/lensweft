use super::*;
use gpui::{AppContext, Context, TestAppContext, Window, point, size};

fn area(id: Option<&str>, bounds: [f32; 4]) -> WorkArea {
    WorkArea {
        monitor: id.map(str::to_owned),
        bounds,
    }
}

#[test]
fn floating_placement_uses_work_area_and_remembers_negative_origin_across_resize() {
    let primary = area(Some("primary"), [0., 0., 1440., 848.]);
    let secondary = area(Some("secondary"), [-1280., 40., 1280., 720.]);
    let areas = [primary.clone(), secondary];
    assert_eq!(
        place(&areas, Some(1), None, true, 200.).unwrap().bounds,
        [-336., 544., 320., 200.]
    );
    let saved = remember(&areas, [-760., 170.], [-800., 140.], true, 200.).unwrap();
    let dragged = place(&areas, Some(0), Some(&saved), true, 200.).unwrap();
    assert_eq!(dragged.area, 1);
    assert!((dragged.bounds[0] + 800.).abs() < 0.01 && (dragged.bounds[1] - 140.).abs() < 0.01);
    let resized = [
        primary.clone(),
        area(Some("secondary"), [-1030., 60., 1030., 615.]),
    ];
    let fitted = place(&resized, Some(0), Some(&saved), true, 200.).unwrap();
    assert_eq!(fitted.area, 1);
    assert!(fitted.bounds[0] >= -1014. && fitted.bounds[0] + 320. <= -16.);
    assert!(fitted.bounds[1] >= 76. && fitted.bounds[1] + 200. <= 659.);
    let disconnected = place(&[primary], Some(1), Some(&saved), true, 200.).unwrap();
    assert_eq!(disconnected.bounds, [1104., 632., 320., 200.]);
}

#[test]
fn floating_placement_invalid_and_too_small_never_offer_unreachable_control() {
    let bad = area(Some("bad"), [0., 0., 700., f32::NAN]);
    let compact = area(None, [-740., -44., 260., 490.]);
    let areas = [bad, compact];
    let fitted = place(&areas, Some(0), None, true, 200.).unwrap();
    assert_eq!(fitted.area, 1);
    assert_eq!(fitted.bounds, [-724., 230., 228., 200.]);
    assert!(place(&areas, None, None, false, 470.).is_none());
    assert!(remember(&areas, [-650., 0.], [-675., -40.], true, 200.).is_none());
    assert!(remember(&areas, [0., 0.], [f32::NAN, 0.], true, 200.).is_none());
}

struct Fixture(PreviewPlacement);
impl Render for Fixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(preview(
            Locale::Vi,
            Theme::DARK,
            Evidence::Unavailable,
            &self.0,
        ))
    }
}

#[gpui::test]
fn floating_preview_moves_only_when_explicitly_dragged_and_has_inert_stop(cx: &mut TestAppContext) {
    let (fixture, cx) = cx.add_window_view(|_, _| Fixture(PreviewPlacement::default()));
    cx.simulate_resize(size(px(640.), px(430.)));
    cx.simulate_accessibility_activation();
    let panel = cx.debug_bounds("floating-placement-preview").unwrap();
    let start = cx.debug_bounds("floating-controller").unwrap();
    let grip = cx.debug_bounds("floating-drag-handle").unwrap().center();
    assert_eq!(f32::from(start.size.width), 320.);
    assert!(f32::from(panel.right() - start.right()).abs() >= INSET);
    let end = grip - point(px(100.), px(55.));
    cx.simulate_mouse_move(end, None, Default::default());
    assert_eq!(cx.debug_bounds("floating-controller").unwrap(), start);
    cx.simulate_mouse_down(grip, MouseButton::Left, Default::default());
    cx.simulate_mouse_move(end, MouseButton::Left, Default::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Default::default());
    cx.run_until_parked();
    let moved = cx.debug_bounds("floating-controller").unwrap();
    assert!(moved.left() < start.left() && moved.top() < start.top());
    assert!(moved.left() >= panel.left() + px(INSET) && moved.top() >= panel.top() + px(INSET));
    let stop = cx.debug_bounds("floating-stop").unwrap().center();
    let before = fixture.read_with(cx, |f, _| f.0.relative.get());
    cx.simulate_click(stop, Default::default());
    assert_eq!(before, fixture.read_with(cx, |f, _| f.0.relative.get()));
    cx.update(|w, _| {
        let tree: serde_json::Value =
            serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
        assert!(tree["nodes"].as_object().unwrap().values().any(|n| {
            n["aria"]["role"] == "Button"
                && n["aria"]["label"] == "Dừng"
                && n["aria"]["description"]
                    .as_str()
                    .is_some_and(|d| d.contains("được cấp quyền"))
        }));
    });
}
