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
        {
            // Visibility/close retires the matching command route. Loss
            // never issues Stop and must not reactivate a superseded route.
            self.lost_floating_lab_stop(id, _window, cx);
            self.lost_lab_controller(id, _window, cx);
        }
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
    #[cfg(test)]
    stop: FocusHandle,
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
            #[cfg(test)]
            if let Some(owner) = source.downcast::<Studio>()
                && owner
                    .update(c, |s, studio, _| {
                        s.lab_blocks_floating_close(w.window_handle().window_id(), studio)
                    })
                    .unwrap_or(false)
            {
                return false;
            }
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
            #[cfg(test)]
            stop: cx.focus_handle().tab_stop(true),
            initial,
            failed_restore: false,
            visible: window.is_visible(),
            _watch: watch,
            _visibility: visibility,
        }
    }

    #[cfg(test)]
    fn request_lab_stop(
        &self,
        window: &Window,
        mount: &super::lab_stop::Mount,
        cx: &mut Context<Self>,
    ) {
        if !self.visible || !window.is_visible() {
            return;
        }
        let Some(owner) = self.source.downcast::<Studio>() else {
            return;
        };
        let id = window.window_handle().window_id();
        owner
            .update(cx, |s, _, cx| s.request_mounted_lab_stop(id, mount, cx))
            .ok();
        cx.notify();
    }

    #[cfg(test)]
    fn refresh_lab_observation(
        &self,
        window: &Window,
        mount: &super::lab_stop::Mount,
        cx: &mut Context<Self>,
    ) {
        let mounted = || self.visible && window.is_visible();
        if !mounted() {
            return;
        }
        let Some(owner) = self.source.downcast::<Studio>() else {
            return;
        };
        let id = window.window_handle().window_id();
        owner
            .update(cx, |s, _, c| {
                s.refresh_floating_lab_observation(id, mount, &mounted, c)
            })
            .ok();
        cx.notify();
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        // Both availability and the gesture are rechecked by the exact
        // Wave N mounted route. Only the lab test profile compiles a control.
        #[cfg(not(test))]
        let refresh: Option<AnyElement> = None;
        #[cfg(test)]
        let refresh = (self.visible && _window.is_visible())
            .then(|| {
                self.studio
                    .read_with(cx, |s, _| {
                        s.floating_lab_refresh(_window.window_handle().window_id())
                    })
                    .ok()
                    .flatten()
            })
            .flatten()
            .map(|mount| {
                let label = locale.label(Msg::Source("Refresh observation", "Làm mới quan sát"));
                let key_mount = mount.clone();
                button(theme, "floating-lab-refresh")
                    .debug_selector(|| "floating-lab-refresh".into())
                    .accessibility_id("floating-lab-refresh")
                    .role(Role::Button)
                    .aria_label(label)
                    .track_focus(&self.stop)
                    .justify_center()
                    .min_h(px(metrics::BUTTON))
                    .h_auto()
                    .py_1()
                    .px_2()
                    .child(div().min_w_0().child(label))
                    .on_key_down(cx.listener(move |this, e: &KeyDownEvent, w, c| {
                        if e.keystroke.modifiers == gpui::Modifiers::default()
                            && !e.is_held
                            && matches!(e.keystroke.key.as_str(), "enter" | "space")
                        {
                            this.refresh_lab_observation(w, &key_mount, c);
                            w.prevent_default();
                            c.stop_propagation();
                        }
                    }))
                    .on_click(cx.listener(move |this, e: &gpui::ClickEvent, w, c| {
                        if e.click_count() == 1 {
                            this.refresh_lab_observation(w, &mount, c);
                        }
                    }))
                    .into_any_element()
            });
        #[cfg(test)]
        let mounted_stop = {
            let mount = (self.visible && _window.is_visible())
                .then(|| {
                    self.studio
                        .read_with(cx, |s, _| {
                            s.enabled_lab_stop(_window.window_handle().window_id())
                        })
                        .ok()
                        .flatten()
                })
                .flatten();
            if mount.is_none()
                && refresh.is_none()
                && available
                && _window.is_visible()
                && self.stop.is_focused(_window)
            {
                // The focused control just lost authority. Keep focus on a
                // reachable control in this window; never activate Studio.
                _window.focus(&self.show, cx);
            }
            mount.map(|mount| {
                let stop = locale.label(Msg::Source("Stop", "Dừng"));
                let key_mount = mount.clone();
                button(theme, "floating-stop")
                    .debug_selector(|| "floating-stop".into())
                    .accessibility_id("floating-stop")
                    .role(Role::Button)
                    .aria_label(stop)
                    .aria_description(locale.label(Msg::Source(
                        "Request Stop from the authorized owner.",
                        "Gửi yêu cầu dừng tới chủ thể đã cấp quyền.",
                    )))
                    .track_focus(&self.stop)
                    .justify_center()
                    .min_w(px(84.))
                    .flex_1()
                    .h_auto()
                    .min_h(px(metrics::BUTTON))
                    .px_2()
                    .py_1()
                    .child(div().min_w_0().child(stop))
                    .on_key_down(cx.listener(move |this, e: &KeyDownEvent, w, c| {
                        if e.keystroke.modifiers == gpui::Modifiers::default()
                            && !e.is_held
                            && matches!(e.keystroke.key.as_str(), "enter" | "space")
                        {
                            this.request_lab_stop(w, &key_mount, c);
                            w.prevent_default();
                            c.stop_propagation();
                        }
                    }))
                    .on_click(cx.listener(move |this, e: &gpui::ClickEvent, w, c| {
                        if e.click_count() == 1 {
                            this.request_lab_stop(w, &mount, c);
                        }
                    }))
                    .into_any_element()
            })
        };
        let unavailable_stop = || {
            floating_controller::unavailable_stop(locale, theme)
                .min_w(px(84.))
                .flex_1()
                .into_any_element()
        };
        #[cfg(test)]
        let (scoped_stop, stop_control) = (
            mounted_stop.is_some(),
            mounted_stop.unwrap_or_else(unavailable_stop),
        );
        #[cfg(not(test))]
        let (scoped_stop, stop_control) = (false, unavailable_stop());
        let stop_notice = if scoped_stop {
            locale.label(Msg::Source(
                "Stop sends a request. It does not confirm a result.",
                "Dừng chỉ gửi yêu cầu, chưa xác nhận kết quả.",
            ))
        } else {
            floating_controller::stop_unavailable(locale)
        };
        let title = locale.label(Msg::Source("Show Studio", "Hiện Studio"));
        let missing = locale.label(Msg::Source(
            "The original Studio window is unavailable.",
            "Cửa sổ Studio ban đầu không khả dụng.",
        ));
        div()
            .id("floating-window")
            .debug_selector(|| "floating-window".into())
            .role(Role::Application)
            .aria_label(floating_controller::controller_title(locale))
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
                    .debug_selector(|| "floating-window-body".into())
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .child(floating_controller::observation(
                        locale,
                        theme,
                        evidence,
                        true,
                        scoped_stop,
                    )),
            )
            // This footer is outside observation scrolling. Longer terminal
            // or recovery copy never pushes Stop or Show Studio out of view.
            .child(
                div()
                    .id("floating-window-footer")
                    .debug_selector(|| "floating-window-footer".into())
                    .flex()
                    .flex_col()
                    .gap_1()
                    .flex_none()
                    .p_2()
                    .border_t_1()
                    .border_color(rgb(theme.border))
                    .bg(rgb(theme.panel))
                    .child(div().flex().flex_wrap().gap_2().child(stop_control).when(
                        available,
                        |controls| {
                            controls.child(
                                button(theme, "floating-show-studio")
                                    .debug_selector(|| "floating-show-studio".into())
                                    .aria_label(title)
                                    .track_focus(&self.show)
                                    .justify_center()
                                    .min_w(px(104.))
                                    .flex_1()
                                    .h_auto()
                                    .min_h(px(metrics::BUTTON))
                                    .px_2()
                                    .py_1()
                                    .child(div().min_w_0().child(title))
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
                        },
                    ))
                    .child(
                        div()
                            .id("floating-stop-notice")
                            .debug_selector(|| "floating-stop-notice".into())
                            .text_size(px(metrics::CAPTION))
                            .line_height(px(16.))
                            .text_color(rgb(theme.muted))
                            .child(stop_notice),
                    )
                    .when_some(refresh, |footer, refresh| footer.child(refresh))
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

#[cfg(all(test, debug_assertions))]
mod compact_geometry_tests {
    use super::*;
    use crate::wave_k_presentation::LabSession;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_runtime::live_observation::{
        Observation, Presentation, StopRequest, Terminal, View,
    };

    #[gpui::test]
    fn compact_controller_keeps_footer_reachable_for_real_request_and_terminal(
        cx: &mut TestAppContext,
    ) {
        cx.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        let owner = cx.update(|w, _| w.window_handle());
        cx.simulate_resize(size(px(911.), px(512.)));
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("view.live_execution");
        cx.simulate_keystrokes("enter tab tab enter");
        cx.run_until_parked();
        let secondary = cx.update(|w, c| {
            assert!(w.is_visible() && studio.read(c).floating_window_ready(c));
            c.windows().into_iter().find(|h| *h != owner).unwrap()
        });
        let mut floating = VisualTestContext::from_window(secondary, &cx.cx);
        floating.simulate_accessibility_activation();
        for (locale, dark, width) in [(Locale::Vi, true, 320.), (Locale::En, false, 240.)] {
            floating.simulate_resize(size(px(width), px(280.)));
            let mut host = LabSession::new();
            let passive = host.attach(Presentation::Floating);
            let observer = passive.observation();
            cx.update(|_, c| {
                studio.update(c, |s, c| {
                    s.locale = locale;
                    s.apply_theme(dark, c);
                    let reader = observer.clone();
                    assert!(s.set_floating_feed(
                        Rc::new(move |_| Some(live_presentation::Evidence::WaveK(reader.view()))),
                        c,
                    ));
                    c.notify();
                })
            });
            for phase in 0..3 {
                match phase {
                    0 => assert_eq!(observer.view(), View::Awaiting),
                    1 => {
                        host.request_stop_for_fixture();
                        assert!(host.refresh(&passive));
                        assert!(matches!(
                            observer.view(),
                            View::Observed(Observation {
                                stop: StopRequest::Requested,
                                terminal: None,
                                ..
                            })
                        ));
                    }
                    _ => {
                        assert!(host.run_once());
                        assert!(host.refresh(&passive));
                        assert!(matches!(
                            observer.view(),
                            View::Observed(Observation {
                                terminal: Some(Terminal::ObservedStop),
                                ..
                            })
                        ));
                    }
                }
                studio.update(cx, |_, c| c.notify());
                floating.run_until_parked();
                let frame = floating.debug_bounds("floating-window").unwrap();
                let body = floating.debug_bounds("floating-window-body").unwrap();
                let footer = floating.debug_bounds("floating-window-footer").unwrap();
                assert!(body.bottom() <= footer.top());
                assert!(footer.bottom() <= frame.bottom());
                for id in [
                    "floating-stop",
                    "floating-stop-notice",
                    "floating-show-studio",
                ] {
                    let bounds = floating.debug_bounds(id).unwrap();
                    assert!(
                        bounds.left() >= footer.left()
                            && bounds.right() <= footer.right()
                            && bounds.top() >= footer.top()
                            && bounds.bottom() < footer.bottom(),
                        "{locale:?} {width}x280 phase {phase}: {id} {bounds:?}, footer {footer:?}",
                    );
                }
            }
            floating.update(|w, _| {
                let json: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = json["nodes"].as_object().unwrap();
                assert!(nodes.values().any(|n| n["aria"]["role"] == "Button"
                    && n["aria"]["description"] == floating_controller::stop_unavailable(locale)));
                let show = locale.label(Msg::Source("Show Studio", "Hiện Studio"));
                assert!(
                    nodes
                        .values()
                        .any(|n| n["aria"]["role"] == "Button" && n["aria"]["label"] == show)
                );
            });
            let before = observer.view();
            let stop = floating.debug_bounds("floating-stop").unwrap().center();
            floating.simulate_click(stop, Default::default());
            assert_eq!(
                observer.view(),
                before,
                "passive Stop cannot contact the owner"
            );
            assert!(!host.run_once());
            cx.update(|w, _| assert!(w.is_visible()));
        }
    }
}
