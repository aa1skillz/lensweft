//! Studio draws in two parts. The canvas is a view of its own and keeps its last
//! picture until something changes; all the rest is the other part.
//!
//! GPUI draws a view again when it is told to, and also when the pointer enters
//! or leaves something in it. So the pointer over a panel, or the caret in a
//! field, says nothing to the canvas. Studio itself speaks up only when
//! something changed, and then both parts are drawn. Some state settles during
//! the frame itself or is owned by GPUI (scroll, focus, drag); compare it before
//! reusing the canvas. An adding form reads its ghost from live fields, and a
//! running canvas can change during layout, so both draw directly.
use super::*;
use adaptive::Shell;

pub(super) struct Faces {
    frame: Entity<Frame>,
    canvas: Entity<Canvas>,
    /// What the frame settled for the canvas, now and when it was drawn last.
    now: RefCell<Option<Settled>>,
    drawn: RefCell<Option<Settled>>,
    pub(super) reader: Reader,
    #[cfg(test)]
    pictures: Cell<usize>,
}

/// Who else looks at the canvas than the eye.
#[derive(Default)]
pub(super) struct Reader {
    /// A screen reader is told of every step, also far from the window.
    aloud: Cell<bool>,
    /// What has the keyboard, which can be there too. Not held on to: what is
    /// gone has to lose the keyboard.
    focus: RefCell<Option<gpui::WeakFocusHandle>>,
}

impl Reader {
    fn look(&self, window: &Window, cx: &App) {
        self.aloud.set(window.is_a11y_active());
        let focus = window.focused(cx).map(|focus| focus.downgrade());
        self.focus.replace(focus);
    }

    /// Something far from the window needs no more than its place in the order of
    /// Tab, unless somebody reads it or uses it from there.
    pub(super) fn passes(&self, focus: Option<&gpui::FocusHandle>) -> bool {
        !self.aloud.get()
            && !focus.is_some_and(|focus| {
                self.focus
                    .borrow()
                    .as_ref()
                    .is_some_and(|held| held == focus)
            })
    }
}

/// Studio works these out while it draws, after the last word to the canvas.
#[derive(Clone, PartialEq)]
struct Settled {
    shell: Rc<Shell>,
    held: Option<camera::Pose>,
    rooms: Rc<[crate::graph::Room]>,
    offset: Point<Pixels>,
    most: Point<Pixels>,
    dragged: bool,
    focus: Option<gpui::WeakFocusHandle>,
    pointer_focus: bool,
    active: bool,
    draft: Option<DraftPin>,
    chosen: Option<Id>,
    view: Option<View>,
    camera: Camera,
    theme: bool,
    locale: Locale,
    live: bool,
}

pub(super) struct Frame {
    studio: gpui::WeakEntity<Studio>,
}

struct Canvas {
    studio: gpui::WeakEntity<Studio>,
    _changes: gpui::Subscription,
}

impl Faces {
    pub(super) fn new(cx: &mut Context<Studio>) -> Self {
        let studio = cx.entity();
        Self {
            frame: cx.new(|_| Frame {
                studio: studio.downgrade(),
            }),
            canvas: cx.new(|cx| Canvas {
                studio: studio.downgrade(),
                _changes: cx.observe(&studio, |_, _, cx| cx.notify()),
            }),
            now: RefCell::default(),
            drawn: RefCell::default(),
            reader: Reader::default(),
            #[cfg(test)]
            pictures: Cell::default(),
        }
    }
}

impl Render for Frame {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let face = self.studio.update(cx, |s, cx| s.frame(window, cx));
        face.unwrap_or_else(|_| gpui::Empty.into_any_element())
    }
}

impl Render for Canvas {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let face = self.studio.update(cx, |s, cx| {
            s.faces.reader.look(window, cx);
            for control in s.canvas_controls.get_mut().values_mut() {
                control.drawn = false;
            }
            let canvas = s.canvas_now(cx);
            let controls = s.canvas_controls.get_mut();
            controls.retain(|_, control| control.drawn);
            canvas
        });
        let canvas = face.ok().flatten();
        div().size_full().flex().flex_col().children(canvas)
    }
}

impl Studio {
    pub(super) fn frame_face(&self) -> Entity<Frame> {
        self.faces.frame.clone()
    }

    /// The canvas, as it was drawn last where nothing changed.
    pub(super) fn canvas_face(
        &self,
        shell: &Shell,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let draft = self.document.editable();
        let drawn = self.faces.drawn.borrow();
        let previous = drawn.as_ref();
        let rooms = self.navigation.rooms.borrow();
        let now = Settled {
            shell: previous
                .filter(|previous| previous.shell.as_ref() == shell)
                .map_or_else(|| Rc::new(shell.clone()), |previous| previous.shell.clone()),
            held: self.navigation.held.get(),
            rooms: previous
                .filter(|previous| previous.rooms.as_ref() == rooms.as_slice())
                .map_or_else(
                    || Rc::from(rooms.as_slice()),
                    |previous| previous.rooms.clone(),
                ),
            offset: self.scroll.offset(),
            most: self.scroll.max_offset(),
            dragged: cx.has_active_drag(),
            focus: window.focused(cx).map(|focus| focus.downgrade()),
            pointer_focus: self.focus_seen.1,
            active: window.is_window_active(),
            draft: DraftPin::current(self),
            chosen: draft.and_then(|draft| draft.selected.clone()),
            view: draft.map(|draft| draft.view),
            camera: self.camera,
            theme: self.dark,
            locale: self.locale,
            live: self.ghost_place().is_some() || self.in_memory.is_some(),
        };
        let reuse = !now.live && !window.is_a11y_active() && previous == Some(&now);
        self.faces.now.replace(Some(now));
        let canvas = self.faces.canvas.clone();
        let high = px(shell.layout.canvas.h as f32);
        // GPUI leaves a view that it does not draw out of what a screen reader
        // is told, so with one everything is drawn.
        if !reuse {
            let view = div().flex().flex_col().flex_1().min_w_0().min_h_0();
            return view.max_h(high).child(canvas).into_any_element();
        }
        let place = gpui::StyleRefinement::default();
        let place = place.flex_1().min_w_0().min_h_0().max_h(high);
        canvas.cached(place).into_any_element()
    }

    fn canvas_now(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        #[cfg(test)]
        self.faces.pictures.update(|pictures| pictures + 1);
        let now = self.faces.now.borrow().clone()?;
        let shell = now.shell.clone();
        self.faces.drawn.replace(Some(now));
        let draft = self.document.editable()?;
        let canvas = self.designer(draft, &shell, self.theme(), cx);
        Some(canvas.into_any_element())
    }
}

// Keep native Tab order even across a long invisible run of cards. Only the
// stop order is cached. World bounds for reveal are published every prepaint.
pub(super) enum Place {
    Draw(AnyElement),
    Stop(FocusHandle),
}

struct Stops(Vec<FocusHandle>);

impl Render for Stops {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().children(self.0.iter().map(|focus| {
            div()
                .id(ElementId::from(focus))
                .track_focus(focus)
                .absolute()
                .size(px(1.))
        }))
    }
}

type StopSlot = Rc<RefCell<Option<Entity<Stops>>>>;
#[derive(Default)]
pub(super) struct StopCache(RefCell<HashMap<usize, StopSlot>>);

#[derive(gpui::IntoElement)]
struct Bank {
    slot: StopSlot,
    handles: Vec<FocusHandle>,
    offset: Point<Pixels>,
}

impl gpui::RenderOnce for Bank {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut slot = self.slot.borrow_mut();
        if slot
            .as_ref()
            .is_none_or(|old| old.read(cx).0 != self.handles)
        {
            *slot = Some(cx.new(|_| Stops(self.handles)));
        }
        // The parent scrolls, but these empty keyboard targets need no moving
        // layout. They have no mouse handlers or ink.
        slot.as_ref().unwrap().clone().cached(
            gpui::StyleRefinement::default()
                .absolute()
                .left(-self.offset.x)
                .top(-self.offset.y)
                .size(px(1.)),
        )
    }
}

impl StopCache {
    pub(super) fn mount(
        &self,
        items: impl Iterator<Item = Place>,
        offset: Point<Pixels>,
    ) -> Vec<AnyElement> {
        let mut views = Vec::new();
        let mut handles = Vec::new();
        let mut cache = self.0.borrow_mut();
        let flush = |views: &mut Vec<AnyElement>,
                     handles: &mut Vec<FocusHandle>,
                     end: usize,
                     cache: &mut HashMap<usize, StopSlot>| {
            if handles.is_empty() {
                return;
            }
            let slot = Rc::clone(cache.entry(end).or_default());
            views.push(
                Bank {
                    slot,
                    handles: std::mem::take(handles),
                    offset,
                }
                .into_any_element(),
            );
        };
        for (at, item) in items.enumerate() {
            if at % 64 == 0 {
                flush(&mut views, &mut handles, at, &mut cache);
            }
            match item {
                Place::Stop(focus) => handles.push(focus),
                Place::Draw(view) => {
                    flush(&mut views, &mut handles, at, &mut cache);
                    views.push(view);
                }
            }
        }
        flush(&mut views, &mut handles, usize::MAX, &mut cache);
        views
    }
}

#[cfg(test)]
#[path = "faces_test.rs"]
mod tests;
