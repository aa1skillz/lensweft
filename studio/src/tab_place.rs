//! Where a part of the screen comes for Tab when it is painted elsewhere.
//!
//! GPUI sorts the stops by the groups around them and then by painting, and a
//! stop in a group comes after every stop outside one. The buttons that float
//! over the canvas are painted after the steps and still come first, so the
//! steps, and what follows them, each sit one group deeper.
use super::*;
use gpui::{Element, GlobalElementId, InspectorElementId, LayoutId};

/// Everything not named here comes first, in the order it is painted.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum TabPlace {
    Steps = 1,
    /// The panel to the right of the canvas.
    Beside,
    /// The view of a run and the messages under the canvas.
    Below,
}

impl TabPlace {
    pub(super) fn wrap(self, child: impl IntoElement) -> Placed {
        Placed(self, child.into_any_element())
    }
}

/// Draws its child as it is.
pub(super) struct Placed(TabPlace, AnyElement);

impl Element for Placed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.1.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.1.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        fn deeper(groups: u8, child: &mut AnyElement, window: &mut Window, cx: &mut App) {
            if groups == 0 {
                child.paint(window, cx);
            } else {
                window.with_tab_group(Some(0), |window| deeper(groups - 1, child, window, cx));
            }
        }
        deeper(self.0 as u8, &mut self.1, window, cx);
    }
}
