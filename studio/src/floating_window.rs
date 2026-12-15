//! An explicit secondary observation window. No run token, adapter, command
//! port, hide/minimize path, or global app activation is present here.
use super::*;
use crate::floating_controller::{self, Remembered, WorkArea};
use gpui::{
    AnyWindowHandle, DisplayId, TitlebarOptions, WeakEntity, WindowBackgroundAppearance,
    WindowBounds, WindowHandle, WindowKind, WindowOptions,
};

const HEIGHT: f32 = 280.;
const SHELL_FALLBACK: Msg = Msg::Source(
    "Could not open a reachable controller window. Studio is still available.",
    "Không thể mở cửa sổ điều khiển có thể truy cập. Studio vẫn dùng được.",
);
const OPENED: Msg = Msg::Source(
    "Controller window opened. Studio stays available.",
    "Đã mở cửa sổ điều khiển. Studio vẫn dùng được.",
);
const CLOSED: Msg = Msg::Source(
    "Controller window closed. Studio is still available.",
    "Cửa sổ điều khiển đã đóng. Studio vẫn dùng được.",
);
const OPENING: Msg = Msg::Source("Opening controller window…", "Đang mở cửa sổ điều khiển…");

/// The caller scopes a renderer-only view to the exact original panel/receiver.
/// None means that source is gone; a stale window must not follow another run.
pub(super) type Feed = Rc<dyn Fn(&Studio) -> Option<live_presentation::Evidence>>;

#[derive(Default)]
pub(super) enum Slot {
    #[default]
    Empty,
    Pending,
    Failed,
    Lost,
    Open(WindowHandle<ControllerWindow>),
}

fn rect(b: Bounds<Pixels>) -> [f32; 4] {
    [
        b.origin.x.into(),
        b.origin.y.into(),
        b.size.width.into(),
        b.size.height.into(),
    ]
}

fn work_areas(cx: &App) -> (Vec<DisplayId>, Vec<WorkArea>) {
    let mut displays = cx.displays();
    if let Some(primary) = cx.primary_display() {
        displays.retain(|d| d.id() != primary.id());
        displays.insert(0, primary);
    }
    displays
        .iter()
        .map(|display| {
            let monitor = display
                .uuid()
                .ok()
                .filter(|id| !id.is_nil())
                .map(|id| id.to_string());
            (
                display.id(),
                WorkArea {
                    monitor,
                    bounds: rect(display.visible_bounds()),
                },
            )
        })
        .unzip()
}

fn options(
    cx: &App,
    window: &Window,
    locale: Locale,
    memory: Option<&Remembered>,
) -> Option<WindowOptions> {
    let (ids, areas) = work_areas(cx);
    let selected = window
        .display(cx)
        .and_then(|d| ids.iter().position(|id| *id == d.id()));
    let placement = floating_controller::place(&areas, selected, memory, true, HEIGHT)?;
    let [x, y, w, h] = placement.bounds;
    Some(WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(
                locale
                    .label(Msg::Source("Floating Controller", "Bộ điều khiển nổi"))
                    .into(),
            ),
            ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(x), px(y)),
            size: size(px(w), px(h)),
        })),
        display_id: Some(ids[placement.area]),
        focus: false,
        is_movable: true,
        is_resizable: false,
        is_minimizable: false,
        // A standard platform titlebar provides supported OS movement. Do not
        // claim a desktop overlay, verified no-activation or compositor blur.
        kind: WindowKind::Floating,
        window_background: WindowBackgroundAppearance::Opaque,
        ..Default::default()
    })
}

impl Studio {
    pub(super) fn floating_window_ready(&self, cx: &App) -> bool {
        matches!(self.floating_window, Slot::Open(handle) if handle.read(cx).is_ok_and(|root| root.visible))
    }
    #[cfg(test)]
    pub(super) fn floating_window_id(&self, cx: &App) -> Option<gpui::WindowId> {
        let Slot::Open(handle) = self.floating_window else {
            return None;
        };
        self.floating_window_ready(cx)
            .then(|| AnyWindowHandle::from(handle).window_id())
    }

    fn note_controller_loss(
        &mut self,
        id: gpui::WindowId,
        closed: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.floating_window, Slot::Open(h) if AnyWindowHandle::from(h).window_id() == id)
        {
            return;
        }
        if closed {
            self.floating_window = Slot::Lost;
        }
        #[cfg(test)]
        self.lost_lab_controller(id, _window, cx);
        cx.notify();
    }

    /// Only the scoped lab host calls this after a matching Floating binding
    /// has attached. This setter cannot hide a view or promote a host ACK.
    #[cfg(test)]
    pub(super) fn set_floating_feed(&mut self, feed: Feed, cx: &mut Context<Self>) -> bool {
        let Slot::Open(handle) = self.floating_window else {
            return false;
        };
        handle
            .update(cx, |controller, _, cx| {
                controller.feed = feed;
                cx.notify();
            })
            .is_ok()
    }

    pub(super) fn floating_window_notice(&self, cx: &App) -> Option<Msg> {
        match self.floating_window {
            Slot::Pending => Some(OPENING),
            Slot::Failed => Some(SHELL_FALLBACK),
            Slot::Lost => Some(CLOSED),
            Slot::Open(_) if self.floating_window_ready(cx) => Some(OPENED),
            Slot::Open(handle) if handle.read(cx).is_ok() => Some(OPENING),
            _ => None,
        }
    }

    pub(super) fn open_floating_controller(
        &mut self,
        feed: Feed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.floating_window, Slot::Pending)
            || matches!(self.floating_window, Slot::Open(handle) if handle.read(cx).is_ok())
        {
            return;
        }
        // Opening again may beat the deferred close event. Retire that
        // exact previous window first; a stale event cannot retire the new one.
        if let Slot::Open(handle) = self.floating_window {
            self.note_controller_loss(AnyWindowHandle::from(handle).window_id(), true, window, cx);
        }
        let Some(opts) = options(cx, window, self.locale, self.floating_placement().as_ref())
        else {
            self.floating_window = Slot::Failed;
            cx.notify();
            return;
        };
        let source = window.window_handle();
        let entity = cx.entity();
        let weak = entity.downgrade();
        let locale = self.locale;
        let theme = self.theme();
        self.floating_window = Slot::Pending;
        let weak_for_view = weak.clone();
        let open = cx.open_window(opts, move |w, c| {
            c.new(|c| {
                ControllerWindow::new(source, weak_for_view, entity, feed, locale, theme, w, c)
            })
        });
        cx.spawn(async move |studio, c| {
            let result = open.await;
            let maybe_handle = result.ok();
            let owner_exists = c.update(|app| app.windows().contains(&source));
            if !owner_exists {
                if let Some(handle) = maybe_handle {
                    handle.update(c, |_, w, _| w.remove_window()).ok();
                }
                return;
            }
            let watcher = maybe_handle.and_then(|handle| {
                let owner = source.downcast::<Studio>()?;
                let id = AnyWindowHandle::from(handle).window_id();
                Some(c.update(|c| {
                    c.on_window_closed(move |c, closed| {
                        if closed == id {
                            c.defer(move |c| {
                                owner
                                    .update(c, |studio, window, c| {
                                        studio.note_controller_loss(id, true, window, c);
                                    })
                                    .ok();
                            });
                        }
                    })
                }))
            });
            let updated = studio.update(c, |s, c| {
                s.floating_window = maybe_handle.map_or(Slot::Failed, Slot::Open);
                s.floating_close_watch = watcher;
                c.notify();
            });
            // A pending platform open must not leave an orphan controller if
            // its owning Studio closed. This is visual cleanup, not Stop.
            if updated.is_err()
                && let Some(handle) = maybe_handle
            {
                handle.update(c, |_, w, _| w.remove_window()).ok();
            }
        })
        .detach();
        cx.notify();
    }
}

pub(super) struct ControllerWindow {
    source: AnyWindowHandle,
    studio: WeakEntity<Studio>,
    feed: Feed,
    locale: Locale,
    theme: Theme,
    show: FocusHandle,
    initial: WindowBounds,
    failed_restore: bool,
    visible: bool,
    _watch: gpui::Subscription,
    _visibility: gpui::Subscription,
}

impl ControllerWindow {
    #[allow(clippy::too_many_arguments)]
    fn new(
        source: AnyWindowHandle,
        studio: WeakEntity<Studio>,
        owner: Entity<Studio>,
        feed: Feed,
        locale: Locale,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial = window.window_bounds();
        let weak = studio.clone();
        window.on_window_should_close(cx, move |w, c| {
            save_position(&weak, initial, w, c);
            true
        });
        let watch = cx.observe(&owner, |_, _, cx| cx.notify());
        let visibility = cx.observe_window_visibility(window, |this, visibility, floating, cx| {
            let previous = std::mem::replace(&mut this.visible, visibility.is_visible());
            if previous
                && !this.visible
                && let Some(owner) = this.source.downcast::<Studio>()
            {
                let id = floating.window_handle().window_id();
                owner
                    .update(cx, |s, w, c| s.note_controller_loss(id, false, w, c))
                    .ok();
            } else {
                this.studio.update(cx, |_, cx| cx.notify()).ok();
            }
        });
        Self {
            source,
            studio,
            feed,
            locale,
            theme,
            show: cx.focus_handle().tab_stop(true),
            initial,
            failed_restore: false,
            visible: window.is_visible(),
            _watch: watch,
            _visibility: visibility,
        }
    }

    fn show_studio(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.source.downcast::<Studio>() else {
            return;
        };
        // Only a deliberate Show Studio gesture may request native activation.
        let restored = owner
            .update(cx, |s, w, c| {
                s.show_live_studio(w, c);
                w.activate_window();
            })
            .is_ok();
        self.failed_restore = !restored;
        if restored {
            save_position(&self.studio, self.initial, window, cx);
        }
        cx.notify();
    }
}

fn save_position(
    studio: &WeakEntity<Studio>,
    initial: WindowBounds,
    window: &Window,
    cx: &mut App,
) {
    let current = window.window_bounds();
    if current == initial || !matches!(current, WindowBounds::Windowed(_)) {
        return;
    }
    let bounds = current.get_bounds();
    let [x, y, _w, h] = rect(bounds);
    let center = bounds.center();
    let (_, areas) = work_areas(cx);
    if let Some(memory) =
        floating_controller::remember(&areas, [center.x.into(), center.y.into()], [x, y], true, h)
    {
        studio
            .update(cx, |s, c| {
                s.save_floating_placement(memory);
                c.notify();
            })
            .ok();
    }
}

impl Render for ControllerWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let available = self.studio.upgrade().is_some();
        let (locale, theme, evidence) = self
            .studio
            .read_with(cx, |s, _| {
                (s.locale, s.theme(), (self.feed)(s).unwrap_or_default())
            })
            .unwrap_or((
                self.locale,
                self.theme,
                live_presentation::Evidence::Unavailable,
            ));
        let title = locale.label(Msg::Source("Show Studio", "Hiện Studio"));
        let missing = locale.label(Msg::Source(
            "The original Studio window is unavailable.",
            "Cửa sổ Studio ban đầu không khả dụng.",
        ));
        div()
            .id("floating-window")
            .debug_selector(|| "floating-window".into())
            .role(Role::Application)
            .key_context("FloatingController")
            .size_full()
            .flex()
            .flex_col()
            .min_w_0()
            .bg(rgb(theme.panel))
            .text_color(rgb(theme.ink))
            .text_size(px(metrics::BODY))
            .child(
                div()
                    .id("floating-window-body")
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .child(floating_controller::surface(locale, theme, evidence, true)),
            )
            .child(
                div()
                    .flex_none()
                    .p_2()
                    .border_t_1()
                    .border_color(rgb(theme.border))
                    .when(available, |footer| {
                        footer.child(
                            button(theme, "floating-show-studio")
                                .debug_selector(|| "floating-show-studio".into())
                                .aria_label(title)
                                .track_focus(&self.show)
                                .justify_center()
                                .w_full()
                                .child(title)
                                .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, c| {
                                    if e.keystroke.modifiers == gpui::Modifiers::default()
                                        && !e.is_held
                                        && matches!(e.keystroke.key.as_str(), "enter" | "space")
                                    {
                                        this.show_studio(w, c);
                                        w.prevent_default();
                                        c.stop_propagation();
                                    }
                                }))
                                .on_click(cx.listener(|this, _, w, c| this.show_studio(w, c))),
                        )
                    })
                    .when(!available || self.failed_restore, |footer| {
                        footer.child(
                            div()
                                .id("floating-no-owner")
                                .role(Role::Status)
                                .aria_label(missing)
                                .child(missing),
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn missing_work_area_keeps_original_studio_surface_available(cx: &mut TestAppContext) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        let displays = cx.update(|_, c| c.displays());
        assert!(!displays.is_empty());
        for display in displays {
            cx.simulate_display_removed(display.id());
        }
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("view.live_execution");
        cx.simulate_keystrokes("enter tab tab enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("execution-summary").is_some());
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(w.is_visible() && s.live_presentation.is_some());
            assert!(matches!(s.floating_window, Slot::Failed));
            assert_eq!(c.windows().len(), 1);
        });
        cx.simulate_keystrokes("escape");
        assert!(studio.read_with(cx, |s, _| s.live_presentation.is_none()));
    }

    #[gpui::test]
    fn separate_controller_mounts_once_and_only_show_studio_activates_its_owner(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(640.), px(430.)));
        let owner = cx.update(|w, _| w.window_handle());
        let before = studio.read_with(cx, |s, _| s.document.editable().unwrap().document().clone());
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("view.live_execution");
        cx.simulate_keystrokes("enter tab tab enter enter");
        cx.run_until_parked();
        let controller = cx.update(|w, c| {
            assert!(w.is_visible());
            let s = studio.read(c);
            assert!(s.floating_window_ready(c));
            assert!(s.live_presentation.is_some());
            assert_eq!(c.windows().len(), 2);
            c.windows()
                .into_iter()
                .find(|h| *h != owner)
                .unwrap()
                .downcast::<ControllerWindow>()
                .unwrap()
        });
        // The lab installs a redacted display binding only after the window
        // has mounted. It neither changes Studio contents nor starts a run.
        cx.update(|_, c| {
            studio.update(c, |s, c| {
                assert!(s.set_floating_feed(
                    Rc::new(|_| Some(live_presentation::Evidence::Unavailable)),
                    c
                ));
            })
        });
        cx.simulate_keystrokes("enter");
        assert_eq!(cx.update(|_, c| c.windows().len()), 2);
        cx.cx.update(|c| {
            controller
                .update(c, |root, w, c| {
                    assert_eq!(root.source, owner);
                    root.show_studio(w, c);
                    assert!(!root.failed_restore);
                })
                .unwrap();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("execution-summary").is_some());
        cx.update(|w, c| {
            assert!(w.is_visible());
            assert_eq!(
                studio.read(c).document.editable().unwrap().document(),
                &before
            );
            controller.update(c, |_, w, _| w.remove_window()).unwrap();
        });
        cx.run_until_parked();
        cx.update(|w, c| {
            assert!(w.is_visible());
            assert!(!studio.read(c).floating_window_ready(c));
            assert_eq!(c.windows().len(), 1);
        });
    }
}
