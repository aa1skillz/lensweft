//! From Home into a workflow and back: the card grows into the canvas, and the
//! canvas goes back into its card. It is drawn over the new screen, which is
//! there at once and takes the keyboard and the mouse from its first frame.
use super::sketch::{Scale, Sketch, Went, picture};
use super::*;
use gpui::{Animation, AnimationExt as _, canvas, ease_out_quint, fill};
use std::cell::Cell;
use std::time::Duration;

pub(in crate::studio) const LASTS: Duration = Duration::from_millis(180);

/// The small picture on a card, and where it was drawn.
#[derive(Clone)]
pub(in crate::studio) struct Steps {
    pub(in crate::studio) sketch: Arc<Sketch>,
    pub(in crate::studio) went: Went,
    pub(in crate::studio) scale: Scale,
    pub(in crate::studio) room: f32,
    pub(in crate::studio) place: Bounds<Pixels>,
}

pub(in crate::studio) struct Zoom {
    /// Where the card is. On the way back it is known when Home was drawn.
    card: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// What was on the card, on the way into it.
    steps: Option<Steps>,
    back: bool,
    /// Each one is an animation of its own.
    at: usize,
}

impl Studio {
    pub(in crate::studio) fn zoom_from(
        &mut self,
        card: Option<(Bounds<Pixels>, Option<Steps>)>,
        cx: &mut Context<Self>,
    ) {
        if let Some((card, steps)) = card {
            self.start_zoom(Rc::new(Cell::new(Some(card))), steps, false, cx);
        }
    }

    pub(in crate::studio) fn zoom_back(
        &mut self,
        card: Rc<Cell<Option<Bounds<Pixels>>>>,
        cx: &mut Context<Self>,
    ) {
        self.start_zoom(card, None, true, cx);
    }

    fn start_zoom(
        &mut self,
        card: Rc<Cell<Option<Bounds<Pixels>>>>,
        steps: Option<Steps>,
        back: bool,
        cx: &mut Context<Self>,
    ) {
        if cx.reduce_motion() {
            return;
        }
        self.zooms += 1;
        let at = self.zooms;
        self.zoom = Some(Zoom {
            card,
            steps,
            back,
            at,
        });
        cx.spawn(async move |studio, cx| {
            cx.background_executor().timer(LASTS).await;
            let _ = studio.update(cx, |studio, cx| {
                if studio.zoom.as_ref().is_some_and(|zoom| zoom.at == at) {
                    studio.zoom = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Over everything else, and nothing for the mouse.
    pub(in crate::studio) fn zoom_view(&self, theme: Theme) -> Option<AnyElement> {
        let zoom = self.zoom.as_ref()?;
        let (card, back) = (zoom.card.clone(), zoom.back);
        // Its steps go while the paper grows, so it is the same card at first.
        let steps = zoom.steps.clone();
        let steps = move |part: f32| {
            let steps = steps.as_ref().filter(|_| part < 0.6)?;
            let picture = picture(&steps.sketch, steps.went, steps.scale, steps.room, theme);
            Some(
                picture
                    .absolute()
                    .left(steps.place.left())
                    .top(steps.place.top())
                    .opacity(1. - part / 0.6),
            )
        };
        let made = Animation::new(LASTS).with_easing(ease_out_quint());
        let view = move |part: f32| {
            let card = card.clone();
            // How much of the way from the card to the window.
            let out = if back { 1. - part } else { part };
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    let ground = gpui::Hsla::from(rgb(theme.ground));
                    window.paint_quad(fill(bounds, ground.opacity((1. - part) * 0.9)));
                    let Some(card) = card.get() else { return };
                    let mix = |from: Pixels, to: Pixels| from + (to - from) * out;
                    let grown = Bounds::from_corners(
                        point(
                            mix(card.left(), bounds.left()),
                            mix(card.top(), bounds.top()),
                        ),
                        point(
                            mix(card.right(), bounds.right()),
                            mix(card.bottom(), bounds.bottom()),
                        ),
                    );
                    let paper = gpui::Hsla::from(rgb(theme.workspace));
                    let radius = px(metrics::CARD_RADIUS * (1. - out));
                    // It is paper where the card is, and clears toward the end.
                    window.paint_quad(
                        fill(grown, paper.opacity(1. - part * part)).corner_radii(radius),
                    );
                },
            )
            .size_full()
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .with_animation(("home-zoom", zoom.at), made, move |all, part| {
                    all.child(view(part)).children(steps(part))
                })
                .into_any_element(),
        )
    }
}
