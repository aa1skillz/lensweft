//! Adaptive Workbench. Pure session transitions from the HO-1 supplement.
//! persisted counts explicit preference changes. No disk or workflow writes.

#[cfg(test)]
mod regressions;

/// The least and the most height that a person can give the open Results, and
/// what they have before anybody chose one.
const RESULTS: (i32, i32, i32) = (168, 1200, 300);
/// The least width at which a panel docks beside the canvas in Focus.
pub(crate) const FOCUS_DOCK_W: i32 = 520;

pub mod m {
    pub const RAIL: i32 = 78;
    pub const RAIL_COMPACT: i32 = 48;
    /// Ground shown around every docked sheet and below the Canvas.
    pub const GUTTER: i32 = 8;
    pub const BAR: i32 = 48;
    pub const CANVAS_MIN_W: i32 = 360;
    pub const CANVAS_MIN_H: i32 = 240;
    pub(super) const RIGHT_COMPACT_CONTENT_W: i32 = 248;
    pub const TABS: i32 = 36;
    pub const TOOLBAR: i32 = 44;
    pub const SUBFLOW: i32 = 32;
    pub const STATUS: i32 = 24;
    pub const SHORT_H: i32 = 600;
    pub const KEY_STEP: i32 = 8;
    pub const KEY_STEP_LARGE: i32 = 32;
    pub const DRAWER_GAP: i32 = 48;
    /// Results while they are closed: one line under the canvas.
    pub const RESULTS_BAR: i32 = 40;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Bottom,
}

impl Side {
    pub const ALL: [Side; 3] = [Side::Left, Side::Right, Side::Bottom];
    pub fn range(self) -> (i32, i32, i32) {
        match self {
            Side::Left => (200, 360, 248),
            Side::Right => (300, 480, 340),
            Side::Bottom => (100, 300, 180),
        }
    }
    #[cfg(test)]
    pub fn name(self) -> &'static str {
        match self {
            Side::Left => "left",
            Side::Right => "right",
            Side::Bottom => "bottom",
        }
    }
    fn idx(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Band {
    Wide,
    Medium,
    Narrow,
    Compact,
    Single,
}
impl Band {
    pub fn of(w: i32) -> Band {
        if w >= 1200 {
            Band::Wide
        } else if w >= 1080 {
            Band::Medium
        } else if w >= 960 {
            Band::Narrow
        } else if w >= 800 {
            Band::Compact
        } else {
            Band::Single
        }
    }
    #[cfg(test)]
    pub fn name(self) -> &'static str {
        match self {
            Band::Wide => "wide",
            Band::Medium => "medium",
            Band::Narrow => "narrow",
            Band::Compact => "compact",
            Band::Single => "single",
        }
    }
    fn docks_side(self) -> bool {
        matches!(self, Band::Wide | Band::Medium | Band::Narrow)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Docked,
    Overlay,
    Collapsed,
    Closed,
    Hidden,
}
impl Mode {
    #[cfg(test)]
    pub fn name(self) -> &'static str {
        match self {
            Mode::Docked => "docked",
            Mode::Overlay => "overlay",
            Mode::Collapsed => "collapsed",
            Mode::Closed => "closed",
            Mode::Hidden => "hidden",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pref {
    pub open: bool,
    pub size: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drag {
    pub side: Side,
    pub origin: i32,
    pub live: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub prefs: [Pref; 3],
    pub focus: bool,
    /// A transient right-side dock requested by the right panel. It keeps the
    /// workflow visible at compact widths instead of turning the panel into an
    /// overlay. The preference itself remains the user's Properties width.
    pub right_dock: bool,
    pub(crate) right_dock_in_focus: bool,
    /// What Results want below the canvas, with their head. None: no Results.
    pub(crate) results: Option<i32>,
    pub drawer: Option<Side>,
    pub drag: Option<Drag>,
    pub persisted: u32,
}

impl Default for State {
    fn default() -> Self {
        State {
            prefs: Side::ALL.map(|s| Pref {
                open: s != Side::Bottom,
                size: s.range().2,
            }),
            focus: false,
            right_dock: false,
            right_dock_in_focus: false,
            results: None,
            drawer: None,
            drag: None,
            persisted: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panel {
    pub mode: Mode,
    pub size: i32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chrome {
    pub tabs: i32,
    pub toolbar: i32,
    pub subflow: i32,
    pub status: i32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub band: Band,
    pub rail: i32,
    pub toolbar: &'static str,
    pub chrome: Chrome,
    pub panels: [Panel; 3],
    pub canvas: Rect,
    /// Results, below the canvas and the panel at its right. Empty without them.
    pub results: Rect,
    pub drawer: Option<Side>,
    pub focus: bool,
    side_strip: i32,
    /// Ground on both sides of a docked sheet. Zero in the reference vectors.
    pub gutter: i32,
}
impl Layout {
    pub fn panel(&self, s: Side) -> Panel {
        self.panels[s.idx()]
    }
    /// From the lower end of the canvas to the end of the window.
    pub fn below_canvas(&self) -> i32 {
        match self.results.h {
            0 => self.chrome.status,
            height => self.chrome.status + height,
        }
    }
    /// The ground between the canvas and the window where no panel is docked.
    pub fn side_strip_width(&self, s: Side) -> i32 {
        if !self.focus && s != Side::Bottom && self.panel(s).mode != Mode::Docked {
            self.side_strip
        } else {
            0
        }
    }
}

impl State {
    pub fn pref(&self, s: Side) -> Pref {
        self.prefs[s.idx()]
    }

    /// Request a transient right dock at the supplied tab width.
    /// This does not persist a dock preference or open a drawer.
    pub fn with_right_dock(&self, size: i32) -> State {
        let mut n = self.clone();
        n.right_dock = true;
        n.prefs[Side::Right.idx()].open = true;
        n.prefs[Side::Right.idx()].size = size.clamp(Side::Right.range().0, Side::Right.range().1);
        if n.drawer == Some(Side::Right) {
            n.drawer = None;
        }
        n
    }
    pub(crate) fn panel_range(&self, side: Side) -> (i32, i32, i32) {
        if self.results.is_some() && side == Side::Bottom {
            RESULTS
        } else {
            side.range()
        }
    }

    fn preferred_size(&self, side: Side) -> i32 {
        match self.results {
            Some(height) if side == Side::Bottom => height,
            _ => self.pref(side).size,
        }
    }

    fn size(&self, s: Side) -> i32 {
        let live = match self.drag {
            Some(d) if d.side == s => d.live,
            _ => self.preferred_size(s),
        };
        let (lo, hi, _) = self.panel_range(s);
        live.clamp(lo, hi)
    }

    /// Solves the effective layout. Never changes preferences.
    pub fn solve(&self, w: i32, h: i32) -> Layout {
        // Reference chrome for the shared vectors and horizontal dock transitions.
        self.solve_measured(
            w,
            h,
            Chrome {
                tabs: m::TABS,
                toolbar: m::TOOLBAR,
                subflow: m::SUBFLOW,
                status: m::STATUS,
            },
            1200 - m::RAIL,
            1080 - m::RAIL,
        )
    }

    // Historical R3 reference vectors deliberately retain their zero-width
    // hidden rail geometry. Native R4 uses the same solver with a named strip.
    pub fn solve_measured(
        &self,
        w: i32,
        h: i32,
        chrome: Chrome,
        full: i32,
        overflow: i32,
    ) -> Layout {
        let rail = if self.focus {
            0
        } else if Band::of(w.max(0)).docks_side() {
            m::RAIL
        } else {
            m::RAIL_COMPACT
        };
        self.solve_with_strip(w, h, chrome, (full, overflow), (rail, 0, 0))
    }
    pub fn solve_r4(&self, w: i32, h: i32) -> Layout {
        self.solve_r4_measured(
            w,
            h,
            Chrome {
                tabs: m::BAR,
                toolbar: 0,
                subflow: 0,
                status: m::GUTTER,
            },
            1200,
            1080,
        )
    }
    /// One bar, no rail: sheets lie on the ground with a gutter around them.
    /// `chrome.status` is the ground below the sheets, not a status row.
    pub fn solve_r4_measured(
        &self,
        w: i32,
        h: i32,
        chrome: Chrome,
        full: i32,
        overflow: i32,
    ) -> Layout {
        let gutter = if self.focus { 0 } else { m::GUTTER };
        self.solve_with_strip(w, h, chrome, (full, overflow), (0, 0, gutter))
    }
    fn solve_with_strip(
        &self,
        w: i32,
        h: i32,
        mut chrome: Chrome,
        (full, overflow): (i32, i32),
        (rail, requested_strip, gutter): (i32, i32, i32),
    ) -> Layout {
        let (w, h) = (w.max(0), h.max(0));
        let b = Band::of(w);
        let focus = self.focus;
        let rail = rail.min(w);
        if focus || h < m::SHORT_H {
            chrome.subflow = 0;
        }
        if focus {
            chrome.status = 0;
        }
        let toolbar = if focus {
            "focus"
        } else if w - rail >= full {
            "full"
        } else if w - rail >= overflow {
            "overflow"
        } else {
            "icons"
        };
        let mut p = Side::ALL.map(|s| Panel {
            mode: if focus {
                Mode::Hidden
            } else if self.pref(s).open {
                Mode::Collapsed
            } else {
                Mode::Closed
            },
            size: self.size(s),
        });
        let avail = w - rail;
        let side_strip = if focus {
            0
        } else {
            requested_strip.min(avail.max(0) / 2)
        };
        let (l, r, bt) = (0usize, 1usize, 2usize);
        if !focus || self.right_dock_in_focus {
            let mut dock_r = (self.pref(Side::Right).open && b.docks_side()) || self.right_dock;
            // Keep Actions beside the canvas in the narrow band when
            // Properties was closed. When both are requested, keep the
            // existing right-dock priority instead of forcing three columns.
            let mut dock_l = !focus
                && self.pref(Side::Left).open
                && (matches!(b, Band::Wide | Band::Medium) || (b == Band::Narrow && !dock_r));
            let used = |p: &[Panel; 3], dl: bool, dr: bool| {
                (if dl {
                    p[l].size + 2 * gutter
                } else {
                    side_strip
                }) + (if dr {
                    p[r].size + 2 * gutter
                } else {
                    side_strip
                })
            };
            if dock_l && avail - used(&p, dock_l, dock_r) < m::CANVAS_MIN_W {
                p[l].size = (p[l].size - (m::CANVAS_MIN_W - (avail - used(&p, dock_l, dock_r))))
                    .max(Side::Left.range().0);
            }
            let compact_canvas_min = (avail / 2).min(280);
            let canvas_min = if self.right_dock {
                // Keep the normal canvas minimum while a compact Properties
                // dock still has room for its fields.
                m::CANVAS_MIN_W.min(
                    (avail - side_strip - 2 * gutter - m::RIGHT_COMPACT_CONTENT_W)
                        .max(compact_canvas_min),
                )
            } else {
                m::CANVAS_MIN_W
            };
            if dock_r && avail - used(&p, dock_l, dock_r) < canvas_min {
                p[r].size = (p[r].size - (canvas_min - (avail - used(&p, dock_l, dock_r))))
                    .max(Side::Right.range().0);
            }
            if dock_l && avail - used(&p, dock_l, dock_r) < m::CANVAS_MIN_W {
                dock_l = false;
                p[l].size = self.size(Side::Left);
                if self.right_dock {
                    p[r].size = self.size(Side::Right).min(
                        (avail - side_strip - 2 * gutter - canvas_min).max(Side::Right.range().0),
                    );
                }
            }
            if dock_r && avail - used(&p, dock_l, dock_r) < canvas_min {
                if self.right_dock {
                    p[r].size = (avail - side_strip - 2 * gutter - canvas_min).max(0);
                    dock_r = p[r].size >= 140;
                } else {
                    dock_r = false;
                    p[r].size = self.size(Side::Right);
                }
            }
            if dock_l {
                p[l].mode = Mode::Docked;
            }
            if dock_r {
                p[r].mode = Mode::Docked;
            }
            let body_h = h - chrome.tabs - chrome.toolbar - chrome.subflow - chrome.status;
            if !focus && self.pref(Side::Bottom).open && b.docks_side() {
                if body_h - p[bt].size >= m::CANVAS_MIN_H {
                    p[bt].mode = Mode::Docked;
                } else if body_h - Side::Bottom.range().0 >= m::CANVAS_MIN_H {
                    p[bt].mode = Mode::Docked;
                    p[bt].size = body_h - m::CANVAS_MIN_H;
                }
            }
        }
        let mut drawer = None;
        if let Some(ds) = self.drawer {
            let x = &mut p[ds.idx()];
            if x.mode != Mode::Docked {
                x.mode = Mode::Overlay;
                if ds == Side::Bottom {
                    x.size = x.size.min(
                        ((h - chrome.tabs - chrome.toolbar - chrome.subflow - chrome.status).max(0)
                            as f64
                            * 0.6)
                            .floor() as i32,
                    );
                } else {
                    x.size = x.size.min((avail - m::DRAWER_GAP).max(0));
                }
                drawer = Some(ds);
            }
        }
        // The canvas goes up to the panels: what it holds passes under them.
        let lw = if p[l].mode == Mode::Docked {
            p[l].size + gutter
        } else {
            side_strip
        };
        let rw = if p[r].mode == Mode::Docked {
            p[r].size + gutter
        } else {
            side_strip
        };
        let bh = if p[bt].mode == Mode::Docked {
            p[bt].size
        } else {
            0
        };
        let top = chrome.tabs + chrome.toolbar + chrome.subflow;
        let mut canvas = Rect {
            x: rail + lw,
            y: top,
            w: (w - rail - lw - rw).max(0),
            h: (h - top - chrome.status - bh).max(0),
        }; /* HO1-F4 */
        let mut results = Rect::default();
        if let Some(want) = self.results {
            let want = match self.drag {
                Some(drag) if drag.side == Side::Bottom => drag.live,
                _ => want,
            };
            // The steps stay in sight, also in a low window.
            let least = m::CANVAS_MIN_H.min(canvas.h * 2 / 5);
            let height = want.min(canvas.h - least).max(0);
            canvas.h -= height;
            results = Rect {
                x: canvas.x + gutter,
                y: canvas.y + canvas.h,
                w: (canvas.w - 2 * gutter).max(0),
                h: height,
            };
        }
        Layout {
            band: b,
            rail,
            toolbar,
            chrome,
            panels: p,
            canvas,
            results,
            drawer,
            focus,
            side_strip,
            gutter,
        }
    }

    pub fn toggle_panel(&self, s: Side, w: i32, h: i32) -> State {
        let mut n = self.clone();
        if n.focus {
            n.drawer = if n.drawer == Some(s) { None } else { Some(s) };
            return n;
        }
        let mode = n.solve_r4(w, h).panel(s).mode;
        if n.drawer == Some(s) {
            n.drawer = None;
            return n;
        }
        if mode == Mode::Docked {
            n.prefs[s.idx()].open = false;
            n.persisted += 1;
            return n;
        } // HO1-F1
        let mut probe = n.clone();
        probe.prefs[s.idx()].open = true;
        probe.drawer = None;
        if probe.solve_r4(w, h).panel(s).mode == Mode::Docked {
            n.prefs[s.idx()].open = true;
            n.drawer = None;
            n.persisted += 1;
            return n;
        }
        n.drawer = Some(s);
        n
    }
    pub fn toggle_focus(&self) -> State {
        let mut n = self.clone();
        n.focus = !n.focus;
        n.right_dock_in_focus = false;
        n.drawer = None;
        n.drag = None;
        n
    }
    #[cfg(test)]
    pub fn begin_drag(&self, s: Side) -> State {
        self.begin_drag_at(s, self.preferred_size(s))
    }

    /// `size`: what is on the screen, which can be less than what is kept.
    pub fn begin_drag_at(&self, side: Side, size: i32) -> State {
        let mut n = self.clone();
        n.drag = Some(Drag {
            side,
            origin: size,
            live: size,
        });
        n
    }

    pub fn drag_to(&self, delta: i32) -> State {
        let mut n = self.clone();
        if let Some(drag) = n.drag {
            let (lo, hi, _) = n.panel_range(drag.side);
            n.drag = Some(Drag {
                live: (drag.origin + delta).clamp(lo, hi),
                ..drag
            });
        }
        n
    }

    pub fn end_drag(&self) -> State {
        let mut n = self.clone();
        if let Some(d) = n.drag.take()
            && d.live != d.origin
        {
            n = n.with_panel_size(d.side, d.live);
        }
        n
    }

    fn step_panel_size(&self, s: Side, start: i32, dir: i32, large: bool) -> i32 {
        let (lo, hi, _) = self.panel_range(s);
        let step = if large {
            m::KEY_STEP_LARGE
        } else {
            m::KEY_STEP
        };
        (start + dir * step).clamp(lo, hi)
    }

    fn with_panel_size(&self, s: Side, size: i32) -> State {
        let mut n = self.clone();
        if n.results.is_some() && s == Side::Bottom {
            n.results = Some(size);
        } else if size != n.pref(s).size {
            n.prefs[s.idx()].size = size;
            n.persisted += 1;
        }
        n
    }

    #[cfg(test)]
    pub fn key_resize(&self, s: Side, dir: i32, large: bool) -> State {
        self.with_panel_size(s, self.step_panel_size(s, self.pref(s).size, dir, large))
    }

    pub fn key_resize_docked(&self, s: Side, dir: i32, large: bool, w: i32, h: i32) -> State {
        let place = |layout: Layout| match s {
            Side::Bottom if self.results.is_some() => Panel {
                mode: Mode::Docked,
                size: layout.results.h,
            },
            _ => layout.panel(s),
        };
        let current = place(self.solve_r4(w, h));
        if current.mode != Mode::Docked || self.drag.is_some() {
            return self.clone();
        }
        // Start at the width that currently has keyboard focus. The saved
        // width can be larger while the canvas minimum compresses its dock.
        let next = self.step_panel_size(s, current.size, dir, large);
        let candidate = place(self.with_panel_size(s, next).solve_r4(w, h));
        // A blocked or imperceptible step must never write a preference the
        // user didn't see. Commit only the effective accepted width.
        if candidate.mode != Mode::Docked || candidate.size == current.size {
            self.clone()
        } else {
            self.with_panel_size(s, candidate.size)
        }
    }
    pub fn reset_size(&self, s: Side) -> State {
        self.with_panel_size(s, self.panel_range(s).2)
    }
    /// HO1-F2/F3: call when the client size changes (before the next solve).
    /// Cancels a separator drag whose side is no longer docked (no write) and
    /// drops a drawer when the band changes outside Focus Mode. Never touches prefs.
    pub fn on_viewport(&self, old_w: i32, w: i32, h: i32) -> State {
        let mut n = self.clone();
        if let Some(d) = n.drag
            && n.solve_r4(w, h).panel(d.side).mode != Mode::Docked
        {
            n.drag = None;
        }
        if !n.focus && n.drawer.is_some() && Band::of(old_w) != Band::of(w) {
            n.drawer = None;
        }
        n
    }
    /// Escape closes the innermost layer: drag, then drawer, then focus mode.
    pub fn escape(&self) -> (State, Option<&'static str>) {
        let mut n = self.clone();
        if n.drag.is_some() {
            n.drag = None;
            return (n, Some("drag"));
        }
        if n.drawer.is_some() {
            n.drawer = None;
            return (n, Some("drawer"));
        }
        if n.focus {
            return (n.toggle_focus(), Some("focus"));
        }
        (n, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn side(v: &Value) -> Option<Side> {
        match v.as_str()? {
            "left" => Some(Side::Left),
            "right" => Some(Side::Right),
            "bottom" => Some(Side::Bottom),
            _ => None,
        }
    }
    fn state(v: &Value) -> State {
        let mut s = State::default();
        for x in Side::ALL {
            let p = &v["prefs"][x.name()];
            s.prefs[x as usize] = Pref {
                open: p["open"].as_bool().unwrap(),
                size: p["size"].as_i64().unwrap() as i32,
            };
        }
        s.focus = v["focus"].as_bool().unwrap();
        s.drawer = side(&v["drawer"]);
        if v["drag"].is_object() {
            let d = &v["drag"];
            s.drag = Some(Drag {
                side: side(&d["side"]).unwrap(),
                origin: d["origin"].as_i64().unwrap() as i32,
                live: d["live"].as_i64().unwrap() as i32,
            });
        }
        s
    }

    #[test]
    fn shared_vectors_match_js_model() {
        // The form of a step needs 300 px, so a drag stops there and not at the
        // 260 px of the first model.
        let text = include_str!("workbench/layout-vectors.json");
        let v: Value = serde_json::from_str(text).unwrap();
        let cases = v["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 128);
        for c in cases {
            let (w, h) = (
                c["viewport"]["w"].as_i64().unwrap() as i32,
                c["viewport"]["h"].as_i64().unwrap() as i32,
            );
            let l = state(&c["state"]).solve(w, h);
            let e = &c["expect"];
            let name = c["name"].as_str().unwrap();
            assert_eq!(l.band.name(), e["band"], "{name} band");
            assert_eq!(l.rail as i64, e["rail"].as_i64().unwrap(), "{name} rail");
            assert_eq!(l.toolbar, e["toolbar"], "{name} toolbar");
            assert_eq!(
                l.chrome.subflow as i64,
                e["chrome"]["subflow"].as_i64().unwrap(),
                "{name}"
            );
            assert_eq!(
                l.chrome.status as i64,
                e["chrome"]["status"].as_i64().unwrap(),
                "{name}"
            );
            for s in Side::ALL {
                assert_eq!(
                    l.panel(s).mode.name(),
                    e[s.name()]["mode"],
                    "{name} {} mode",
                    s.name()
                );
                assert_eq!(
                    l.panel(s).size as i64,
                    e[s.name()]["size"].as_i64().unwrap(),
                    "{name} {} size",
                    s.name()
                );
            }
            for k in ["x", "y", "w", "h"] {
                let got = match k {
                    "x" => l.canvas.x,
                    "y" => l.canvas.y,
                    "w" => l.canvas.w,
                    _ => l.canvas.h,
                };
                assert_eq!(
                    got as i64,
                    e["canvas"][k].as_i64().unwrap(),
                    "{name} canvas.{k}"
                );
            }
            assert_eq!(
                l.drawer.map(|d| d.name()),
                e["drawer"].as_str(),
                "{name} drawer"
            );
        }
    }

    #[test]
    fn preferences_survive_any_resize_sequence() {
        let mut s = State::default();
        s.prefs[0].size = 320;
        let before = s.clone();
        for w in [1366, 1100, 1000, 900, 700, 900, 1366] {
            let _ = s.solve(w, 768);
        }
        assert_eq!(s, before);
        assert_eq!(s.solve(1366, 768).panel(Side::Left).mode, Mode::Docked);
    }

    #[test]
    fn escape_order_and_drag_cancel() {
        let s = State::default()
            .toggle_focus()
            .toggle_panel(Side::Right, 1366, 768)
            .begin_drag(Side::Right)
            .drag_to(-500);
        assert_eq!(s.solve(1366, 768).panel(Side::Right).size, 300);
        let (s, c) = s.escape();
        assert_eq!(c, Some("drag"));
        assert_eq!(s.pref(Side::Right).size, 340);
        let (s, c) = s.escape();
        assert_eq!(c, Some("drawer"));
        let (s, c) = s.escape();
        assert_eq!(c, Some("focus"));
        assert_eq!(s.persisted, 0);
    }
}

#[cfg(test)]
mod r4_closed_panel_tests {
    use super::*;
    #[test]
    fn a_closed_panel_leaves_its_whole_room_to_the_canvas() {
        let state = State::default();
        let opened = state.solve_r4(1288, 712);
        let closed = state
            .toggle_panel(Side::Left, 1288, 712)
            .toggle_panel(Side::Right, 1288, 712);
        let solved = closed.solve_r4(1288, 712);
        // Up to the edges of the window, without a strip beside it.
        assert_eq!(solved.canvas.x, solved.rail);
        assert_eq!(solved.canvas.w, 1288 - solved.rail);
        assert_eq!(
            solved.canvas.w - opened.canvas.w,
            opened.panel(Side::Left).size + opened.panel(Side::Right).size + 2 * m::GUTTER
        );
        let focused = closed.toggle_focus().solve_r4(1288, 712);
        assert_eq!(focused.canvas.w, 1288);
        let compact = state.solve_r4(352, 320);
        assert_eq!(compact.canvas.w, 352 - compact.rail);
    }

    #[test]
    fn transient_right_dock_resizes_canvas_at_compact_widths() {
        let mut state = State::default();
        state.prefs[Side::Right.idx()].open = false;
        state.right_dock = true;
        let properties = state.solve_r4(640, 480);
        assert_eq!(properties.panel(Side::Right).mode, Mode::Docked);
        assert!(properties.canvas.w >= m::CANVAS_MIN_W);
    }

    #[test]
    fn results_take_their_height_from_the_canvas_only() {
        let state = |results| State {
            results,
            ..State::default()
        };
        for (w, h) in [(1280, 720), (1366, 768), (1440, 900), (1920, 1080)] {
            let without = state(None).solve_r4(w, h);
            let closed = state(Some(m::RESULTS_BAR)).solve_r4(w, h);
            assert_eq!(closed.results.h, m::RESULTS_BAR);
            assert_eq!(closed.canvas.h, without.canvas.h - m::RESULTS_BAR);
            let open = state(Some(300)).solve_r4(w, h);
            assert_eq!(
                (open.canvas.x, open.canvas.w),
                (without.canvas.x, without.canvas.w)
            );
            assert!(open.canvas.h >= m::CANVAS_MIN_H, "{w}x{h}");
            assert_eq!(open.results.h, 300, "{w}x{h}");
            assert_eq!(open.results.x, open.canvas.x + m::GUTTER);
            assert_eq!(
                open.results.x + open.results.w,
                open.canvas.x + open.canvas.w - m::GUTTER
            );
            assert_eq!(
                open.results.y + open.results.h + m::GUTTER,
                h,
                "it ends where the panels end"
            );
            // What was chosen in a large window never hides the steps.
            let most = state(Some(1200)).solve_r4(w, h);
            assert_eq!(most.canvas.h, m::CANVAS_MIN_H);
        }
        for (w, h) in [(640, 430), (352, 320), (100, 100), (0, 0)] {
            let solved = state(Some(300)).solve_r4(w, h);
            assert!(solved.canvas.h >= 0 && solved.results.h >= 0, "{w}x{h}");
        }
    }

    #[test]
    fn a_wider_right_dock_takes_its_width_from_the_canvas() {
        let properties = State::default().solve_r4(1366, 768);
        let data = State::default().with_right_dock(414).solve_r4(1366, 768);
        assert_eq!(properties.panel(Side::Right).size, 340);
        let narrower = State::default().key_resize_docked(Side::Right, -1, false, 1366, 768);
        assert!(narrower.solve_r4(1366, 768).panel(Side::Right).size < 340);
        assert_eq!(
            State::default()
                .with_panel_size(Side::Right, 360)
                .solve_r4(1366, 768)
                .panel(Side::Right)
                .size,
            360
        );
        assert_eq!(data.panel(Side::Right).size, 414);
        assert!(data.canvas.w < properties.canvas.w);
    }
}
