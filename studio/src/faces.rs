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

#[cfg(test)]
#[path = "faces_test.rs"]
mod tests;
