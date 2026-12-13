use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui::{
    AnyElement, App, Bounds, Context, Div, ElementId, Entity, FocusHandle, Focusable, FontWeight,
    KeyBinding, KeyDownEvent, MouseButton, PathBuilder, PathPromptOptions, Pixels, Point,
    PromptButton, PromptLevel, Role, ScrollHandle, SharedString, Stateful, Toggled, Window,
    WindowAppearance, actions, anchored, canvas, deferred, div, fill, point, prelude::*, px, rgb,
    size,
};
use lensweft_editor::workflow::WorkflowError;
use lensweft_editor::{Action, Branch, Node, Orientation};

use crate::{
    catalog::{Entry, Filter, LOG, Locale, MESSAGE_LABEL, MESSAGE_VI},
    graph::{Graph, Kind},
    input::TextInput,
    model::{
        Document, Draft, MessageTarget, Sequence, Target, View, node_detail, read_only_message,
    },
    style::{Icon, PRIMARY, PRIMARY_HOVER, PRIMARY_TEXT, Theme, metrics},
    ui::{self, ActionSearch},
};

#[cfg(test)]
#[path = "studio_file_test.rs"]
mod file_test;

#[cfg(all(test, target_os = "linux"))]
#[path = "studio_keyboard_test.rs"]
mod keyboard_test;

#[path = "adaptive.rs"]
mod adaptive;
use crate::workbench::{Mode, Side, State};
use adaptive::Shell;

#[path = "library.rs"]
mod library;
#[path = "palette.rs"]
mod palette;
#[path = "rail.rs"]
mod rail;
#[path = "settings.rs"]
mod settings;

actions!(
    studio,
    [
        Tab,
        BackTab,
        FocusWorkflow,
        OpenSettings,
        ChooseSetting,
        SearchCommands,
        NextCommand,
        PreviousCommand,
        RunCommand,
        OpenView,
        LightTheme,
        DarkTheme,
        ToggleActions,
        ToggleProperties,
        ToggleFocus,
        AddLibraryLog,
        InsertAfter,
        EditMessage,
        ApplyMessage,
        ChooseLog,
        NextGroup,
        SwitchLanguage,
        Submit,
        Dismiss,
        Undo,
        Open,
        Save,
        SaveAs,
        Vertical,
        Horizontal,
        Steps
    ]
);

pub fn bind_keys(cx: &mut App) {
    let context = Some("Studio");
    let workspace = Some("Studio && !CommandPalette && !LibraryQuery");
    cx.bind_keys([
        KeyBinding::new("enter", ToggleProperties, Some("PropertiesTrigger")),
        KeyBinding::new("space", ToggleProperties, Some("PropertiesTrigger")),
        KeyBinding::new("enter", ToggleFocus, Some("FocusTrigger")),
        KeyBinding::new("space", ToggleFocus, Some("FocusTrigger")),
        KeyBinding::new("enter", ToggleActions, Some("LibraryTrigger")),
        KeyBinding::new("space", ToggleActions, Some("LibraryTrigger")),
        KeyBinding::new("enter", AddLibraryLog, Some("LibraryQuery > Input")),
        KeyBinding::new("enter", AddLibraryLog, Some("LibraryLog")),
        KeyBinding::new("space", AddLibraryLog, Some("LibraryLog")),
        KeyBinding::new("ctrl-k", SearchCommands, context),
        KeyBinding::new("enter", SearchCommands, Some("SearchTrigger")),
        KeyBinding::new("space", SearchCommands, Some("SearchTrigger")),
        KeyBinding::new("down", NextCommand, Some("CommandPalette")),
        KeyBinding::new("up", PreviousCommand, Some("CommandPalette")),
        KeyBinding::new("enter", RunCommand, Some("CommandPalette")),
        KeyBinding::new("tab", Tab, context),
        KeyBinding::new("shift-tab", BackTab, context),
        KeyBinding::new(
            "a",
            InsertAfter,
            Some("Studio && !CommandPalette && !ActionPicker && !CanvasLayoutMenu && !ViewMenu && !MessageEditor && !LibraryQuery"),
        ),
        KeyBinding::new("enter", OpenSettings, Some("SettingsTrigger")),
        KeyBinding::new("space", OpenSettings, Some("SettingsTrigger")),
        KeyBinding::new("enter", ChooseSetting, Some("Appearance")),
        KeyBinding::new("space", ChooseSetting, Some("Appearance")),
        KeyBinding::new("tab", Tab, Some("Appearance")),
        KeyBinding::new("shift-tab", BackTab, Some("Appearance")),
        KeyBinding::new("escape", Dismiss, Some("Appearance")),
        KeyBinding::new("enter", FocusWorkflow, Some("WorkflowRail")),
        KeyBinding::new("space", FocusWorkflow, Some("WorkflowRail")),
        KeyBinding::new("enter", OpenView, Some("ViewTrigger")),
        KeyBinding::new("space", OpenView, Some("ViewTrigger")),
        KeyBinding::new("down", OpenView, Some("ViewTrigger")),
        KeyBinding::new("enter", LightTheme, Some("LightThemeItem")),
        KeyBinding::new("space", LightTheme, Some("LightThemeItem")),
        KeyBinding::new("enter", DarkTheme, Some("DarkThemeItem")),
        KeyBinding::new("space", DarkTheme, Some("DarkThemeItem")),
        KeyBinding::new("enter", EditMessage, Some("MessageValue")),
        KeyBinding::new("space", EditMessage, Some("MessageValue")),
        KeyBinding::new("enter", ApplyMessage, Some("MessageEditor > PickerInput")),
        KeyBinding::new("enter", ApplyMessage, Some("MessageApply")),
        KeyBinding::new("space", ApplyMessage, Some("MessageApply")),
        KeyBinding::new("escape", Dismiss, context),
        KeyBinding::new("enter", ChooseLog, Some("PickerResult")),
        KeyBinding::new("space", ChooseLog, Some("PickerResult")),
        KeyBinding::new("enter", Submit, Some("PickerCommit")),
        KeyBinding::new("space", Submit, Some("PickerCommit")),
        KeyBinding::new("enter", Dismiss, Some("PickerCancel")),
        KeyBinding::new("space", Dismiss, Some("PickerCancel")),
        KeyBinding::new("enter", NextGroup, Some("PickerGroup")),
        KeyBinding::new("space", NextGroup, Some("PickerGroup")),
        KeyBinding::new("enter", SwitchLanguage, Some("PickerLanguage")),
        KeyBinding::new("space", SwitchLanguage, Some("PickerLanguage")),
        KeyBinding::new("enter", ChooseLog, Some("ActionSearch > Input")),
        KeyBinding::new("enter", Submit, Some("LogConfiguration > PickerInput")),
        KeyBinding::new("ctrl-z", Undo, workspace),
        KeyBinding::new("ctrl-o", Open, workspace),
        KeyBinding::new("ctrl-s", Save, workspace),
        KeyBinding::new("ctrl-shift-s", SaveAs, workspace),
        KeyBinding::new("alt-1", Vertical, workspace),
        KeyBinding::new("alt-2", Horizontal, workspace),
        KeyBinding::new("alt-3", Steps, workspace),
    ]);
}

pub struct Studio {
    document: Document,
    file_busy: bool,
    focus: FocusHandle,
    search_trigger: FocusHandle,
    palette: Option<palette::Palette>,
    workflow_focus: FocusHandle,
    settings_trigger: FocusHandle,
    settings: Option<settings::Settings>,
    comfortable: bool,
    locale: Locale,
    layout_trigger: FocusHandle,
    menu_items: [FocusHandle; 2],
    view_trigger: FocusHandle,
    menu: Option<Menu>,
    steps_focus: FocusHandle,
    picker: Option<Picker>,
    message_focus: FocusHandle,
    property: Option<MessageEdit>,
    scroll: ScrollHandle,
    canvas_controls: RefCell<HashMap<String, CanvasControl>>,
    dark: bool,
    library_search: ActionSearch,
    library_scroll: ScrollHandle,
    library_trigger: FocusHandle,
    workbench: State,
    last_width: i32,
    drag_start: Pixels,
    properties_trigger: FocusHandle,
    before_focus: Option<(FocusHandle, Option<Panel>)>,
    panel_focus: [FocusHandle; 2],
    outline: bool,
    status: SharedString,
    error: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Layout,
    View,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    Actions,
    Properties,
}

struct MessageEdit {
    cancel: FocusHandle,
    apply: FocusHandle,
    target: MessageTarget,
    input: Entity<TextInput>,
    error: Option<&'static str>,
}

enum Phase {
    Search(ActionSearch),
    Configure(&'static Entry, Entity<TextInput>),
}

impl Phase {
    fn configure(
        entry: &'static Entry,
        theme: Theme,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        Phase::Configure(
            entry,
            cx.new(|cx| {
                TextInput::new(
                    theme,
                    locale.label(["Enter a message", "Nhập thông báo"]),
                    locale.label(["Message, required", "Thông báo, bắt buộc"]),
                    cx,
                )
            }),
        )
    }
}

struct Picker {
    target: Target,
    anchor: Point<Pixels>,
    restore_focus: Option<FocusHandle>,
    phase: Phase,
    filter: Filter,
    language: FocusHandle,
    group: FocusHandle,
    cancel: FocusHandle,
    submit: FocusHandle,
    error: Option<&'static str>,
}

impl Focusable for Phase {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self {
            Self::Search(search) => search.focus_handle(cx),
            Self::Configure(_, input) => input.focus_handle(cx),
        }
    }
}

impl Picker {
    fn searching(&self) -> bool {
        matches!(self.phase, Phase::Search(_))
    }

    fn value<'a>(&self, cx: &'a App) -> &'a str {
        match &self.phase {
            Phase::Search(search) => search.value(cx),
            Phase::Configure(_, input) => input.read(cx).value(),
        }
    }

    fn is_composing(&self, cx: &App) -> bool {
        match &self.phase {
            Phase::Search(search) => search.is_composing(cx),
            Phase::Configure(_, input) => input.read(cx).is_composing(),
        }
    }

    fn field(&self) -> AnyElement {
        match &self.phase {
            Phase::Search(search) => search
                .field(self.filter.locale, "lensweft.action-picker.search")
                .into_any_element(),
            Phase::Configure(_, input) => input.clone().into_any_element(),
        }
    }

    fn available(&self, cx: &App) -> Option<&'static Entry> {
        if !self.searching() {
            return None;
        }
        self.filter
            .results(self.value(cx))
            .into_iter()
            .find(|entry| entry.can_insert())
    }
}

#[derive(Clone)]
struct CanvasControl {
    focus: FocusHandle,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    drawn: bool,
}

struct DragLog {
    revision: u64,
}

struct DragPreview(Theme, Locale);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = self.0;
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .h(px(36.))
            .rounded(px(metrics::CONTROL_RADIUS))
            .border_1()
            .border_color(rgb(theme.accent))
            .bg(rgb(theme.selection))
            .text_color(rgb(theme.ink))
            .text_size(px(metrics::BODY))
            .child(Icon::Log.glyph(theme.accent))
            .child(self.1.label(LOG.title))
    }
}

impl Studio {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        ui::apply_theme(dark, cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.observe_window_bounds(window, Self::viewport_changed)
            .detach();
        cx.on_text_scale_factor_change(|cx| cx.refresh_windows())
            .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.cancel_resize();
                cx.stop_active_drag(window);
                this.close_menu(window, cx);
            }
        })
        .detach();
        let studio = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            studio
                .update(cx, |this, cx| this.should_close(window, cx))
                .unwrap_or(true)
        });
        Self {
            document: Document::Editable(Box::new(Draft::sample())),
            file_busy: false,
            focus,
            search_trigger: cx.focus_handle().tab_stop(true),
            palette: None,
            settings_trigger: cx.focus_handle().tab_stop(true),
            settings: None,
            comfortable: false,
            workflow_focus: cx.focus_handle().tab_stop(true),
            locale: Locale::En,
            layout_trigger: cx.focus_handle().tab_stop(true),
            menu_items: [cx.focus_handle(), cx.focus_handle()],
            view_trigger: cx.focus_handle().tab_stop(true),
            menu: None,
            steps_focus: cx.focus_handle().tab_stop(true),
            picker: None,
            message_focus: cx.focus_handle().tab_stop(true),
            property: None,
            scroll: ScrollHandle::new(),
            canvas_controls: RefCell::default(),
            dark,
            library_search: ActionSearch::new(cx),
            library_scroll: ScrollHandle::new(),
            library_trigger: cx.focus_handle().tab_stop(true),
            workbench: State::default(),
            last_width: adaptive::viewport(window).0,
            drag_start: px(0.),
            properties_trigger: cx.focus_handle().tab_stop(true),
            before_focus: None,
            panel_focus: [cx.focus_handle(), cx.focus_handle()],
            outline: false,
            status: "Select a + to add an action".into(),
            error: false,
        }
    }

    fn theme(&self) -> Theme {
        if self.dark { Theme::DARK } else { Theme::LIGHT }
    }

    fn set_status(&mut self, status: impl Into<SharedString>, error: bool) {
        self.status = status.into();
        self.error = error;
    }

    fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.file_busy {
            return false;
        }
        let pending_input = self.picker.as_ref().is_some_and(|picker| {
            !picker.searching() && (picker.is_composing(cx) || !picker.value(cx).is_empty())
        });
        if self.property.is_none()
            && !pending_input
            && !self.document.editable().is_some_and(Draft::is_dirty)
        {
            return true;
        }
        self.confirm_discard(
            "Close Studio and discard unsaved changes?",
            window,
            cx,
            |_, window, _| {
                window.remove_window();
            },
        );
        false
    }

    fn confirm_discard(
        &mut self,
        message: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        discard: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.cancel_resize();
        self.file_busy = true;
        cx.notify();
        let answer = window.prompt(
            PromptLevel::Warning,
            message,
            Some("Choose Cancel to keep editing. You can then save your changes."),
            &[PromptButton::cancel("Cancel"), PromptButton::new("Discard")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let confirmed = matches!(answer.await, Ok(1));
            this.update_in(cx, |this, window, cx| {
                this.file_busy = false;
                if confirmed {
                    discard(this, window, cx);
                } else {
                    this.set_status("Kept unsaved changes", false);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn open_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_busy || self.picker.is_some() || self.property.is_some() {
            return;
        }
        self.close_menu(window, cx);
        self.cancel_resize();
        self.file_busy = true;
        cx.stop_active_drag(window);
        cx.notify();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open workflow".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let path = selection
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result.map_err(|error| error.to_string()))
                .map(|paths| paths.and_then(|mut paths| paths.pop()));
            this.update_in(cx, |this, window, cx| {
                this.file_busy = false;
                match path {
                    Ok(Some(path)) if this.document.editable().is_some_and(Draft::is_dirty) => {
                        this.confirm_discard(
                            "Open another workflow and discard unsaved changes?",
                            window,
                            cx,
                            move |this, window, cx| this.load_file(path, window, cx),
                        );
                    }
                    Ok(Some(path)) => this.load_file(path, window, cx),
                    Ok(None) => this.set_status("Open cancelled", false),
                    Err(error) => this.set_status(format!("Open dialog failed · {error}"), true),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn load_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        match Document::open(path) {
            Ok(document) => {
                let title = document.title();
                let status = match document {
                    Document::Editable(_) => format!("Opened {title}"),
                    Document::ReadOnly { .. } => format!("Opened {title} in read-only mode"),
                };
                self.document = document;
                self.before_focus = None;
                self.workbench.drawer = None;
                self.canvas_controls.get_mut().clear();
                self.scroll.set_offset(Point::default());
                window.focus(&self.focus, cx);
                self.set_status(status, false);
            }
            Err(error) => self.set_status(format!("Open failed · {error}"), true),
        }
    }

    fn save_file(&mut self, save_as: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_busy || self.picker.is_some() || self.property.is_some() {
            return;
        }
        self.close_menu(window, cx);
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        if !save_as && draft.path().is_some() {
            let result = draft.save();
            self.report_save(result);
            cx.notify();
            return;
        }

        let directory = draft.path().and_then(Path::parent).unwrap_or(Path::new(""));
        let suggested_name = if draft.path().is_some() {
            "workflow-copy.lwflow"
        } else {
            "intake-review.lwflow"
        };
        let selection = cx.prompt_for_new_path(directory, Some(suggested_name));
        self.cancel_resize();
        self.file_busy = true;
        cx.stop_active_drag(window);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let path = selection
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result.map_err(|error| error.to_string()));
            this.update_in(cx, |this, _, cx| {
                this.file_busy = false;
                match path {
                    Ok(Some(path)) => {
                        if let Some(draft) = this.document.editable_mut() {
                            let result = draft.save_as(&path);
                            this.report_save(result);
                        }
                    }
                    Ok(None) => this.set_status("Save As cancelled", false),
                    Err(error) => this.set_status(format!("Save As dialog failed · {error}"), true),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn report_save(&mut self, result: Result<(), WorkflowError>) {
        match result {
            Ok(()) => self.set_status(format!("Saved {}", self.document.title()), false),
            Err(WorkflowError::VisibleDurabilityUncertain(_)) => {
                self.set_status(
                    "File is visible · Durability unconfirmed · Retry with Save",
                    true,
                );
            }
            Err(WorkflowError::ExternalChange) => {
                self.set_status(
                    "File changed on disk · Use Save As to keep your edits",
                    true,
                );
            }
            Err(WorkflowError::DestinationExists) => {
                self.set_status(
                    "That file already exists · Choose a new name with Save As",
                    true,
                );
            }
            Err(error) => self.set_status(format!("Save failed · {error}"), true),
        }
    }

    fn open_picker(
        &mut self,
        target: Target,
        position: Point<Pixels>,
        restore_focus: Option<FocusHandle>,
        search: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_busy
            || self.picker.is_some()
            || self.property.is_some()
            || self.document.editable().is_none()
            || self.settings.is_some()
            || self.palette.is_some()
            || self.library_search.is_composing(cx)
        {
            return;
        }
        self.close_menu(window, cx);
        self.cancel_resize();
        cx.stop_active_drag(window);
        let theme = self.theme();
        let phase = if search {
            Phase::Search(ActionSearch::new(cx))
        } else {
            Phase::configure(&LOG, theme, self.locale, cx)
        };
        window.focus(&phase.focus_handle(cx), cx);
        self.picker = Some(Picker {
            target,
            anchor: position + point(px(10.), px(8.)),
            restore_focus,
            phase,
            filter: Filter {
                locale: self.locale,
                ..Filter::default()
            },
            language: cx.focus_handle().tab_stop(true),
            group: cx.focus_handle().tab_stop(true),
            cancel: cx.focus_handle().tab_stop(true),
            submit: cx.focus_handle().tab_stop(true),
            error: None,
        });
        cx.notify();
    }

    fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = self.picker.take() {
            window.focus(
                picker
                    .restore_focus
                    .as_ref()
                    .filter(|f| f.is_rendered(window))
                    .unwrap_or(&self.focus),
                cx,
            );
            cx.notify();
        }
    }

    fn insert_after(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.document.editable() else {
            return;
        };
        self.insert_at(
            draft.target_after_selection(),
            window.focused(cx),
            window,
            cx,
        );
    }

    fn insert_at(
        &mut self,
        target: Target,
        focused: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = self.insertion_position(&target);
        self.open_picker(target, position, focused, true, window, cx);
    }

    fn insertion_position(&self, target: &Target) -> Point<Pixels> {
        self.canvas_controls
            .borrow()
            .get(&target.key())
            .map(|control| control.bounds.get().bottom_left())
            .filter(|position| self.scroll.bounds().contains(position))
            .unwrap_or_else(|| self.scroll.bounds().center())
    }

    fn drop_log(
        &mut self,
        drag: &DragLog,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_window_active() {
            return;
        }
        self.configure_log(target, drag.revision, window.mouse_position(), window, cx);
    }

    fn configure_log(
        &mut self,
        target: Target,
        revision: u64,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.document.editable() else {
            return;
        };
        match draft.drop_target(target, revision) {
            Ok(target) => self.open_picker(target, position, window.focused(cx), false, window, cx),
            Err(message) => {
                self.set_status(message, true);
                cx.notify();
            }
        }
    }

    fn choose_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let theme = self.theme();
        let Some(picker) = self
            .picker
            .as_mut()
            .filter(|picker| !picker.is_composing(cx))
        else {
            return;
        };
        let Some(entry) = picker.available(cx) else {
            return;
        };
        picker.phase = Phase::configure(entry, theme, picker.filter.locale, cx);
        window.focus(&picker.phase.focus_handle(cx), cx);
        cx.notify();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_busy {
            return;
        }
        let Some(picker) = &mut self.picker else {
            return;
        };
        let Phase::Configure(entry, input) = &picker.phase else {
            return;
        };
        let input = input.read(cx);
        if input.is_composing() {
            return;
        }
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        match draft.insert(&picker.target, entry, input.value()) {
            Ok(()) => {
                self.set_status("Added Log message · Ctrl+Z to undo", false);
                self.close_picker(window, cx);
            }
            Err(message) => {
                picker.error = Some(message);
                window.focus(&picker.phase.focus_handle(cx), cx);
                cx.notify();
            }
        }
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_busy || self.picker.is_some() || self.property.is_some() {
            return;
        }
        self.close_menu(window, cx);
        let Some(draft) = self
            .document
            .editable_mut()
            .filter(|draft| draft.editor().can_undo())
        else {
            return;
        };
        match draft.undo() {
            Ok(()) => {
                // Undo can remove the focused node or the last enabled Undo button.
                // Keep subsequent editor shortcuts on the Studio dispatch path.
                window.focus(&self.focus, cx);
                self.set_status("Undid the last edit", false);
            }
            Err(message) => self.set_status(message, true),
        }
        cx.notify();
    }

    fn set_view(
        &mut self,
        view: View,
        orientation: Orientation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_busy || self.picker.is_some() || self.property.is_some() {
            return;
        }
        if self.close_menu(window, cx) && view == View::Steps {
            window.focus(&self.steps_focus, cx);
        }
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        let orientation_changed =
            view == View::Flowchart && draft.editor().orientation() != orientation;
        if draft.view != view || orientation_changed {
            cx.stop_active_drag(window);
            self.scroll.set_offset(Point::default());
        }
        match view {
            View::Flowchart => draft.orient(orientation),
            View::Steps => draft.select_view(View::Steps),
        }
        if orientation_changed {
            self.set_status("Changed Flowchart orientation", false);
        }
        cx.notify();
    }

    fn focus_step(&mut self, backward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() || self.library_search.is_composing(cx) {
            return;
        }
        self.close_menu(window, cx);
        let cycle = |controls: &[&FocusHandle], window: &mut Window, cx: &mut Context<Self>| {
            let index = controls
                .iter()
                .position(|handle| handle.is_focused(window))
                .unwrap_or(0);
            let next = if backward {
                (index + controls.len() - 1) % controls.len()
            } else {
                (index + 1) % controls.len()
            };
            window.focus(controls[next], cx);
        };
        if let Some(settings) = &self.settings {
            cycle(&settings.controls.each_ref(), window, cx);
            return;
        }
        if let Some(edit) = &self.property {
            let input = edit.input.focus_handle(cx);
            cycle(&[&input, &edit.cancel, &edit.apply], window, cx);
            return;
        }
        if let Some(picker) = &self.picker {
            let input = picker.phase.focus_handle(cx);
            let search_order = [
                &input,
                &picker.group,
                &picker.language,
                &picker.submit,
                &picker.cancel,
            ];
            let unavailable_order = [&input, &picker.group, &picker.language, &picker.cancel];
            let config_order = [&input, &picker.cancel, &picker.submit];
            let controls = if picker.available(cx).is_some() {
                &search_order[..]
            } else if picker.searching() {
                &unavailable_order[..]
            } else {
                &config_order[..]
            };
            cycle(controls, window, cx);
            return;
        }
        if backward {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
        let controls = self.canvas_controls.borrow();
        let Some(target) = controls
            .values()
            .find(|control| control.focus.is_focused(window))
        else {
            return;
        };
        self.reveal(target.bounds.get(), window);
    }

    fn reveal(&self, target: Bounds<Pixels>, window: &mut Window) {
        let viewport = self.scroll.bounds();
        let padding = px(8.);
        let dx = (viewport.left() + padding - target.left()).max(px(0.))
            - (target.right() - viewport.right() + padding).max(px(0.));
        let dy = (viewport.top() + padding - target.top()).max(px(0.))
            - (target.bottom() - viewport.bottom() + padding).max(px(0.));
        if dx != px(0.) || dy != px(0.) {
            self.scroll.set_offset(self.scroll.offset() + point(dx, dy));
            window.refresh();
        }
    }

    fn canvas_control(
        &self,
        key: String,
        theme: Theme,
        cx: &Context<Self>,
    ) -> (Stateful<Div>, CanvasControl) {
        let mut controls = self.canvas_controls.borrow_mut();
        let control = controls
            .entry(key.clone())
            .or_insert_with(|| CanvasControl {
                focus: cx.focus_handle().tab_stop(true),
                bounds: Rc::default(),
                drawn: true,
            });
        control.drawn = true;
        let control = control.clone();
        let bounds = control.bounds.clone();
        let element = button(theme, key)
            .track_focus(&control.focus)
            .relative()
            .child(
                canvas(move |current, _, _| bounds.set(current), |_, (), _, _| {})
                    .absolute()
                    .inset_0(),
            );
        (element, control)
    }

    fn open_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_busy || self.picker.is_some() || self.property.is_some() || self.menu.is_some()
        {
            return;
        }
        cx.stop_active_drag(window);
        self.cancel_resize();
        self.menu = Some(Menu::View);
        window.focus(&self.menu_items[usize::from(self.dark)], cx);
        cx.notify();
    }

    fn apply_theme(&mut self, dark: bool, cx: &mut App) {
        self.dark = dark;
        ui::apply_theme(dark, cx);
    }

    fn set_theme(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu == Some(Menu::View) {
            self.apply_theme(dark, cx);
            self.close_menu(window, cx);
        }
    }

    fn document_label(&self) -> String {
        let title = self.document.title();
        match self.document.editable() {
            Some(draft) if draft.is_dirty() => format!("{title}, unsaved changes"),
            Some(_) => title,
            None => format!("{title}, read-only"),
        }
    }

    fn file_bar(&self, theme: Theme, shell: &Shell, cx: &Context<Self>) -> impl IntoElement {
        let can_save = self.property.is_none() && self.document.editable().is_some();
        let control = |id, label, shortcut, enabled, command: Box<dyn gpui::Action>| {
            if enabled {
                button(theme, id)
                    .h(px(metrics::BUTTON.max(shell.line + 4.)))
                    .aria_label(shortcut)
                    .px_2()
                    .child(label)
                    .on_click(move |_, window, cx| {
                        window.dispatch_action(command.boxed_clone(), cx)
                    })
                    .into_any_element()
            } else {
                div()
                    .flex_none()
                    .px_2()
                    .text_color(rgb(theme.muted))
                    .child(label)
                    .into_any_element()
            }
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
            .child(
                div()
                    .relative()
                    .flex_none()
                    .child(
                        button(theme, "view-trigger")
                            .h(px(metrics::BUTTON.max(shell.line + 4.)))
                            .key_context("ViewTrigger")
                            .track_focus(&self.view_trigger)
                            .aria_label("View")
                            .aria_expanded(self.menu == Some(Menu::View))
                            .px_2()
                            .when(!shell.compact_files, |d| d.child("View"))
                            .child(Icon::Down.glyph(theme.muted))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(OpenView), cx)
                            }),
                    )
                    .when(self.menu == Some(Menu::View), |bar| {
                        bar.child(self.choice_menu(Menu::View, usize::from(self.dark), theme, cx))
                    }),
            )
            .child(self.search_button(theme, shell))
            .child(control(
                "open-file",
                "Open",
                "Open workflow, Control O",
                self.property.is_none(),
                Box::new(Open),
            ))
            .child(control(
                "save-file",
                "Save",
                "Save workflow, Control S",
                can_save,
                Box::new(Save),
            ))
            .child(control(
                "save-as",
                "Save As",
                "Save workflow as, Control Shift S",
                can_save,
                Box::new(SaveAs),
            ))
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

    fn editor_body(&self, shell: &Shell, theme: Theme, cx: &Context<Self>) -> impl IntoElement {
        let layout = &shell.layout;
        let draft = self.document.editable();
        let mode = draft
            .map(|draft| match (draft.view, draft.editor().orientation()) {
                (View::Steps, _) => "Steps",
                (_, Orientation::Vertical) => "Flowchart · Vertical",
                (_, Orientation::Horizontal) => "Flowchart · Horizontal",
            })
            .unwrap_or("Read-only");
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .when(layout.chrome.subflow > 0, |root| {
                root.child(
                    div()
                        .flex()
                        .items_center()
                        .text_size(px(shell.font))
                        .line_height(px(shell.line))
                        .h(px(layout.chrome.subflow as f32))
                        .flex_none()
                        .px_3()
                        .border_b_1()
                        .border_color(rgb(theme.border))
                        .child(
                            div()
                                .h_full()
                                .flex()
                                .items_center()
                                .px_2()
                                .border_b_2()
                                .border_color(rgb(theme.accent))
                                .child("Main"),
                        )
                        .child(
                            div()
                                .ml_auto()
                                .text_size(px(shell.caption))
                                .text_color(rgb(theme.muted))
                                .child(mode),
                        ),
                )
            })
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .when(layout.panel(Side::Left).mode == Mode::Docked, |body| {
                        body.child(self.panel_view(Panel::Actions, layout, theme, cx))
                    })
                    .child(match &self.document {
                        Document::Editable(draft) => {
                            self.designer(draft, theme, cx).into_any_element()
                        }
                        Document::ReadOnly { workflow, .. } => div()
                            .flex_1()
                            .min_w_0()
                            .p_6()
                            .bg(rgb(theme.canvas))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Read-only workflow"),
                            )
                            .child(div().mt_2().child(read_only_message(workflow)))
                            .into_any_element(),
                    })
                    .when(layout.panel(Side::Right).mode == Mode::Docked, |body| {
                        body.child(self.panel_view(Panel::Properties, layout, theme, cx))
                    })
                    .when_some(layout.drawer, |body, side| {
                        body.child(div().absolute().inset_0().occlude().on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                window.prevent_default();
                                if !this.blocked(cx) {
                                    this.dismiss_layout(window, cx);
                                }
                            }),
                        ))
                        .child(self.panel_view(
                            if side == Side::Left {
                                Panel::Actions
                            } else {
                                Panel::Properties
                            },
                            layout,
                            theme,
                            cx,
                        ))
                    }),
            )
    }

    fn toolbar(&self, shell: &Shell, theme: Theme, cx: &Context<Self>) -> impl IntoElement {
        let draft = self.document.editable();
        let can_undo = self.property.is_none() && draft.is_some_and(|d| d.editor().can_undo());
        let visible = |side| matches!(shell.layout.panel(side).mode, Mode::Docked | Mode::Overlay);
        let left = visible(Side::Left);
        let right = visible(Side::Right);
        let full = shell.layout.toolbar == "full";
        let modes = full || shell.layout.toolbar == "overflow";
        let height = px(metrics::BUTTON.max(shell.line + 4.));
        let mode = |id, label, icon: Icon, command: Box<dyn gpui::Action>, selected| {
            button(theme, id)
                .aria_label(label)
                .aria_toggled(toggled(selected))
                .px_2()
                .when(selected, |element| {
                    element
                        .bg(rgb(theme.selection))
                        .text_color(rgb(theme.accent))
                })
                .child(icon.glyph(if selected { theme.accent } else { theme.muted }))
                .h(height)
                .when(modes, |d| d.child(label))
                .on_click(move |_, window, cx| window.dispatch_action(command.boxed_clone(), cx))
        };
        let flow = draft.is_some_and(|d| d.view == View::Flowchart);
        let flowchart_command: Box<dyn gpui::Action> = match draft
            .map(|d| d.editor().orientation())
            .unwrap_or(Orientation::Vertical)
        {
            Orientation::Vertical => Box::new(Vertical),
            Orientation::Horizontal => Box::new(Horizontal),
        };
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
            .child(if can_undo {
                button(theme, "undo")
                    .h(height)
                    .aria_label("Undo edit, Control Z")
                    .px_2()
                    .child(Icon::Undo.glyph(theme.ink))
                    .when(full, |d| d.child("Undo"))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(Undo), cx))
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .text_color(rgb(theme.muted))
                    .child(Icon::Undo.glyph(theme.muted))
                    .when(full, |d| d.child("Undo"))
                    .into_any_element()
            })
            .child(div().h_5().w(px(1.)).mx_1().bg(rgb(theme.border)))
            .child(
                button(theme, "library")
                    .h(height)
                    .track_focus(&self.library_trigger)
                    .key_context("LibraryTrigger")
                    .aria_label(
                        self.locale
                            .label(["Actions and outline", "Hành động và bố cục"]),
                    )
                    .aria_toggled(toggled(left))
                    .px_2()
                    .when(left, |element| {
                        element
                            .bg(rgb(theme.selection))
                            .text_color(rgb(theme.accent))
                    })
                    .child(Icon::Actions.glyph(if left { theme.accent } else { theme.muted }))
                    .when(full, |d| {
                        d.child(self.locale.label(["Actions", "Hành động"]))
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_panel(Panel::Actions, window, cx)
                    })),
            )
            .child(div().flex_1())
            .when(draft.is_some(), |bar| {
                bar.child(mode(
                    "flowchart",
                    "Flowchart",
                    Icon::Canvas,
                    flowchart_command,
                    flow,
                ))
                .child(
                    mode("steps", "Steps", Icon::Steps, Box::new(Steps), !flow)
                        .track_focus(&self.steps_focus),
                )
            })
            .child(div().h_5().w(px(1.)).mx_1().bg(rgb(theme.border)))
            .child(
                button(theme, "properties")
                    .h(height)
                    .track_focus(&self.properties_trigger)
                    .key_context("PropertiesTrigger")
                    .aria_label("Properties")
                    .aria_toggled(toggled(right))
                    .px_2()
                    .when(right, |element| {
                        element
                            .bg(rgb(theme.selection))
                            .text_color(rgb(theme.accent))
                    })
                    .child(Icon::Properties.glyph(if right { theme.accent } else { theme.muted }))
                    .when(full, |d| d.child("Properties"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_panel(Panel::Properties, window, cx)
                    })),
            )
            .child(
                button(theme, "view.focus")
                    .h(height)
                    .px_2()
                    .key_context("FocusTrigger")
                    .aria_label("Focus mode")
                    .aria_toggled(toggled(self.workbench.focus))
                    .when(self.workbench.focus, |d| d.bg(rgb(theme.selection)))
                    .child(self.locale.label(["Focus", "Tập trung"]))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_focus(window, cx))),
            )
    }

    fn panel_header(
        &self,
        label: &'static str,
        panel: Panel,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .h(px(38.))
            .px_3()
            .border_b_1()
            .border_color(rgb(theme.border))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
            .child(div().flex_1())
            .child(
                button(theme, ("close-panel", panel as usize))
                    .aria_label(format!("{} {label}", self.locale.label(["Close", "Đóng"])))
                    .w(px(metrics::BUTTON))
                    .justify_center()
                    .child(Icon::Close.glyph(theme.muted))
                    .on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.toggle_panel(panel, window, cx)
                        }),
                    ),
            )
    }

    fn actions_panel(
        &self,
        draft: Option<&Draft>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = self.locale;
        let tab = |label, outline| {
            let active = self.outline == outline;
            button(theme, ("library-tab", usize::from(outline)))
                .aria_label(label)
                .aria_toggled(toggled(active))
                .px_2()
                .when(active, |element| {
                    element
                        .bg(rgb(theme.selection))
                        .text_color(rgb(theme.accent))
                })
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.library_search.is_composing(cx) {
                        return;
                    }
                    this.outline = outline;
                    cx.notify();
                }))
        };
        div()
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .h_full()
            .bg(rgb(theme.panel))
            .border_r_1()
            .border_color(rgb(theme.border))
            .child(self.panel_header(
                locale.label(["Action library", "Thư viện hành động"]),
                Panel::Actions,
                theme,
                cx,
            ))
            .when_some(draft, |panel, draft| {
                panel
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .p_2()
                            .child(tab(locale.label(["Actions", "Hành động"]), false))
                            .child(tab(locale.label(["Outline", "Bố cục"]), true)),
                    )
                    .when(self.outline, |panel| {
                        panel.child(
                            div()
                                .id("outline-scroll")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .px_3()
                                .children(self.outline_rows(draft, draft.root(), 0, theme, cx)),
                        )
                    })
            })
            .when(!self.outline || draft.is_none(), |panel| {
                panel.child(self.library(draft, theme, cx))
            })
    }

    fn outline_rows(
        &self,
        draft: &Draft,
        sequence: Sequence<'_>,
        depth: usize,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        for node in sequence.nodes {
            let id = node.id().clone();
            let selected = draft.selected.as_ref() == Some(node.id());
            rows.push(
                button(theme, format!("outline-{}", id.as_str()))
                    .h(px(self.row_height().max(metrics::BUTTON)))
                    .w_full()
                    .pl(px(8. + 12. * depth as f32))
                    .aria_label(draft.node_title(node).to_owned())
                    .aria_selected(selected)
                    .when(selected, |row| {
                        row.bg(rgb(theme.selection)).text_color(rgb(theme.accent))
                    })
                    .child(node_icon(node).glyph(if selected { theme.accent } else { theme.muted }))
                    .child(div().truncate().child(draft.node_title(node).to_owned()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.property.is_none()
                            && let Some(draft) = this.document.editable_mut()
                        {
                            draft.selected = Some(id.clone());
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            if let Node::If {
                id,
                then_body,
                else_body,
                ..
            } = node
            {
                for (branch, nodes) in [(Branch::Then, then_body), (Branch::Else, else_body)] {
                    let sequence = sequence.branch(id, branch, nodes);
                    rows.push(
                        div()
                            .pl(px(14. + 12. * depth as f32))
                            .flex()
                            .items_center()
                            .flex_none()
                            .h(px(self.row_height()))
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(sequence.name())
                            .into_any_element(),
                    );
                    rows.extend(self.outline_rows(draft, sequence, depth + 1, theme, cx));
                }
            }
        }
        rows
    }

    fn edit_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_busy || self.picker.is_some() || self.property.is_some() {
            return;
        }
        self.close_menu(window, cx);
        self.cancel_resize();
        cx.stop_active_drag(window);
        let Some((target, value)) = self.document.editable().and_then(Draft::message_target) else {
            return;
        };
        let input = cx.new(|cx| TextInput::literal(self.theme(), value, cx));
        window.focus(&input.focus_handle(cx), cx);
        self.property = Some(MessageEdit {
            cancel: cx.focus_handle().tab_stop(true),
            apply: cx.focus_handle().tab_stop(true),
            target,
            input,
            error: None,
        });
        cx.notify();
    }

    fn finish_message(&mut self, apply: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.property else {
            return;
        };
        if self.file_busy || edit.input.read(cx).is_composing() {
            return;
        }
        if apply {
            let Some(draft) = self.document.editable_mut() else {
                return;
            };
            match draft.set_message(&edit.target, edit.input.read(cx).value()) {
                Ok(true) => self.set_status("Updated message · Ctrl+Z to undo", false),
                Ok(false) => {}
                Err(message) => {
                    edit.error = Some(message);
                    window.focus(&edit.input.focus_handle(cx), cx);
                    cx.notify();
                    return;
                }
            }
        }
        self.property = None;
        if self.show_panel(Panel::Properties, window) {
            window.focus(&self.message_focus, cx);
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn message_field(&self, value: &str, theme: Theme) -> AnyElement {
        if let Some(edit) = &self.property {
            return div()
                .flex()
                .flex_col()
                .gap_2()
                .key_context("MessageEditor")
                .child(edit.input.clone())
                .when_some(edit.error, |body, error| {
                    body.child(
                        div()
                            .id("property-error")
                            .role(Role::Alert)
                            .text_color(rgb(theme.danger))
                            .child(error),
                    )
                })
                .child(
                    div()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child("Shift+Enter for a new line"),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            button(theme, "cancel-message")
                                .track_focus(&edit.cancel)
                                .key_context("PickerCancel")
                                .px_2()
                                .child("Cancel")
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(Dismiss), cx)
                                }),
                        )
                        .child(
                            button(theme, "apply-message")
                                .track_focus(&edit.apply)
                                .key_context("MessageApply")
                                .px_2()
                                .child("Apply")
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(ApplyMessage), cx)
                                }),
                        ),
                )
                .into_any_element();
        }
        div()
            .child(Self::property_value(value, theme))
            .child(
                button(theme, "edit-message")
                    .key_context("MessageValue")
                    .track_focus(&self.message_focus)
                    .px_2()
                    .aria_label("Edit message")
                    .child("Edit message")
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(EditMessage), cx)),
            )
            .into_any_element()
    }

    fn property_value(value: &str, theme: Theme) -> Div {
        div()
            .min_h(px(34.))
            .px_2()
            .py_2()
            .rounded(px(metrics::CONTROL_RADIUS))
            .bg(rgb(theme.canvas))
            .border_1()
            .border_color(rgb(theme.border))
            .child(value.to_owned())
    }

    fn properties_panel(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let content = if let Some(node) = draft.selected_node() {
            let (subtitle, section, label, kind, value) = match node {
                Node::Action {
                    action: action @ Action::Log { message },
                    ..
                } => (
                    action.id(),
                    "Inputs",
                    MESSAGE_LABEL,
                    "Text",
                    self.message_field(message, theme),
                ),
                Node::Action {
                    action: action @ Action::Catalog(_),
                    ..
                } => (
                    action.id(),
                    "Action",
                    "Execution",
                    "",
                    Self::property_value(execution_status(action), theme).into_any_element(),
                ),
                Node::If { condition, .. } => (
                    "If / Else",
                    "Inputs",
                    "Condition",
                    "Boolean",
                    Self::property_value(if *condition { "True" } else { "False" }, theme)
                        .into_any_element(),
                ),
            };
            div()
                .flex()
                .flex_col()
                .p_4()
                .gap_4()
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(node_icon(node).glyph(theme.accent))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_size(px(metrics::HEADING))
                                        .child(draft.node_title(node).to_owned()),
                                )
                                .child(
                                    div()
                                        .text_size(px(metrics::CAPTION))
                                        .text_color(rgb(theme.muted))
                                        .child(subtitle),
                                ),
                        ),
                )
                .child(
                    div()
                        .pt_3()
                        .border_t_1()
                        .border_color(rgb(theme.border))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .mb_3()
                                .child(section),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .mb_2()
                                .text_size(px(metrics::CAPTION))
                                .text_color(rgb(theme.muted))
                                .child(label)
                                .child(kind),
                        )
                        .child(value),
                )
        } else {
            div()
                .p_4()
                .text_color(rgb(theme.muted))
                .child("Select a step to inspect its inputs.")
        };
        div()
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .h_full()
            .bg(rgb(theme.workspace))
            .border_l_1()
            .border_color(rgb(theme.border))
            .child(self.panel_header("Properties", Panel::Properties, theme, cx))
            .child(
                div()
                    .id("properties-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(content),
            )
    }

    fn slot(
        &self,
        target: Target,
        compact: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (element, control) = self.canvas_control(target.key(), theme, cx);
        let description = target.description();
        let click_target = target.clone();
        let palette_target = target.clone();
        let drop_target = target;
        element
            .aria_label(format!("Add action. {description}"))
            .on_action(cx.listener(move |this, _: &SearchCommands, window, cx| {
                this.open_palette(Some(palette_target.clone()), window, cx)
            }))
            .h(px(32.))
            .when(compact, |slot| {
                slot.w(px(32.)).justify_center().child(
                    div()
                        .size(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(rgb(theme.panel))
                        .border_1()
                        .border_color(rgb(theme.edge))
                        .child(Icon::Plus.glyph(theme.accent).size(px(12.))),
                )
            })
            .when(!compact, |slot| {
                slot.px_2()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(Icon::Plus.glyph(theme.accent).size(px(14.)))
                    .child("Insert")
            })
            .drag_over::<DragLog>(move |style, _, _, _| {
                style
                    .bg(rgb(theme.selection))
                    .border_color(rgb(theme.accent))
            })
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    this.open_picker(
                        click_target.clone(),
                        event.position(),
                        Some(control.focus.clone()),
                        true,
                        window,
                        cx,
                    );
                }),
            )
            .on_drop(cx.listener(move |this, drag: &DragLog, window, cx| {
                this.drop_log(drag, drop_target.clone(), window, cx);
            }))
    }

    fn node_button(
        &self,
        draft: &Draft,
        node: &Node,
        scope: &str,
        row: Option<usize>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = node.id().clone();
        let title = draft.node_title(node).to_owned();
        let detail = node_detail(node);
        let selected = draft.selected.as_ref() == Some(&id);
        let (element, _) = self.canvas_control(format!("node-{}", id.as_str()), theme, cx);
        let accessible_label = if let Some(row) = row {
            format!("Step {row}. {title}. {detail}. {scope}")
        } else {
            format!("{title}. {detail}. {scope}")
        };
        element
            .aria_label(accessible_label)
            .aria_selected(selected)
            .h(px(if row.is_some() {
                self.row_height().max(metrics::BUTTON)
            } else {
                54.
            }))
            .w_full()
            .px_3()
            .min_w_0()
            .bg(rgb(if row.is_some() {
                theme.workspace
            } else {
                theme.node
            }))
            .border_color(rgb(theme.border))
            .when(selected, |element| {
                element
                    .border_color(rgb(theme.accent))
                    .bg(rgb(theme.selection))
            })
            .when_some(row, |element, index| {
                element.child(
                    div()
                        .w_6()
                        .flex_none()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(index.to_string()),
                )
            })
            .child(node_icon(node).glyph(if selected { theme.accent } else { theme.muted }))
            .child(
                div()
                    .flex()
                    .when(row.is_none(), |label| label.flex_col())
                    .when(row.is_some(), |label| {
                        label.items_center().gap_2().h(px(self.row_height()))
                    })
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .truncate()
                            .child(detail.to_owned()),
                    ),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.property.is_none()
                    && let Some(draft) = this.document.editable_mut()
                {
                    draft.selected = Some(id.clone());
                }
                if Self::compact(window) && this.workbench.drawer != Some(Side::Left) {
                    this.workbench.drawer = Some(Side::Right);
                }
                cx.notify();
            }))
    }

    fn flowchart(&self, draft: &Draft, theme: Theme, cx: &Context<Self>) -> impl IntoElement {
        let orientation = draft.editor().orientation();
        let graph = Graph::new(draft.root(), orientation);
        let edge = rgb(theme.edge);
        let connectors = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let at = |(x, y)| bounds.origin + point(px(x), px(y));
                for (from, to) in graph.segments {
                    let from = at(from);
                    let to = at(to);
                    let origin = point(from.x.min(to.x), from.y.min(to.y));
                    let extent = size(
                        (to.x - from.x).abs().max(px(1.)),
                        (to.y - from.y).abs().max(px(1.)),
                    );
                    window.paint_quad(fill(Bounds::new(origin, extent), edge));
                }
                for tip in graph.arrows {
                    let tip = at(tip);
                    let (base, offset) = match orientation {
                        Orientation::Vertical => (point(px(0.), px(-5.)), point(px(3.), px(0.))),
                        Orientation::Horizontal => (point(px(-5.), px(0.)), point(px(0.), px(3.))),
                    };
                    let mut path = PathBuilder::fill();
                    path.move_to(tip);
                    path.line_to(tip + base + offset);
                    path.line_to(tip + base - offset);
                    path.close();
                    if let Ok(path) = path.build() {
                        window.paint_path(path, edge);
                    }
                }
            },
        )
        .absolute()
        .inset_0();
        let items = graph.items.into_iter().map(|item| {
            let (x, y) = item.origin;
            let (w, h) = item.size;
            let content = match item.kind {
                Kind::Start | Kind::End => {
                    let (icon, label) = if matches!(item.kind, Kind::Start) {
                        (Icon::Start, "Start")
                    } else {
                        (Icon::Stop, "End")
                    };
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .bg(rgb(theme.workspace))
                        .border_1()
                        .border_color(rgb(theme.border))
                        .rounded_full()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(icon.glyph(theme.muted).size(px(14.)))
                        .child(label)
                        .into_any_element()
                }
                Kind::Node(node, scope) => self
                    .node_button(draft, node, &scope, None, theme, cx)
                    .h_full()
                    .into_any_element(),
                Kind::Slot(target) => self.slot(target, true, theme, cx).into_any_element(),
                Kind::Branch(label) => div()
                    .text_size(px(11.))
                    .text_color(rgb(theme.muted))
                    .child(label)
                    .into_any_element(),
                Kind::Join => div()
                    .size_full()
                    .rounded_full()
                    .bg(rgb(theme.edge))
                    .into_any_element(),
            };
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w))
                .h(px(h))
                .child(content)
        });
        div()
            .flex()
            .w_full()
            .h_full()
            .min_w(px(graph.size.0))
            .min_h(px(graph.size.1))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .mx_auto()
                    .my_auto()
                    .w(px(graph.size.0))
                    .h(px(graph.size.1))
                    .child(connectors)
                    .children(items),
            )
    }

    fn steps_rows(
        &self,
        draft: &Draft,
        sequence: Sequence<'_>,
        depth: usize,
        index: &mut usize,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        let indent = px(24. * depth as f32);
        for (gap, node) in sequence.nodes.iter().enumerate() {
            rows.push(
                div()
                    .pl(indent + px(28.))
                    .child(self.slot(sequence.target(gap), false, theme, cx))
                    .into_any_element(),
            );
            *index += 1;
            rows.push(
                div()
                    .pl(indent)
                    .child(self.node_button(draft, node, sequence.name(), Some(*index), theme, cx))
                    .into_any_element(),
            );
            if let Node::If {
                id,
                then_body,
                else_body,
                ..
            } = node
            {
                for (branch, nodes) in [(Branch::Then, then_body), (Branch::Else, else_body)] {
                    let sequence = sequence.branch(id, branch, nodes);
                    rows.push(
                        div()
                            .pl(indent + px(26.))
                            .flex()
                            .items_center()
                            .flex_none()
                            .h(px(self.row_height()))
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(sequence.name())
                            .into_any_element(),
                    );
                    rows.extend(self.steps_rows(draft, sequence, depth + 1, index, theme, cx));
                }
            }
        }
        rows.push(
            div()
                .pl(indent + px(28.))
                .child(self.slot(sequence.target(sequence.nodes.len()), false, theme, cx))
                .into_any_element(),
        );
        rows
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.menu.take() else {
            return false;
        };
        let trigger = match menu {
            Menu::Layout => &self.layout_trigger,
            Menu::View => &self.view_trigger,
        };
        window.focus(trigger, cx);
        cx.notify();
        true
    }

    fn canvas_layout(
        &self,
        orientation: Orientation,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let selected = usize::from(orientation == Orientation::Horizontal);
        div()
            .absolute()
            .bottom(px(6.))
            .left(px(8.))
            .child(
                button(theme, "canvas-layout")
                    .track_focus(&self.layout_trigger)
                    .aria_label("Canvas Layout")
                    .aria_expanded(self.menu == Some(Menu::Layout))
                    .px_2()
                    .bg(rgb(theme.panel))
                    .border_color(rgb(theme.border))
                    .child(Icon::Layout.glyph(theme.muted))
                    .child("Layout")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if !this.file_busy && this.picker.is_none() && this.property.is_none() {
                            cx.stop_active_drag(window);
                            this.cancel_resize();
                            this.menu = Some(Menu::Layout);
                            window.focus(&this.menu_items[selected], cx);
                            cx.notify();
                        }
                    })),
            )
            .when(self.menu == Some(Menu::Layout), |layout| {
                layout.child(self.choice_menu(Menu::Layout, selected, theme, cx))
            })
    }

    fn choice_menu(
        &self,
        menu: Menu,
        selected: usize,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let (id, label, context) = match menu {
            Menu::Layout => ("canvas-layout-menu", "Canvas Layout", "CanvasLayoutMenu"),
            Menu::View => ("view-menu", "View", "ViewMenu"),
        };
        let items: [(_, _, _, Box<dyn gpui::Action>); 2] = match menu {
            Menu::Layout => [
                ("vertical", "Vertical", Icon::Down, Box::new(Vertical)),
                (
                    "horizontal",
                    "Horizontal",
                    Icon::Right,
                    Box::new(Horizontal),
                ),
            ],
            Menu::View => [
                (
                    "light-theme",
                    "Light theme",
                    Icon::Sun,
                    Box::new(LightTheme),
                ),
                ("dark-theme", "Dark theme", Icon::Moon, Box::new(DarkTheme)),
            ],
        };
        deferred(
            div()
                .id(id)
                .role(Role::Menu)
                .aria_label(label)
                .key_context(context)
                .absolute()
                .when(menu == Menu::Layout, |list| list.bottom(px(36.)))
                .when(menu == Menu::View, |list| list.top(px(36.)))
                .left_0()
                .w(px(192.))
                .p_1()
                .rounded(px(metrics::CONTROL_RADIUS))
                .border_1()
                .border_color(rgb(theme.border))
                .bg(rgb(theme.panel))
                .shadow_lg()
                .occlude()
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    let next = match event.keystroke.key.as_str() {
                        "up" | "down" => usize::from(this.menu_items[0].is_focused(window)),
                        "home" => 0,
                        "end" => 1,
                        _ => return,
                    };
                    cx.stop_propagation();
                    window.focus(&this.menu_items[next], cx);
                }))
                .children(items.into_iter().enumerate().map(
                    |(index, (id, label, icon, command))| {
                        let active = index == selected;
                        button(theme, id)
                            .role(Role::MenuItemRadio)
                            .when(menu == Menu::View, |item| {
                                item.key_context(if index == 0 {
                                    "LightThemeItem"
                                } else {
                                    "DarkThemeItem"
                                })
                            })
                            .track_focus(&self.menu_items[index])
                            .tab_stop(false)
                            .aria_label(label)
                            .aria_toggled(toggled(active))
                            .px_2()
                            .child(icon.glyph(theme.muted))
                            .child(label)
                            .when(active, |item| {
                                item.bg(rgb(theme.selection))
                                    .child(div().ml_auto().child(Icon::Check.glyph(theme.accent)))
                            })
                            .on_click(move |_, window, cx| {
                                window.dispatch_action(command.boxed_clone(), cx);
                            })
                    },
                )),
        )
        .with_priority(1)
    }

    fn designer(&self, draft: &Draft, theme: Theme, cx: &Context<Self>) -> impl IntoElement {
        let view = match draft.view {
            View::Flowchart => self.flowchart(draft, theme, cx).into_any_element(),
            View::Steps => div()
                .px_5()
                .py_3()
                .flex()
                .flex_col()
                .w_full()
                .children(self.steps_rows(draft, draft.root(), 0, &mut 0, theme, cx))
                .into_any_element(),
        };
        let scroll = div()
            .id("designer-scroll")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .bg(rgb(theme.canvas))
            .overflow_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(cx.listener(|this, event: &gpui::ScrollEvent, window, cx| {
                if event.modifiers.shift && this.scroll.max_offset().x > px(0.) {
                    let delta = event.delta.pixel_delta(px(36.));
                    if delta.x == px(0.) {
                        this.scroll
                            .set_offset(this.scroll.offset() + point(delta.y, px(0.)));
                        cx.stop_propagation();
                        window.refresh();
                    }
                }
            }))
            .child(view);
        div()
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .bg(rgb(theme.canvas))
            .when(draft.view == View::Flowchart, |designer| {
                designer.pb(px(44.)).child(self.canvas_layout(
                    draft.editor().orientation(),
                    theme,
                    cx,
                ))
            })
            .child(scroll)
    }

    fn search_results(&self, picker: &Picker, theme: Theme, cx: &App) -> Stateful<Div> {
        let locale = picker.filter.locale;
        let results = picker.filter.results(picker.value(cx));
        let mut body = div()
            .id("picker-results")
            .flex()
            .flex_col()
            .gap_2()
            .when(results.len() > 4, |list| {
                list.h(px(172.)).overflow_y_scroll()
            });
        if results.is_empty() {
            return body.child(
                div()
                    .text_color(rgb(theme.muted))
                    .child(locale.label(["No matching actions", "Không tìm thấy hành động"])),
            );
        }
        for entry in results {
            let title = locale.label(entry.title);
            let group = locale.label(entry.group.labels());
            if entry.can_insert() {
                body = body.child(
                    button(theme, "log-search-result")
                        .key_context("PickerResult")
                        .track_focus(&picker.submit)
                        .h(px(46.))
                        .px_2()
                        .aria_label(format!("{title}, {group}"))
                        .child(Icon::Log.glyph(theme.accent))
                        .child(
                            div().flex().flex_col().child(title).child(
                                div()
                                    .text_size(px(metrics::CAPTION))
                                    .text_color(rgb(theme.muted))
                                    .child(group),
                            ),
                        )
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(ChooseLog), cx)),
                );
            } else {
                body = body.child(
                    div()
                        .flex_none()
                        .px_2()
                        .text_color(rgb(theme.muted))
                        .child(title)
                        .child(div().text_size(px(metrics::CAPTION)).child(format!(
                            "{group} · {}",
                            locale.label(["View only", "Chỉ xem"])
                        ))),
                );
            }
        }
        body
    }

    fn picker(&self, picker: &Picker, theme: Theme, cx: &Context<Self>) -> impl IntoElement {
        let searching = picker.searching();
        let locale = picker.filter.locale;
        let form = div()
            .id("insert-picker")
            .role(Role::Dialog)
            .aria_label("Add action")
            .key_context(if searching {
                "ActionPicker ActionSearch"
            } else {
                "ActionPicker LogConfiguration"
            })
            .occlude()
            .w(px(364.))
            .bg(rgb(theme.workspace))
            .rounded(px(metrics::DIALOG_RADIUS))
            .border_1()
            .border_color(rgb(theme.border))
            .shadow_lg()
            .child(
                div()
                    .px_3()
                    .pt_3()
                    .pb_2()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(15.))
                            .child("Add action"),
                    )
                    .child(
                        div()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(picker.target.description()),
                    ),
            )
            .when(searching, |form| {
                form.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .p_3()
                        .child(picker.field())
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    button(theme, "picker-group")
                                        .track_focus(&picker.group)
                                        .px_2()
                                        .aria_label(format!(
                                            "Next group, {}",
                                            picker.filter.group_name()
                                        ))
                                        .child(format!("{} →", picker.filter.group_name()))
                                        .key_context("PickerGroup")
                                        .on_click(|_, window, cx| {
                                            window.dispatch_action(Box::new(NextGroup), cx)
                                        }),
                                )
                                .child(
                                    button(theme, "picker-language")
                                        .track_focus(&picker.language)
                                        .px_2()
                                        .aria_label("Switch action language")
                                        .child(locale.label(["EN → VI", "VI → EN"]))
                                        .key_context("PickerLanguage")
                                        .on_click(|_, window, cx| {
                                            window.dispatch_action(Box::new(SwitchLanguage), cx)
                                        }),
                                ),
                        )
                        .child(self.search_results(picker, theme, cx)),
                )
            })
            .when(!searching, |form| {
                form.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .p_3()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .py_1()
                                .child(Icon::Log.glyph(theme.accent))
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(locale.label(LOG.title)),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(metrics::CAPTION))
                                .text_color(rgb(theme.muted))
                                .child(format!(
                                    "{} · {}",
                                    locale.label([MESSAGE_LABEL, MESSAGE_VI]),
                                    locale.label(["Required", "Bắt buộc"])
                                )),
                        )
                        .child(picker.field())
                        .when_some(picker.error, |body, error| {
                            body.child(
                                div()
                                    .id("message-error")
                                    .role(Role::Alert)
                                    .aria_label(error)
                                    .text_size(px(metrics::CAPTION))
                                    .text_color(rgb(theme.danger))
                                    .child(error),
                            )
                        }),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(rgb(theme.border))
                    .child(
                        button(theme, "cancel-insert")
                            .key_context("PickerCancel")
                            .track_focus(&picker.cancel)
                            .px_3()
                            .aria_label("Cancel insertion")
                            .child("Cancel")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_picker(window, cx)),
                            ),
                    )
                    .when(!searching, |footer| {
                        footer.child(
                            button_base(theme, "commit-insert")
                                .key_context("PickerCommit")
                                .track_focus(&picker.submit)
                                .px_3()
                                .aria_label("Add log message")
                                .bg(rgb(PRIMARY))
                                .text_color(rgb(PRIMARY_TEXT))
                                .hover(|style| style.bg(rgb(PRIMARY_HOVER)))
                                .child("Add action")
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(Submit), cx)
                                }),
                        )
                    }),
            );
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("picker-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_picker(window, cx);
                        }),
                    ),
            )
            .child(
                deferred(
                    div().absolute().inset_0().child(
                        anchored()
                            .position(picker.anchor)
                            .snap_to_window_with_margin(px(metrics::SPACE_12))
                            .child(form),
                    ),
                )
                .with_priority(1),
            )
    }
}

impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for control in self.canvas_controls.get_mut().values_mut() {
            control.drawn = false;
        }
        let theme = self.theme();
        let draft = self.document.editable();
        let library_revision = draft.map(|d| d.document().revision());
        let read_only = match &self.document {
            Document::ReadOnly { workflow, .. } => Some(workflow),
            Document::Editable(_) => None,
        };
        let document_status = match draft {
            Some(draft) => {
                let state = if draft.is_dirty() {
                    "Unsaved changes"
                } else if draft.path().is_some() {
                    "No unsaved changes"
                } else {
                    "Unsaved sample"
                };
                format!("{state} · Revision {}", draft.document().revision())
            }
            None => "Read-only".into(),
        };
        let shell = self.measure_shell(window, cx.text_scale_factor(), &document_status);
        let root = div()
            .id("lensweft-studio")
            .on_action(
                cx.listener(|this, _: &ToggleFocus, window, cx| this.toggle_focus(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ToggleProperties, window, cx| {
                this.toggle_panel(Panel::Properties, window, cx)
            }))
            .on_mouse_move(cx.listener(Self::resize_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::resize_end))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.cancel_resize();
                    cx.notify();
                }),
            )
            .role(Role::Application)
            .aria_label("Lensweft Studio")
            .size_full()
            .relative()
            .flex()
            .bg(rgb(theme.workspace))
            .text_color(rgb(theme.ink))
            .font_family(adaptive::FAMILY)
            .text_size(px(metrics::BODY))
            .line_height(px(18.))
            .track_focus(&self.focus)
            .key_context(if self.settings.is_some() {
                "Appearance"
            } else {
                "Studio"
            })
            .on_action(
                cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ChooseSetting, window, cx| {
                this.choose_focused_setting(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleActions, window, cx| {
                this.toggle_panel(Panel::Actions, window, cx)
            }))
            .on_action(cx.listener(move |this, _: &AddLibraryLog, window, cx| {
                if let Some(revision) = library_revision {
                    this.add_library_log(revision, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Tab, window, cx| this.focus_step(false, window, cx)))
            .on_action(
                cx.listener(|this, _: &BackTab, window, cx| this.focus_step(true, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &InsertAfter, window, cx| this.insert_after(window, cx)),
            )
            .on_action(cx.listener(|this, _: &NextGroup, _, cx| {
                if let Some(picker) = this.picker.as_mut().filter(|p| p.searching()) {
                    picker.filter.next_group();
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &SwitchLanguage, _, cx| {
                if let Some(picker) = this.picker.as_mut().filter(|p| p.searching()) {
                    this.locale = match picker.filter.locale {
                        Locale::En => Locale::Vi,
                        Locale::Vi => Locale::En,
                    };
                    picker.filter.locale = this.locale;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ChooseLog, window, cx| this.choose_log(window, cx)))
            .on_action(cx.listener(|this, _: &Submit, window, cx| this.submit(window, cx)))
            .on_action(
                cx.listener(|this, _: &EditMessage, window, cx| this.edit_message(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ApplyMessage, window, cx| {
                this.finish_message(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SearchCommands, window, cx| {
                this.open_palette(None, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextCommand, _, cx| this.move_command(false, cx)))
            .on_action(cx.listener(|this, _: &PreviousCommand, _, cx| this.move_command(true, cx)))
            .on_action(
                cx.listener(|this, _: &RunCommand, window, cx| this.run_command(None, window, cx)),
            )
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                if this.settings.is_some() {
                    this.close_settings(false, window, cx);
                    return;
                }
                if let Some(palette) = &this.palette {
                    if !palette.composing(cx) {
                        this.close_palette(window, cx);
                    }
                    return;
                }
                if this.property.is_some() {
                    this.finish_message(false, window, cx);
                    return;
                }
                if this.close_menu(window, cx) || this.file_busy || cx.stop_active_drag(window) {
                    return;
                }
                if let Some(picker) = &this.picker {
                    if !picker.is_composing(cx) {
                        this.close_picker(window, cx);
                    }
                    return;
                }
                if this.workbench.drag.is_none()
                    && this.library_search.focus_handle(cx).is_focused(window)
                {
                    if !this.library_search.is_composing(cx) {
                        window.focus(&this.library_trigger, cx);
                    }
                    return;
                }
                this.dismiss_layout(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenView, window, cx| this.open_view(window, cx)))
            .on_action(
                cx.listener(|this, _: &LightTheme, window, cx| this.set_theme(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &DarkTheme, window, cx| this.set_theme(true, window, cx)),
            )
            .on_action(cx.listener(|this, _: &Undo, window, cx| this.undo(window, cx)))
            .on_action(cx.listener(|this, _: &Vertical, window, cx| {
                this.set_view(View::Flowchart, Orientation::Vertical, window, cx)
            }))
            .on_action(cx.listener(|this, _: &Horizontal, window, cx| {
                this.set_view(View::Flowchart, Orientation::Horizontal, window, cx)
            }))
            .on_action(cx.listener(|this, _: &Steps, window, cx| {
                this.set_view(View::Steps, Orientation::Vertical, window, cx)
            }))
            .on_action(cx.listener(|this, _: &Open, window, cx| this.open_file(window, cx)))
            .on_action(cx.listener(|this, _: &Save, window, cx| this.save_file(false, window, cx)))
            .on_action(cx.listener(|this, _: &SaveAs, window, cx| this.save_file(true, window, cx)))
            .on_action(
                cx.listener(|this, _: &FocusWorkflow, window, cx| this.focus_workflow(window, cx)),
            )
            .flex_row()
            .when(!shell.layout.focus, |root| {
                root.child(self.rail(theme, shell.layout.rail, cx))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.file_bar(theme, &shell, cx))
                    .child(self.toolbar(&shell, theme, cx))
                    .child(self.editor_body(&shell, theme, cx))
                    .when(shell.layout.chrome.status > 0, |root| {
                        root.child(
                            div()
                                .id("studio-status")
                                .role(Role::Status)
                                .aria_label(format!(
                                    "{} · {document_status} · Development build",
                                    self.status
                                ))
                                .flex()
                                .items_center()
                                .h(px(shell.layout.chrome.status as f32))
                                .flex_none()
                                .px_3()
                                .gap_2()
                                .bg(rgb(theme.titlebar))
                                .border_t_1()
                                .border_color(rgb(theme.border))
                                .text_size(px(shell.caption))
                                .line_height(px(shell.layout.chrome.status as f32 - 4.))
                                .text_color(rgb(theme.muted))
                                .when(read_only.is_some(), |bar| {
                                    bar.child(Icon::Lock.glyph(theme.muted))
                                })
                                .child(
                                    Icon::Info
                                        .glyph(if self.error {
                                            theme.danger
                                        } else {
                                            theme.muted
                                        })
                                        .size(px(14.)),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(rgb(if self.error {
                                            theme.danger
                                        } else {
                                            theme.muted
                                        }))
                                        .child(self.status.clone()),
                                )
                                .child(div().ml_auto().min_w_0().truncate().child(document_status))
                                .when(shell.status_detail, |d| {
                                    d.child(div().flex_none().child("Development build"))
                                }),
                        )
                    }),
            )
            .when(self.menu.is_some(), |root| {
                root.child(
                    div()
                        .id("menu-backdrop")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_menu(window, cx);
                            }),
                        ),
                )
            })
            .when_some(self.settings.as_ref(), |root, settings| {
                root.child(self.appearance(settings, theme, cx))
            })
            .when_some(self.palette.as_ref(), |root, palette| {
                root.child(self.command_palette(palette, theme, cx))
            })
            .when_some(self.picker.as_ref(), |root, picker| {
                root.child(self.picker(picker, theme, cx))
            });
        self.canvas_controls
            .get_mut()
            .retain(|_, control| control.drawn);
        root
    }
}

fn button(theme: Theme, id: impl Into<ElementId>) -> Stateful<Div> {
    button_base(theme, id).hover(move |style| style.bg(rgb(theme.hover)))
}

fn button_base(theme: Theme, id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .focusable()
        .tab_stop(true)
        .flex()
        .items_center()
        .gap_2()
        .h(px(metrics::BUTTON))
        .flex_none()
        .rounded(px(metrics::CONTROL_RADIUS))
        .border_1()
        .border_color(gpui::transparent_black())
        .cursor_pointer()
        .focus_visible(move |style| theme.focus_ring(style))
}

fn toggled(active: bool) -> Toggled {
    if active {
        Toggled::True
    } else {
        Toggled::False
    }
}

fn execution_status(action: &Action) -> &'static str {
    use lensweft_catalog::Availability;
    match lensweft_catalog::availability(action.id(), Some(action.version())) {
        Availability::Unsupported => "Unsupported",
        Availability::UnknownId | Availability::UnknownVersion | Availability::Structural => {
            "Unavailable"
        }
    }
}

fn node_icon(node: &Node) -> Icon {
    match node {
        Node::If { .. } => Icon::Branch,
        Node::Action {
            action: Action::Log { .. },
            ..
        } => Icon::Log,
        Node::Action {
            action: Action::Catalog(_),
            ..
        } => Icon::Actions,
    }
}
