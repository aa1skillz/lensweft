use super::*;
use palette::Command as Cmd;

pub(super) fn tip(
    theme: Theme,
    label: &str,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
    let label = label.to_owned();
    move |_, cx| cx.new(|_| rail::RailTip(label.clone(), theme)).into()
}

impl Menu {
    fn entries(self, editable: bool) -> &'static [Cmd] {
        use Cmd::*;
        match self {
            Self::File => &[Open, Save, SaveAs],
            Self::View => &[Actions, Inspector, Focus, Appearance],
            Self::Layout if editable => &[Vertical, Horizontal, Fit],
            Self::Layout => &[Vertical, Horizontal],
        }
    }
}

impl Studio {
    pub(super) fn open_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_menu(Menu::View, window, cx)
    }

    pub(super) fn open_menu(&mut self, menu: Menu, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx) {
            return;
        }
        cx.stop_active_drag(window);
        self.cancel_resize();
        self.menu = Some(menu);
        let selected = match menu {
            Menu::File | Menu::View => 0,
            Menu::Layout => usize::from(
                self.document
                    .editable()
                    .is_some_and(|d| d.editor().orientation() == Orientation::Horizontal),
            ),
        };
        window.focus(&self.menu_items[selected], cx);
        cx.notify();
    }

    fn reason(&self, cmd: Cmd) -> Option<&'static str> {
        if self.property.is_some() {
            return Some(self.locale.label([
                "Apply or cancel the property edit",
                "Áp dụng hoặc hủy chỉnh sửa",
            ]));
        }
        if self.file_busy {
            return Some(
                self.locale
                    .label(["File operation in progress", "Đang xử lý tệp"]),
            );
        }
        if self.document.editable().is_none()
            && !matches!(
                cmd,
                Cmd::Open | Cmd::Actions | Cmd::Inspector | Cmd::Focus | Cmd::Appearance
            )
        {
            return Some(
                self.locale
                    .label(["Read-only workflow", "Quy trình chỉ đọc"]),
            );
        }
        if cmd == Cmd::Undo
            && !self
                .document
                .editable()
                .is_some_and(|d| d.editor().can_undo())
        {
            return Some(
                self.locale
                    .label(["Nothing to undo", "Không có gì để hoàn tác"]),
            );
        }
        None
    }

    pub(super) fn choose_menu(&mut self, index: usize, w: &mut Window, c: &mut Context<Self>) {
        let Some(cmd) = self
            .menu
            .and_then(|m| m.entries(self.document.editable().is_some()).get(index))
            .copied()
        else {
            return;
        };
        if self.reason(cmd).is_some() {
            return;
        }
        self.close_menu(w, c);
        self.execute(cmd, w, c);
    }

    pub(super) fn choice_menu(
        &self,
        menu: Menu,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let (id, context) = match menu {
            Menu::File => ("file-menu", "FileMenu"),
            Menu::View => ("view-menu", "ViewMenu"),
            Menu::Layout => ("canvas-layout-menu", "CanvasLayoutMenu"),
        };
        let entries = menu.entries(self.document.editable().is_some());
        let height = metrics::BUTTON.max(shell.line + 4.);
        deferred(
            div()
                .id(id)
                .role(Role::Menu)
                .aria_label(match menu {
                    Menu::File => self.locale.label(["File", "Tệp"]),
                    Menu::View => self.locale.label(["View", "Xem"]),
                    Menu::Layout => self.locale.label(["Layout", "Bố cục"]),
                })
                .key_context(context)
                .absolute()
                .when(menu == Menu::Layout, |d| {
                    d.bottom(px(height + 6.)).right_0()
                })
                .when(menu != Menu::Layout, |d| d.top(px(height + 3.)).left_0())
                .w(px(shell.menu_width))
                .p_1()
                .rounded(px(metrics::CONTROL_RADIUS))
                .border_1()
                .border_color(rgb(theme.border))
                .bg(rgb(theme.panel))
                .shadow_lg()
                .occlude()
                .on_key_down(cx.listener(move |this, e: &KeyDownEvent, w, c| {
                    let n = entries.len();
                    let current = this
                        .menu_items
                        .iter()
                        .position(|f| f.is_focused(w))
                        .unwrap_or(0);
                    let next = match e.keystroke.key.as_str() {
                        "up" => (current + n - 1) % n,
                        "down" => (current + 1) % n,
                        "home" => 0,
                        "end" => n - 1,
                        _ => return,
                    };
                    c.stop_propagation();
                    w.focus(&this.menu_items[next], c);
                }))
                .children(entries.iter().enumerate().map(|(i, &cmd)| {
                    let label = cmd.label(self.locale);
                    let reason = self.reason(cmd);
                    let active = match cmd {
                        Cmd::Focus => self.workbench.focus,
                        Cmd::Actions | Cmd::Inspector => matches!(
                            shell
                                .layout
                                .panel(if cmd == Cmd::Actions {
                                    Side::Left
                                } else {
                                    Side::Right
                                })
                                .mode,
                            Mode::Docked | Mode::Overlay
                        ),
                        Cmd::Vertical | Cmd::Horizontal => {
                            self.document.editable().is_some_and(|d| {
                                (d.editor().orientation() == Orientation::Horizontal)
                                    == (cmd == Cmd::Horizontal)
                            })
                        }
                        _ => false,
                    };
                    button(theme, ("menu-command", i))
                        .role(Role::MenuItem)
                        .track_focus(&self.menu_items[i])
                        .tab_stop(false)
                        .key_context("CommandItem")
                        .h(px(height))
                        .px_2()
                        .aria_label(format!("{label} {}", reason.unwrap_or(cmd.shortcut())))
                        .when(active, |d| {
                            d.bg(rgb(theme.selection)).aria_toggled(Toggled::True)
                        })
                        .when(reason.is_some(), |d| {
                            d.text_color(rgb(theme.muted)).cursor_default()
                        })
                        .child(
                            div()
                                .w(px(16.))
                                .when(active, |d| d.child(Icon::Check.glyph(theme.accent))),
                        )
                        .child(label)
                        .child(
                            div()
                                .ml_auto()
                                .text_color(rgb(theme.muted))
                                .text_size(px(shell.caption))
                                .child(cmd.shortcut()),
                        )
                        .on_click(cx.listener(move |this, _, w, c| this.choose_menu(i, w, c)))
                }))
                .when(
                    self.document.editable().is_none() && menu != Menu::View,
                    |d| {
                        d.child(
                            div().p_2().text_size(px(shell.caption)).child(
                                self.locale
                                    .label(["Read-only workflow", "Quy trình chỉ đọc"]),
                            ),
                        )
                    },
                ),
        )
        .with_priority(1)
    }

    pub(super) fn file_bar(
        &self,
        theme: Theme,
        shell: &Shell,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let trigger = |menu, label: &'static str, focus: &FocusHandle, context, id| {
            div()
                .relative()
                .flex_none()
                .child(
                    button(theme, id)
                        .h(px(metrics::BUTTON.max(shell.line + 4.)))
                        .key_context(context)
                        .track_focus(focus)
                        .aria_label(label)
                        .when(self.menu.is_none(), |d| d.tooltip(tip(theme, label)))
                        .aria_expanded(self.menu == Some(menu))
                        .px_2()
                        .child(label)
                        .child(Icon::Down.glyph(theme.muted))
                        .on_click(cx.listener(move |this, _, w, c| this.open_menu(menu, w, c))),
                )
                .when(self.menu == Some(menu), |d| {
                    d.child(self.choice_menu(menu, shell, theme, cx))
                })
        };
        div()
            .flex()
            .items_center()
            .text_size(px(shell.font))
            .line_height(px(shell.line))
            .h(px(shell.layout.chrome.tabs as f32))
            .flex_none()
            .px_3()
            .gap_1()
            .border_b_1()
            .border_color(rgb(theme.border))
            .bg(rgb(theme.panel))
            .child(trigger(
                Menu::File,
                self.locale.label(["File", "Tệp"]),
                &self.file_trigger,
                "FileTrigger",
                "file-trigger",
            ))
            .child(trigger(
                Menu::View,
                self.locale.label(["View", "Xem"]),
                &self.view_trigger,
                "ViewTrigger",
                "view-trigger",
            ))
            .child(self.search_button(theme, shell))
            .child(
                div()
                    .id("active-document")
                    .role(Role::Tab)
                    .aria_selected(true)
                    .aria_label(self.document_label())
                    .h_full()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .border_b_2()
                    .border_color(rgb(theme.accent))
                    .bg(rgb(theme.workspace))
                    .child(Icon::File.glyph(theme.muted))
                    .child(div().min_w_0().truncate().child(self.document.title()))
                    .when(
                        self.document.editable().is_some_and(Draft::is_dirty),
                        |tab| {
                            tab.child(
                                div()
                                    .flex_none()
                                    .size(px(8.))
                                    .rounded_full()
                                    .bg(rgb(theme.accent)),
                            )
                        },
                    ),
            )
    }

    pub(super) fn toolbar(
        &self,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let visible = |side| matches!(shell.layout.panel(side).mode, Mode::Docked | Mode::Overlay);
        let full = shell.layout.toolbar == "full";
        let modes = full || shell.layout.toolbar == "overflow";
        let control = |cmd: Cmd, icon: Icon, selected: Option<bool>, show: bool| {
            let label = cmd.label(self.locale);
            let reason = self.reason(cmd);
            let text = format!("{label} {}", reason.unwrap_or(cmd.shortcut()));
            let active = selected == Some(true);
            button(theme, cmd.id())
                .h(px(metrics::BUTTON.max(shell.line + 4.)))
                .px_2()
                .aria_label(text.clone())
                .tooltip(tip(theme, &text))
                .when_some(selected, |d, value| d.aria_toggled(toggled(value)))
                .when(active, |d| {
                    d.bg(rgb(theme.selection)).text_color(rgb(theme.accent))
                })
                .when(reason.is_some(), |d| {
                    d.tab_stop(false)
                        .cursor_default()
                        .text_color(rgb(theme.muted))
                })
                .child(icon.glyph(if active { theme.accent } else { theme.muted }))
                .when(show, |d| d.child(label))
                .when(reason.is_none(), |d| {
                    d.on_click(cx.listener(move |this, _, w, c| {
                        if this.reason(cmd).is_none() {
                            this.execute(cmd, w, c)
                        }
                    }))
                })
        };
        let divider = || div().h_5().w(px(1.)).mx_1().bg(rgb(theme.border));
        div()
            .flex()
            .items_center()
            .text_size(px(shell.font))
            .line_height(px(shell.line))
            .h(px(shell.layout.chrome.toolbar as f32))
            .flex_none()
            .px_3()
            .gap_1()
            .border_b_1()
            .border_color(rgb(theme.border))
            .bg(rgb(theme.panel))
            .child(
                control(Cmd::Actions, Icon::Actions, Some(visible(Side::Left)), full)
                    .track_focus(&self.library_trigger)
                    .key_context("LibraryTrigger"),
            )
            .child(divider())
            .child(control(Cmd::Undo, Icon::Undo, None, full))
            .child(control(Cmd::Insert, Icon::Plus, None, full))
            .child(divider())
            .when_some(self.document.editable(), |d, draft| {
                let flow = draft.view == View::Flowchart;
                d.child(control(Cmd::Flowchart, Icon::Canvas, Some(flow), modes))
                    .child(
                        control(Cmd::Steps, Icon::Steps, Some(!flow), modes)
                            .track_focus(&self.steps_focus),
                    )
            })
            .child(div().flex_1())
            .child(
                control(
                    Cmd::Inspector,
                    Icon::Properties,
                    Some(visible(Side::Right)),
                    full,
                )
                .track_focus(&self.properties_trigger)
                .key_context("PropertiesTrigger"),
            )
            .when(full || shell.layout.focus, |bar| {
                bar.child(
                    button(theme, "view.focus")
                        .h(px(metrics::BUTTON.max(shell.line + 4.)))
                        .px_2()
                        .key_context("FocusTrigger")
                        .track_focus(&self.focus_trigger)
                        .aria_label(Cmd::Focus.label(self.locale))
                        .tooltip(tip(theme, Cmd::Focus.label(self.locale)))
                        .aria_toggled(toggled(self.workbench.focus))
                        .when(self.workbench.focus, |d| d.bg(rgb(theme.selection)))
                        .child(Cmd::Focus.label(self.locale))
                        .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                        .on_click(cx.listener(|this, _, w, c| this.toggle_focus(w, c))),
                )
            })
        // The execution zone stays empty until runtime commands are available.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn command_menus_and_narrow_keyboard_routes(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(640.), px(430.)));
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let shell = s.measure_shell(w, 1., "");
            assert_ne!(shell.layout.toolbar, "full");
            assert!(shell.menu_width < shell.layout.canvas.w as f32);
            w.focus(&s.layout_trigger.clone(), c);
        });
        cx.simulate_keystrokes("enter down enter");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.layout_trigger.is_focused(w));
            let d = s.document.editable().unwrap();
            assert_eq!(d.editor().orientation(), Orientation::Horizontal);
            assert!(d.is_dirty() && !d.editor().can_undo());
            assert_eq!(d.document().revision(), 0);
        });
        cx.simulate_keystrokes("space end enter");
        assert!(studio.read_with(cx, |s, _| matches!(s.camera, Camera::Fit)));
        cx.simulate_keystrokes("enter home enter");
        assert!(!studio.read_with(cx, |s, _| s.document.editable().unwrap().is_dirty()));
        cx.update(|w, c| w.focus(&studio.read(c).view_trigger.clone(), c));
        cx.simulate_keystrokes("enter home down down enter");
        assert!(studio.read_with(cx, |s, _| s.workbench.focus));
        cx.simulate_keystrokes("escape ctrl-k i n s p e c t o r enter");
        assert_eq!(
            studio.read_with(cx, |s, _| s.workbench.drawer),
            Some(Side::Right)
        );
        cx.simulate_keystrokes("escape ctrl-k a c t i o n s enter");
        assert_eq!(
            studio.read_with(cx, |s, _| s.workbench.drawer),
            Some(Side::Left)
        );
    }

    #[gpui::test]
    fn command_read_only_and_busy_guards(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                s.file_busy = true;
                s.change_zoom(None, w, c);
                s.open_menu(Menu::File, w, c);
                assert!(s.menu.is_none() && matches!(s.camera, Camera::Actual));
                s.file_busy = false;
                s.load_file(
                    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                        .join("../crates/lensweft-editor/tests/fixtures/future.lwflow"),
                    w,
                    c,
                );
                for cmd in [
                    Cmd::Vertical,
                    Cmd::Horizontal,
                    Cmd::Insert,
                    Cmd::Save,
                    Cmd::SaveAs,
                    Cmd::Undo,
                ] {
                    assert_eq!(s.reason(cmd), Some("Read-only workflow"));
                }
                s.open_menu(Menu::Layout, w, c);
            })
        });
        cx.simulate_keystrokes("down enter");
        assert!(studio.read_with(cx, |s, _| s.menu == Some(Menu::Layout)));
        cx.simulate_keystrokes("escape f alt-2");
        assert!(studio.read_with(cx, |s, _| s.document.editable().is_none()
            && matches!(s.camera, Camera::Actual)));
    }
}
