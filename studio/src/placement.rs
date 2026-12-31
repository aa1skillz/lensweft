//! GPUI coordinates are logical pixels (DIP). Persist only a stable GPUI monitor UUID when available.
use super::*;
use gpui::{WindowBounds, WindowOptions};

type Rect = [f32; 4];

fn rect(b: Bounds<Pixels>) -> Rect {
    [
        b.origin.x.into(),
        b.origin.y.into(),
        b.size.width.into(),
        b.size.height.into(),
    ]
}

fn valid([x, y, w, h]: Rect) -> bool {
    [x, y, w, h]
        .into_iter()
        .all(|v| v.is_finite() && v.abs() <= 1_000_000.)
        && w > 0.
        && h > 0.
}

pub(super) fn saved(data: &Value) -> Option<Rect> {
    let r = &data["window"];
    if r.get("maximized").is_some_and(|v| !v.is_boolean())
        || r.get("monitor").is_some_and(|v| {
            !v.as_str().is_some_and(|id| {
                id.len() == 36
                    && id.bytes().enumerate().all(|(i, b)| {
                        if matches!(i, 8 | 13 | 18 | 23) {
                            b == b'-'
                        } else {
                            b.is_ascii_hexdigit()
                        }
                    })
            })
        })
    {
        return None;
    }
    let bounds = [
        r["x"].as_f64()? as f32,
        r["y"].as_f64()? as f32,
        r["width"].as_f64()? as f32,
        r["height"].as_f64()? as f32,
    ];
    valid(bounds).then_some(bounds)
}

fn monitor(display: &dyn gpui::PlatformDisplay) -> Option<String> {
    // X11 reports a nil UUID for a screen spanning multiple monitors.
    display
        .uuid()
        .ok()
        .filter(|id| !id.is_nil())
        .map(|id| id.to_string())
}

// Primary first for ties. Keep the largest visible intersection, or center
// on the primary work area when the saved monitor is gone.
fn fit(
    saved: Option<Rect>,
    monitor: Option<&str>,
    areas: &[(Option<String>, Rect)],
) -> Option<(usize, Rect)> {
    let saved = saved.filter(|&r| valid(r));
    let [x, y, w, h] = saved.unwrap_or([0., 0., 1320., 820.]);
    let mut best = None;
    let mut overlap = 0.;
    for (i, (id, area)) in areas.iter().enumerate() {
        let area @ [ax, ay, aw, ah] = *area;
        if !valid(area) {
            continue;
        }
        // A sliver of window body cannot serve as a draggable title bar.
        let title_w = (x + w).min(ax + aw) - x.max(ax);
        let title_h = (y + h.min(40.)).min(ay + ah) - y.max(ay);
        let visible = if saved.is_some()
            && monitor.is_none_or(|m| id.as_deref() == Some(m))
            && title_w >= 64.
            && title_h >= 24.
        {
            ((x + w).min(ax + aw) - x.max(ax)).max(0.) * ((y + h).min(ay + ah) - y.max(ay)).max(0.)
        } else {
            0.
        };
        if best.is_none() || visible > overlap {
            best = Some((i, area));
            overlap = visible;
        }
    }
    let (i, [ax, ay, aw, ah]) = best?;
    let w = w.max(640.).min(aw);
    let h = h.max(430.).min(ah);
    let origin = |p: f32, start: f32, slack: f32| {
        if overlap == 0. {
            start + (slack / 2.).floor()
        } else {
            p.clamp(start, start + slack)
        }
    };
    Some((i, [origin(x, ax, aw - w), origin(y, ay, ah - h), w, h]))
}

pub(crate) fn configure(options: &mut WindowOptions, source: &Result<Store, ()>, cx: &App) {
    let mut displays = cx.displays();
    if let Some(primary) = cx.primary_display() {
        displays.retain(|d| d.id() != primary.id());
        displays.insert(0, primary);
    }
    let areas = displays
        .iter()
        .map(|d| (monitor(d.as_ref()), rect(d.visible_bounds())))
        .collect::<Vec<_>>();
    let placement = source.as_ref().ok().and_then(|s| saved(&s.data));
    let window = source.as_ref().ok().map(|s| &s.data["window"]);
    let preferred = window.and_then(|w| w["monitor"].as_str());
    if let Some((i, [x, y, w, h])) = fit(placement, preferred, &areas) {
        options.display_id = Some(displays[i].id());
        let bounds = Bounds {
            origin: point(px(x), px(y)),
            size: size(px(w), px(h)),
        };
        options.window_bounds = Some(if window.is_some_and(|w| w["maximized"] == true) {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        });
        options.window_min_size = Some(size(px(w.min(640.)), px(h.min(430.))));
    }
}

impl Studio {
    pub(in crate::studio) fn save_placement(&mut self, window: &Window, cx: &App) {
        let Some(store) = &mut self.preferences else {
            return;
        };
        let current = window.window_bounds();
        if store.access != Access::Writable
            || !window.is_visible()
            || window.is_fullscreen()
            || store.initial == Some(current)
        {
            return;
        }
        let (bounds, maximized) = match current {
            WindowBounds::Windowed(b) if !window.is_maximized() => (b, false),
            // GPUI Windows reports rcNormalPosition, not the maximized surface.
            // X11 reports the surface, so keep the previous restore rectangle.
            WindowBounds::Maximized(b) => (
                if cfg!(windows) {
                    b
                } else {
                    store.initial.map_or(b, |initial| initial.get_bounds())
                },
                true,
            ),
            _ => return,
        };
        if !valid(rect(bounds)) {
            return;
        }
        let identity = window.display(cx).and_then(|d| monitor(d.as_ref()));
        if saved(&store.data) == Some(rect(bounds))
            && store.data["window"]["monitor"].as_str() == identity.as_deref()
            && store.data["window"]["maximized"].as_bool().unwrap_or(false) == maximized
        {
            return;
        }
        let [x, y, width, height] = rect(bounds);
        let placement = &mut store.data["window"];
        if !placement.is_object() {
            *placement = json!({});
        }
        for (key, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            placement[key] = value.into();
        }
        placement["maximized"] = maximized.into();
        if let Some(id) = identity {
            placement["monitor"] = id.into();
        } else if let Some(obj) = placement.as_object_mut() {
            obj.remove("monitor");
        }
        self.save_preferences(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_dip_size_survives_scale_changes_until_work_area_is_smaller() {
        for scale in [1., 1.25, 1.5, 2.] {
            // Logical work area supplied by GPUI for a synthetic 1920×1040 desktop.
            let work = [0., 0., 1920. / scale, 1040. / scale];
            let (_, [x, y, w, h]) =
                fit(Some([40., 40., 1024., 640.]), None, &[(None, work)]).unwrap();
            assert_eq!((w, h), (1024_f32.min(work[2]), 640_f32.min(work[3])));
            assert!(x >= 0. && y >= 0. && x + w <= work[2] && y + h <= work[3]);
        }
    }

    #[test]
    fn restore_uses_visible_work_areas_and_bounded_dip() {
        let areas = [
            (Some("main".to_string()), [0., 32., 1280., 720.]),
            (Some("second".to_string()), [-1920., 0., 1920., 1080.]),
        ];
        let stored = Some([80., 80., 800., 600.]);
        assert_eq!(
            fit(stored, Some("gone"), &areas),
            Some((0, [240., 92., 800., 600.]))
        );
        assert_eq!(
            fit(stored, Some("main"), &areas),
            Some((0, [80., 80., 800., 600.]))
        );
        assert_eq!(
            fit(Some([1279., 35., 800., 600.]), None, &areas),
            Some((0, [240., 92., 800., 600.]))
        );
        let fit = |r, areas: &[(Option<String>, Rect)]| fit(r, None, areas);
        assert_eq!(fit(None, &areas), Some((0, areas[0].1)));
        assert_eq!(
            fit(Some([-1780., 22., 800., 640.]), &areas),
            Some((1, [-1780., 22., 800., 640.]))
        );
        assert_eq!(
            fit(Some([1150., 32., 240., 220.]), &areas),
            Some((0, [640., 32., 640., 430.]))
        );
        assert_eq!(
            fit(Some([-1780., 22., 800., 640.]), &areas[..1]),
            Some((0, [240., 72., 800., 640.]))
        );
        assert_eq!(
            fit(
                Some([30., 20., 9999., 9999.]),
                &[(None, [0., 0., 550., 400.])]
            ),
            Some((0, [0., 0., 550., 400.]))
        );
        for bad in [f32::INFINITY, f32::NAN, 0., -1., 1e20] {
            assert_eq!(fit(Some([1., 2., bad, 500.]), &areas), fit(None, &areas));
        }
        assert_eq!(fit(None, &[]), None);
    }
}
