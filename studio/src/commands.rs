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
            Self::Node => &[],
            Self::Run => &[RunAll, RunUpTo, StepByStep],
            Self::File if editable => &[
                Home,
                New,
                Open,
                Manager,
                Save,
                SaveAs,
                Actions,
                Inspector,
                Focus,
                Data,
                ExecutionSettings,
                Appearance,
                Resources,
            ],
            Self::File => &[
                Home,
                New,
                Open,
                Manager,
                Save,
                SaveAs,
                Actions,
                Inspector,
                Focus,
                ExecutionSettings,
                Appearance,
                Resources,
            ],
            Self::Zoom if editable => &[
                OneLine,
                Vertical,
                Fit,
                ActualSize,
                ZoomLarger,
                ZoomSmaller,
                StepNumbers,
                ThreadsOfStep,
                AllThreads,
                NoThreads,
            ],
            Self::Layout if editable => &[
                OneLine,
                Vertical,
                Fit,
                ActualSize,
                ZoomLarger,
                ZoomSmaller,
                Horizontal,
                FitSelection,
                FitBlock,
                RevealSelected,
                FocusSelected,
                FocusCameraNavigation,
                LayoutPreview,
                StepNumbers,
                ThreadsOfStep,
                AllThreads,
                NoThreads,
            ],
            Self::Layout | Self::Zoom => {
                &[OneLine, Vertical, Fit, ActualSize, ZoomLarger, ZoomSmaller]
            }
            // The step or the place itself says what it offers.
            Self::Step | Self::Place => &[],
        }
    }
}

/// The longest menu has a stop for the keyboard at every entry.
pub(super) const MENU_ROOM: usize = 18;

/// Two linked squares show the direction even when the menu is closed.
pub(super) fn direction_picture(down: bool, ink: u32, side: f32) -> Div {
    let node = || {
        div()
            .size(px(side))
            .border_color(rgb(ink))
            .border_1()
            .rounded(px(crate::style::metrics::FOCUS))
    };
    div()
        .flex()
        .items_center()
        .when(down, |d| d.flex_col())
        .child(node())
        .child(
            div()
                .bg(rgb(ink))
                .w(px(if down { 1. } else { 4. }))
                .h(px(if down { 4. } else { 1. })),
        )
        .child(node())
}

/// Why a run cannot end after a step now.
pub(super) const CHOOSE_ONE: Msg =
    Msg::Source("Choose one step first.", "Hãy chọn một bước trước.");

const RUN_MENU_WIDTH: f32 = 312.;

/// What each way to run does, in the menu beside Run.
fn run_about(menu: Menu, cmd: Cmd) -> Option<(Icon, Msg)> {
    (menu == Menu::Run).then_some(())?;
    Some(match cmd {
        Cmd::RunAll => (Icon::Start, Msg::Source("All steps", "Tất cả các bước")),
        Cmd::RunUpTo => (
            Icon::RunTo,
            Msg::Source("Ends after this step", "Kết thúc sau bước này"),
        ),
        Cmd::StepByStep => (
            Icon::StepOver,
            Msg::Source("Waits before every step", "Dừng trước mỗi bước"),
        ),
        _ => return None,
    })
}

fn is_fold(cmd: Cmd) -> bool {
    matches!(
        cmd,
        Cmd::Fold | Cmd::Unfold | Cmd::FoldOthers | Cmd::UnfoldAll
    )
}

/// The workflow menu names what opens, not the command behind it.
fn menu_label(menu: Menu, cmd: Cmd) -> Option<Msg> {
    if matches!(menu, Menu::Layout | Menu::Zoom) {
        return match cmd {
            Cmd::OneLine => Some(Msg::Source("Across", "Ngang")),
            Cmd::Vertical => Some(Msg::Source("Down", "Dọc")),
            Cmd::ActualSize => Some(Msg::Source("Actual size", "Cỡ thực")),
            _ => None,
        };
    }
    (menu == Menu::File).then_some(())?;
    Some(match cmd {
        Cmd::Manager => Msg::Source("Open recent…", "Mở gần đây…"),
        Cmd::Open => Msg::Source("Open…", "Mở…"),
        Cmd::Save => Msg::Source("Save", "Lưu"),
        Cmd::SaveAs => Msg::Source("Save as…", "Lưu thành…"),
        Cmd::Actions => Msg::Source("Actions panel", "Bảng Hành động"),
        // The bar calls the same command Data.
        Cmd::Data => Msg::Source("Data", "Dữ liệu"),
        Cmd::ExecutionSettings => Msg::Source("Run settings…", "Cài đặt chạy…"),
        Cmd::Appearance => Msg::Source("Settings…", "Cài đặt…"),
        Cmd::Inspector => Msg::Source("Properties panel", "Bảng Thuộc tính"),
        _ => return None,
    })
}

impl Studio {
    pub(super) fn menu_entries(&self, menu: Menu) -> Vec<Cmd> {
        let draft = self.document.editable();
        if menu == Menu::Step {
            return draft.map(Self::step_menu_entries).unwrap_or_default();
        }
        if menu == Menu::Node {
            return self.node_menu_entries();
        }
        if menu == Menu::Place {
            return self.place_menu_entries();
        }
        menu.entries(draft.is_some())
            .iter()
            .copied()
            .filter(|&cmd| menu != Menu::Zoom || draft.is_none() || self.reason(cmd).is_none())
            .collect()
    }

    /// "Run up to" names the step that it means.
    fn run_up_to_words(&self, menu: Menu, cmd: Cmd) -> Option<SharedString> {
        let say = |en, vi| self.locale.label(Msg::Source(en, vi));
        match (menu, cmd) {
            (Menu::Node, Cmd::RunUpTo) => Some(say("Run up to here", "Chạy đến đây").into()),
            (Menu::Run, Cmd::RunUpTo) => {
                let step = self.run_target();
                let draft = self.document.editable()?;
                let node = step.as_ref().and_then(|step| draft.node(step));
                Some(match node {
                    Some(node) => {
                        let title = draft.localized_title(node, self.locale);
                        format!("{} {title}", say("Run up to", "Chạy đến")).into()
                    }
                    None => say("Run up to…", "Chạy đến…").into(),
                })
            }
            _ => None,
        }
    }

    /// Bring the chosen step into sight, clear of a message, and leave the keyboard where it is. The
    /// step may have to be drawn first.
    pub(super) fn show_chosen_step(&self, w: &mut Window, c: &mut Context<Self>) {
        c.on_next_frame(w, |_, w, c| {
            c.on_next_frame(w, |s, w, c| {
                let step = s.document.editable().and_then(|d| d.selected.clone());
                let Some(step) = step else {
                    return;
                };
                let controls = s.canvas_controls.borrow();
                let control = controls.get(&format!("node-{}", step.as_str()));
                let bounds = control.map(|control| control.bounds.get());
                drop(controls);
                if !s.reveal_indexed_steps_row(&step, w)
                    && let Some(mut bounds) = bounds
                {
                    // News of the change stands over the foot of the canvas.
                    bounds.size.height += px(shell_bar::NOTICE_ROOM);
                    s.reveal(bounds, w);
                }
                c.notify();
            });
            c.notify();
        });
    }

    pub(super) fn focus_selection(&self, w: &mut Window, c: &mut Context<Self>) {
        if self.focus_open_result(w, c) {
            return;
        }
        self.focus_step_in_view(w, c);
    }

    /// Its card or its row in sight, wherever the keyboard is.
    pub(super) fn show_step_in_view(&self, step: &Id, w: &mut Window) {
        let control = { self.canvas_controls.borrow() }
            .get(&format!("node-{}", step.as_str()))
            .cloned();
        if let Some(control) = control
            && !self.reveal_indexed_steps_row(step, w)
        {
            self.reveal(control.bounds.get(), w);
        }
    }

    /// The chosen step, or the workflow while none is chosen.
    pub(super) fn focus_step_in_view(&self, w: &mut Window, c: &mut Context<Self>) {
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
                .iter()
                .find(|(_, control)| control.focus.is_focused(w))
            {
                Some((place, control)) if control.target.is_some() => {
                    let place = place.clone();
                    drop(controls);
                    self.open_gap_menu(&place, None, w, c);
                    return;
                }
                Some((_, control)) => control.node.clone(),
                None => draft.selected.clone(),
            };
            let Some(id) = id else { return };
            let Some(control) = controls.get(&format!("node-{}", id.as_str())) else {
                return;
            };
            (id, control.bounds.get())
        };
        drop(controls);
        let previous = (draft.selected.clone(), draft.additional_steps.clone());
        draft.choose_for_menu(&node);
        let Some(target) = draft.action_target() else {
            (draft.selected, draft.additional_steps) = previous;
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
        if self.file_busy || self.form_waits(c) || self.property.is_some() {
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
                self.set_notice(Msg::Source("Edit redone", "Đã làm lại thay đổi"), false);
            }
            Err(error) => self.report_step_edit_refusal(error),
        }
        c.notify();
    }

    pub(super) fn action_shortcut(&mut self, cmd: Cmd, w: &mut Window, c: &mut Context<Self>) {
        // Tab moves focus independently. Never edit a different selected node
        // while a gap or another node owns keyboard focus.
        let draft = self.document.editable();
        let chosen = |id: &lensweft_editor::Id| draft.is_some_and(|d| d.step_selected(id));
        let controls = self.canvas_controls.borrow();
        let focused = controls
            .values()
            .find(|control| control.focus.is_focused(w));
        let of_a_place = self.place_has_keys(w);
        if (!of_a_place
            && focused.is_some_and(|control| !control.node.as_ref().is_some_and(chosen)))
            || (cmd == Cmd::Duplicate && focused.is_none() && !self.focus.is_focused(w))
        {
            return;
        }
        drop(controls);
        self.execute(cmd, w, c);
    }

    pub(super) fn edit_action(&mut self, cmd: Cmd, w: &mut Window, c: &mut Context<Self>) {
        if self.has_step_group() {
            self.group_command(cmd, w, c);
            return;
        }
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
                let slot = draft.past_folded(slot.clone(), cmd == Cmd::Later);
                draft.move_action(&target, &slot)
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

    pub(super) fn open_menu(&mut self, menu: Menu, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx) {
            return;
        }
        cx.stop_active_drag(window);
        self.cancel_resize();
        self.navigation.layout_reveal = if matches!(menu, Menu::Layout | Menu::Zoom) {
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
            Menu::File | Menu::Zoom | Menu::Step | Menu::Place | Menu::Run => 0,
            Menu::Layout => usize::from(self.flow_shape() == Some(Cmd::Vertical)),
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
            let mut index = row;
            if let Some(menu @ (Menu::Zoom | Menu::Layout)) = self.menu {
                let entries = self.menu_entries(menu);
                if menu == Menu::Zoom
                    && let Some(start) = entries.iter().position(|cmd| cmd.threads().is_some())
                {
                    index = index.min(start);
                }
                if index == 1 {
                    index = 0;
                } else if index >= 2 && !self.zoom_has_overview.get() {
                    index -= 1;
                }
            }
            self.menu_scroll.scroll_to_item(index);
        }
    }

    pub(super) fn reason(&self, cmd: Cmd) -> Option<&'static str> {
        if cmd == Cmd::ZoomLarger && self.flow_zoom() >= camera::MAX {
            return Some(self.locale.label(Msg::Source(
                "Maximum zoom reached",
                "Đã đạt mức thu phóng tối đa",
            )));
        }
        if cmd == Cmd::ZoomSmaller && self.flow_zoom() <= camera::MIN {
            return Some(self.locale.label(Msg::Source(
                "Minimum zoom reached",
                "Đã đạt mức thu phóng tối thiểu",
            )));
        }
        if self.property.is_some() {
            return Some(self.locale.label(Msg::FinishPropertyEdit));
        }
        if self.file_busy {
            return Some(self.locale.label(Msg::FileBusy));
        }
        if self.document.editable().is_none()
            && !matches!(
                cmd,
                Cmd::Home
                    | Cmd::New
                    | Cmd::Open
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
        let on_group = matches!(
            cmd,
            Cmd::Earlier | Cmd::Later | Cmd::Delete | Cmd::Duplicate
        ) && self.has_step_group();
        if on_group || matches!(cmd, Cmd::CopySteps | Cmd::CutSteps | Cmd::PasteSteps) {
            return self.group_reason(cmd);
        }
        if matches!(cmd, Cmd::MakeBlock | Cmd::TakeApart) {
            return self.block_reason(cmd);
        }
        if matches!(cmd, Cmd::StopBefore | Cmd::NoStopBefore) && self.mark_target().is_none() {
            return Some(self.locale.label(CHOOSE_ONE));
        }
        if cmd == Cmd::MakeSubflow {
            return self.subflow_reason();
        }
        if cmd == Cmd::RunUpTo && self.run_target().is_none() {
            return Some(self.locale.label(CHOOSE_ONE));
        }
        let edits = match cmd {
            Cmd::EditStep => self.can_edit_step(),
            Cmd::RenameStep => self.can_rename(),
            _ => true,
        };
        if !edits {
            return Some(self.locale.label(Msg::Source(
                "This step has nothing to edit.",
                "Bước này không có gì để sửa.",
            )));
        }
        if cmd == Cmd::ShowData && self.step_with_data().is_none() {
            return Some(self.locale.label(Msg::Source(
                "Run the workflow to see the data of this step.",
                "Hãy chạy quy trình để xem dữ liệu của bước này.",
            )));
        }
        if !cmd.available_for(self.node_menu.as_ref().map(|(target, _)| target)) {
            return Some(self.locale.label(Msg::SequenceUnavailable));
        }
        if matches!(
            cmd,
            Cmd::RevealSelected
                | Cmd::FocusSelected
                | Cmd::FocusCameraNavigation
                | Cmd::FitSelection
                | Cmd::FitBlock
        ) {
            let Some(paint) = &self.navigation.layout_reveal else {
                return Some(self.locale.label(Msg::Source(
                    "Select a step in Flowchart first.",
                    "Hãy chọn một bước trong sơ đồ trước.",
                )));
            };
            if cmd == Cmd::FitBlock && !self.fits_a_block(paint) {
                return Some(self.locale.label(Msg::Source(
                    "Select a step inside an If or a loop first.",
                    "Hãy chọn một bước trong khối Nếu hoặc vòng lặp trước.",
                )));
            }
        }
        if cmd.threads().is_some()
            && let Some(reason) = self.threads_reason()
        {
            return Some(self.locale.label(reason));
        }
        if cmd == Cmd::LayoutPreview
            && let Some(reason) = self.layout_preview_reason()
        {
            return Some(reason);
        }
        if cmd == Cmd::Undo
            && !self
                .document
                .editable()
                .is_some_and(|d| d.editor().can_undo())
        {
            return Some(self.locale.label(Msg::NothingToUndo));
        }
        if cmd == Cmd::RedoIfEdit
            && !self
                .document
                .editable()
                .is_some_and(Draft::can_redo_if_edit)
        {
            return Some(
                self.locale
                    .label(Msg::Source("Nothing to redo", "Không có gì để làm lại")),
            );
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
            .and_then(|m| self.menu_entries(m).get(index).copied())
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
        if self.reason(cmd).is_some() || self.choose_in_gap(cmd, w, c) {
            return;
        }
        if matches!(
            cmd,
            Cmd::RevealSelected
                | Cmd::FocusSelected
                | Cmd::FocusCameraNavigation
                | Cmd::FitSelection
                | Cmd::FitBlock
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
                Cmd::FitSelection => self.fit_selection(&reveal, w, c),
                Cmd::FitBlock => self.fit_block(&reveal, w, c),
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
        self.choice_menu_with_overview(menu, shell, theme, cx, None)
    }

    pub(super) fn choice_menu_with_overview(
        &self,
        menu: Menu,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
        overview: Option<Stateful<Div>>,
    ) -> impl IntoElement {
        let (id, context) = match menu {
            Menu::Node => ("node-menu", "NodeMenu"),
            Menu::File => ("file-menu", "FileMenu"),
            Menu::Layout => ("canvas-layout-menu", "CanvasLayoutMenu"),
            Menu::Zoom => ("canvas-zoom-menu", "CanvasZoomMenu"),
            Menu::Step => ("step-menu", "StepMenu"),
            Menu::Place => ("place-menu", "PlaceMenu"),
            Menu::Run => ("run-menu", "RunMenu"),
        };
        let entries = self.menu_entries(menu);
        let n = entries.len();
        let height = metrics::BUTTON.max(shell.line + 4.);
        let at_shapes = matches!(menu, Menu::Layout | Menu::Zoom);
        let zoom = menu == Menu::Zoom;
        if at_shapes {
            self.zoom_has_overview.set(overview.is_some());
        }
        let segments = if zoom {
            entries.iter().filter(|cmd| cmd.threads().is_some()).count()
        } else {
            0
        };
        let content = div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Menu)
            .aria_label(match menu {
                Menu::Node => self.locale.label(Msg::EditAction),
                Menu::File => self.locale.label(shell_bar::WORKFLOW_MENU),
                Menu::Layout => self.locale.label(Msg::Layout),
                Menu::Zoom => self.locale.label(super::camera::ZOOM),
                Menu::Step => self.locale.label(Msg::Source("More for this step", "Thêm cho bước này")),
                Menu::Place => self.locale.label(Msg::Source("This place", "Vị trí này")),
                Menu::Run => self.locale.label(shell_bar::RUN_MENU),
            })
            .key_context(context)
            .w(px(match menu {
                // The name of the step and the key stand on one line.
                Menu::Run => shell.menu_width.max(RUN_MENU_WIDTH),
                Menu::Zoom => shell.menu_width.max(252.),
                _ => shell.menu_width,
            })
            .min(shell.menu_max_size.width))
            .max_h(if menu == Menu::File {
                // It opens below its button and scrolls rather than cover the bar.
                shell.menu_max_size.height - px(shell.layout.chrome.tabs as f32)
            } else {
                shell.menu_max_size.height
            })
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.menu_scroll)
            .p_1()
            .text_size(px(shell.font))
            .line_height(px(shell.line))
            .rounded(px(metrics::CONTROL_RADIUS))
            .border_1()
            .border_color(rgb(theme.border))
            .bg(rgb(theme.panel))
            .when(zoom, |menu| {
                menu.rounded(px(metrics::DIALOG_RADIUS))
                    .p(px(6.))
                    .border_color(rgb(theme.border))
                    .bg(rgb(theme.workspace))
            })
            .shadow_lg()
            .occlude()
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, w, c| {
                if n == 0 {
                    return;
                }
                let current = this
                    .menu_items
                    .iter()
                    .position(|f| f.is_focused(w))
                    .unwrap_or(0);
                let key = e.keystroke.key.as_str();
                if zoom && this.zoom_has_overview.get() && let Some(toggle)=this.menu_toggle(w) {
                    if toggle.is_focused(w) && matches!(key, "up" | "down") {
                        c.stop_propagation();
                        w.focus(&this.menu_items[if key == "up" { 1 } else { 2 % n }],c);
                        this.reveal_menu_focus(w);
                        c.notify();
                        return;
                    }
                    if (current == 1 && key == "down") || (current == 2 && key == "up") {
                        c.stop_propagation();
                        w.focus(toggle, c);
                        this.menu_scroll.scroll_to_item(1);
                        c.notify();
                        return;
                    }
                }
                let next = match key {
                    "up" => (current + n - 1) % n,
                    "down" => (current + 1) % n,
                    // The shapes stand side by side.
                    "left" if at_shapes && current==1 => current - 1,
                    "right" if at_shapes && current==0 => current + 1,
                    "home" => 0,
                    "end" => n - 1,
                    _ => return,
                };
                c.stop_propagation();
                w.focus(&this.menu_items[next], c);
                this.reveal_menu_focus(w);
                c.notify();
            }))
            .map(|list| {
                let mut entries: Vec<_> = entries.iter().enumerate().map(|(i, &cmd)| {
                let place = self.place_menu_words(cmd).map(SharedString::from);
                let place = place.or_else(|| self.run_up_to_words(menu, cmd));
                let about = run_about(menu, cmd).map(|(icon, about)| (icon, self.locale.label(about)));
                let label = place.or_else(|| self.step_menu_words(cmd)).unwrap_or_else(|| {
                    let name = menu_label(menu, cmd);
                    name.map_or_else(|| cmd.label(self.locale), |name| self.locale.label(name))
                        .into()
                });
                let reason = self.reason(cmd);
                // Files, what is shown, settings.
                let starts_group = match menu {
                    Menu::File => {
                        matches!(cmd, Cmd::Save | Cmd::Actions | Cmd::ExecutionSettings)
                    }
                    Menu::Node => {
                        matches!(cmd, Cmd::RunUpTo | Cmd::CopySteps | Cmd::Earlier | Cmd::Delete)
                            || i > 0 && is_fold(cmd) && !is_fold(entries[i - 1])
                    }
                    Menu::Place => cmd == Cmd::SelectAll,
                    Menu::Layout => matches!(
                        cmd,
                        Cmd::RevealSelected | Cmd::LayoutPreview | Cmd::ThreadsOfStep
                    ),
                    Menu::Zoom => cmd==Cmd::StepNumbers,
                    _ => false,
                };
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
                    Cmd::Vertical | Cmd::Horizontal | Cmd::OneLine => {
                        self.flow_shape() == Some(cmd)
                    }
                    Cmd::StepNumbers => self.choices.numbers,
                    Cmd::ThreadsOfStep | Cmd::AllThreads | Cmd::NoThreads => {
                        cmd.threads() == Some(self.choices.threads)
                    }
                    Cmd::Fit => menu == Menu::Zoom && self.camera == Camera::Fit,
                    Cmd::ActualSize => self.shows_actual_size(),
                    Cmd::AboutStep => self.step_details_open(),
                    _ => false,
                };
                let shape = at_shapes && i < 2;
                let segment=zoom && cmd.threads().is_some();
                // One key goes through the three, so it stands at the next one.
                let shortcut = match cmd.threads() {
                    Some(threads) if threads == self.choices.threads.next() => "T",
                    _ => cmd.shortcut(),
                };
                let reveal = matches!(
                    cmd,
                    Cmd::RevealSelected
                        | Cmd::FocusSelected
                        | Cmd::FocusCameraNavigation
                        | Cmd::FitSelection
                        | Cmd::FitBlock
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
                let item = button_base(theme, item_id)
                    .when(matches!(menu, Menu::Zoom | Menu::Node | Menu::Place | Menu::Run) || matches!(cmd, Cmd::Fit | Cmd::LayoutPreview) || cmd.threads().is_some(), |d| {
                        d.debug_selector(move || cmd.id().into())
                    })
                    .when(menu == Menu::Step, |d| {
                        d.debug_selector(move || match cmd {
                            Cmd::WhereUsed(field) => format!("binding-lens-{field}"),
                            _ => cmd.id().into(),
                        })
                    })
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
                    .when(shape, |d| d.w_full().flex_col().gap_1().py_2())
                    .when(zoom, |row| {
                        row.min_h(px(height))
                            .when(active, |row| row.font_weight(FontWeight::SEMIBOLD))
                            .when(reason.is_some(), |row| row.opacity(0.7))
                    })
                    .aria_label(label.clone())
                    .when(active, |d| {
                        // A row has its check mark. Only a picture needs a ground.
                        d.when(shape, |d| d.bg(rgb(theme.selection)))
                            .aria_toggled(Toggled::True)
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
                    .when(shape, |d| {
                        let tip_words = format!("{label} · {shortcut}");
                        d.debug_selector(move || cmd.id().into())
                            .aria_keyshortcuts(shortcut.replace("Ctrl+", "Control+"))
                            .when(reason.is_none(), |d| d.tooltip(tip(theme, &tip_words)))
                            .child(div().h(px(26.)).flex().items_center().child(direction_picture(cmd==Cmd::Vertical,if active{theme.ink}else{theme.muted},10.)))
                            .child(div().whitespace_nowrap().child(label.clone()))
                    })
                    .when(segment,|d|{
                        let words = match cmd {
                            Cmd::ThreadsOfStep=>Msg::Source("Selected","Đã chọn"),
                            Cmd::AllThreads=>Msg::Source("All","Tất cả"),
                            _=>Msg::Source("None","Tắt"),
                        };
                        d.px_1().justify_center().when(active, |d|d.bg(rgb(theme.selection))).child(self.locale.label(words))
                    })
                    .when(zoom && !shape && !segment, |row| {
                        row.child(div().flex_1().min_w_0().line_clamp(2).child(label.clone()))
                            .when(active, |row| row.child(Icon::Check.glyph(theme.ink)))
                    })
                    .when(!shape && !zoom, |d| {
                        let ink = if reason.is_none() { theme.ink } else { theme.muted };
                        let words = div().flex_1().min_w_0();
                        d.child(
                            div()
                                .flex_none()
                                .w(px(16.))
                                .when_some(about, |d, (icon, _)| d.child(icon.glyph(ink)))
                                .when(active, |d| d.child(Icon::Check.glyph(theme.accent))),
                        )
                        .child(match about {
                            None => words.line_clamp(2).child(label),
                            // Why it cannot be chosen says more than what it does.
                            Some((_, about)) => words.child(div().truncate().child(label)).child(
                                div()
                                    .text_size(px(shell.caption))
                                    .text_color(rgb(theme.muted))
                                    .child(reason.unwrap_or(about)),
                            ),
                        })
                    })
                    .when(!shape && !segment && !shortcut.is_empty(), |d| {
                        d.when(reason.is_none(), |d| {
                            d.aria_keyshortcuts(shortcut.replace("Ctrl+", "Control+"))
                        })
                        .child(
                            div()
                                .flex_none()
                                .text_color(rgb(theme.muted))
                                .text_size(px(shell.caption))
                                .when(zoom, |keys| {
                                    keys.font_weight(FontWeight::NORMAL)
                                        .line_height(px(shell.caption + metrics::SPACE_8))
                                        .px(px(6.))
                                        .rounded(px(metrics::CHIP_RADIUS))
                                        .bg(rgb(theme.panel))
                                })
                                .child(shortcut),
                        )
                    });
                div()
                    .flex()
                    .flex_none()
                    .flex_col()
                    .when(starts_group, |row| {
                        row.child(div().h(px(1.)).mx_2().my_1().bg(rgb(theme.border)))
                    })
                    .when(shape || segment, |place| place.flex_1().min_w_0())
                    .child(item)
                }).collect();
                if at_shapes && entries.len() >= 2 {
                    let lines = entries.split_off(entries.len() - segments);
                    let rest = entries.split_off(2);
                    list.child(div().flex().flex_none().gap_1().children(entries))
                        .children(overview.map(|button| button.w_full().justify_start().px_2().gap_2()
                            .child(self.locale.label(Msg::Source("Flowchart overview", "Tổng quan lưu đồ")))))
                        .children(rest)
                        .when(segments>0,|d|d.child(div().flex().flex_none().items_center().gap_1().pl_2()
                            .child(self.locale.label(Msg::Source("Lines","Đường nối"))).children(lines)))
                } else {
                    list.children(entries)
                }
            })
            .when(
                self.document.editable().is_none(),
                |d| {
                    d.child(
                        div()
                            .p_2()
                            .text_size(px(shell.caption))
                            .child(self.locale.label(Msg::WorkflowReadOnly)),
                    )
                },
            );
        let below = match menu {
            Menu::Node => self.node_menu.as_ref().map(|(_, anchor)| *anchor),
            Menu::Step => self.properties_menu_bounds.get(),
            Menu::Place => self.place_menu.as_ref().map(|menu| menu.at),
            _ => None,
        };
        let surface = if let Some(anchor) = below {
            div()
                .absolute()
                .inset_0()
                .child(placement::node_menu(anchor).child(content))
                .into_any_element()
        } else {
            // Keep each trigger's existing side, then clamp the popover to the
            // actual viewport instead of covering/clipping its last choices.
            let (position, corner) = if matches!(menu, Menu::Layout | Menu::Zoom) {
                (
                    div().bottom(px(height + 6.)).left_0(),
                    gpui::Anchor::BottomLeft,
                )
            } else if menu == Menu::Run {
                (div().top(px(height + 3.)).right_0(), gpui::Anchor::TopRight)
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

    /// Quiet controls over the top right corner of the Canvas: where the
    /// selected step is, and a way along a long flow.
    pub(super) fn canvas_tools(
        &self,
        draft: &Draft,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let width = shell.layout.canvas.w;
        // The panel says where a run waits.
        let held = self.navigation.held.get().is_some();
        let authored_scope = if width >= 900 && !held {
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
        let continuation = self.compact_flow_continuation(shell, theme, cx);
        if continuation.is_none() && authored_scope.is_none() {
            return None;
        }
        Some(
            div()
                .id("designer-canvas-header")
                .debug_selector(|| "designer-canvas-header".into())
                .absolute()
                .top_2()
                .right_2()
                .when(
                    adaptive::panel_is_closed(&shell.layout, Side::Right),
                    // Beside the three tabs and the button of the closed panel.
                    |tools| {
                        let buttons = 4. * (adaptive::TOGGLE + metrics::SPACE_4);
                        tools.right(px(buttons + 2. * adaptive::TOGGLE_INSET))
                    },
                )
                .max_w(px((width as f32 * 0.6).max(0.)))
                .flex()
                .items_center()
                .gap_1()
                .text_size(px(shell.font))
                .line_height(px(shell.line))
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
                            .px_2()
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
                .children(continuation),
        )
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
            let shell = s.measure_shell(w, 1.);
            assert_ne!(shell.layout.toolbar, "full");
            assert!(shell.menu_width < shell.layout.canvas.w as f32);
            w.focus(&s.layout_trigger.clone(), c);
        });
        cx.simulate_keystrokes("down home down down down down down down enter");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.layout_trigger.is_focused(w));
            let d = s.document.editable().unwrap();
            assert_eq!(d.editor().orientation(), Orientation::Horizontal);
            assert!(d.is_dirty() && !d.editor().can_undo());
            assert_eq!(d.document().revision(), 0);
        });
        super::camera::choose_zoom(cx, "view.fit");
        assert!(studio.read_with(cx, |s, _| matches!(s.camera, Camera::Fit)));
        cx.update(|w, c| w.focus(&studio.read(c).layout_trigger.clone(), c));
        cx.simulate_keystrokes("down home down enter");
        assert!(!studio.read_with(cx, |s, _| s.document.editable().unwrap().is_dirty()));
        cx.update(|w, c| w.focus(&studio.read(c).file_trigger.clone(), c));
        cx.simulate_keystrokes("enter home down down down down down down down down enter");
        assert!(studio.read_with(cx, |s, _| s.workbench.focus));
        cx.simulate_keystrokes("escape ctrl-k i n s p e c t o r enter");
        cx.run_until_parked();
        let design = cx.debug_bounds("designer-scroll").unwrap();
        assert!(cx.debug_bounds("properties-head").is_some());
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.workbench.drawer.is_none());
            assert!(
                s.panel_focus[Panel::Properties as usize].contains_focused(w, c)
                    || s.step_form_has_keys(w, c)
            );
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(cx.debug_bounds("properties-head").is_none());
        // In a window this small Properties lie over the workflow.
        assert_eq!(cx.debug_bounds("designer-scroll"), Some(design));
        cx.simulate_keystrokes("ctrl-k a c t i o n s enter");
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
                    node["aria"]["role"] == "Label" && node["aria"]["label"] == full_label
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
                assert_eq!(
                    s.measure_shell(w, 1.).detail == shell_bar::Detail::Tiny,
                    compact
                );
                assert!(s.file_trigger.is_focused(w));
                let draft = s.document.editable().unwrap();
                assert_eq!(s.document.title(), title);
                assert_eq!(draft.workflow_bytes(), bytes);
                assert!(draft.is_dirty());
                assert_eq!(draft.editor().undo_depth(), 0);
            });
            let tab = cx.debug_bounds("active-document").unwrap();
            let title = cx.debug_bounds("active-document-title").unwrap();
            assert!(tab.left() >= px(0.) && tab.right() <= px(width));
            assert!(tab.size.width <= px(280.));
            let dirty = cx.debug_bounds("active-document-dirty");
            // At every width the dot follows the name.
            let dirty = dirty.unwrap();
            assert_eq!(dirty.size, size(px(6.), px(6.)));
            assert!(title.right() <= dirty.left() && dirty.right() <= tab.right());
            assert_eq!(
                title.left() - tab.left(),
                px(8.),
                "the name starts at the same inset at every width"
            );
            if compact {
                compact_geometry = Some((tab, title, dirty));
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
            let toolbar = test.debug_bounds("studio-document-titlebar").unwrap();
            let groups = [
                "designer-toolbar-document",
                "designer-canvas-view-tabs",
                "designer-toolbar-tools",
            ]
            .map(|id| test.debug_bounds(id).expect("one bar, three groups"));
            assert!(groups.iter().all(|g| toolbar.contains(&g.center())));
            assert!(groups.windows(2).all(|g| g[0].right() < g[1].left()));
            // With room to spare the views sit in the middle of the window.
            assert!((groups[1].center().x - toolbar.center().x).abs() <= px(2.));
            for (cmd, index) in [(Cmd::Save, 0), (Cmd::Undo, 0), (Cmd::Test, 2)] {
                assert!(groups[index].contains(&test.debug_bounds(cmd.id()).unwrap().center()));
            }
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
                assert!(s.in_memory.is_some() || s.last_report().is_some());
                assert!(s.test_panel.is_none());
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
                "designer-toolbar",
                "designer-toolbar-draft-review",
                Cmd::Insert.id(),
                Cmd::Focus.id(),
                Cmd::Actions.id(),
                Cmd::Inspector.id(),
            ] {
                assert!(
                    test.debug_bounds(removed).is_none(),
                    "R4 duplicate control: {removed}"
                );
            }
            test.simulate_resize(size(px(352.), px(320.)));
            test.run_until_parked();
            for gone in [Cmd::Save.id(), Cmd::Undo.id()] {
                assert!(test.debug_bounds(gone).is_none(), "{gone}");
            }
            assert!(test.debug_bounds(Cmd::Actions.id()).is_none());
            // The buttons of the panels stand on the work area at every size.
            assert!(test.debug_bounds("toggle-actions").is_some());
            let titlebar = test.debug_bounds("studio-document-titlebar").unwrap();
            for kept in [
                Cmd::Test.id(),
                "file-trigger",
                "search-commands",
                "runtime-v1-run",
            ] {
                let kept = test.debug_bounds(kept).expect(kept);
                assert!(titlebar.contains(&kept.center()) && kept.right() <= titlebar.right());
            }
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_opens_from_commands_and_restores_focus_without_checking(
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
            assert!(cx.debug_bounds("designer-toolbar-draft-review").is_none());
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input(Cmd::Debugger.id());
            cx.simulate_keystrokes("enter");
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
            cx.simulate_resize(size(px(352.), px(320.)));
            cx.run_until_parked();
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
            test.simulate_keystrokes("a l o g enter x enter");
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
            let views = test.debug_bounds("designer-canvas-view-tabs").unwrap();
            assert!((px(112.)..=px(280.)).contains(&tab.size.width));
            assert!(views.left() - tab.right() > px(100.));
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
            assert!(test.debug_bounds(Cmd::Save.id()).is_none());
            assert!(test.debug_bounds(Cmd::Undo.id()).is_none());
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
                let (mode, detail) = test.update(|w, c| {
                    let shell = studio.read(c).measure_shell(w, 1.);
                    (shell.layout.toolbar, shell.detail)
                });
                modes.insert(mode);
                let toolbar = test.debug_bounds("studio-document-titlebar").unwrap();
                let save = test.debug_bounds(Cmd::Save.id());
                assert_eq!(save.is_some(), width >= 430, "{locale:?} {width} {mode}");
                let title = test.debug_bounds("active-document-title").unwrap();
                assert!(title.size.width >= px(44.), "{locale:?} {width}: {title:?}");
                let row: Vec<_> = [
                    "file-trigger",
                    Cmd::Save.id(),
                    Cmd::Undo.id(),
                    Cmd::RedoIfEdit.id(),
                    "designer-canvas-view-tabs",
                    "search-commands",
                    Cmd::Test.id(),
                    "runtime-v1-run",
                ]
                .into_iter()
                .filter_map(|id| test.debug_bounds(id))
                .collect();
                // Undo with Redo go before Data; the state of the file later.
                let shown = match detail {
                    shell_bar::Detail::Tiny if width < 430 => 5,
                    shell_bar::Detail::Tiny => 6,
                    shell_bar::Detail::Slim => 6,
                    _ => 8,
                };
                assert_eq!(row.len(), shown, "{locale:?} {width} {detail:?}");
                assert!(
                    row.windows(2).all(|pair| pair[0].right() <= pair[1].left())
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
            test.simulate_keystrokes("a l o g enter x enter");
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

    /// The Flowchart goes up to the edge of its panel. The Steps start below
    /// the buttons that open a closed panel.
    fn first_row_top(s: &Studio, w: &Window) -> Pixels {
        let layout = s.measure_shell(w, 1.).layout;
        let steps = s.document.editable().unwrap().view == View::Steps;
        let head = match steps && adaptive::has_closed_panel(&layout) {
            true => adaptive::PANEL_HEAD,
            false => 0.,
        };
        px(layout.canvas.y as f32 + head)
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
                ("designer-canvas-flowchart", "tab enter", View::Steps),
                ("designer-canvas-steps", "shift-tab space", View::Flowchart),
            ] {
                let bounds = test.debug_bounds(anchor).expect("mounted keyboard anchor");
                test.simulate_click(bounds.center(), gpui::Modifiers::default());
                settle(test);
                test.simulate_keystrokes(keyboard);
                settle(test);
                test.update(|w, app| {
                    let s = studio.read(app);
                    assert!(
                        s.document.editable().unwrap().view == expected,
                        "CANVAS_VIEW_TAB_KEY_NOT_ACTIVATED: {keyboard}"
                    );
                    assert_eq!(s.scroll.bounds().top(), first_row_top(s, w));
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
                    let label = locale.label(Msg::Source("Workflow view", "Chế độ xem quy trình"));
                    let list = nodes
                        .values()
                        .find(|node| {
                            node["aria"]["role"] == "TabList" && node["aria"]["label"] == label
                        })
                        .expect("R3 active canvas has one named native tab list");
                    let children = list["children"].as_array().unwrap();
                    // Data and Results have their own tabs below.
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
            test.simulate_keystrokes("ctrl-alt-f");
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
                let bar = test.debug_bounds("studio-document-titlebar").unwrap();
                assert!(caption.top() >= bar.bottom());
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
    fn view_tabs_switch_views_and_the_canvas_starts_below_the_one_bar(cx: &mut TestAppContext) {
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
            let header = test.debug_bounds("studio-document-titlebar").unwrap();
            assert_eq!(header.size.height, px(metrics::BAR));
            test.update(|w, c| {
                let large = studio.read(c).measure_shell(w, 2.25);
                assert!(large.layout.chrome.tabs as f32 > f32::from(header.size.height));
                assert!(large.control() >= large.line + 4.);
                let usual = studio.read(c).measure_shell(w, 1.);
                assert!(large.percent > usual.percent * 2.);
                let (_, viewport_height) = large.graph_viewport();
                assert_eq!(
                    viewport_height,
                    (large.layout.canvas.h as f32 - large.canvas_bar()).max(0.)
                );
            });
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
                    assert_eq!(s.scroll.bounds().top(), first_row_top(s, w));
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
                assert_eq!(s.measure_shell(w, 1.).layout.toolbar, mode);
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
            let toolbar = cx.debug_bounds("studio-document-titlebar").unwrap();
            // Each panel has its button below the bar, at its own edge.
            let [left, right] = ["toggle-actions", "toggle-properties"].map(|id| {
                let button = cx.debug_bounds(id).expect("a button for each panel");
                assert!(button.top() >= toolbar.bottom());
                assert!(button.size.width >= px(24.) && button.size.height >= px(24.));
                button
            });
            assert!(left.right() < px(width / 2.) && right.left() > px(width / 2.));
            let controls = [
                "file-trigger",
                "designer-canvas-flowchart",
                "designer-canvas-steps",
                Cmd::Test.id(),
                "runtime-v1-run",
            ]
            .map(|id| {
                cx.debug_bounds(id)
                    .expect("retained control on the one bar")
            });
            assert!(cx.debug_bounds(Cmd::Flowchart.id()).is_none());
            assert!(cx.debug_bounds(Cmd::Steps.id()).is_none());
            assert!(toolbar.left() >= px(0.) && toolbar.right() <= px(width));
            assert!(controls.iter().all(|control| {
                control.size.width >= px(28.)
                    && control.size.height >= px(28.)
                    && toolbar.contains(&control.origin)
                    && control.bottom() <= toolbar.bottom()
            }));
            assert!(
                controls
                    .windows(2)
                    .all(|pair| pair[0].right() < pair[1].left())
            );
            assert!(
                toolbar.right() - controls[3].right() >= px(10.),
                "the Test target must keep its trailing safety inset"
            );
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
                s.load_fixture(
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

    /// The menu of the chosen step, with the keyboard alone.
    fn choose_in_step_menu(studio: &Entity<Studio>, cx: &mut gpui::VisualTestContext, cmd: Cmd) {
        cx.simulate_keystrokes("shift-f10 home");
        let entries = studio.read_with(cx, |s, _| s.node_menu_entries());
        for _ in 0..entries.iter().position(|one| *one == cmd).unwrap() {
            cx.simulate_keystrokes("down");
        }
        cx.simulate_keystrokes("enter");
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
        cx.simulate_keystrokes("alt-3");
        choose_in_step_menu(&studio, cx, Cmd::Later);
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
