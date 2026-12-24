use super::*;
use crate::catalog::Msg;
use palette::Command as Cmd;

#[path = "commands/placement.rs"]
pub(super) mod placement;

pub(super) fn tip(
    theme: Theme,
    label: &str,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
    let label = label.to_owned();
    move |_, cx| cx.new(|_| rail::RailTip::new(label.clone(), theme)).into()
}

impl Menu {
    fn entries(self, editable: bool) -> &'static [Cmd] {
        use Cmd::*;
        match self {
            Self::Node => &[Earlier, Later, Delete, Undo],
            // Keep End on the established Save As command.
            Self::File => &[Open, Save, Manager, Templates, SaveAs],
            Self::View if editable => &[
                Actions,
                Inspector,
                Focus,
                Variables,
                ExecutionSettings,
                Appearance,
            ],
            Self::View => &[Actions, Inspector, Focus, ExecutionSettings, Appearance],
            // Preserve End and the incumbent whole-workflow Fit route.
            Self::Layout if editable => &[
                Vertical,
                Horizontal,
                RevealSelected,
                FocusSelected,
                FocusCameraNavigation,
                Fit,
            ],
            Self::Layout => &[Vertical, Horizontal],
        }
    }
}

impl Studio {
    fn menu_entries(&self, menu: Menu) -> &'static [Cmd] {
        let draft = self.document.editable();
        if menu == Menu::Node
            && matches!(
                draft.and_then(Draft::selected_node),
                Some(Node::IfV2 { .. })
            )
        {
            &[
                Cmd::Earlier,
                Cmd::Later,
                Cmd::Delete,
                Cmd::Undo,
                Cmd::Duplicate,
            ]
        } else {
            menu.entries(draft.is_some())
        }
    }

    pub(super) fn focus_selection(&self, w: &mut Window, c: &mut Context<Self>) {
        let controls = self.canvas_controls.borrow();
        let control = self
            .document
            .editable()
            .and_then(|d| d.selected_node())
            .and_then(|node| controls.get(&format!("node-{}", node.id().as_str())));
        if let Some(control) = control {
            w.focus(&control.focus, c);
            let control = control.clone();
            c.on_next_frame(w, move |s, w, _| {
                if control.focus.is_focused(w) {
                    let revealed = control
                        .node
                        .as_ref()
                        .is_some_and(|id| s.reveal_indexed_steps_row(id, w));
                    if !revealed {
                        s.reveal(control.bounds.get(), w);
                    }
                }
            });
        } else {
            w.focus(&self.focus, c);
        }
    }

    pub(super) fn open_node_menu(
        &mut self,
        pointer: Option<(&lensweft_editor::Id, Point<Pixels>)>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.blocked(c) {
            return;
        }
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        let controls = self.canvas_controls.borrow();
        let (node, anchor) = if let Some((id, position)) = pointer {
            (id.clone(), Bounds::new(position, Default::default()))
        } else {
            let id = match controls
                .values()
                .find(|control| control.focus.is_focused(w))
            {
                Some(control) => control.node.clone(),
                None => draft.selected.clone(),
            };
            let Some(id) = id else { return };
            let Some(control) = controls.get(&format!("node-{}", id.as_str())) else {
                return;
            };
            (id, control.bounds.get())
        };
        drop(controls);
        let previous = draft.selected.replace(node);
        let Some(target) = draft.action_target() else {
            draft.selected = previous;
            return;
        };
        self.retire_branch_caller();
        self.node_menu = Some((target, anchor));
        self.open_menu(Menu::Node, w, c);
    }

    pub(super) fn report_step_edit_refusal(
        &mut self,
        error: lensweft_editor::workflow::DraftEditError,
    ) {
        if let Some(draft) = self.document.editable() {
            self.set_status(draft.step_edit_message(error, self.locale), true);
        }
    }

    pub(super) fn redo_if_edit(&mut self, w: &mut Window, c: &mut Context<Self>) {
        // The same moments in which Undo leaves the draft alone.
        if self.file_busy || self.picker.is_some() || self.property.is_some() {
            return;
        }
        self.close_menu(w, c);
        let Some(draft) = self
            .document
            .editable_mut()
            .filter(|draft| draft.can_redo_if_edit())
        else {
            return;
        };
        match draft.redo_if_edit() {
            Ok(()) => {
                self.focus_selection(w, c);
                self.set_notice(
                    Msg::Source("Edit redone", "Đã làm lại thay đổi"),
                    false,
                );
            }
            Err(error) => self.report_step_edit_refusal(error),
        }
        c.notify();
    }

    pub(super) fn action_shortcut(&mut self, cmd: Cmd, w: &mut Window, c: &mut Context<Self>) {
        // Tab moves focus independently. Never edit a different selected node
        // while a gap or another node owns keyboard focus.
        let selected = self.document.editable().and_then(|d| d.selected.as_ref());
        let controls = self.canvas_controls.borrow();
        let focused = controls
            .values()
            .find(|control| control.focus.is_focused(w));
        if focused.is_some_and(|control| control.node.as_ref() != selected)
            || (cmd == Cmd::Duplicate && focused.is_none() && !self.focus.is_focused(w))
        {
            return;
        }
        drop(controls);
        self.execute(cmd, w, c);
    }

    pub(super) fn edit_action(&mut self, cmd: Cmd, w: &mut Window, c: &mut Context<Self>) {
        let delete_edit_point = (cmd == Cmd::Delete)
            .then(|| self.capture_delete_edit_point(w))
            .flatten();
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        let Some(target) = draft.action_target() else {
            return;
        };
        let result = match cmd {
            Cmd::Earlier | Cmd::Later => {
                let Some(slot) = (if cmd == Cmd::Earlier {
                    &target.earlier
                } else {
                    &target.later
                }) else {
                    return;
                };
                draft.move_action(&target, slot)
            }
            Cmd::Delete => draft.delete_action(&target),
            Cmd::Duplicate => draft.duplicate_action(&target),
            _ => return,
        };
        match result {
            Ok(()) => {
                c.stop_active_drag(w);
                if cmd == Cmd::Duplicate {
                    let pin = DraftPin::current(self).expect("editable after duplication");
                    let copied = self
                        .document
                        .editable()
                        .and_then(|draft| draft.selected.clone())
                        .expect("duplication selects the new action");
                    // Reserve the destination handle now. Rendering reuses it
                    // for this ID; a deferred callback never steals focus.
                    let control = self
                        .canvas_controls
                        .borrow_mut()
                        .entry(format!("node-{}", copied.as_str()))
                        .or_insert_with(|| {
                            CanvasControl::new(Some(&copied), c.focus_handle().tab_stop(true))
                        })
                        .clone();
                    w.focus(&control.focus, c);
                    // Wait for actual bounds before revealing the new row.
                    c.on_next_frame(w, move |_, w, c| {
                        c.on_next_frame(w, move |s, w, _| {
                            if control.focus.is_focused(w)
                                && control.focus.is_rendered(w)
                                && pin.matches(s)
                                && s.document.editable().and_then(|d| d.selected.as_ref())
                                    == Some(&copied)
                            {
                                s.reveal(control.bounds.get(), w);
                            }
                        });
                    });
                    self.set_notice(
                        Msg::Source(
                            "Step duplicated · Ctrl+Z to undo",
                            "Đã nhân bản bước · Ctrl+Z để hoàn tác",
                        ),
                        false,
                    );
                } else {
                    if delete_edit_point
                        .and_then(|anchor| self.focus_delete_survivor(anchor, w, c))
                        .is_none()
                    {
                        self.focus_selection(w, c);
                    }
                    self.set_status(format!("{} · Ctrl+Z", cmd.label(self.locale)), false);
                }
            }
            Err(error)
                if cmd == Cmd::Duplicate
                    && !matches!(
                        error,
                        lensweft_editor::workflow::DraftEditError::Edit(
                            lensweft_editor::EditError::UnavailableBinding { .. }
                        )
                    ) =>
            {
                self.set_notice(
                    Msg::Source(
                        "This step could not be duplicated. Draft unchanged.",
                        "Không thể nhân bản bước này. Bản nháp không thay đổi.",
                    ),
                    true,
                )
            }
            Err(error) => self.report_step_edit_refusal(error),
        }
        c.notify();
    }

    pub(super) fn open_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_menu(Menu::View, window, cx)
    }

    pub(super) fn open_menu(&mut self, menu: Menu, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx) {
            return;
        }
        cx.stop_active_drag(window);
        self.cancel_resize();
        self.navigation.layout_reveal = if menu == Menu::Layout {
            self.fit_selection_paint(cx).map(std::rc::Rc::new)
        } else {
            None
        };
        self.menu = Some(menu);
        self.menu_scroll = gpui::ScrollHandle::new();
        let selected = match menu {
            Menu::Node => usize::from(
                self.reason(Cmd::Earlier).is_some() && self.reason(Cmd::Later).is_none(),
            ),
            Menu::File | Menu::View => 0,
            Menu::Layout => usize::from(
                self.document
                    .editable()
                    .is_some_and(|d| d.editor().orientation() == Orientation::Horizontal),
            ),
        };
        window.focus(&self.menu_items[selected], cx);
        self.reveal_menu_focus(window);
        cx.notify();
    }

    pub(super) fn reveal_menu_focus(&self, window: &Window) {
        if self.menu.is_some()
            && let Some(row) = self
                .menu_items
                .iter()
                .position(|focus| focus.is_focused(window))
        {
            self.menu_scroll.scroll_to_item(row);
        }
    }

    pub(super) fn reason(&self, cmd: Cmd) -> Option<&'static str> {
        if self.property.is_some() {
            return Some(self.locale.label(Msg::FinishPropertyEdit));
        }
        if self.file_busy {
            return Some(self.locale.label(Msg::FileBusy));
        }
        if self.document.editable().is_none()
            && !matches!(
                cmd,
                Cmd::Open
                    | Cmd::Manager
                    | Cmd::Templates
                    | Cmd::Welcome
                    | Cmd::Resources
                    | Cmd::Actions
                    | Cmd::Inspector
                    | Cmd::Focus
                    | Cmd::ExecutionSettings
                    | Cmd::Appearance
            )
        {
            return Some(self.locale.label(Msg::WorkflowReadOnly));
        }
        if !cmd.available_for(self.node_menu.as_ref().map(|(target, _)| target)) {
            return Some(self.locale.label(Msg::SequenceUnavailable));
        }
        if matches!(
            cmd,
            Cmd::RevealSelected | Cmd::FocusSelected | Cmd::FocusCameraNavigation
        ) && self.navigation.layout_reveal.is_none()
        {
            return Some(self.locale.label(Msg::Source(
                "Select a step in Flowchart first.",
                "Hãy chọn một bước trong sơ đồ trước.",
            )));
        }
        if cmd == Cmd::Undo
            && !self
                .document
                .editable()
                .is_some_and(|d| d.editor().can_undo())
        {
            return Some(self.locale.label(Msg::NothingToUndo));
        }
        None
    }

    pub(super) fn choose_menu(&mut self, index: usize, w: &mut Window, c: &mut Context<Self>) {
        self.choose_menu_with_reveal(index, None, w, c);
    }

    fn choose_menu_with_reveal(
        &mut self,
        index: usize,
        painted: Option<&std::rc::Rc<super::camera::FitSelectionPaint>>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(cmd) = self
            .menu
            .and_then(|m| self.menu_entries(m).get(index))
            .copied()
        else {
            return;
        };
        if let Some((target, _)) = &self.node_menu
            && self
                .document
                .editable()
                .and_then(Draft::action_target)
                .as_ref()
                != Some(target)
        {
            self.close_menu(w, c);
            return;
        }
        if self.reason(cmd).is_some() {
            return;
        }
        if matches!(
            cmd,
            Cmd::RevealSelected | Cmd::FocusSelected | Cmd::FocusCameraNavigation
        ) {
            let Some(reveal) = self.navigation.layout_reveal.clone() else {
                return;
            };
            if painted.is_some_and(|paint| !std::rc::Rc::ptr_eq(paint, &reveal)) {
                return;
            }
            self.close_menu(w, c);
            match cmd {
                Cmd::FocusSelected => self.focus_camera_selection(&reveal, w, c),
                Cmd::FocusCameraNavigation => self.focus_camera_navigation(&reveal, w, c),
                _ => self.reveal_camera_selection(&reveal, w, c),
            }
        } else {
            self.close_menu(w, c);
            self.execute(cmd, w, c);
        }
    }

    pub(super) fn choice_menu(
        &self,
        menu: Menu,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let (id, context) = match menu {
            Menu::Node => ("node-menu", "NodeMenu"),
            Menu::File => ("file-menu", "FileMenu"),
            Menu::View => ("view-menu", "ViewMenu"),
            Menu::Layout => ("canvas-layout-menu", "CanvasLayoutMenu"),
        };
        let entries = self.menu_entries(menu);
        let height = metrics::BUTTON.max(shell.line + 4.);
        let content = div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Menu)
            .aria_label(match menu {
                Menu::Node => self.locale.label(Msg::EditAction),
                Menu::File => self.locale.label(Msg::File),
                Menu::View => self.locale.label(Msg::View),
                Menu::Layout => self.locale.label(Msg::Layout),
            })
            .key_context(context)
            .w(px(shell.menu_width).min(shell.menu_max_size.width))
            .max_h(shell.menu_max_size.height)
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.menu_scroll)
            .p_1()
            .text_size(px(shell.font))
            .line_height(px(shell.line))
            .rounded(px(metrics::CONTROL_RADIUS))
            .border_1()
            .border_color(rgb(theme.control_outline))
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
                this.reveal_menu_focus(w);
                c.notify();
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
                    Cmd::Vertical | Cmd::Horizontal => self.document.editable().is_some_and(|d| {
                        (d.editor().orientation() == Orientation::Horizontal)
                            == (cmd == Cmd::Horizontal)
                    }),
                    _ => false,
                };
                let shortcut = cmd.shortcut();
                let reveal = matches!(
                    cmd,
                    Cmd::RevealSelected | Cmd::FocusSelected | Cmd::FocusCameraNavigation
                )
                .then(|| self.navigation.layout_reveal.clone())
                .flatten();
                let item_id = if matches!(cmd, Cmd::FocusSelected | Cmd::FocusCameraNavigation) {
                    // Don't match a held click across separate Layout visits.
                    reveal.as_ref().map_or_else(
                        || ElementId::from(("menu-command", i)),
                        |receipt| {
                            ElementId::NamedInteger(
                                if cmd == Cmd::FocusSelected {
                                    "layout-focus-selected".into()
                                } else {
                                    cmd.id().into()
                                },
                                Rc::as_ptr(receipt) as usize as u64,
                            )
                        },
                    )
                } else {
                    ElementId::from(("menu-command", i))
                };
                button_base(theme, item_id)
                    .when(cmd == Cmd::FocusSelected, |d| {
                        d.debug_selector(|| "layout-focus-selected".into())
                    })
                    .when(cmd == Cmd::FocusSelected && reason.is_none(), |d| {
                        let label = self.locale.label(Msg::Source(
                            "Move keyboard focus to the selected step without changing zoom.",
                            "Đưa tiêu điểm bàn phím đến bước đã chọn mà không đổi thu phóng.",
                        ));
                        d.aria_description(label).tooltip(tip(theme, label))
                    })
                    .when(cmd == Cmd::FocusCameraNavigation, |d| {
                        d.debug_selector(|| "layout-focus-camera-navigation".into())
                    })
                    .when(cmd == Cmd::FocusCameraNavigation && reason.is_none(), |d| {
                        let help = self.locale.label(Msg::Source(
                            "Move focus to the zoom percentage. Pan with arrows or Page Up/Down, then press Ctrl+Enter to return to the selected step.",
                            "Đưa tiêu điểm đến phần trăm thu phóng. Cuộn bằng phím mũi tên hoặc Page Up/Down, rồi nhấn Ctrl+Enter để về bước đã chọn.",
                        ));
                        d.aria_description(help).tooltip(tip(theme, help))
                    })
                    .when(cmd == Cmd::RevealSelected, |d| {
                        d.debug_selector(|| "layout-reveal-selected".into())
                    })
                    .when(cmd == Cmd::RevealSelected && reason.is_none(), |d| {
                        let label = self.locale.label(Msg::Source(
                            "Center the selected step without changing zoom.",
                            "Đưa bước đã chọn vào giữa mà không đổi thu phóng.",
                        ));
                        d.aria_description(label).tooltip(tip(theme, label))
                    })
                    .role(Role::MenuItem)
                    .track_focus(&self.menu_items[i])
                    .tab_stop(false)
                    .key_context("CommandItem")
                    .h_auto()
                    .min_h(px(height))
                    .py_1()
                    .px_2()
                    .aria_label(label)
                    .when(active, |d| {
                        d.bg(rgb(theme.selection)).aria_toggled(Toggled::True)
                    })
                    .when_some(reason, |d, reason| {
                        d.aria_description(reason)
                            .text_color(rgb(theme.muted))
                            .cursor_default()
                            .tooltip(tip(theme, reason))
                    })
                    .when(reason.is_none(), |d| {
                        d.hover(move |style| style.bg(rgb(theme.hover)))
                            .on_click(cx.listener(move |this, _, w, c| {
                                if this.menu == Some(menu) {
                                    this.choose_menu_with_reveal(i, reveal.as_ref(), w, c);
                                }
                            }))
                    })
                    .child(
                        div()
                            .flex_none()
                            .w(px(16.))
                            .when(active, |d| d.child(Icon::Check.glyph(theme.accent))),
                    )
                    .child(div().flex_1().min_w_0().line_clamp(2).child(label))
                    .when(!shortcut.is_empty(), |d| {
                        d.when(reason.is_none(), |d| {
                            d.aria_keyshortcuts(shortcut.replace("Ctrl+", "Control+"))
                        })
                        .child(
                            div()
                                .flex_none()
                                .text_color(rgb(theme.muted))
                                .text_size(px(shell.caption))
                                .child(shortcut),
                        )
                    })
            }))
            .when(
                self.document.editable().is_none() && menu != Menu::View,
                |d| {
                    d.child(
                        div()
                            .p_2()
                            .text_size(px(shell.caption))
                            .child(self.locale.label(Msg::WorkflowReadOnly)),
                    )
                },
            );
        let surface = if let Some((_, anchor)) = &self.node_menu {
            div()
                .absolute()
                .inset_0()
                .child(placement::node_menu(*anchor).child(content))
                .into_any_element()
        } else {
            // Keep each trigger's existing side, then clamp the popover to the
            // actual viewport instead of covering/clipping its last choices.
            let (position, corner) = if menu == Menu::Layout {
                (
                    div().bottom(px(height + 6.)).right_0(),
                    gpui::Anchor::BottomRight,
                )
            } else {
                (div().top(px(height + 3.)).left_0(), gpui::Anchor::TopLeft)
            };
            position
                .absolute()
                .size(px(0.))
                .child(placement::window_menu(corner).child(content))
                .into_any_element()
        };
        deferred(surface).with_priority(1)
    }

    pub(super) fn file_bar(
        &self,
        theme: Theme,
        shell: &Shell,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let trigger = |menu,
                       label: &'static str,
                       icon: Icon,
                       focus: &FocusHandle,
                       context,
                       id: &'static str| {
            div()
                .relative()
                .flex_none()
                .child(
                    button(theme, id)
                        .debug_selector(move || id.into())
                        .h(px(metrics::BUTTON.max(shell.line + 4.)))
                        .key_context(context)
                        .track_focus(focus)
                        .aria_label(label)
                        .when(self.menu.is_none(), |d| d.tooltip(tip(theme, label)))
                        .aria_expanded(self.menu == Some(menu))
                        .when(self.menu == Some(menu), |d| d.bg(rgb(theme.selection)))
                        .active(move |d| d.bg(rgb(theme.selection)))
                        .when(shell.icon_title_menus, |trigger| {
                            trigger
                                .w(px(adaptive::TITLE_MENU_ICON_WIDTH))
                                .justify_center()
                                .child(icon.glyph(theme.muted))
                        })
                        .when(!shell.icon_title_menus, |trigger| {
                            trigger.px_2().child(label)
                        })
                        .on_click(cx.listener(move |this, _, w, c| this.open_menu(menu, w, c))),
                )
                .when(self.menu == Some(menu), |d| {
                    d.child(self.choice_menu(menu, shell, theme, cx))
                })
        };
        let document_label = self.document_label();
        let focused = self.workbench.focus;
        let focus_label = if focused {
            self.locale
                .label(Msg::Source("Exit Focus Mode", "Thoát chế độ tập trung"))
        } else {
            Cmd::Focus.label(self.locale)
        };
        let focus_tooltip = format!("{focus_label} · Ctrl+Alt+F");
        let visible_focus = self.locale.label(if focused {
            Msg::Source("Exit Focus", "Thoát tập trung")
        } else {
            Msg::Source("Focus", "Tập trung")
        });
        div()
            .id("studio-document-titlebar")
            .debug_selector(|| "studio-document-titlebar".into())
            .flex()
            .items_center()
            .text_size(px(shell.font))
            .line_height(px(shell.line))
            .h(px(shell.layout.chrome.tabs as f32))
            .flex_none()
            .when(shell.icon_title_menus, |bar| bar.px_1().gap(px(2.)))
            .when(!shell.icon_title_menus, |bar| bar.px_3().gap_1())
            .border_b_1()
            .border_color(rgb(theme.border))
            .bg(rgb(theme.panel))
            .child(trigger(
                Menu::File,
                self.locale.label(Msg::File),
                Icon::File,
                &self.file_trigger,
                "FileTrigger",
                "file-trigger",
            ))
            .child(trigger(
                Menu::View,
                self.locale.label(Msg::View),
                Icon::ViewMenu,
                &self.view_trigger,
                "ViewTrigger",
                "view-trigger",
            ))
            .when(!shell.icon_title_menus, |bar| {
                bar.child(self.search_button(theme, shell))
            })
            .when(shell.icon_title_menus, |bar| {
                let title = self.locale.label(Msg::SearchCommands);
                bar.child(
                    button(theme, "search-commands")
                        .h(px(metrics::BUTTON.max(shell.line + 4.)))
                        .w(px(adaptive::TITLE_MENU_ICON_WIDTH))
                        .justify_center()
                        .key_context("SearchTrigger")
                        .track_focus(&self.search_trigger)
                        .aria_label(title)
                        .aria_keyshortcuts("Control+K")
                        .tooltip(tip(theme, &format!("{title} Ctrl+K")))
                        .child(Icon::Lookup.glyph(theme.muted))
                        .on_click(|_, w, c| w.dispatch_action(Box::new(SearchCommands), c)),
                )
            })
            .child(
                div()
                    .id("active-document")
                    .debug_selector(|| "active-document".into())
                    .role(Role::Tab)
                    .aria_selected(true)
                    .aria_label(document_label.clone())
                    .when(!self.blocked(cx), |tab| {
                        tab.tooltip(move |_, cx| {
                            cx.new(|_| rail::RailTip::document_title(document_label.clone(), theme))
                                .into()
                        })
                    })
                    .h_full()
                    .flex()
                    .min_w(px(if shell.compact_files { 0. } else { 112. }))
                    .max_w(px(260.))
                    .items_center()
                    .when(shell.compact_files, |tab| tab.gap_1().px_2())
                    .when(!shell.compact_files, |tab| tab.gap_2().px_3())
                    .border_b_2()
                    .border_color(rgb(theme.accent))
                    .bg(rgb(theme.workspace))
                    // Spend compact width on the title, not its decorative glyph.
                    .when(!shell.compact_files, |tab| {
                        tab.child(Icon::File.glyph(theme.muted))
                    })
                    .child(
                        div()
                            .debug_selector(|| "active-document-title".into())
                            .min_w_0()
                            .truncate()
                            .child(self.document.title()),
                    )
                    .when(
                        self.document.editable().is_some_and(Draft::is_dirty),
                        |tab| {
                            tab.child(
                                div()
                                    .debug_selector(|| "active-document-dirty".into())
                                    .flex_none()
                                    .size(px(8.))
                                    .rounded_full()
                                    .bg(rgb(theme.accent)),
                            )
                        },
                    ),
            )
            .child(
                button(theme, "view.focus")
                    .ml_auto()
                    .debug_selector(|| "view.focus".into())
                    .key_context("FocusTrigger")
                    .track_focus(&self.focus_trigger)
                    .aria_label(focus_label)
                    .aria_keyshortcuts("Control+Alt+F")
                    .tooltip(tip(theme, &focus_tooltip))
                    .aria_toggled(toggled(focused))
                    .w(px(shell.title_focus_width))
                    .h(px(metrics::BUTTON.max(shell.line + 4.).max(28.)))
                    .flex_none()
                    .justify_center()
                    .when(focused, |d| d.bg(rgb(theme.selection)))
                    .child(
                        if focused { Icon::Close } else { Icon::Focus }.glyph(if focused {
                            theme.accent
                        } else {
                            theme.muted
                        }),
                    )
                    .when(shell.title_focus_label, |d| {
                        d.px_2().child(
                            div()
                                .id("studio-title-focus-label")
                                .debug_selector(|| "studio-title-focus-label".into())
                                .min_w_0()
                                .child(visible_focus),
                        )
                    })
                    // A press here first saves an open field, then acts.
                    .when(!self.blocked(cx) || self.editing_inline(), |d| {
                        d.on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                            .on_click(cx.listener(|this, _, w, c| this.toggle_focus(w, c)))
                    })
                    .when(self.blocked(cx), |d| d.tab_stop(false).cursor_default()),
            )
    }

    fn shell_command_control(
        &self,
        (cmd, icon, selected, show): (Cmd, Icon, Option<bool>, bool),
        (id, height, theme): (&'static str, f32, Theme),
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let label = cmd.label(self.locale);
        let reason = if self.in_memory.is_some() {
            Some(self.locale.label(Msg::Source(
                "Close Run before editing",
                "Đóng lượt chạy trước khi sửa",
            )))
        } else {
            self.reason(cmd)
        };
        let mut text = format!("{label} {}", reason.unwrap_or(cmd.shortcut()));
        if reason.is_none() && matches!(cmd, Cmd::Steps | Cmd::Flowchart) {
            text.push_str(self.locale.label(Msg::StepNavigation));
        }
        let active = selected == Some(true);
        button(theme, id)
            .debug_selector(move || id.into())
            .h(px(height))
            .px_2()
            .aria_label(text.clone())
            .tooltip(tip(theme, &text))
            .when_some(selected, |d, value| {
                if matches!(cmd, Cmd::Flowchart | Cmd::Steps) {
                    let tab = d.role(Role::Tab).aria_label(label).aria_selected(value);
                    if cmd == Cmd::Steps {
                        tab.aria_keyshortcuts("Alt+3")
                    } else {
                        tab
                    }
                } else {
                    d.aria_toggled(toggled(value))
                }
            })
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
    }

    pub(super) fn designer_view_header(
        &self,
        draft: &Draft,
        step_count: usize,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let width = shell.layout.canvas.w;
        let flowchart = draft.view == View::Flowchart;

        let view_labels = shell.designer_view_labels();
        let authored_scope = if width >= 900 {
            draft.selected.as_ref().and_then(|node| {
                if draft.sequence_edge(node, false)?.scope.is_empty() {
                    return None;
                }
                let label = properties_scope::selected_scope(draft, node, self.locale)?;
                Some((node, label))
            })
        } else {
            None
        };
        let view_tab = |cmd, icon, active, id| {
            self.shell_command_control(
                (cmd, icon, Some(active), view_labels),
                (id, shell.designer_header_control(), theme),
                cx,
            )
            .rounded(px(0.))
            .h(px(shell.designer_header() - 1.))
            .bg(rgb(theme.panel))
            .relative()
            .when(active, |tab| {
                tab.border_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(super::run_rows::tab_mark(theme))
            })
            .when(self.reason(cmd).is_none(), |tab| {
                tab.key_context("ActivateChoice").on_action(cx.listener(
                    move |this, _: &ActivateChoice, w, c| {
                        if this.reason(cmd).is_none() {
                            this.execute(cmd, w, c);
                        }
                    },
                ))
            })
        };
        div()
            .id("designer-canvas-header")
            .debug_selector(|| "designer-canvas-header".into())
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(shell.designer_header()))
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .border_b_1()
            .border_color(rgb(theme.border))
            .bg(rgb(theme.panel))
            .text_size(px(shell.font))
            .line_height(px(shell.line))
            .child(
                div()
                    .id("designer-canvas-view-tabs")
                    .debug_selector(|| "designer-canvas-view-tabs".into())
                    .role(Role::TabList)
                    .aria_label(
                        self.locale
                            .label(Msg::Source("Canvas view", "Chế độ khung vẽ")),
                    )
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .child(
                        view_tab(Cmd::Steps, Icon::Steps, !flowchart, "designer-canvas-steps")
                            .track_focus(&self.steps_focus),
                    )
                    .child(view_tab(
                        Cmd::Flowchart,
                        Icon::Canvas,
                        flowchart,
                        "designer-canvas-flowchart",
                    )),
            )
            .when(width >= 470, |header| {
                let count = match (self.locale, step_count) {
                    (Locale::En, 1) => "1 step".to_owned(),
                    (Locale::En, n) => format!("{n} steps"),
                    (Locale::Vi, n) => format!("{n} bước"),
                };
                header.child(
                    div().flex_1().min_w_0().flex().justify_end().child(
                        div()
                            .debug_selector(|| "designer-step-count".into())
                            .truncate()
                            .text_size(px(shell.caption))
                            .text_color(rgb(theme.muted))
                            .child(count),
                    ),
                )
            })
            .when(flowchart, |header| {
                header.child(self.smart_layout_preview_trigger(
                    width >= 720,
                    shell.designer_header_control(),
                    theme,
                    cx,
                ))
            })
            .when_some(
                self.compact_flow_continuation(shell, theme, cx),
                |header, control| header.child(control),
            )
            .when_some(authored_scope, |header, (node, label)| {
                let paint = ElementId::Name(
                    format!(
                        "canvas-scope-{:p}-{}-{}-{}",
                        Rc::as_ptr(&self.document_session),
                        draft.document().revision(),
                        node.as_str(),
                        self.locale.name(),
                    )
                    .into(),
                );
                header.child(
                    div()
                        .id(paint)
                        .debug_selector(|| "designer-canvas-authored-scope".into())
                        .role(Role::Label)
                        .aria_label(label.clone())
                        .min_w_0()
                        .flex_1()
                        .whitespace_nowrap()
                        .text_ellipsis_start()
                        .overflow_hidden()
                        .text_size(px(shell.caption))
                        .text_color(rgb(theme.muted))
                        .child(label.clone())
                        .hoverable_tooltip(move |_, cx| {
                            cx.new(|_| rail::RailTip::scope(label.clone(), theme))
                                .into()
                        }),
                )
            })
    }

    fn toolbar_review_available(&self, c: &App) -> bool {
        !self.blocked(c)
            && self.reason(Cmd::Debugger).is_none()
            && self.debugger.is_none()
            && self.test_panel.is_none()
            && self.variables.is_none()
            && self.binding_lens.is_none()
            && self.live_presentation.is_none()
    }

    fn open_toolbar_draft_review(&mut self, pin: &DraftPin, w: &mut Window, c: &mut Context<Self>) {
        if !pin.matches(self)
            || !self.toolbar_review_available(c)
            || !self.draft_review_trigger.is_rendered(w)
        {
            return;
        }
        w.focus(&self.draft_review_trigger, c);
        self.open_debugger(w, c);
    }

    pub(super) fn toolbar(
        &self,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let full = shell.layout.toolbar == "full";
        let modes = full || shell.layout.toolbar == "overflow";
        // In the icon-only band, reserve the row for controls and its edge inset.
        // The separators are decorative; do not shrink the existing hit targets.
        let separators = shell.layout.toolbar != "icons" && !shell.compact_focus_tools;
        let control = |cmd: Cmd, icon: Icon, selected: Option<bool>, show: bool| {
            self.shell_command_control(
                (cmd, icon, selected, show),
                (cmd.id(), metrics::BUTTON.max(shell.line + 4.), theme),
                cx,
            )
        };
        let divider = || div().h_5().w(px(1.)).mx_1().bg(rgb(theme.border));
        let group = |id: &'static str, label| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Group)
                .aria_label(self.locale.label(label))
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
        };
        let viewport_width = shell.layout.canvas.x
            + shell.layout.canvas.w
            + if shell.layout.panel(Side::Right).mode == Mode::Docked {
                shell.layout.panel(Side::Right).size
            } else {
                0
            };
        // Keep existing measured control order below the reference wide band,
        // in Focus Mode, or when larger type needs the available width.
        let grouped = full && viewport_width >= 1360 && shell.font <= metrics::BODY * 1.25;
        let document = || {
            group(
                "designer-toolbar-document",
                Msg::Source("Document", "Tài liệu"),
            )
            .child(control(Cmd::Save, Icon::Save, None, full).aria_keyshortcuts("Control+S"))
            .child(control(Cmd::Undo, Icon::Undo, None, false).aria_keyshortcuts("Control+Z"))
        };
        let insert = || control(Cmd::Insert, Icon::Plus, None, full);
        let run = || {
            let label = self
                .locale
                .label(Msg::Source("Run in memory", "Chạy trong bộ nhớ"));
            let caption = self.locale.label(Msg::Source("Run", "Chạy"));
            let pin = DraftPin::current(self).map(Rc::new);
            let paint = pin.as_ref().map_or_else(
                || "runtime-v1-run-readonly".to_owned(),
                |pin| {
                    format!(
                        "runtime-v1-run-{:p}-{}-{:?}",
                        Rc::as_ptr(&pin.session),
                        pin.revision,
                        pin.orientation
                    )
                },
            );
            let run_button = button_base(theme, paint)
                .debug_selector(|| "runtime-v1-run".into())
                .track_focus(&self.runtime_run_trigger)
                .key_context("ActivateChoice")
                .h(px(metrics::BUTTON.max(shell.line + 4.)))
                .aria_label(label)
                .aria_keyshortcuts("Control+F5")
                .tooltip(tip(theme, &format!("{label} · Ctrl+F5")))
                .hover(|d| d.bg(rgb(PRIMARY_HOVER)))
                .bg(rgb(PRIMARY))
                .text_color(rgb(PRIMARY_TEXT))
                .w(px(in_memory_run::EXECUTION_SLOT_WIDTH))
                .flex_none()
                .justify_center()
                .child(Icon::Start.glyph(PRIMARY_TEXT))
                .child(caption);
            let run_button = self.follow_inline_press(
                run_button,
                |s, w, c| {
                    if w.is_window_active() && s.runtime_run_trigger.is_rendered(w) {
                        w.focus(&s.runtime_run_trigger, c);
                        s.run_in_memory(None, w, c);
                    }
                },
                cx,
            );
            if let Some(pin) = pin.filter(|_| self.can_open_in_memory(cx)) {
                let click = pin.clone();
                run_button
                    .on_click(cx.listener(move |s, _, w, c| {
                        if w.is_window_active()
                            && click.matches(s)
                            && s.can_open_in_memory(c)
                            && s.runtime_run_trigger.is_rendered(w)
                        {
                            w.focus(&s.runtime_run_trigger, c);
                            s.run_in_memory(Some(&click), w, c);
                        }
                    }))
                    .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                        s.run_in_memory(Some(&pin), w, c);
                    }))
            } else {
                run_button.tab_stop(false).cursor_default()
            }
        };
        let chip = self.toolbar_runtime_chip(
            full && viewport_width >= 1180 && shell.font <= metrics::BODY * 1.25,
            metrics::BUTTON.max(shell.line + 4.),
            theme,
            cx,
        );
        let (mut status_chip, chip_width, chip_clickable) = match chip {
            Some((element, width, clickable)) => (Some(element), width, clickable),
            None => (None, 0., false),
        };
        let draft_controls = || {
            let check = control(Cmd::Test, Icon::Check, None, modes)
                .track_focus(&self.test_trigger)
                .into_any_element();
            // At reference widths there is room for a direct authored
            // Review action. Compact keeps Check Draft and Command Search.
            let review = (full
                && shell.layout.canvas.w >= 700
                && shell.font <= metrics::BODY * 1.25
                && self.document.editable().is_some())
            .then(|| DraftPin::current(self))
            .flatten();
            if let Some(pin) = review {
                let enabled = self.toolbar_review_available(cx);
                let label = Cmd::Debugger.label(self.locale);
                let pin = Rc::new(pin);
                let click_pin = Rc::clone(&pin);
                group(
                    "designer-toolbar-draft-checks",
                    Msg::Source("Draft checks", "Kiểm tra bản nháp"),
                )
                .child(
                    button(theme, "designer-toolbar-draft-review")
                        .debug_selector(|| "designer-toolbar-draft-review".into())
                        .key_context("ActivateChoice")
                        .track_focus(&self.draft_review_trigger)
                        .h(px(metrics::BUTTON.max(shell.line + 4.)))
                        .w(px(metrics::BUTTON))
                        .justify_center()
                        .aria_label(label)
                        .tooltip(tip(theme, label))
                        .child(Icon::Log.glyph(if enabled { theme.accent } else { theme.muted }))
                        .when(enabled, |button| {
                            button
                                .on_click(cx.listener(move |this, _, w, c| {
                                    this.open_toolbar_draft_review(&click_pin, w, c)
                                }))
                                .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| {
                                    this.open_toolbar_draft_review(&pin, w, c)
                                }))
                        })
                        .when(!enabled, |button| button.tab_stop(false).cursor_default()),
                )
                .child(check)
                .into_any_element()
            } else {
                if grouped {
                    group(
                        "designer-toolbar-draft-checks",
                        Msg::Source("Draft checks", "Kiểm tra bản nháp"),
                    )
                    .child(check)
                    .into_any_element()
                } else {
                    check
                }
            }
        };
        let stop = self.toolbar_stop_control(metrics::BUTTON.max(shell.line + 4.), theme, cx);
        let has_execution_slot = stop.is_some();
        let unlocked = if has_execution_slot {
            in_memory_run::EXECUTION_SLOT_WIDTH
        } else {
            0.
        } + if chip_clickable {
            chip_width + if has_execution_slot { 4. } else { 0. }
        } else {
            0.
        };
        let bar = div()
            .relative()
            .debug_selector(|| "designer-toolbar".into())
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
            .bg(rgb(theme.workspace));
        let bar = if grouped {
            bar.child(document())
                .child(divider())
                .child(
                    group(
                        "designer-toolbar-authoring",
                        Msg::Source("Authoring", "Soạn thảo"),
                    )
                    .child(insert()),
                )
                .child(div().flex_1())
                .child(divider())
                .child(draft_controls())
                .children(status_chip.take())
                .when(
                    self.document.editable().is_some() && self.in_memory.is_none(),
                    |bar| bar.child(run()),
                )
        } else {
            // The middle band keeps Save as an icon; only the icon band drops it.
            bar.when(modes, |bar| bar.child(document()))
                .when(!modes, |bar| {
                    bar.child(control(Cmd::Undo, Icon::Undo, None, false))
                })
                .child(insert())
                .when(separators, |bar| bar.child(divider()))
                .child(div().flex_1())
                .child(draft_controls())
                .children(status_chip.take())
                .when(
                    self.document.editable().is_some() && self.in_memory.is_none(),
                    |bar| bar.child(run()),
                )
        };
        bar.children(stop).when(self.in_memory.is_some(), |bar| {
            bar.child(
                div()
                    .id("runtime-v1-toolbar-authoring-scrim")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .right(px(if unlocked > 0. { unlocked + 12. } else { 0. }))
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, w, c| {
                        w.prevent_default();
                        c.stop_propagation();
                    })
                    .on_mouse_down(MouseButton::Right, |_, w, c| {
                        w.prevent_default();
                        c.stop_propagation();
                    }),
            )
        })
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
    fn active_document_title_hover_is_bounded_and_keeps_existing_routes(cx: &mut TestAppContext) {
        use gpui::VisualTestContext;
        use lensweft_editor::{EditorSession, Id, WorkflowDocument, workflow::WorkflowDraft};
        use std::time::Duration;

        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_accessibility_activation();
        let draw = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
        };
        for (width, height, locale, dark) in [
            (352., 320., Locale::Vi, true),
            (1280., 720., Locale::En, false),
        ] {
            cx.simulate_resize(size(px(width), px(height)));
            let title = "Đối soát hóa đơn tháng mười hai — phê duyệt tập trung theo khu vực; bảng tổng hợp người phụ trách 2026".to_owned();
            let (bytes, full_label) = studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                let blank =
                    WorkflowDocument::new(Id::new("tab-title").unwrap(), 0, vec![]).unwrap();
                s.document = Document::Editable(Box::new(Draft::from_template(
                    WorkflowDraft::new(title.clone(), EditorSession::new(blank)),
                )));
                w.focus(&s.file_trigger, c);
                c.notify();
                (
                    s.document.editable().unwrap().workflow_bytes(),
                    s.document_label(),
                )
            });
            assert!(full_label.contains(&title));
            draw(cx);
            let tab = cx.debug_bounds("active-document").unwrap();
            assert!(tab.size.width > px(0.) && tab.right() <= px(width));
            assert!(cx.debug_bounds("active-document-title-tip").is_none());
            cx.simulate_mouse_move(tab.center(), None, Default::default());
            draw(cx);
            cx.executor().advance_clock(Duration::from_millis(600));
            draw(cx);
            let tip = cx
                .debug_bounds("active-document-title-tip")
                .expect("hover over the active tab reveals the document title");
            assert!(tip.left() >= px(0.) && tip.right() <= px(width), "{tip:?}");
            assert!(tip.top() >= px(0.) && tip.bottom() <= px(height), "{tip:?}");
            assert!(
                tip.size.width <= px(320.) && tip.size.height > px(32.),
                "{tip:?}"
            );
            assert_eq!(cx.debug_bounds("active-document"), Some(tab));
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.file_trigger.is_focused(w));
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.workflow_bytes(), bytes);
                assert_eq!(draft.editor().undo_depth(), 0);
                assert!(s.settings.is_none() && s.menu.is_none());
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Tab" && node["aria"]["label"] == full_label
                }));
            });
            // An overlay keeps its own focus; the covered tab cannot expose a tip.
            studio.update_in(cx, |s, w, c| s.open_settings(w, c));
            draw(cx);
            cx.simulate_mouse_move(tab.center(), None, Default::default());
            cx.executor().advance_clock(Duration::from_millis(600));
            draw(cx);
            assert!(cx.debug_bounds("active-document-title-tip").is_none());
            assert!(studio.read_with(cx, |s, _| s.settings.is_some()));
            cx.simulate_keystrokes("escape");
            draw(cx);
            assert!(studio.read_with(cx, |s, _| s.settings.is_none()));
            assert_eq!(
                studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes()),
                bytes
            );
            eprintln!(
                "DV21-A {locale:?} dark={dark} {width}x{height}: tab={tab:?} tooltip={tip:?}"
            );
        }
    }

    #[gpui::test]
    fn compact_active_tab_reserves_width_for_title_and_dirty_marker(cx: &mut TestAppContext) {
        use lensweft_editor::{EditorSession, Id, WorkflowDocument, workflow::WorkflowDraft};

        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut compact_geometry = None;
        for (width, height, locale, dark, compact) in [
            (1280., 720., Locale::En, false, false),
            (352., 320., Locale::Vi, true, true),
        ] {
            cx.simulate_resize(size(px(width), px(height)));
            let title =
                "Đối soát hóa đơn tháng mười hai — đối chiếu từng chi nhánh và bàn giao kết quả";
            let bytes = studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                let doc = WorkflowDocument::new(Id::new("compact-tab-title").unwrap(), 0, vec![])
                    .unwrap();
                s.document = Document::Editable(Box::new(Draft::from_template(
                    WorkflowDraft::new(title, EditorSession::new(doc)),
                )));
                w.focus(&s.file_trigger, c);
                c.notify();
                s.document.editable().unwrap().workflow_bytes()
            });
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
                let s = studio.read(c);
                assert_eq!(s.measure_shell(w, 1., "").compact_files, compact);
                assert!(s.file_trigger.is_focused(w));
                let draft = s.document.editable().unwrap();
                assert_eq!(s.document.title(), title);
                assert_eq!(draft.workflow_bytes(), bytes);
                assert!(draft.is_dirty());
                assert_eq!(draft.editor().undo_depth(), 0);
            });
            let tab = cx.debug_bounds("active-document").unwrap();
            let title = cx.debug_bounds("active-document-title").unwrap();
            let dirty = cx.debug_bounds("active-document-dirty").unwrap();
            eprintln!(
                "DV21-A2 {locale:?} dark={dark} {width}x{height} compact={compact}: tab={tab:?} title={title:?} dirty={dirty:?}"
            );
            assert!(tab.left() >= px(0.) && tab.right() <= px(width));
            assert!(tab.size.width <= px(260.));
            assert_eq!(dirty.size, size(px(8.), px(8.)));
            assert!(title.right() <= dirty.left() && dirty.right() <= tab.right());
            if compact {
                compact_geometry = Some((tab, title, dirty));
            } else {
                assert!(
                    title.left() - tab.left() >= px(32.),
                    "ordinary tab retains icon and spacing"
                );
            }
        }
        let (tab, title, dirty) = compact_geometry.unwrap();
        assert_eq!(
            title.left() - tab.left(),
            px(8.),
            "compact title starts after the inner inset, not a decorative file glyph"
        );
        assert!(
            title.size.width >= px(44.),
            "compact title must retain usable space with an unsaved draft"
        );
        assert!(dirty.right() <= tab.right() - px(8.));
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn r3_wide_toolbar_uses_five_live_groups_and_one_supported_primary(cx: &mut TestAppContext) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for locale in [Locale::En, Locale::Vi] {
            let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(size(px(1440.), px(900.)));
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                w.activate_window();
                c.notify();
            });
            test.run_until_parked();
            let toolbar = test.debug_bounds("designer-toolbar").unwrap();
            let groups = [
                "designer-toolbar-document",
                "designer-toolbar-authoring",
                "designer-toolbar-draft-checks",
            ]
            .map(|id| {
                test.debug_bounds(id)
                    .expect("R4 toolbar group remains functional")
            });
            assert!(groups.iter().all(|g| toolbar.contains(&g.center())));
            assert!(groups.windows(2).all(|g| g[0].right() < g[1].left()));
            for (cmd, index) in [
                (Cmd::Save, 0),
                (Cmd::Undo, 0),
                (Cmd::Insert, 1),
                (Cmd::Test, 2),
            ] {
                assert!(groups[index].contains(&test.debug_bounds(cmd.id()).unwrap().center()));
            }
            assert!(
                groups[2].contains(
                    &test
                        .debug_bounds("designer-toolbar-draft-review")
                        .unwrap()
                        .center()
                )
            );
            // R4's actual primary is the admitted in-memory Run entry;
            // Check Draft remains a distinct secondary F5 command. The old
            // R3 primary-check wrapper is intentionally absent, not hidden.
            let generation = studio.read_with(test, |s, c| {
                assert!(s.can_open_in_memory(c) && s.reason(Cmd::Test).is_none());
                s.in_memory_generation
            });
            let run = test
                .debug_bounds("runtime-v1-run")
                .expect("R4 genuine Run entry");
            assert!(toolbar.contains(&run.center()) && run.left() >= groups[2].right());
            assert!(
                test.debug_bounds("designer-toolbar-primary-check")
                    .is_none()
            );
            test.simulate_click(run.center(), gpui::Modifiers::default());
            test.run_until_parked();
            test.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
            assert!(test.debug_bounds("runtime-v1-submit").is_none());
            studio.read_with(test, |s, _| {
                assert!(s.in_memory.is_some() && s.test_panel.is_none());
                assert_eq!(
                    s.in_memory_generation,
                    generation + 1,
                    "nothing to ask, so Run starts"
                );
            });
            test.simulate_keystrokes("escape");
            test.run_until_parked();
            test.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
            assert!(studio.read_with(test, |s, _| s.in_memory.is_none()));

            for removed in [
                "designer-toolbar-view",
                "designer-toolbar-inspection",
                Cmd::Actions.id(),
                Cmd::Inspector.id(),
            ] {
                assert!(
                    test.debug_bounds(removed).is_none(),
                    "R4 duplicate control: {removed}"
                );
            }
            let titlebar = test.debug_bounds("studio-document-titlebar").unwrap();
            let focus = test.debug_bounds(Cmd::Focus.id()).unwrap();
            assert!(titlebar.contains(&focus.center()) && !toolbar.contains(&focus.center()));
            test.simulate_resize(size(px(352.), px(320.)));
            test.run_until_parked();
            assert!(test.debug_bounds("designer-toolbar-authoring").is_none());
            assert!(
                test.debug_bounds("designer-toolbar-primary-check")
                    .is_none()
            );
            assert!(test.debug_bounds(Cmd::Test.id()).is_some());
            assert!(test.debug_bounds(Cmd::Actions.id()).is_none());
            assert!(test.debug_bounds("toggle-actions").is_some());
            let titlebar = test.debug_bounds("studio-document-titlebar").unwrap();
            let focus = test.debug_bounds(Cmd::Focus.id()).unwrap();
            assert!(titlebar.contains(&focus.center()) && focus.right() <= titlebar.right());
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn wide_draft_toolbar_opens_review_and_restores_exact_focus_without_checking(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for locale in [Locale::En, Locale::Vi] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(1440.), px(900.)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                w.activate_window();
                c.notify();
            });
            cx.run_until_parked();
            let before = studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone(),
                )
            });
            let group = cx
                .debug_bounds("designer-toolbar-draft-checks")
                .expect("R3 wide Draft Review and Check Draft command group is missing");
            let review = cx.debug_bounds("designer-toolbar-draft-review").unwrap();
            let check = cx.debug_bounds(Cmd::Test.id()).unwrap();
            assert!(group.contains(&review.center()) && group.contains(&check.center()));
            assert!(review.right() < check.left());
            cx.simulate_click(review.center(), gpui::Modifiers::default());
            cx.run_until_parked();
            studio.read_with(cx, |s, _| {
                assert!(s.debugger.is_some() && s.test_panel.is_none())
            });
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.debugger.is_none() && s.test_panel.is_none());
                assert!(w.focused(c).is_some_and(|focus| focus.is_rendered(w)));
            });
            cx.simulate_keystrokes("space");
            cx.run_until_parked();
            studio.read_with(cx, |s, _| {
                assert!(s.debugger.is_some() && s.test_panel.is_none())
            });
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            cx.simulate_resize(size(px(352.), px(320.)));
            cx.run_until_parked();
            assert!(cx.debug_bounds("designer-toolbar-draft-review").is_none());
            assert!(cx.debug_bounds(Cmd::Test.id()).is_some());
            studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                assert_eq!(
                    before,
                    (
                        d.workflow_bytes(),
                        d.editor().history_state(),
                        d.selected.clone()
                    )
                );
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn wide_document_toolbar_save_writes_the_current_draft(cx: &mut TestAppContext) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for locale in [Locale::En, Locale::Vi] {
            let (studio, test) =
                cx.add_window_view(|w, cx| Studio::with_preferences(w, cx, Err(())));
            test.simulate_resize(size(px(1440.), px(900.)));
            studio.update_in(test, |s, w, _| {
                s.locale = locale;
                w.activate_window();
            });
            test.run_until_parked();
            test.simulate_keystrokes("a enter x enter");
            test.run_until_parked();
            let edited = studio.read_with(test, |s, _| {
                let draft = s.document.editable().unwrap();
                assert!(draft.is_dirty() && draft.editor().can_undo());
                draft.document().clone()
            });
            let group = test
                .debug_bounds("designer-toolbar-document")
                .expect("wide document group");
            let tab = test.debug_bounds("active-document").unwrap();
            let focus = test.debug_bounds("view.focus").unwrap();
            assert!((px(112.)..=px(260.)).contains(&tab.size.width));
            assert!(focus.left() - tab.right() > px(100.));
            let save = test.debug_bounds(Cmd::Save.id()).expect("wide Save");
            let undo = test.debug_bounds(Cmd::Undo.id()).expect("wide Undo");
            assert!(group.contains(&save.center()) && group.contains(&undo.center()));
            assert!(save.right() < undo.left());
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("toolbar.lwflow");
            test.simulate_click(save.center(), gpui::Modifiers::default());
            assert!(test.did_prompt_for_new_path());
            test.simulate_new_path_selection(|_| Some(path.clone()));
            test.run_until_parked();
            studio.read_with(test, |s, _| {
                let draft = s.document.editable().unwrap();
                assert!(!draft.is_dirty() && draft.editor().can_undo());
                assert_eq!(draft.document(), &edited);
            });
            let saved = Document::open(path).unwrap();
            assert_eq!(saved.editable().unwrap().document(), &edited);
            test.simulate_resize(size(px(352.), px(320.)));
            test.run_until_parked();
            assert!(test.debug_bounds("designer-toolbar-document").is_none());
            assert!(test.debug_bounds(Cmd::Save.id()).is_none());
            assert!(test.debug_bounds(Cmd::Undo.id()).is_some());
            assert!(test.debug_bounds(Cmd::Test.id()).is_some());
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn middle_toolbar_keeps_an_icon_save_that_writes_and_never_overlaps(cx: &mut TestAppContext) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for locale in [Locale::En, Locale::Vi] {
            let (studio, test) =
                cx.add_window_view(|w, cx| Studio::with_preferences(w, cx, Err(())));
            studio.update_in(test, |s, w, _| {
                s.locale = locale;
                w.activate_window();
            });
            let mut modes = std::collections::BTreeSet::new();
            for width in (352..=1440).step_by(16) {
                test.simulate_resize(size(px(width as f32), px(430.)));
                test.run_until_parked();
                let mode =
                    test.update(|w, c| studio.read(c).measure_shell(w, 1., "").layout.toolbar);
                modes.insert(mode);
                let toolbar = test.debug_bounds("designer-toolbar").unwrap();
                let save = test.debug_bounds(Cmd::Save.id());
                assert_eq!(save.is_some(), mode != "icons", "{locale:?} {width} {mode}");
                let row: Vec<_> = save
                    .into_iter()
                    .chain(
                        [
                            Cmd::Undo.id(),
                            Cmd::Insert.id(),
                            Cmd::Test.id(),
                            "runtime-v1-run",
                        ]
                        .map(|id| test.debug_bounds(id).expect(id)),
                    )
                    .collect();
                assert!(
                    row.windows(2).all(|pair| pair[0].right() < pair[1].left())
                        && row[0].left() >= toolbar.left()
                        && row[row.len() - 1].right() <= toolbar.right(),
                    "{locale:?} {width} {mode}: {row:?}"
                );
            }
            assert_eq!(
                modes.into_iter().collect::<Vec<_>>(),
                ["full", "icons", "overflow"]
            );

            test.simulate_resize(size(px(640.), px(430.)));
            test.run_until_parked();
            let save = test.debug_bounds(Cmd::Save.id()).expect("Save at 640");
            assert!(save.size.width >= px(32.) && save.size.width <= px(40.));
            test.simulate_keystrokes("a enter x enter");
            test.run_until_parked();
            assert!(studio.read_with(test, |s, _| s.document.editable().unwrap().is_dirty()));
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("middle.lwflow");
            let save = test.debug_bounds(Cmd::Save.id()).expect("Save at 640");
            test.simulate_click(save.center(), gpui::Modifiers::default());
            assert!(test.did_prompt_for_new_path());
            test.simulate_new_path_selection(|_| Some(path.clone()));
            test.run_until_parked();
            let saved = Document::open(path).unwrap();
            studio.read_with(test, |s, _| {
                let draft = s.document.editable().unwrap();
                assert!(!draft.is_dirty() && draft.editor().can_undo());
                assert_eq!(saved.editable().unwrap().document(), draft.document());
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn canvas_view_tabs_support_enter_and_space_without_editing(cx: &mut TestAppContext) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height) in [(Locale::Vi, 352., 320.), (Locale::En, 1440., 900.)] {
            let (studio, test) =
                cx.add_window_view(|w, cx| Studio::with_preferences(w, cx, Err(())));
            test.simulate_resize(size(px(width), px(height)));
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                w.activate_window();
            });
            let settle = |test: &mut gpui::VisualTestContext| {
                test.run_until_parked();
                test.update(|w, app| {
                    w.refresh();
                    w.draw(app).clear(app);
                });
            };
            settle(test);
            let snapshot = |s: &Studio, _: &gpui::App| {
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.selected.clone(),
                    d.editor().history_state(),
                )
            };
            let before = studio.read_with(test, snapshot);
            for (anchor, keyboard, expected) in [
                ("designer-canvas-flowchart", "shift-tab enter", View::Steps),
                ("designer-canvas-steps", "tab space", View::Flowchart),
            ] {
                let bounds = test.debug_bounds(anchor).expect("mounted keyboard anchor");
                test.simulate_click(bounds.center(), gpui::Modifiers::default());
                settle(test);
                test.simulate_keystrokes(keyboard);
                settle(test);
                let header = test.debug_bounds("designer-canvas-header").unwrap();
                test.update(|w, app| {
                    let s = studio.read(app);
                    assert!(
                        s.document.editable().unwrap().view == expected,
                        "CANVAS_VIEW_TAB_KEY_NOT_ACTIVATED: {keyboard}"
                    );
                    assert_eq!(s.scroll.bounds().top(), header.bottom());
                    assert!(s.scroll.bounds().bottom() <= w.viewport_size().height);
                    assert_eq!(snapshot(s, app), before);
                });
            }
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn r3_canvas_view_exposes_named_tabs_and_only_one_selected(cx: &mut TestAppContext) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height) in [(Locale::Vi, 352., 320.), (Locale::En, 1440., 900.)] {
            let (studio, test) =
                cx.add_window_view(|w, cx| Studio::with_preferences(w, cx, Err(())));
            test.simulate_resize(size(px(width), px(height)));
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                w.activate_window();
            });
            for (anchor, active) in [
                ("designer-canvas-steps", Cmd::Steps),
                ("designer-canvas-flowchart", Cmd::Flowchart),
            ] {
                test.run_until_parked();
                let bounds = test
                    .debug_bounds(anchor)
                    .expect("mounted canvas view control");
                test.simulate_click(bounds.center(), gpui::Modifiers::default());
                test.run_until_parked();
                test.update(|w, app| {
                    w.refresh();
                    w.draw(app).clear(app);
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    let nodes = tree["nodes"].as_object().unwrap();
                    let label = locale.label(Msg::Source("Canvas view", "Chế độ khung vẽ"));
                    let list = nodes
                        .values()
                        .find(|node| {
                            node["aria"]["role"] == "TabList" && node["aria"]["label"] == label
                        })
                        .expect("R3 active canvas has one named native tab list");
                    let children = list["children"].as_array().unwrap();
                    assert_eq!(children.len(), 2);
                    for cmd in [Cmd::Flowchart, Cmd::Steps] {
                        let tab = children
                            .iter()
                            .filter_map(|id| nodes.get(id.as_str()?))
                            .find(|node| node["aria"]["label"] == cmd.label(locale))
                            .expect("localized canvas tab");
                        assert_eq!(tab["aria"]["role"], "Tab");
                        assert_eq!(tab["aria"]["selected"], cmd == active);
                        assert!(tab["aria"]["toggled"].is_null());
                    }
                });
            }
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn focus_canvas_header_shows_the_exact_authored_branch_without_editing(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for locale in [Locale::En, Locale::Vi] {
            let (studio, test) = cx.add_window_view(Studio::new);
            test.simulate_resize(size(px(1640.), px(900.)));
            test.simulate_accessibility_activation();
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/route-request.lwflow")).unwrap()
            else {
                panic!("editable authored branches");
            };
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    Document::Editable(Box::new(Draft::new(workflow))),
                    "Authored branch fixture",
                    w,
                    app,
                );
                w.activate_window();
            });
            let settle = |test: &mut gpui::VisualTestContext| {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            };
            let snapshot = |s: &Studio, _: &App| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.editor().undo_depth(),
                )
            };
            settle(test);
            let focus = test.debug_bounds("view.focus").unwrap();
            test.simulate_click(focus.center(), Default::default());
            settle(test);
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(s.workbench.focus && !s.show_panel(Panel::Properties, w));
            });
            let before = studio.read_with(test, snapshot);
            let mut labels = Vec::new();
            for id in ["ready_for_review", "missing_attachment"] {
                let card = test.update(|w, c| {
                    let s = studio.read(c);
                    let card = s
                        .canvas_controls
                        .borrow()
                        .get(&format!("node-{id}"))
                        .unwrap()
                        .clone();
                    assert!(card.drawn && card.focus.is_rendered(w));
                    card.bounds.get().center()
                });
                test.simulate_click(card, Default::default());
                settle(test);
                let caption = test
                    .debug_bounds("designer-canvas-authored-scope")
                    .expect("CANVAS_AUTHORED_BRANCH_SCOPE_MISSING");
                let header = test.debug_bounds("designer-canvas-header").unwrap();
                assert!(header.contains(&caption.center()) && caption.size.width > px(0.));
                let step = test.debug_bounds("designer-canvas-steps").unwrap();
                assert!(caption.left() >= step.right());
                let expected = studio.read_with(test, |s, c| {
                    let d = s.document.editable().unwrap();
                    assert_eq!(d.selected.as_ref().unwrap().as_str(), id);
                    assert_eq!(snapshot(s, c), before);
                    let expected =
                        properties_scope::caption(d, &s.document_session, locale, s.theme());
                    assert!(expected.is_some());
                    let title = d.localized_title(d.document().body().first().unwrap(), locale);
                    let branch = d
                        .sequence_edge(d.selected.as_ref().unwrap(), false)
                        .unwrap();
                    assert_eq!(branch.scope.len(), 1);
                    let branch_label = locale.label(
                        d.root()
                            .branch(&branch.scope[0].parent, branch.scope[0].branch, &[])
                            .name(),
                    );
                    format!(
                        "{}: {} › {} · {}",
                        locale.label(Msg::Source("Location", "Vị trí")),
                        locale.label(d.root().name()),
                        title,
                        branch_label
                    )
                });
                test.update(|w, _| {
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    assert!(
                        tree["nodes"].as_object().unwrap().values().any(|node| {
                            node["aria"]["label"].as_str() == Some(expected.as_str())
                        })
                    );
                });
                labels.push(expected);
            }
            assert_ne!(labels[0], labels[1]);
            test.simulate_resize(size(px(640.), px(430.)));
            settle(test);
            assert!(
                test.debug_bounds("designer-canvas-authored-scope")
                    .is_none()
            );
            assert!(test.debug_bounds("designer-canvas-flowchart").is_some());
            studio.read_with(test, |s, c| assert_eq!(snapshot(s, c), before));
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn canvas_view_header_switches_views_and_reserves_only_its_own_band(cx: &mut TestAppContext) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height) in [(Locale::Vi, 352., 320.), (Locale::En, 1440., 900.)] {
            let (studio, test) = cx.add_window_view(Studio::new);
            test.simulate_resize(gpui::size(px(width), px(height)));
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                w.activate_window();
            });
            let settle = |test: &mut gpui::VisualTestContext| {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            };
            settle(test);
            let header = test
                .debug_bounds("designer-canvas-header")
                .expect("R3 Shell B canvas top line must be mounted");
            assert_eq!(header.size.height, px(37.));
            test.update(|w, c| {
                let mut large = studio.read(c).measure_shell(w, 2.25, "");
                if width >= 1440. {
                    let measured_min = (large.designer_view_label_width.ceil() as i32).max(470);
                    large.layout.canvas.w = measured_min - 1;
                    assert!(!large.designer_view_labels());
                    large.layout.canvas.w = measured_min;
                    assert!(large.designer_view_labels());
                }
                assert!(large.designer_header() > f32::from(header.size.height));
                assert!(large.designer_header_control() >= large.line + 4.);
                assert!(large.designer_header() - large.designer_header_control() >= 5.);
                let (_, viewport_height) = large.graph_viewport();
                assert_eq!(
                    viewport_height,
                    (large.layout.canvas.h as f32 - large.designer_header() - large.canvas_bar())
                        .max(0.)
                );
            });
            assert_eq!(
                test.debug_bounds("designer-step-count").is_some(),
                width >= 470.
            );
            assert!(
                test.debug_bounds(Cmd::Steps.id()).is_none(),
                "R3_DUPLICATE_STEPS_COMMAND"
            );
            assert!(
                test.debug_bounds(Cmd::Flowchart.id()).is_none(),
                "R3_DUPLICATE_FLOWCHART_COMMAND"
            );
            test.update(|w, app| assert!(studio.read(app).steps_focus.is_rendered(w)));
            let snapshot = |s: &Studio, _: &gpui::App| {
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.selected.clone(),
                    d.editor().undo_depth(),
                    d.is_dirty(),
                )
            };
            let before = studio.read_with(test, snapshot);
            for (selector, view) in [
                ("designer-canvas-steps", View::Steps),
                ("designer-canvas-flowchart", View::Flowchart),
            ] {
                let control = test
                    .debug_bounds(selector)
                    .expect("mounted canvas view control");
                assert!(header.contains(&control.center()));
                test.simulate_click(control.center(), gpui::Modifiers::default());
                settle(test);
                test.update(|w, app| {
                    let s = studio.read(app);
                    assert!(s.document.editable().unwrap().view == view);
                    assert_eq!(s.scroll.bounds().top(), header.bottom());
                    assert!(s.scroll.bounds().bottom() <= w.viewport_size().height);
                    assert_eq!(snapshot(s, app), before);
                });
            }
        }
    }

    #[gpui::test]
    fn compact_toolbar_keeps_test_control_inside_its_trailing_inset(cx: &mut TestAppContext) {
        use lensweft_editor::{EditorSession, Id, WorkflowDocument, workflow::WorkflowDraft};

        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_accessibility_activation();
        let title =
            "Đối soát hóa đơn tháng mười hai — đối chiếu từng chi nhánh và bàn giao kết quả";
        let bytes = studio.update_in(cx, |s, w, c| {
            let doc =
                WorkflowDocument::new(Id::new("compact-toolbar").unwrap(), 0, vec![]).unwrap();
            s.document = Document::Editable(Box::new(Draft::from_template(WorkflowDraft::new(
                title,
                EditorSession::new(doc),
            ))));
            w.focus(&s.test_trigger, c);
            c.notify();
            s.document.editable().unwrap().workflow_bytes()
        });
        for (width, height, locale, dark, mode) in [
            (352., 320., Locale::Vi, true, "icons"),
            (1280., 720., Locale::En, false, "full"),
        ] {
            cx.simulate_resize(size(px(width), px(height)));
            studio.update(cx, |s, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                c.notify();
            });
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
                let s = studio.read(c);
                assert_eq!(s.measure_shell(w, 1., "").layout.toolbar, mode);
                assert!(s.test_trigger.is_focused(w));
                assert_eq!(s.document.title(), title);
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.workflow_bytes(), bytes);
                assert_eq!(draft.editor().undo_depth(), 0);
                let label = format!("{} {}", Cmd::Test.label(locale), Cmd::Test.shortcut());
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Button" && node["aria"]["label"] == label
                }));
            });
            let toolbar = cx.debug_bounds("designer-toolbar").unwrap();
            let controls = [Cmd::Undo, Cmd::Insert, Cmd::Test]
                .map(|cmd| cx.debug_bounds(cmd.id()).expect("retained toolbar control"));
            let test = controls[2];
            // R4: each side panel owns its toggle, in its header or edge strip.
            for id in ["toggle-actions", "toggle-properties"] {
                let edge = cx.debug_bounds(id).expect("panel-owned toggle");
                assert!(edge.top() >= toolbar.bottom());
                assert!(edge.left() >= px(0.) && edge.right() <= px(width));
                assert!(edge.size.width >= px(24.) && edge.size.height >= px(24.));
            }
            let canvas_header = cx.debug_bounds("designer-canvas-header").unwrap();
            // R4 order: Steps, then Flowchart.
            let view_controls = ["designer-canvas-steps", "designer-canvas-flowchart"]
                .map(|id| cx.debug_bounds(id).expect("relocated Canvas view target"));
            assert!(toolbar.bottom() <= canvas_header.top());
            assert!(view_controls.iter().all(|control| {
                control.size.width >= px(32.)
                    && control.size.height >= px(32.)
                    && canvas_header.contains(&control.origin)
                    && control.right() <= canvas_header.right()
                    && control.bottom() <= canvas_header.bottom()
            }));
            assert!(view_controls[0].right() < view_controls[1].left());
            assert!(cx.debug_bounds(Cmd::Flowchart.id()).is_none());
            assert!(cx.debug_bounds(Cmd::Steps.id()).is_none());
            let first_gap = controls[1].left() - controls[0].right();
            let second_gap = controls[2].left() - controls[1].right();
            eprintln!(
                "DV21-A3 {locale:?} dark={dark} {width}x{height} {mode}: {}",
                format_args!(
                    "toolbar={toolbar:?} test={test:?} group gaps={first_gap:?},{second_gap:?}"
                )
            );
            assert!(toolbar.left() >= px(0.) && toolbar.right() <= px(width));
            assert!(controls.iter().all(|control| {
                control.size.width >= px(32.)
                    && control.size.height >= px(32.)
                    && toolbar.contains(&control.origin)
                    && control.right() <= toolbar.right()
                    && control.bottom() <= toolbar.bottom()
            }));
            assert!(
                controls
                    .windows(2)
                    .all(|pair| pair[0].right() < pair[1].left())
            );
            assert!(
                toolbar.right() - test.right() >= px(10.),
                "the Test target must keep its trailing safety inset"
            );
            if mode == "icons" {
                assert_eq!(first_gap, px(4.));
                assert!(
                    second_gap >= px(4.),
                    "the far toolbar cluster must not overlap"
                );
            } else {
                assert!(first_gap >= px(4.) && second_gap >= px(16.));
            }
        }
    }

    #[gpui::test]
    fn command_read_only_and_busy_guards(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                s.file_busy = true;
                for cmd in [Cmd::Earlier, Cmd::Later, Cmd::Delete] {
                    s.execute(cmd, w, c);
                }
                s.open_node_menu(None, w, c);
                assert!(!s.document.editable().unwrap().is_dirty());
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
                    Cmd::Earlier,
                    Cmd::Later,
                    Cmd::Delete,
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

    #[gpui::test]
    fn structural_keyboard_menu_palette_and_focus(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(640.), px(430.)));
        cx.run_until_parked();
        cx.simulate_keystrokes("alt-up shift-f10");
        assert!(studio.read_with(cx, |s, _| s.menu == Some(Menu::Node)));
        cx.simulate_keystrokes("escape");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(
                s.canvas_controls.borrow()["node-intake"]
                    .focus
                    .is_focused(w)
            );
            assert!(!s.document.editable().unwrap().is_dirty());
        });
        cx.simulate_keystrokes("alt-3 shift-f10 home down enter");
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert_eq!(d.document().body()[1].id().as_str(), "intake");
            assert!(
                s.canvas_controls.borrow()["node-intake"]
                    .focus
                    .is_focused(w)
            );
            assert_eq!(d.editor().undo_depth(), 1);
        });
        cx.simulate_keystrokes("alt-2 alt-up alt-down delete");
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert_eq!(d.document().revision(), 4);
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "intake_valid");
            assert!(
                s.canvas_controls.borrow()["node-intake_valid"]
                    .focus
                    .is_focused(w)
            );
        });
        cx.simulate_keystrokes("delete alt-1 ctrl-z ctrl-z ctrl-z ctrl-z");
        assert!(!studio.read_with(cx, |s, _| s.document.editable().unwrap().is_dirty()));
        cx.update(|w, c| {
            let f = studio.read(c).canvas_controls.borrow()["node-intake"]
                .focus
                .clone();
            w.focus(&f, c);
            studio.update(c, |s, _| s.locale = Locale::Vi);
        });
        cx.simulate_keystrokes("delete");
        assert!(!studio.read_with(cx, |s, _| s.document.editable().unwrap().is_dirty()));
        cx.simulate_keystrokes(
            "shift-f10 escape ctrl-k d i space c h u y e n space x u o n g enter",
        );
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.document().body()[1].id().as_str(), "intake");
        });
        cx.simulate_keystrokes("ctrl-k x o a enter");
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.document().body().len(), 1);
        });
    }

    #[gpui::test]
    fn structural_stale_menu_and_palette_cannot_retarget(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        for keys in ["shift-f10 home down down", "ctrl-k d e l e t e"] {
            cx.simulate_keystrokes(keys);
            studio.update(cx, |s, c| {
                assert!(s.menu == Some(Menu::Node) || s.palette.is_some());
                let d = s.document.editable_mut().unwrap();
                let t = d.action_target().unwrap();
                d.move_action(&t, t.later.as_ref().unwrap()).unwrap();
                d.select_view(View::Steps);
                d.undo().unwrap();
                c.notify();
            });
            cx.simulate_keystrokes("enter");
            studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                assert!(s.menu.is_none() && s.palette.is_none());
                assert!(!d.editor().can_undo() && !d.is_dirty());
                assert_eq!(d.document().body(), Draft::sample().document().body());
            });
        }
    }

    #[gpui::test]
    fn structural_right_click_and_outside_click_are_non_mutating(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_keystrokes("alt-3");
        let pos = studio.read_with(cx, |s, _| {
            s.canvas_controls.borrow()["node-accepted"]
                .bounds
                .get()
                .center()
        });
        cx.simulate_mouse_down(pos, MouseButton::Right, Default::default());
        cx.simulate_mouse_up(pos, MouseButton::Right, Default::default());
        assert!(studio.read_with(cx, |s, _| s.menu == Some(Menu::Node)));
        let other = studio.read_with(cx, |s, _| {
            s.canvas_controls.borrow()["node-intake"]
                .bounds
                .get()
                .center()
        });
        cx.simulate_mouse_down(other, MouseButton::Left, Default::default());
        cx.simulate_mouse_up(other, MouseButton::Left, Default::default());
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.menu.is_none());
            assert!(
                s.canvas_controls.borrow()["node-accepted"]
                    .focus
                    .is_focused(w)
            );
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "accepted");
            assert!(!d.is_dirty() && !d.editor().can_undo());
        });
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "commands/header_shell_test.rs"]
mod header_shell_test;
