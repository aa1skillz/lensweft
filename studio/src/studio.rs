use crate::catalog::{Msg, Pattern};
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
use lensweft_editor::{Action, Branch, Control, Id, Node, Orientation};

use crate::{
    catalog::{Entry, Filter, LOG, Locale, MESSAGE_LABEL, MESSAGE_VI},
    graph::{Graph, Kind},
    input::TextInput,
    model::{
        BindingTarget, Document, Draft, Sequence, Target, View, node_detail, read_only_message,
    },
    style::{Icon, PRIMARY, PRIMARY_HOVER, PRIMARY_TEXT, Theme, metrics},
    ui::{self, ActionSearch},
};

#[path = "ui_disk.rs"]
mod ui_disk;

#[path = "smart_layout_preview.rs"]
mod smart_layout_preview;

#[cfg(test)]
#[path = "studio_file_test.rs"]
mod file_test;

#[cfg(test)]
#[path = "duplicate_step_test.rs"]
mod duplicate_step_test;
#[cfg(all(test, target_os = "linux"))]
#[path = "studio_keyboard_test.rs"]
mod keyboard_test;

#[path = "tab_place.rs"]
mod tab_place;
use steps_place::GapPlace;
use tab_place::TabPlace;
#[path = "adaptive.rs"]
mod adaptive;
#[path = "binding_lens.rs"]
mod binding_lens;
#[path = "binding_lens_query.rs"]
mod binding_lens_query;
#[path = "camera.rs"]
mod camera;
#[path = "check.rs"]
mod check;
#[path = "commands.rs"]
mod commands;
#[path = "data_page.rs"]
mod data_page;
#[path = "date_parse_properties.rs"]
mod date_parse_properties;
#[path = "debugger.rs"]
mod debugger;
#[path = "disk_conflict.rs"]
mod disk_conflict;
#[path = "drop_files.rs"]
mod drop_files;
#[path = "dropped_run.rs"]
mod dropped_run;
#[path = "empty_workflow.rs"]
mod empty_workflow;
#[path = "faces.rs"]
mod faces;
#[path = "flow_summary.rs"]
mod flow_summary;
#[path = "form_leaving.rs"]
mod form_leaving;
#[path = "form_place.rs"]
mod form_place;
#[path = "ghost_card.rs"]
mod ghost_card;
#[path = "home.rs"]
mod home;
#[path = "paste_places.rs"]
mod paste_places;
#[path = "place_menu.rs"]
mod place_menu;
#[path = "private_values.rs"]
mod private_values;
#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "python_run_test.rs"]
mod python_run_test;
#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "status_clarity_test.rs"]
mod status_clarity_test;
#[path = "step_box.rs"]
mod step_box;
#[path = "step_groups.rs"]
mod step_groups;
#[path = "step_menu.rs"]
mod step_menu;
#[path = "step_name.rs"]
mod step_name;
#[path = "step_open.rs"]
mod step_open;
#[path = "step_shown.rs"]
pub(crate) mod step_shown;
#[path = "step_summary.rs"]
mod step_summary;
#[path = "stop_marks.rs"]
mod stop_marks;
#[path = "subflow_canvas.rs"]
mod subflow_canvas;
#[path = "subflow_card.rs"]
mod subflow_card;
#[path = "subflow_make.rs"]
mod subflow_make;
#[path = "subflow_steps.rs"]
mod subflow_steps;
#[path = "typed_condition_editor.rs"]
mod typed_condition_editor;
use crate::workbench::{Mode, Side, State};
use adaptive::Shell;
use camera::Camera;

#[path = "call_form.rs"]
mod call_form;
// Final release reopens and reads the resource. Keep this entire command out
// of interactive builds until delivery can validate without blocking the UI.
#[cfg(all(test, target_os = "linux"))]
#[path = "csv_step.rs"]
pub(crate) mod csv_step;
#[path = "file_form.rs"]
mod file_form;
#[path = "file_info_properties.rs"]
mod file_info_properties;
#[path = "floating_window.rs"]
mod floating_window;
#[path = "flowchart_card.rs"]
mod flowchart_card;
#[path = "flowchart_node_output.rs"]
mod flowchart_node_output;
#[path = "flowchart_paint.rs"]
mod flowchart_paint;
#[cfg(all(test, target_os = "linux"))]
#[path = "flowchart_paint_test.rs"]
mod flowchart_paint_test;
#[path = "flowchart_run.rs"]
mod flowchart_run;
#[path = "flowchart_tables.rs"]
mod flowchart_tables;
#[path = "flowchart_threads.rs"]
mod flowchart_threads;
#[path = "flowchart_values.rs"]
mod flowchart_values;
#[path = "tabular_authoring/grouping.rs"]
mod grouping_picker;
#[cfg(test)]
#[path = "lab_stop.rs"]
mod lab_stop;
#[path = "library.rs"]
mod library;
#[path = "loop_form.rs"]
mod loop_form;
#[path = "loop_progress.rs"]
mod loop_progress;
#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "loop_test.rs"]
mod loop_test;
#[path = "picker_action_preview.rs"]
mod picker_action_preview;
#[path = "picker_family.rs"]
mod picker_family;
#[path = "picker_list.rs"]
mod picker_list;
#[path = "picker_result_paging.rs"]
mod picker_result_paging;
#[path = "predicate_picker.rs"]
mod predicate_picker;
#[cfg(all(test, target_os = "linux"))]
#[path = "studio_predicate_test.rs"]
mod predicate_test;
#[cfg(all(test, target_os = "linux"))]
#[path = "studio_sort_test.rs"]
mod sort_test;
#[path = "step_selection.rs"]
mod step_selection;
#[path = "table_form.rs"]
mod table_form;
#[path = "try_step.rs"]
mod try_step;
use crate::catalog::binding_entry;
use file_form::BindingForm;
#[path = "choices.rs"]
mod choices;
#[path = "draft_test.rs"]
mod draft_test;
#[path = "in_memory_run.rs"]
mod in_memory_run;
#[path = "in_memory_run_visit.rs"]
mod in_memory_run_visit;
#[cfg(all(test, target_os = "linux"))]
#[path = "json_literal_inspection_test.rs"]
mod json_literal_inspection_test;
#[cfg(test)]
#[path = "keep_before_run_test.rs"]
mod keep_before_run_test;
#[cfg(test)]
#[path = "lab_run.rs"]
mod lab_run;
#[path = "live_presentation.rs"]
pub(crate) mod live_presentation;
#[path = "lower_panel.rs"]
mod lower_panel;
#[path = "onboarding.rs"]
mod onboarding;
#[cfg(test)]
#[path = "one_place_test.rs"]
mod one_place_test;
#[path = "operations.rs"]
mod operations;
#[path = "palette.rs"]
mod palette;
#[path = "picker_search_navigation.rs"]
mod picker_search_navigation;
#[path = "portable_draft.rs"]
mod portable_draft;
#[path = "portable_json_draft.rs"]
mod portable_json_draft;
#[cfg(test)]
#[path = "portable_palette_test.rs"]
mod portable_palette_test;
#[path = "portable_split_draft.rs"]
mod portable_split_draft;
#[cfg(test)]
#[path = "portable_split_test.rs"]
mod portable_split_test;
#[path = "preferences.rs"]
pub(crate) mod preferences;
#[path = "properties_scope.rs"]
mod properties_scope;
#[path = "python_choice.rs"]
mod python_choice;
#[path = "python_run.rs"]
mod python_run;
#[path = "rail.rs"]
mod rail;
#[path = "reorder.rs"]
mod reorder;
#[path = "result_export.rs"]
mod result_export;
#[path = "results.rs"]
mod results;
#[allow(
    dead_code,
    reason = "The view of the differences needs no status column"
)]
#[path = "results_compare.rs"]
mod results_compare;
#[path = "results_differences.rs"]
mod results_differences;
#[path = "results_sheet.rs"]
mod results_sheet;
#[path = "results_weave.rs"]
mod results_weave;
#[path = "right_side.rs"]
mod right_side;
#[path = "run_list.rs"]
mod run_list;
#[path = "run_presentation.rs"]
mod run_presentation;
#[path = "run_results.rs"]
pub(crate) mod run_results;
#[path = "run_rows.rs"]
mod run_rows;
#[path = "settings.rs"]
mod settings;
#[path = "shell_bar.rs"]
mod shell_bar;
#[path = "step_blocks.rs"]
mod step_blocks;
#[path = "steps_branch_heading.rs"]
mod steps_branch_heading;
#[path = "steps_context_menu.rs"]
mod steps_context_menu;
#[path = "steps_fold.rs"]
mod steps_fold;
#[path = "steps_indent.rs"]
mod steps_indent;
#[path = "steps_place.rs"]
mod steps_place;
#[path = "steps_projection.rs"]
mod steps_projection;
#[path = "ui/table_view.rs"]
pub(crate) mod table_view;
#[path = "tabular_authoring.rs"]
mod tabular_authoring;
#[path = "typed_json_binding.rs"]
mod typed_json_binding;
#[path = "typed_json_editor.rs"]
mod typed_json_editor;
#[path = "variables.rs"]
mod variables;
#[path = "web_connections.rs"]
mod web_connections;
#[path = "web_run.rs"]
mod web_run;
#[path = "window_frame.rs"]
pub(crate) mod window_frame;
#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "workflow_input_test.rs"]
mod workflow_input_test;
#[path = "workflow_manager.rs"]
mod workflow_manager;

actions!(
    studio,
    [
        Tab,
        BackTab,
        FocusWorkflow,
        OpenSettings,
        ChooseSetting,
        SearchCommands,
        FindStep,
        NextThreads,
        NextCommand,
        PreviousCommand,
        RunCommand,
        CheckDraft,
        SimulateDraft,
        RunInMemory,
        StepByStep,
        ToggleStop,
        RunUpToStep,
        OpenRunMenu,
        Fit,
        ResetZoom,
        ZoomIn,
        ZoomOut,
        Flowchart,
        OpenFileMenu,
        OpenLayout,
        ChooseMenu,
        NodeMenu,
        MoveEarlier,
        MoveLater,
        DeleteAction,
        DuplicateAction,
        RenameStep,
        CopySteps,
        CutSteps,
        PasteSteps,
        SelectAllSteps,
        MakeBlock,
        TakeApart,
        ToggleFold,
        ToggleActions,
        ReturnBranchCaller,
        ToggleProperties,
        ToggleFocus,
        NextRegion,
        PreviousRegion,
        AddLibraryResult,
        NextLibraryResult,
        PreviousLibraryResult,
        InsertAfter,
        EditMessage,
        ApplyMessage,
        ChooseResult,
        ActivateChoice,
        Submit,
        Dismiss,
        Undo,
        RedoIfEdit,
        NewWorkflow,
        Open,
        Save,
        SaveAs,
        Vertical,
        Horizontal,
        OneLine,
        Steps
    ]
);

/// Answers to the question before something is lost. `Msg::Discard` stands
/// beside `SAVE`; alone, the answer says what goes.
const SAVE: Msg = Msg::Source("Save", "Lưu");
const DISCARD: Msg = Msg::Source("Discard changes", "Bỏ thay đổi");

pub fn bind_keys(cx: &mut App) {
    results::bind_table_view_keys(cx);
    let context = Some("Studio");
    let canvas_keys = Some(
        "Studio && !CommandPalette && !ActionPicker && !NodeMenu && !StepMenu && !CanvasLayoutMenu && !CanvasZoomMenu && !FileMenu && !RunMenu && !MessageEditor && !LibraryQuery && !LibraryRow && !LibraryFamily && !VariablesTab && !TypedConditionSearch && !StepName",
    );
    // From a panel tab or collapse button these would edit a step out of context.
    // Navigation keys such as Alt+3 keep working there.
    let step_edits = canvas_keys.map(|keys| format!("{keys} && !PanelHeader"));
    let step_edits = step_edits.as_deref();
    let workspace = Some("Studio && !CommandPalette && !LibraryQuery");
    cx.bind_keys([
        KeyBinding::new("enter", ToggleProperties, Some("PropertiesTrigger")),
        KeyBinding::new("space", ToggleProperties, Some("PropertiesTrigger")),
        KeyBinding::new("enter", ToggleFocus, Some("FocusTrigger")),
        KeyBinding::new("space", ToggleFocus, Some("FocusTrigger")),
        KeyBinding::new("ctrl-alt-f", ToggleFocus, context),
        KeyBinding::new("f6", NextRegion, context),
        KeyBinding::new("shift-f6", PreviousRegion, context),
        KeyBinding::new("ctrl-b", ToggleActions, context),
        KeyBinding::new("ctrl-alt-b", ToggleProperties, context),
        KeyBinding::new("enter", ToggleActions, Some("LibraryTrigger")),
        KeyBinding::new("space", ToggleActions, Some("LibraryTrigger")),
        KeyBinding::new("enter", AddLibraryResult, Some("LibraryQuery > Input")),
        KeyBinding::new("down", NextLibraryResult, Some("LibraryQuery > Input")),
        KeyBinding::new("up", PreviousLibraryResult, Some("LibraryQuery > Input")),
        KeyBinding::new("down", NextLibraryResult, Some("LibraryRow")),
        KeyBinding::new("down", NextLibraryResult, Some("LibraryFamily")),
        KeyBinding::new("up", PreviousLibraryResult, Some("LibraryFamily")),
        KeyBinding::new("alt-right", ReturnBranchCaller, canvas_keys),
        KeyBinding::new("up", PreviousLibraryResult, Some("LibraryRow")),
        KeyBinding::new("f5", CheckDraft, context),
        // The older check with its simulation opens only from the review of a
        // draft. Its own tests come in directly.
        #[cfg(test)]
        KeyBinding::new("ctrl-alt-f5", SimulateDraft, context),
        KeyBinding::new("ctrl-f5", RunInMemory, context),
        KeyBinding::new("f10", StepByStep, context),
        KeyBinding::new("ctrl-f10", RunUpToStep, context),
        KeyBinding::new("ctrl-k", SearchCommands, context),
        KeyBinding::new("ctrl-f", FindStep, context),
        KeyBinding::new("enter", SearchCommands, Some("SearchTrigger")),
        KeyBinding::new("space", SearchCommands, Some("SearchTrigger")),
        KeyBinding::new("down", NextCommand, Some("CommandPalette")),
        KeyBinding::new("up", PreviousCommand, Some("CommandPalette")),
        KeyBinding::new("enter", RunCommand, Some("CommandPalette")),
        KeyBinding::new("tab", Tab, context),
        KeyBinding::new("shift-tab", BackTab, context),
        KeyBinding::new("a", InsertAfter, step_edits),
        KeyBinding::new("shift-f10", NodeMenu, canvas_keys),
        KeyBinding::new("alt-up", MoveEarlier, step_edits),
        KeyBinding::new("alt-down", MoveLater, step_edits),
        KeyBinding::new("delete", DeleteAction, step_edits),
        KeyBinding::new("ctrl-d", DuplicateAction, step_edits),
        KeyBinding::new("f2", RenameStep, step_edits),
        KeyBinding::new("enter", Submit, Some("StepName > PickerInput")),
        KeyBinding::new("escape", Dismiss, Some("StepName > PickerInput")),
        KeyBinding::new("ctrl-c", CopySteps, step_edits),
        KeyBinding::new("ctrl-x", CutSteps, step_edits),
        KeyBinding::new("ctrl-v", PasteSteps, step_edits),
        KeyBinding::new("ctrl-a", SelectAllSteps, step_edits),
        KeyBinding::new("ctrl-g", MakeBlock, step_edits),
        KeyBinding::new("ctrl-shift-g", TakeApart, step_edits),
        KeyBinding::new("ctrl-.", ToggleFold, step_edits),
        KeyBinding::new("f9", ToggleStop, step_edits),
        KeyBinding::new("enter", OpenSettings, Some("SettingsTrigger")),
        KeyBinding::new("space", OpenSettings, Some("SettingsTrigger")),
        KeyBinding::new("enter", ChooseSetting, Some("Appearance")),
        KeyBinding::new("space", ChooseSetting, Some("Appearance")),
        KeyBinding::new("tab", Tab, Some("Appearance")),
        KeyBinding::new("shift-tab", BackTab, Some("Appearance")),
        KeyBinding::new("escape", Dismiss, Some("Appearance")),
        KeyBinding::new("escape", Dismiss, Some("Results")),
        KeyBinding::new("ctrl-alt-f", ToggleFocus, Some("Results")),
        KeyBinding::new("f6", NextRegion, Some("Results")),
        KeyBinding::new("shift-f6", PreviousRegion, Some("Results")),
        KeyBinding::new("ctrl-b", ToggleActions, Some("Results")),
        KeyBinding::new("ctrl-alt-b", ToggleProperties, Some("Results")),
        KeyBinding::new("tab", Tab, Some("Results")),
        KeyBinding::new("shift-tab", BackTab, Some("Results")),
        KeyBinding::new("ctrl-k", SearchCommands, Some("Results")),
        KeyBinding::new("ctrl-f", FindStep, Some("Results")),
        KeyBinding::new("f5", CheckDraft, Some("Results")),
        #[cfg(test)]
        KeyBinding::new("ctrl-alt-f5", SimulateDraft, Some("Results")),
        KeyBinding::new("ctrl-f5", RunInMemory, Some("Results")),
        KeyBinding::new("ctrl-f5", RunInMemory, Some("CheckPanel")),
        KeyBinding::new("f10", StepByStep, Some("Results")),
        KeyBinding::new("ctrl-f10", RunUpToStep, Some("Results")),
        KeyBinding::new("ctrl-z", Undo, Some("Results")),
        KeyBinding::new("ctrl-shift-z", RedoIfEdit, Some("Results")),
        KeyBinding::new("ctrl-n", NewWorkflow, Some("Results")),
        KeyBinding::new("ctrl-o", Open, Some("Results")),
        KeyBinding::new("ctrl-s", Save, Some("Results")),
        KeyBinding::new("ctrl-shift-s", SaveAs, Some("Results")),
        KeyBinding::new("alt-1", Vertical, Some("Results")),
        KeyBinding::new("alt-2", Horizontal, Some("Results")),
        KeyBinding::new("alt-3", Steps, Some("Results")),
        KeyBinding::new("alt-4", OneLine, Some("Results")),
        KeyBinding::new("enter", FocusWorkflow, Some("WorkflowRail")),
        KeyBinding::new("space", FocusWorkflow, Some("WorkflowRail")),
        KeyBinding::new("enter", OpenFileMenu, Some("FileTrigger")),
        KeyBinding::new("space", OpenFileMenu, Some("FileTrigger")),
        KeyBinding::new("down", OpenFileMenu, Some("FileTrigger")),
        KeyBinding::new("enter", OpenRunMenu, Some("RunMenuTrigger")),
        KeyBinding::new("space", OpenRunMenu, Some("RunMenuTrigger")),
        KeyBinding::new("down", OpenRunMenu, Some("RunMenuTrigger")),
        KeyBinding::new("down", OpenLayout, Some("LayoutTrigger")),
        KeyBinding::new("enter", ChooseMenu, Some("CommandItem")),
        KeyBinding::new("space", ChooseMenu, Some("CommandItem")),
        KeyBinding::new("enter", EditMessage, Some("MessageValue")),
        KeyBinding::new("space", EditMessage, Some("MessageValue")),
        KeyBinding::new("enter", ApplyMessage, Some("MessageEditor > PickerInput")),
        KeyBinding::new("enter", ApplyMessage, Some("MessageApply")),
        KeyBinding::new("space", ApplyMessage, Some("MessageApply")),
        KeyBinding::new("escape", Dismiss, context),
        KeyBinding::new("escape", Dismiss, Some("DiskOpenNotice")),
        // GPUI resolves bindings before raw key listeners can see is_held.
        KeyBinding::new("escape", gpui::NoAction, Some("TableEscape")),
        KeyBinding::new("enter", ActivateChoice, Some("ActivateChoice")),
        KeyBinding::new("space", ActivateChoice, Some("ActivateChoice")),
        KeyBinding::new("enter", Submit, Some("PickerCommit")),
        KeyBinding::new("space", Submit, Some("PickerCommit")),
        KeyBinding::new("enter", Dismiss, Some("PickerCancel")),
        KeyBinding::new("space", Dismiss, Some("PickerCancel")),
        KeyBinding::new("enter", ChooseResult, Some("ActionSearch > Input")),
        KeyBinding::new("ctrl-enter", Submit, Some("SharedFieldEdit")),
        KeyBinding::new("enter", Submit, Some("ActionConfiguration > PickerInput")),
        KeyBinding::new("ctrl-z", Undo, workspace),
        KeyBinding::new("ctrl-shift-z", RedoIfEdit, step_edits),
        KeyBinding::new("ctrl-n", NewWorkflow, workspace),
        KeyBinding::new("ctrl-o", Open, workspace),
        KeyBinding::new("ctrl-s", Save, workspace),
        KeyBinding::new("ctrl-shift-s", SaveAs, workspace),
        KeyBinding::new("ctrl-0", ResetZoom, canvas_keys),
        KeyBinding::new("ctrl-=", ZoomIn, canvas_keys),
        KeyBinding::new("ctrl--", ZoomOut, canvas_keys),
        KeyBinding::new("f", Fit, canvas_keys),
        KeyBinding::new("t", NextThreads, canvas_keys),
        KeyBinding::new("alt-1", Vertical, workspace),
        KeyBinding::new("alt-2", Horizontal, workspace),
        KeyBinding::new("alt-3", Steps, workspace),
        KeyBinding::new("alt-4", OneLine, workspace),
        KeyBinding::new("alt-3", Steps, Some("LibraryQuery")),
        KeyBinding::new("escape", Dismiss, Some("Home")),
        KeyBinding::new("ctrl-k", SearchCommands, Some("Home")),
        KeyBinding::new("ctrl-n", NewWorkflow, Some("Home")),
        KeyBinding::new("ctrl-o", Open, Some("Home")),
        KeyBinding::new("ctrl-shift-o", drop_files::CompareFiles, Some("Home")),
        KeyBinding::new("tab", Tab, Some("Home")),
        KeyBinding::new("shift-tab", BackTab, Some("Home")),
        KeyBinding::new("down", NextCommand, Some("Home")),
        KeyBinding::new("up", PreviousCommand, Some("Home")),
        KeyBinding::new("right", home::Right, Some("Home")),
        KeyBinding::new("left", home::Left, Some("Home")),
        KeyBinding::new("ctrl-enter", home::RunHere, Some("Home")),
        KeyBinding::new("down", NextCommand, Some("HomeSearch > Input")),
        KeyBinding::new("up", PreviousCommand, Some("HomeSearch > Input")),
        KeyBinding::new("enter", Submit, Some("HomeSearch > Input")),
    ]);
}

// Resolve static notices at display time, so switching languages never
// leaves the initial sample hint or a permission warning in the old locale.
// Recorded file details and external diagnostics are immutable snapshots.
enum Notice {
    Label(Msg),
    ReadOnlyTest,
    Detail(SharedString),
    /// The window shows it already. This is for a screen reader.
    Heard(SharedString),
    PortableSplitComplete {
        count: usize,
    },
}

enum SaveRequest {
    Standard,
    ChooseDestination,
    ChooseDestinationFromFind(Rc<workflow_manager::FindSaveAsOrigin>),
    ExistingPathOnly,
}

type AfterSave = Box<dyn FnOnce(&mut Studio, &mut Window, &mut Context<Studio>)>;
type AfterReplacementAbort =
    Box<dyn FnOnce(&mut Studio, ReplacementAbort, &mut Window, &mut Context<Studio>)>;

enum ReplacementAbort {
    PromptCancelled,
    SaveAsCancelled,
    SaveAsOccupied,
}

enum ReplacementRecovery {
    PromptOnly(AfterSave),
    PromptOrSaveAsNoCommit(AfterReplacementAbort),
}

// The pinned GPUI TestPlatform does not expose a writable OS text scale.
#[cfg(test)]
struct StudioHeaderTestScale(f32);

#[cfg(test)]
impl gpui::Global for StudioHeaderTestScale {}

#[derive(Clone)]
struct DraftPin {
    session: Rc<()>,
    revision: u64,
    orientation: Orientation,
}

impl PartialEq for DraftPin {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.session, &other.session)
            && self.revision == other.revision
            && self.orientation == other.orientation
    }
}

impl DraftPin {
    fn current(studio: &Studio) -> Option<Self> {
        let draft = studio.document.editable()?;
        Some(Self::for_draft(&studio.document_session, draft))
    }

    fn for_draft(session: &Rc<()>, draft: &Draft) -> Self {
        Self {
            session: session.clone(),
            revision: draft.document().revision(),
            orientation: draft.direction(),
        }
    }

    fn matches_draft(&self, session: &Rc<()>, draft: &Draft) -> bool {
        Rc::ptr_eq(&self.session, session)
            && self.revision == draft.document().revision()
            && self.orientation == draft.direction()
    }

    /// The steps are the same. The flowchart can be turned meanwhile.
    fn same_steps(&self, studio: &Studio) -> bool {
        studio.document.editable().is_some_and(|draft| {
            Rc::ptr_eq(&self.session, &studio.document_session)
                && self.revision == draft.document().revision()
        })
    }

    fn matches(&self, studio: &Studio) -> bool {
        studio
            .document
            .editable()
            .is_some_and(|draft| self.matches_draft(&studio.document_session, draft))
    }
}

pub struct Studio {
    document: Document,
    document_session: Rc<()>,
    tabular_metadata: Option<tabular_authoring::AttachedTabularMetadata>,
    known_columns: tabular_authoring::KnownColumns,
    named_tables: tabular_authoring::NamedTables,
    given_columns: tabular_authoring::given::GivenColumns,
    /// The open form recalled columns. Closing it takes them back.
    looked: Option<tabular_authoring::Look>,
    /// The system dialog that asks for the file with column names, and then
    /// the reading of that file. Both outlive the Studio dialog that asked.
    header_dialog: Option<variables::HeaderDialog>,
    recent_workflows: Vec<PathBuf>,
    recent_history: workflow_manager::RecentHistory,
    file_busy: bool,
    web_manager: Option<Entity<web_connections::Manager>>,
    web_catalog: web_connections::Snapshot,
    result_export: result_export::Job,
    // A pending Open owns file_busy until its own reply releases it. If a
    // future handoff retires Open early, it must clear this lease first.
    open_file_request: Option<Rc<()>>,
    opening: Option<ui_disk::Opening>,
    disk_readers: ui_disk::Readers,
    open_notice_focus: FocusHandle,
    close_open_notice_focus: FocusHandle,
    read_only_controls: [FocusHandle; 3],
    disk_check: Rc<()>,
    disk_conflict: Option<disk_conflict::DiskConflict>,
    /// Height of the "Check again" notices in the current frame.
    recheck_height: std::cell::Cell<f32>,
    /// What the notice about the file on the disk takes above the workbench.
    conflict_height: std::cell::Cell<f32>,
    focus: FocusHandle,
    search_trigger: FocusHandle,
    /// We draw the window buttons ourselves. Tests can ask for either form.
    own_frame: bool,
    painted_title: String,
    bar_height: std::cell::Cell<f32>,
    palette: Option<palette::Palette>,
    home: Option<home::Home>,
    /// Recent previews while Home is closed.
    home_facts: HashMap<PathBuf, home::Fact>,
    /// The program has just started: there is no workflow to go back to.
    nothing_open: bool,
    drop_visit: Option<drop_files::Visit>,
    drop_hint: Option<drop_files::Hint>,
    /// A run that asks nothing is on its way.
    unasked: Option<dropped_run::Unasked>,
    /// What the run log knows this version of the workflow by.
    body_seen: RefCell<Option<(DraftPin, Option<u64>)>>,
    subflow_refused: Option<subflow_make::Refused>,
    /// The card of Home that grows into this workflow, or takes it back.
    zoom: Option<home::Zoom>,
    zooms: usize,
    drop_chooser: Option<Rc<()>>,
    compare_files_focus: FocusHandle,
    settings: Option<settings::Settings>,
    #[cfg(test)]
    lab_run: Option<lab_run::Run>,
    live_presentation: Option<live_presentation::Panel>,
    wave_k_observation: Option<crate::wave_k_presentation::LabObservation>,
    floating_window: floating_window::Slot,
    floating_close_watch: Option<gpui::Subscription>,
    #[cfg(test)]
    mounted_lab_stop: Option<lab_stop::MountedStop>,
    #[cfg(test)]
    pending_lab_stop: Option<lab_stop::PendingRestore>,
    #[cfg(test)]
    retired_lab_stop: bool,
    test_panel: Option<draft_test::Panel>,
    log_recheck: Option<draft_test::LogRecheck>,
    check: check::Check,
    data: data_page::DataPage,
    variables: Option<variables::Variables>,
    check_list: Option<right_side::Instead>,
    flow_summary_focus: FocusHandle,
    binding_lens: Option<binding_lens::Panel>,
    binding_scroll: binding_lens::Anchors,
    step_details: file_form::StepDetails,
    properties_menu: FocusHandle,
    properties_menu_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    debugger: Option<debugger::Panel>,
    test_trigger: FocusHandle,
    runtime_run_trigger: FocusHandle,
    run_menu_trigger: FocusHandle,
    in_memory: Option<in_memory_run::Panel>,
    python_choice: python_choice::Choice,
    #[cfg(test)]
    fake_python: Option<python_run::LocalHost>,
    #[cfg(test)]
    fake_web: Option<web_run::FakeWeb>,
    /// How long the disk takes to answer about a file.
    #[cfg(test)]
    fake_slow_disk: std::time::Duration,
    #[cfg(test)]
    fake_slow_preview: Option<(PathBuf, std::time::Duration)>,
    /// Native Read CSV choices attached to steps in this open workflow.
    read_file_choices: HashMap<Id, lensweft_runtime::RememberedFile>,
    /// The last run that ended, until the next one starts.
    results: Option<results::Results>,
    /// The view Results shows in place of the flowchart or the steps.
    in_memory_generation: u64,
    python_trial: bool,
    run_list: Option<run_list::RunList>,
    /// What the user answered before the last run, by the id of the question.
    last_answers: HashMap<Id, (lensweft_editor::Scalar, String)>,
    own_runs: run_list::OwnRuns,
    /// When the user left a run that gave no report.
    run_left: Option<std::time::Instant>,
    run_key: Option<in_memory_run::RunPress>,
    run_log: Option<Rc<crate::run_log::Keeper>>,
    comfortable: bool,
    locale: Locale,
    layout_trigger: FocusHandle,
    subflow_canvas: Option<subflow_canvas::Visit>,
    /// Where a run stops, kept on this computer.
    marks_kept: stop_marks::Kept,
    faces: faces::Faces,
    card_data: RefCell<Option<Rc<subflow_card::CardData>>>,
    open_subflow_focus: FocusHandle,
    smart_layout_preview: Option<smart_layout_preview::Preview>,
    camera_focus: FocusHandle,
    strip_focus: FocusHandle,
    strip_cursor: Option<(DraftPin, usize)>,
    focus_trigger: FocusHandle,
    menu_items: [FocusHandle; commands::MENU_ROOM],
    menu_scroll: ScrollHandle,
    zoom_has_overview: Cell<bool>,
    file_trigger: FocusHandle,
    navigation: camera::Navigation,
    camera: Camera,
    menu: Option<Menu>,
    place_menu: Option<place_menu::PlaceMenu>,
    node_menu: Option<(crate::model::ActionTarget, Bounds<Pixels>)>,
    step_menu_focus: FocusHandle,
    steps_focus: FocusHandle,
    picker: Option<Picker>,
    step_form: step_shown::StepForm,
    message_focus: FocusHandle,
    condition_focus: FocusHandle,
    typed_condition_editor: Option<typed_condition_editor::TypedConditionEditor>,
    typed_condition_opener_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    scope_disclosure: properties_scope::Disclosure,
    file_focus: [FocusHandle; binding_lens::FIELDS],
    edit_all_focus: FocusHandle,
    /// Where a press closed an inline field, for the control under it.
    inline_left: Option<Point<Pixels>>,
    /// The press that `follow_inline_press` has already acted on.
    inline_followed: Option<Point<Pixels>>,
    inline_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    loop_focus: [FocusHandle; 2],
    try_focus: try_step::TryFocus,
    edit_all_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    property: Option<MessageEdit>,
    typed_json_edit: Option<typed_json_editor::Edit>,
    typed_json_focus: FocusHandle,
    typed_json_path_focus: FocusHandle,
    scroll: ScrollHandle,
    library_pressed: bool,
    landing: Option<library::landing::Landing>,
    reorder: Option<reorder::Press>,
    canvas_controls: RefCell<HashMap<String, CanvasControl>>,
    step_box: Option<step_box::StepBox>,
    step_name: Option<step_name::StepName>,
    /// The steps of the last Copy or Cut. They never leave this window.
    copied_steps: Option<lensweft_editor::CopiedSteps>,
    /// They look for their place now.
    placing: Option<paste_places::Placing>,
    steps_scroll_rows: RefCell<Option<steps_projection::ScrollRows>>,
    dark: bool,
    /// The person has not chosen dark or light, so a change of the system's
    /// colours is taken over at once.
    follows_system_theme: bool,
    library_search: ActionSearch,
    /// Also show actions that this version cannot run.
    library_show_all: bool,
    /// The row last chosen by a press or by the keyboard.
    library_selected: Option<(&'static str, u32)>,
    /// The action whose plus is under the pointer.
    library_aim: Option<(&'static str, u32)>,
    /// The row that holds the keyboard, and the place on the canvas where a
    /// step would go now. Both are settled once for each draw.
    library_held: Option<(&'static str, u32)>,
    library_goes: Option<String>,
    library_scroll: ScrollHandle,
    library_rows: HashMap<(&'static str, u32), FocusHandle>,
    library_families: library::Families,
    library_trigger: FocusHandle,
    workbench: State,
    preferences: Option<preferences::Store>,
    startup_prefs: preferences::Startup,
    separators: [FocusHandle; 3],
    last_width: i32,
    last_height: i32,
    drag_start: Point<Pixels>,
    choices: choices::Choices,
    sheet: results_sheet::Sheet,
    /// The reader chose the plain table over the differences. It holds while
    /// the app is open.
    plain_comparison: bool,
    /// The table whose name is under the pointer. Only its thread is lit.
    lit_table: Option<Id>,
    properties_trigger: FocusHandle,
    /// What had the keyboard in the last frame, and whether a press gave it.
    focus_seen: (Option<FocusHandle>, bool),
    actions_tab: FocusHandle,
    before_focus: Option<(FocusHandle, Option<Panel>)>,
    before_focus_drawer: Option<Side>,
    /// The card whose step was opened in the panel that lies over the canvas.
    drawer_from: Option<FocusHandle>,
    panel_focus: [FocusHandle; 2],
    status: Notice,
    notice_epoch: u64,
    /// The open form had rows or code beside its fields at the last frame.
    form_was_wide: bool,
    toast: shell_bar::Toast,
    error: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Node,
    File,
    Layout,
    Zoom,
    /// More for the step that Properties shows.
    Step,
    /// The empty canvas, or the line between two steps.
    Place,
    /// The other ways to run.
    Run,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    Actions,
    Properties,
}

enum NodePresentation {
    Step {
        index: usize,
        depth: usize,
        columns: steps_place::Columns,
        /// In a branch that the last run did not take.
        quiet: bool,
        /// How many digits the number of the last step has.
        digits: usize,
    },
    Flow {
        values: bool,
        width: f32,
        scale: f32,
        ordinal: usize,
        /// In a branch that the last run did not take.
        passed: bool,
        /// Farther from the window than [`AWAY`].
        away: bool,
    },
}

/// Cards this far outside the window are drawn already, so that scrolling
/// always meets a whole card.
const AWAY: f32 = 160.;

struct JsonTextEditPin {
    // A new Open may reuse workflow, revision and node IDs.
    session: Rc<()>,
    output: Id,
    _staged_syntax_watch: gpui::Subscription,
    navigation: JsonEditorNavigation,
}

struct JsonEditorNavigation {
    jump: FocusHandle,
    jump_scroll: gpui::ScrollAnchor,
    input_scroll: gpui::ScrollAnchor,
}

#[path = "log_parts.rs"]
mod log_parts;

struct MessageEdit {
    log: Option<log_parts::Editor>,
    // The existing Log route has no Parse JSON binding pin.
    json: Option<JsonTextEditPin>,
    file_info: Option<file_info_properties::Edit>,
    standalone_repair: Option<draft_test::StandaloneRepairReturn>,
    cancel: FocusHandle,
    apply: FocusHandle,
    target: BindingTarget,
    input: Entity<TextInput>,
    error: Option<&'static str>,
}

enum Phase {
    Search(Rc<ActionSearch>),
    Bindings(Box<BindingForm>),
    Configure(&'static Entry, Box<log_parts::Insert>),
    Loop(Box<loop_form::LoopForm>),
    Call(Box<call_form::CallForm>),
}

struct Picker {
    target: Target,
    restore_focus: Option<FocusHandle>,
    restore_panel: Option<Panel>,
    phase: Phase,
    results: HashMap<(&'static str, u32), FocusHandle>,
    results_scroll: ScrollHandle,
    filter: Filter,
    group: FocusHandle,
    family_menu_open: bool,
    /// Also the actions that cannot run yet, as in the Actions panel.
    show_all: bool,
    action_preview: Option<Rc<picker_action_preview::ActionPreview>>,
    configuration_return: Option<Rc<picker_search_navigation::ConfigurationReturn>>,
    saved_table:
        Option<lensweft_editor::workflow::column_identity::authoring_provider::SavedTableTarget>,
    /// The table a new table step reads, when the user chose another one.
    table_choice: Option<Id>,
    table_choice_focus: FocusHandle,
    predicate: Option<predicate_picker::PredicatePicker>,
    /// The form of a step on a table, in place of the popup.
    table_form: Option<table_form::TableForm>,
    grouping: Option<grouping_picker::GroupingPicker>,
    grouping_offer_focus: FocusHandle,
    grouping_offer_epoch: std::cell::RefCell<Option<Rc<grouping_picker::Offer>>>,
    predicate_offer_focus: [FocusHandle; 7],
    predicate_offer_epoch: std::cell::RefCell<[Option<Rc<predicate_picker::Offer>>; 7]>,
    columns_offer_focus: FocusHandle,
    columns_offer_epoch: std::cell::RefCell<Option<Rc<predicate_picker::ColumnsOffer>>>,
    form_menu: FocusHandle,
    form_menu_open: bool,
    preview_edit_search: FocusHandle,
    show_every: FocusHandle,
    widen_search: FocusHandle,
    standalone_repair: Option<draft_test::StandaloneRepairReturn>,
    cancel: FocusHandle,
    submit: FocusHandle,
    leaving: form_leaving::Leaving,
    error: Option<&'static str>,
}

impl Focusable for Phase {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self {
            Self::Search(search) => search.focus_handle(cx),
            Self::Bindings(form) => form.first_focus(cx),
            Self::Configure(_, form) => form.input.focus_handle(cx),
            Self::Loop(form) => form.first_focus(cx),
            Self::Call(form) => form.first_focus(),
        }
    }
}

impl Picker {
    fn searching(&self) -> bool {
        !self.authorizing_tabular_insert() && matches!(self.phase, Phase::Search(_))
    }

    /// Nothing is chosen in it yet.
    fn only_searches(&self) -> bool {
        self.searching() && self.action_preview.is_none()
    }

    /// A loop form without any list has nothing to add.
    fn offers_commit(&self) -> bool {
        !matches!(&self.phase, Phase::Loop(form) if !form.ready())
    }

    fn authorizing_tabular_insert(&self) -> bool {
        self.predicate.is_some() || self.table_form.is_some() || self.grouping.is_some()
    }

    fn value(&self, cx: &App) -> SharedString {
        match &self.phase {
            Phase::Search(search) => search.value(cx),
            Phase::Bindings(_) | Phase::Loop(_) | Phase::Call(_) => "".into(),
            Phase::Configure(_, form) => form.input.read(cx).value().to_owned().into(),
        }
    }

    fn is_composing(&self, cx: &App) -> bool {
        if let Some(form) = &self.table_form {
            return form.is_composing(cx);
        }
        if let Some(predicate) = &self.predicate {
            return predicate.is_composing(cx);
        }
        match &self.phase {
            Phase::Search(search) => search.is_composing(cx),
            Phase::Bindings(form) => form.composing(cx),
            Phase::Configure(_, form) => form.input.read(cx).is_composing(),
            Phase::Loop(form) => form.is_composing(cx),
            Phase::Call(form) => form.is_composing(cx),
        }
    }

    fn field(&self) -> AnyElement {
        match &self.phase {
            Phase::Bindings(_) | Phase::Configure(..) | Phase::Loop(_) | Phase::Call(_) => {
                unreachable!("configuration fields render together")
            }
            Phase::Search(search) => search
                .field(self.filter.locale, "lensweft.action-picker.search")
                .into_any_element(),
        }
    }

    fn result_focus(&self, entry: &Entry) -> &FocusHandle {
        &self.results[&(entry.id, entry.version)]
    }

    fn available(&self, cx: &App) -> Option<&'static Entry> {
        if !self.searching() {
            return None;
        }
        self.search_results(cx)
            .into_iter()
            .find(|entry| entry.can_insert())
    }
}

#[derive(Clone)]
struct CanvasControl {
    node: Option<lensweft_editor::Id>,
    focus: FocusHandle,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    drawn: bool,
    /// Where a step goes that is added or pasted here.
    target: Option<Target>,
}

type DistantControl = (Rc<Cell<Bounds<Pixels>>>, Bounds<Pixels>);

impl CanvasControl {
    fn new(node: Option<&lensweft_editor::Id>, focus: FocusHandle) -> Self {
        Self {
            node: node.cloned(),
            focus,
            bounds: Rc::default(),
            drawn: false,
            target: None,
        }
    }
}

fn system_is_dark(window: &Window) -> bool {
    matches!(
        window.appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

impl Studio {
    #[cfg(test)]
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_preferences(window, cx, preferences::Store::local())
    }

    #[cfg(test)]
    pub(crate) fn with_preferences(
        window: &mut Window,
        cx: &mut Context<Self>,
        mut source: Result<preferences::Store, ()>,
    ) -> Self {
        if let Ok(store) = &mut source {
            store.initial = Some(window.window_bounds());
        }
        let mut studio = Self::with_defaults(window, cx);
        studio.attach_preferences(source, cx);
        studio
    }

    pub(crate) fn with_defaults(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let dark = system_is_dark(window);
        ui::init_studio_kit(cx);
        ui::apply_theme(dark, cx);
        cx.observe_window_appearance(window, |this, window, cx| {
            this.system_theme_changed(system_is_dark(window), cx);
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.observe_window_bounds(window, Self::viewport_changed)
            .detach();
        cx.on_text_scale_factor_change(|cx| cx.refresh_windows())
            .detach();
        cx.on_focus_lost(window, Self::keep_keys_alive).detach();
        // Initial activation is not a return from another application. Only
        // probe after a real loss of focus, once per inactive interval.
        let returning = Cell::new(false);
        cx.observe_window_activation(window, move |this, window, cx| {
            if window.is_window_active() {
                this.settle_one_run(window, cx);
                if returning.replace(false) {
                    this.check_disk(window, cx);
                    this.refresh_document_connections(cx);
                    if this.home.is_some()
                        && this.in_memory.is_none()
                        && this.subflow_canvas.is_none()
                        && this.smart_layout_preview.is_none()
                    {
                        this.look_at_recents(window, cx);
                    }
                }
            } else {
                returning.set(true);
                this.disk_check = Rc::new(());
                this.cancel_navigation();
                this.cancel_resize();
                // The release of a held key goes to the other window.
                this.sheet.table_escape_down = false;
                cx.notify();
                cx.stop_active_drag(window);
                this.close_menu(window, cx);
            }
        })
        .detach();
        #[cfg(test)]
        cx.observe_window_visibility(window, |s, visibility, w, c| {
            if !visibility.is_visible() {
                s.lose_hidden_studio_lab_stop(w, c);
            }
        })
        .detach();
        let studio = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            studio
                .update(cx, |this, cx| {
                    #[cfg(test)]
                    if this.lab_summary_guarded() {
                        return false;
                    }
                    this.should_close(window, cx)
                })
                .unwrap_or(true)
        });
        let binding_scroll = binding_lens::Anchors::new();
        Self {
            preferences: None,
            startup_prefs: Default::default(),
            separators: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            document: Document::Editable(Box::new(Draft::sample())),
            document_session: Rc::new(()),
            tabular_metadata: None,
            known_columns: Default::default(),
            named_tables: Default::default(),
            given_columns: Default::default(),
            looked: None,
            header_dialog: None,
            recent_workflows: Vec::new(),
            recent_history: Default::default(),
            file_busy: false,
            web_manager: None,
            web_catalog: Default::default(),
            result_export: result_export::Job::default(),
            open_file_request: None,
            opening: None,
            disk_readers: Default::default(),
            open_notice_focus: cx.focus_handle().tab_stop(true),
            close_open_notice_focus: cx.focus_handle().tab_stop(true),
            read_only_controls: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            disk_check: Rc::new(()),
            disk_conflict: None,
            recheck_height: std::cell::Cell::default(),
            conflict_height: std::cell::Cell::default(),
            focus,
            search_trigger: cx.focus_handle().tab_stop(true),
            own_frame: window_frame::PAINTED,
            painted_title: String::new(),
            bar_height: std::cell::Cell::new(metrics::BAR),
            palette: None,
            home: None,
            home_facts: HashMap::new(),
            nothing_open: false,
            drop_visit: None,
            drop_hint: None,
            unasked: None,
            body_seen: RefCell::default(),
            subflow_refused: None,
            zoom: None,
            zooms: 0,
            drop_chooser: None,
            compare_files_focus: cx.focus_handle().tab_stop(true),
            settings: None,
            #[cfg(test)]
            lab_run: None,
            live_presentation: None,
            wave_k_observation: None,
            floating_window: Default::default(),
            floating_close_watch: None,
            #[cfg(test)]
            mounted_lab_stop: None,
            #[cfg(test)]
            pending_lab_stop: None,
            #[cfg(test)]
            retired_lab_stop: false,
            test_panel: None,
            log_recheck: None,
            check: check::Check::new(cx),
            data: Default::default(),
            variables: None,
            check_list: None,
            flow_summary_focus: cx.focus_handle().tab_stop(true),
            binding_lens: None,
            binding_scroll,
            step_details: None,
            properties_menu: cx.focus_handle().tab_stop(true),
            properties_menu_bounds: Rc::default(),
            debugger: None,
            test_trigger: cx.focus_handle().tab_stop(true),
            runtime_run_trigger: cx.focus_handle().tab_stop(true),
            run_menu_trigger: cx.focus_handle().tab_stop(true),
            in_memory: None,
            python_choice: python_choice::Choice::new(cx),
            #[cfg(test)]
            fake_python: None,
            #[cfg(test)]
            fake_web: None,
            #[cfg(test)]
            fake_slow_disk: std::time::Duration::ZERO,
            #[cfg(test)]
            fake_slow_preview: None,
            results: None,
            in_memory_generation: 0,
            python_trial: false,
            run_list: None,
            last_answers: HashMap::new(),
            read_file_choices: HashMap::new(),
            own_runs: Default::default(),
            run_left: None,
            run_key: None,
            run_log: None,
            comfortable: false,
            locale: Locale::En,
            layout_trigger: cx.focus_handle().tab_stop(true),
            subflow_canvas: None,
            marks_kept: stop_marks::Kept::default(),
            faces: faces::Faces::new(cx),
            card_data: RefCell::default(),
            open_subflow_focus: cx.focus_handle().tab_stop(true),
            smart_layout_preview: None,
            camera_focus: cx.focus_handle(),
            strip_focus: cx.focus_handle().tab_stop(true),
            strip_cursor: None,
            focus_trigger: cx.focus_handle().tab_stop(true),
            menu_items: std::array::from_fn(|_| cx.focus_handle()),
            menu_scroll: ScrollHandle::new(),
            zoom_has_overview: Cell::new(false),
            file_trigger: cx.focus_handle().tab_stop(true),
            navigation: Default::default(),
            camera: Camera::default(),
            menu: None,
            node_menu: None,
            place_menu: None,
            step_menu_focus: cx.focus_handle().tab_stop(true),
            steps_focus: cx.focus_handle().tab_stop(true),
            picker: None,
            step_form: step_shown::StepForm::new(cx),
            message_focus: cx.focus_handle().tab_stop(true),
            condition_focus: cx.focus_handle().tab_stop(true),
            typed_condition_editor: None,
            typed_condition_opener_bounds: Rc::default(),
            scope_disclosure: properties_scope::Disclosure::new(cx),
            file_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            inline_left: None,
            inline_followed: None,
            inline_bounds: Rc::default(),
            edit_all_focus: cx.focus_handle().tab_stop(true),
            loop_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            try_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            edit_all_bounds: Rc::default(),
            property: None,
            typed_json_edit: None,
            typed_json_focus: cx.focus_handle().tab_stop(true),
            typed_json_path_focus: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
            library_pressed: false,
            landing: None,
            reorder: None,
            canvas_controls: RefCell::default(),
            copied_steps: None,
            placing: None,
            step_box: None,
            step_name: None,
            steps_scroll_rows: RefCell::default(),
            dark,
            follows_system_theme: true,
            library_search: ActionSearch::new(window, cx),
            library_show_all: false,
            library_selected: None,
            library_aim: None,
            library_held: None,
            library_goes: None,
            library_scroll: ScrollHandle::new(),
            library_rows: Filter::default()
                .results("")
                .into_iter()
                .filter(|entry| entry.can_insert())
                .map(|entry| ((entry.id, entry.version), cx.focus_handle().tab_stop(true)))
                .collect(),
            library_families: library::Families::new(cx),
            library_trigger: cx.focus_handle().tab_stop(true),
            workbench: State::default(),
            last_width: adaptive::viewport(window).0,
            last_height: adaptive::viewport(window).1,
            drag_start: Point::default(),
            choices: Default::default(),
            sheet: results_sheet::Sheet::new(cx),
            plain_comparison: false,
            lit_table: None,
            properties_trigger: cx.focus_handle().tab_stop(true),
            focus_seen: (None, false),
            actions_tab: cx.focus_handle().tab_stop(true),
            before_focus: None,
            before_focus_drawer: None,
            drawer_from: None,
            panel_focus: [cx.focus_handle(), cx.focus_handle()],
            status: Notice::Label(Msg::SampleHint),
            notice_epoch: 0,
            form_was_wide: false,
            toast: Default::default(),
            error: false,
        }
    }

    fn theme(&self) -> Theme {
        if self.dark { Theme::DARK } else { Theme::LIGHT }
    }

    fn status_text(&self) -> SharedString {
        match &self.status {
            Notice::Label(key) => self.locale.label(*key).into(),
            Notice::ReadOnlyTest => format!(
                "{} · {}",
                palette::Command::Test.label(self.locale),
                self.locale.label(Msg::WorkflowReadOnly)
            )
            .into(),
            Notice::Detail(text) | Notice::Heard(text) => text.clone(),
            Notice::PortableSplitComplete { count } => self
                .locale
                .format(Pattern::PortableSplitComplete { count: *count })
                .into(),
        }
    }

    fn document_status(&self) -> String {
        let text = match self.document.editable() {
            Some(draft) => {
                let state = if draft.is_dirty() {
                    self.locale.label(Msg::UnsavedChanges)
                } else if let Some(state) = self.disk_conflict_state() {
                    self.locale.label(state)
                } else if draft.path().is_some() {
                    self.locale.label(Msg::NoChanges)
                } else {
                    self.locale.label(Msg::UnsavedSample)
                };
                self.locale.format(Pattern::DocumentState {
                    state,
                    revision: draft.document().revision(),
                })
            }
            None => self.locale.label(Msg::ReadOnly).into(),
        };
        if let Some(warning) = self.excel_session_warning() {
            format!("{text} · {warning}")
        } else {
            text
        }
    }

    fn excel_session_warning(&self) -> Option<&'static str> {
        let draft = self.document.editable()?;
        (draft
            .document()
            .variables()
            .iter()
            .any(|var| var.ty == lensweft_editor::Scalar::ExcelSession)
            && lensweft_editor::workflow::excel_session_lifecycle::check_excel_sessions(
                draft.document(),
            )
            .is_ok_and(|summary| !summary.unclosed_session_ids().is_empty()))
        .then(|| {
            self.locale.label(Msg::Source(
                "Excel draft has an unclosed workbook session.",
                "Bản nháp Excel còn phiên sổ làm việc chưa đóng.",
            ))
        })
    }

    fn set_notice(&mut self, key: Msg, error: bool) {
        self.status = Notice::Label(key);
        self.notice_epoch += 1;
        self.error = error;
    }

    /// What the chosen card and the form show already. A screen reader says it,
    /// and nothing lies over the workflow.
    fn set_heard(&mut self, key: Msg) {
        self.status = Notice::Heard(self.locale.label(key).into());
        self.notice_epoch += 1;
        self.error = false;
    }

    fn set_status(&mut self, status: impl Into<SharedString>, error: bool) {
        self.status = Notice::Detail(status.into());
        self.notice_epoch += 1;
        self.error = error;
    }

    fn editing_child(&self) -> bool {
        self.subflow_canvas
            .as_ref()
            .is_some_and(subflow_canvas::Visit::editing)
    }

    fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.file_busy || self.holds_close_for_save(window, cx) {
            return false;
        }
        self.abandon_open();
        cx.notify();
        // Keep staged child text until the user explicitly applies or cancels.
        if self.editing_child() {
            return false;
        }
        // Close belongs to the parent. Leave the visit before
        // checking pending Data and before offering the normal Save action.
        if self.subflow_canvas.take().is_some() {
            window.focus(&self.open_subflow_focus, cx);
            cx.notify();
        }
        // A refused value stays pending, so the question below still asks.
        self.leave_inline(window, cx);
        let refused = !self.keep_saved_value(window, cx);
        self.leave_step_form(window, cx);
        let pending_input = self.picker.as_ref().is_some_and(|picker| {
            matches!(
                picker.phase,
                Phase::Bindings(_) | Phase::Loop(_) | Phase::Call(_)
            ) || picker.predicate.is_some()
                || picker.grouping.is_some()
                || picker.table_form.is_some()
                || !picker.searching() && (picker.is_composing(cx) || !picker.value(cx).is_empty())
        });
        // An empty search or an untouched form holds nothing, and would only
        // stand in the way of saving.
        if self.picker.is_some() && !pending_input {
            self.close_picker(window, cx);
        }
        let pending_input = pending_input || refused || self.typed_json_edit.is_some();
        if self.property.is_none()
            && self.variables.is_none()
            && !pending_input
            && !self.document.editable().is_some_and(Draft::is_dirty)
        {
            self.save_placement(window, cx);
            return true;
        }
        // What stands in an open form is not in the workflow yet, so saving the
        // file would not keep it.
        let whole = self.property.is_none() && self.variables.is_none() && !pending_input;
        self.confirm_discard(
            self.locale.label(Msg::CloseDiscard),
            whole,
            window,
            cx,
            |this, window, cx| {
                this.save_placement(window, cx);
                window.remove_window();
            },
        );
        false
    }

    fn confirm_discard(
        &mut self,
        message: &str,
        offer_save: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        discard: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.confirm_discard_with_recovery(
            message,
            offer_save,
            window,
            cx,
            discard,
            ReplacementRecovery::PromptOnly(Box::new(|_, _, _| {})),
        );
    }

    fn confirm_discard_with_recovery(
        &mut self,
        message: &str,
        offer_save: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        discard: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        recovery: ReplacementRecovery,
    ) {
        if self.editing_child() {
            return;
        }
        self.cancel_resize();
        self.file_busy = true;
        cx.notify();
        let mut buttons = vec![
            PromptButton::cancel(self.locale.label(Msg::Cancel)),
            PromptButton::new(self.locale.label(DISCARD)),
        ];
        let pin = offer_save.then(|| DraftPin::current(self)).flatten();
        let save;
        let (message, hint) = if pin.is_some() {
            buttons[1] = PromptButton::new(self.locale.label(Msg::Discard));
            buttons.push(PromptButton::new(self.locale.label(SAVE)));
            let title = self.document.title();
            save = match self.locale {
                Locale::En => format!("Save {title}?"),
                Locale::Vi => format!("Lưu {title}?"),
            };
            let hint = Msg::Source(
                "Your last changes are not saved yet.",
                "Các thay đổi gần nhất chưa được lưu.",
            );
            (save.as_str(), hint)
        } else {
            (message, Msg::DiscardHint)
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            message,
            Some(self.locale.label(hint)),
            &buttons,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let choice = answer.await.ok();
            this.update_in(cx, |this, window, cx| {
                this.file_busy = false;
                if pin.as_ref().is_some_and(|pin| !pin.matches(this)) {
                    this.report_stale_document_action();
                } else {
                    match choice {
                        Some(1) => discard(this, window, cx),
                        Some(2) if pin.is_some() => {
                            let on_no_commit = match recovery {
                                ReplacementRecovery::PromptOnly(_) => None,
                                ReplacementRecovery::PromptOrSaveAsNoCommit(restore) => {
                                    Some(restore)
                                }
                            };
                            let _ = this.save_file_then(
                                SaveRequest::Standard,
                                Some(Box::new(discard)),
                                on_no_commit,
                                window,
                                cx,
                            );
                        }
                        Some(0) => {
                            this.set_notice(Msg::KeptChanges, false);
                            match recovery {
                                ReplacementRecovery::PromptOnly(restore) => {
                                    restore(this, window, cx)
                                }
                                ReplacementRecovery::PromptOrSaveAsNoCommit(restore) => {
                                    restore(this, ReplacementAbort::PromptCancelled, window, cx);
                                }
                            }
                        }
                        _ => this.set_notice(Msg::KeptChanges, false),
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn open_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_workflow_file(window, cx, |this, result, w, c| match result {
            Ok(Some(path)) => this.request_open(path, w, c),
            Ok(None) => this.set_notice(Msg::OpenCancelled, false),
            Err(error) => this.set_status(
                this.locale.format(Pattern::OpenDialogFailed { error }),
                true,
            ),
        });
    }

    // Shared native chooser only. Its lease and draft checks apply to every
    // continuation, including the opt-in Manager recovery route.
    fn choose_workflow_file(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        complete: impl FnOnce(
            &mut Self,
            Result<Option<PathBuf>, String>,
            &mut Window,
            &mut Context<Self>,
        ) + 'static,
    ) {
        if self.editing_child()
            || self.file_busy
            || self.open_file_request.is_some()
            || self.form_waits(cx)
            || self.property.is_some()
        {
            return;
        }
        self.close_menu(window, cx);
        self.cancel_resize();
        let origin_session = self.document_session.clone();
        let origin_draft = DraftPin::current(self);
        let request = Rc::new(());
        self.open_file_request = Some(request.clone());
        self.file_busy = true;
        cx.stop_active_drag(window);
        cx.notify();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.locale.label(Msg::OpenWorkflow).into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let reply = selection.await;
            this.update_in(cx, |this, window, cx| {
                // A late reply must not release or report against another prompt,
                // even if both prompts came from the same editor instance.
                if !this
                    .open_file_request
                    .as_ref()
                    .is_some_and(|active| Rc::ptr_eq(active, &request))
                {
                    return;
                }
                this.open_file_request = None;
                this.file_busy = false;
                // The live session also identifies an unchanged read-only origin,
                // which does not have a DraftPin.
                let origin_matches = Rc::ptr_eq(&origin_session, &this.document_session)
                    && match &origin_draft {
                        Some(pin) => pin.matches(this),
                        None => this.document.editable().is_none(),
                    };
                if !origin_matches {
                    this.report_stale_document_action();
                    cx.notify();
                    return;
                }
                let path = reply
                    .map_err(|error| error.to_string())
                    .and_then(|result| result.map_err(|error| error.to_string()))
                    .map(|paths| paths.and_then(|mut paths| paths.pop()));
                complete(this, path, window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn replace_document(
        &mut self,
        document: Document,
        status: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editing_child() {
            return;
        }
        self.abandon_open();
        self.subflow_canvas = None;
        drop(self.take_home());
        self.nothing_open = false;
        self.step_name = None;
        self.unasked = None;
        self.in_memory = None;
        self.results = None;
        self.sheet = results_sheet::Sheet::new(cx);
        self.data = Default::default();
        self.run_list = None;
        self.last_answers.clear();
        self.own_runs = Default::default();
        self.look_for_earlier_runs(cx);
        self.typed_condition_editor = None;
        self.binding_lens = None;
        self.debugger = None;
        self.library_selected = None;
        self.library_aim = None;
        if self
            .property
            .as_ref()
            .is_some_and(|edit| edit.json.is_some() || edit.file_info.is_some())
        {
            self.property = None;
        }
        if self
            .picker
            .as_ref()
            .is_some_and(Picker::authorizing_tabular_insert)
            && let Some(picker) = self.picker.take()
        {
            if let Some(predicate) = &picker.predicate {
                self.retire_native_predicate(predicate);
            }
            if let Some(form) = &picker.table_form {
                self.retire_table_form(form);
            }
            if let Some(grouping) = &picker.grouping {
                self.retire_native_grouping(grouping);
            }
        }
        self.tabular_metadata = None;
        self.known_columns = Default::default();
        self.looked = None;
        self.given_columns = Default::default();
        self.read_file_choices.clear();
        self.drop_visit = None;
        self.drop_chooser = None;
        self.disk_check = Rc::new(());
        self.disk_conflict = None;
        self.document = document;
        self.navigation.direction_margin = Default::default();
        if let Some(draft) = self.document.editable_mut() {
            draft.canvas_direction = self.choices.direction(draft.document().id().as_str());
        }
        self.document_session = Rc::new(());
        self.navigation.layout.get_mut().take();
        self.web_catalog = Default::default();
        self.refresh_document_connections(cx);
        self.copied_steps = None;
        #[cfg(all(test, target_os = "linux"))]
        if let Some(draft) = self.document.editable_mut() {
            csv_step::select_shipped(draft);
        }
        self.retire_focus_camera_return();
        self.cancel_navigation();
        self.camera = if self
            .document
            .editable()
            .is_some_and(|draft| draft.direction() == Orientation::Horizontal)
        {
            Camera::Initial
        } else {
            Camera::default()
        };
        self.before_focus = None;
        self.before_focus_drawer = None;
        self.workbench.right_dock_in_focus = false;
        self.workbench.drawer = None;
        self.canvas_controls.get_mut().clear();
        self.scroll.set_offset(Point::default());
        window.focus(&self.focus, cx);
        self.set_status(status, false);
        cx.notify();
    }

    fn save_file(&mut self, save_as: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Unlike the disabled File menu rows, native shortcuts reach this
        // dispatch. Explain the refusal before any chooser or save attempt.
        if self.document.editable().is_none() {
            if !self.error {
                let refusal = if save_as {
                    Msg::Source(
                        "Save As is unavailable for a read-only workflow. Use Ctrl+O to open an editable workflow.",
                        "Không thể lưu thành tệp khác từ quy trình chỉ đọc. Nhấn Ctrl+O để mở quy trình có thể chỉnh sửa.",
                    )
                } else {
                    Msg::Source(
                        "Save is unavailable for a read-only workflow. Use Ctrl+O to open an editable workflow.",
                        "Không thể lưu quy trình chỉ đọc. Nhấn Ctrl+O để mở quy trình có thể chỉnh sửa.",
                    )
                };
                self.set_notice(refusal, false);
                cx.notify();
            }
            return;
        }
        // What stands in the form of a step belongs in the file.
        if !self.leave_inline(window, cx) {
            return;
        }
        let request = if save_as {
            SaveRequest::ChooseDestination
        } else {
            SaveRequest::Standard
        };
        let _ = self.save_file_then(request, None, None, window, cx);
    }

    fn report_stale_document_action(&mut self) {
        self.set_notice(
            Msg::Source(
                "The draft changed while the dialog was open. No pending action was applied.",
                "Bản nháp đã thay đổi khi hộp thoại mở. Thao tác đang chờ không được thực hiện.",
            ),
            true,
        );
    }

    fn save_file_then(
        &mut self,
        request: SaveRequest,
        next: Option<AfterSave>,
        on_no_commit: Option<AfterReplacementAbort>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Result<(), WorkflowError>> {
        if self.subflow_canvas.is_some()
            || self.file_busy
            || self.form_waits(cx)
            || self.property.is_some()
        {
            return None;
        }
        self.close_menu(window, cx);
        let pin = DraftPin::current(self)?;
        let draft = self.document.editable_mut()?;
        if !matches!(
            &request,
            SaveRequest::ChooseDestination | SaveRequest::ChooseDestinationFromFind(_)
        ) && draft.path().is_some()
        {
            let result = draft.save();
            self.report_save_then(&result, next, window, cx);
            return Some(result);
        }
        let from_find = match request {
            SaveRequest::ExistingPathOnly => return None,
            SaveRequest::ChooseDestinationFromFind(origin) => Some(origin),
            _ => None,
        };

        let directory = draft.path().and_then(Path::parent).unwrap_or(Path::new(""));
        let suggested_name = if draft.path().is_some() {
            "workflow-copy.lwflow"
        } else if draft.document().id().as_str() == "intake_review" {
            "intake-review.lwflow"
        } else {
            "workflow.lwflow"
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
            this.update_in(cx, |this, window, cx| {
                this.file_busy = false;
                let current = pin.matches(this) && from_find.as_ref().is_none_or(
                    |origin| origin.may_publish(this, window, cx),
                );
                match path {
                    Ok(_) if from_find.is_some() && !current && pin.matches(this) => {
                        this.set_notice(Msg::Source(
                            "The originating Find changed while Save As was open. No file was saved.",
                            "Chế độ Tìm quy trình ban đầu đã thay đổi khi Lưu thành mở. Không có tệp nào được lưu.",
                        ), true);
                    }
                    Ok(Some(_)) if !current => this.report_stale_document_action(),
                    Ok(Some(path)) => {
                        if let Some(draft) = this.document.editable_mut() {
                            let result = draft.save_as(&path);
                            // Only the typed no-overwrite refusal proves there
                            // was no commit. Unknown or uncertain errors never
                            // restore an incumbent replacement visit.
                            let occupied = matches!(&result, Err(WorkflowError::DestinationExists));
                            this.report_save_then(&result, next, window, cx);
                            if matches!(&result, Err(WorkflowError::VisibleDurabilityUncertain(_)))
                                && let Some(origin) = &from_find
                            {
                                origin.report_uncertain(this, window, cx);
                            }
                            if occupied && let Some(restore) = on_no_commit {
                                restore(this, ReplacementAbort::SaveAsOccupied, window, cx);
                            }
                        }
                    }
                    Ok(None) if on_no_commit.is_some() && !current => {
                        this.report_stale_document_action();
                    }
                    Ok(None) => {
                        this.set_notice(Msg::SaveAsCancelled, false);
                        if let Some(restore) = on_no_commit {
                            restore(this, ReplacementAbort::SaveAsCancelled, window, cx);
                        }
                    }
                    Err(error) => this.set_status(
                        this.locale.format(Pattern::SaveDialogFailed { error }),
                        true,
                    ),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        None
    }

    fn report_save_then(
        &mut self,
        result: &Result<(), WorkflowError>,
        next: Option<AfterSave>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let durable = result.is_ok();
        let published = matches!(
            result,
            Ok(()) | Err(WorkflowError::VisibleDurabilityUncertain(_))
        );
        self.leave_disk_conflict(published, window, cx);
        self.report_save(result, cx);
        self.settle_disk_conflict_focus(window, cx);
        if durable && let Some(next) = next {
            next(self, window, cx);
        }
        cx.notify();
    }

    fn report_save(&mut self, result: &Result<(), WorkflowError>, cx: &mut Context<Self>) {
        self.disk_check = Rc::new(());
        match result {
            Ok(()) => {
                self.disk_conflict = None;
                self.set_status(
                    self.locale.format(Pattern::Saved {
                        title: self.document.title(),
                    }),
                    false,
                );
                self.remember_workflow(cx);
            }
            Err(WorkflowError::VisibleDurabilityUncertain(_)) => {
                // These bytes are in place, so nothing on disk is in the way.
                self.disk_conflict = None;
                self.set_notice(Msg::SaveUncertain, true);
            }
            Err(WorkflowError::ExternalChange) => {
                self.note_disk_conflict(cx);
                self.set_notice(Msg::SaveExternalChange, true);
            }
            Err(WorkflowError::DestinationExists) => {
                self.set_notice(Msg::SaveExists, true);
            }
            Err(error) => self.set_status(
                self.locale.format(Pattern::SaveFailed {
                    error: error.to_string(),
                }),
                true,
            ),
        }
    }

    fn open_picker(
        &mut self,
        target: Target,
        restore_focus: Option<FocusHandle>,
        search: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (self.opens_quietly(), search) {
            (true, _) => {}
            (false, true) => self.leave_step_form_behind(window, cx),
            (false, false) => self.leave_step_form(window, cx),
        }
        if self.file_busy || self.picker.is_some() || self.document.editable().is_none() {
            return;
        }
        if !self.opens_quietly() {
            let other = self.property.is_some()
                || self.settings.is_some()
                || self.palette.is_some()
                || self.library_search.is_composing(cx);
            if other {
                return;
            }
            self.close_menu(window, cx);
            self.cancel_resize();
            self.restore_columns();
            cx.stop_active_drag(window);
        }
        let theme = self.theme();
        let phase = if search {
            Phase::Search(Rc::new(ActionSearch::new(window, cx)))
        } else {
            let draft = self.document.editable().expect("editable picker target");
            Phase::Configure(
                &LOG,
                Box::new(log_parts::Insert::new(
                    draft,
                    &target,
                    self.document_session.clone(),
                    (theme, self.locale),
                    cx,
                )),
            )
        };
        let restore_panel = [Panel::Actions, Panel::Properties]
            .into_iter()
            .find(|panel| self.panel_focus[*panel as usize].contains_focused(window, cx));
        window.focus(&phase.focus_handle(cx), cx);
        self.picker = Some(Picker {
            target,
            restore_focus,
            restore_panel,
            phase,
            results: self
                .library_rows
                .keys()
                .map(|&id| (id, cx.focus_handle().tab_stop(true)))
                .collect(),
            results_scroll: ScrollHandle::new(),
            filter: Filter {
                locale: self.locale,
                ..Filter::default()
            },
            group: cx.focus_handle().tab_stop(true),
            family_menu_open: false,
            show_all: self.library_show_all,
            action_preview: None,
            configuration_return: None,
            saved_table: None,
            table_choice: None,
            table_choice_focus: cx.focus_handle().tab_stop(true),
            predicate: None,
            table_form: None,
            grouping: None,
            grouping_offer_focus: cx.focus_handle().tab_stop(true),
            grouping_offer_epoch: std::cell::RefCell::default(),
            predicate_offer_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            predicate_offer_epoch: std::cell::RefCell::default(),
            columns_offer_focus: cx.focus_handle().tab_stop(true),
            columns_offer_epoch: std::cell::RefCell::default(),
            form_menu: cx.focus_handle(),
            form_menu_open: false,
            preview_edit_search: cx.focus_handle().tab_stop(true),
            show_every: cx.focus_handle().tab_stop(true),
            widen_search: cx.focus_handle().tab_stop(true),
            standalone_repair: None,
            cancel: cx.focus_handle().tab_stop(true),
            submit: cx.focus_handle().tab_stop(true),
            leaving: form_leaving::Leaving::default(),
            error: None,
        });
        cx.notify();
    }

    fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_picker(false, window, cx);
    }

    fn cancel_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_picker(true, window, cx);
    }

    fn finish_picker(
        &mut self,
        explicitly_cancelled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stay_in_step_form(explicitly_cancelled, window, cx);
        self.forget_step_form();
        let covered = self.form_is_open();
        if let Some(picker) = self.picker.take() {
            let composing = picker.is_composing(cx);
            if let Some(predicate) = &picker.predicate {
                self.retire_native_predicate(predicate);
            }
            if let Some(form) = &picker.table_form {
                if explicitly_cancelled {
                    self.scroll.set_offset(form.canvas_before);
                }
                self.retire_table_form(form);
            }
            if let Some(grouping) = &picker.grouping {
                self.retire_native_grouping(grouping);
            }
            self.forget_look();
            if explicitly_cancelled
                && picker.cancel.is_rendered(window)
                && matches!(&picker.phase, Phase::Bindings(form) if form.editing())
                && !composing
                && let Some(continuation) = picker.standalone_repair
                && continuation.restore(self, window, cx)
            {
                return;
            }
            if explicitly_cancelled
                && picker.cancel.is_rendered(window)
                && window.is_window_active()
                && !composing
                && Self::compact(window)
                && !self.workbench.focus
                && self.workbench.drawer.is_none()
                && !self.show_panel(Panel::Properties, window)
                && !self.blocked(cx)
                && let Phase::Bindings(form) = &picker.phase
                && let Some(receipt) = &form.single_properties_caller
                && let Some(field) = picker
                    .restore_focus
                    .as_ref()
                    .filter(|focus| !focus.is_rendered(window))
                    .cloned()
                && receipt.matches(self)
            {
                self.workbench.drawer = Some(Side::Right);
                let receipt = receipt.clone();
                window.focus(self.trigger(Side::Right, window), cx);
                cx.on_next_frame(window, move |this, w, c| {
                    this.finish_collapsed_properties_cancel(receipt, field, true, w, c);
                });
                cx.notify();
                return;
            }
            let otherwise = picker
                .restore_panel
                .map(|panel| self.trigger(panel.side(), window))
                .unwrap_or(&self.focus)
                .clone();
            match picker.restore_focus {
                Some(before) if before.is_rendered(window) => window.focus(&before, cx),
                // The panel under the form comes back with the next frame.
                Some(before) if covered && self.show_panel(Panel::Properties, window) => {
                    window.focus(&before, cx);
                }
                _ => window.focus(&otherwise, cx),
            }
            cx.notify();
        }
    }

    fn finish_collapsed_properties_cancel(
        &mut self,
        receipt: Rc<file_form::SinglePropertiesCaller>,
        field: FocusHandle,
        retry: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_window_active()
            // Under the form the button of the panel was not there yet.
            || !(self.trigger(Side::Right, window).is_focused(window)
                || self.focus.is_focused(window))
            || !receipt.matches(self)
            || self.blocked(cx)
            || self.binding_lens.is_some()
            || self.variables.is_some()
            || self.debugger.is_some()
            || self.test_panel.is_some()
            || self.live_presentation.is_some()
            || self.workbench.drawer != Some(Side::Right)
            || !self.show_panel(Panel::Properties, window)
        {
            return;
        }
        if field.is_rendered(window) {
            window.focus(&field, cx);
            self.reveal_binding(window, cx);
            self.reveal_edit_all_focus(window, cx);
            cx.notify();
        } else if retry {
            cx.on_next_frame(window, move |this, w, c| {
                this.finish_collapsed_properties_cancel(receipt, field, false, w, c);
            });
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
        self.open_picker(target, focused, true, window, cx);
    }

    fn choose_result(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self
            .picker
            .as_mut()
            .filter(|picker| picker.searching() && !picker.is_composing(cx))
        else {
            return;
        };
        if let Some(entry) = picker.available(cx) {
            self.choose_entry(entry, window, cx);
        } else {
            self.pick_searched_compare(window, cx);
        }
    }

    /// Open what a row of the flow group needs before it stands in the workflow.
    fn configure_control(&mut self, entry: &'static Entry, w: &mut Window, c: &mut Context<Self>) {
        match entry.id {
            crate::catalog::IF_ID => {
                let returning = self.configuration_search_return(entry, w, c);
                self.open_condition_form(w, c);
                if let Some(picker) = self.picker.as_mut().filter(|p| p.table_form.is_some()) {
                    picker.configuration_return = returning;
                }
            }
            crate::catalog::LOOP_ID => {
                let returning = self.configuration_search_return(entry, w, c);
                // A table that is ready here is what a loop is mostly for.
                if !self.open_row_loop_form(w, c) {
                    self.configure_loop(w, c);
                } else if let Some(picker) = self.picker.as_mut() {
                    picker.configuration_return = returning;
                }
            }
            _ => self.insert_control(entry, w, c),
        }
    }

    fn choose_entry(&mut self, entry: &'static Entry, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .picker
            .as_ref()
            .is_some_and(|p| p.action_preview.is_some())
        {
            return;
        }
        if entry.is_control() {
            self.configure_control(entry, window, cx);
            return;
        }
        if entry.uses_binding_form() {
            let returning = self.configuration_search_return(entry, window, cx);
            let search_refusal = self
                .picker
                .as_ref()
                .filter(|picker| picker.searching())
                .and_then(|picker| picker.error.map(|error| (picker.cancel.clone(), error)));
            self.configure_bindings(entry, file_form::FormMode::Insert, window, cx);
            if let (Some((visit, previous)), Some(picker)) = (search_refusal, self.picker.as_mut())
                && picker.cancel == visit
                && picker.error == Some(previous)
                && matches!(&picker.phase, Phase::Bindings(form) if !form.of_step())
            {
                // The old Search refusal does not describe the newly staged
                // action. Failed offers and current form errors still own
                // their existing notices.
                picker.error = None;
            }
            if let Some(picker) = self.picker.as_mut()
                && matches!(&picker.phase, Phase::Bindings(form) if !form.of_step())
            {
                picker.configuration_return = returning;
            }
            return;
        }
        let theme = self.theme();
        let returning = self.configuration_search_return(entry, window, cx);
        let Some(picker) = self
            .picker
            .as_mut()
            .filter(|p| p.searching() && !p.is_composing(cx))
        else {
            return;
        };
        let Some(draft) = self.document.editable() else {
            return;
        };
        picker.phase = Phase::Configure(
            entry,
            Box::new(log_parts::Insert::new(
                draft,
                &picker.target,
                self.document_session.clone(),
                (theme, picker.filter.locale),
                cx,
            )),
        );
        picker.configuration_return = returning;
        window.focus(&picker.phase.focus_handle(cx), cx);
        cx.notify();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = self.picker.as_ref();
        let next = picker.and_then(|picker| picker.leaving.pending.clone());
        self.submit_form(window, cx);
        if let Some(next) = next.filter(|_| self.picker.is_none()) {
            self.finish_form_leave(next, window, cx);
        }
    }

    fn submit_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_busy
            || self
                .picker
                .as_ref()
                .is_some_and(Picker::authorizing_tabular_insert)
            || self.configure_picker_preview(window, cx)
            || self.close_unchanged_inline(window, cx)
        {
            return;
        }
        if self
            .picker
            .as_ref()
            .is_some_and(|picker| matches!(picker.phase, Phase::Loop(_)))
        {
            self.submit_loop(window, cx);
            return;
        }
        if self
            .picker
            .as_ref()
            .is_some_and(|picker| matches!(picker.phase, Phase::Call(_)))
        {
            self.submit_call(window, cx);
            return;
        }
        let recheck = self.picker.as_ref().and_then(|picker| {
            picker
                .standalone_repair
                .as_ref()?
                .standalone_typed_recheck(self)
        });
        let edit_point = self.picker.as_ref().and_then(|picker| match &picker.phase {
            Phase::Configure(..) => self.capture_insert_edit_point(&picker.target, window),
            Phase::Bindings(form) if !form.of_step() => {
                self.capture_insert_edit_point(&picker.target, window)
            }
            _ => None,
        });
        let Some(picker) = &mut self.picker else {
            return;
        };
        if let Phase::Bindings(form) = &picker.phase {
            if form.composing(cx) {
                return;
            }
            let Some(draft) = self.document.editable_mut() else {
                return;
            };
            let locale = picker.filter.locale;
            let file = form.chosen_table_file(cx);
            let said = if form.of_step() {
                Msg::ActionUpdated
            } else {
                crate::model::STEP_ADDED
            };
            match form.apply(
                draft,
                &picker.target,
                &self.document_session,
                locale,
                window,
                cx,
            ) {
                Ok(changed) => {
                    let step = draft.selected.clone();
                    if changed {
                        if let Some(message) = form.batch_label(locale, true) {
                            self.set_status(message, false);
                        } else {
                            self.set_heard(said);
                        }
                    }
                    self.close_picker(window, cx);
                    if let Some(step) = step {
                        self.learn_file_columns(&step, file, cx);
                    }
                    if changed && let Some(anchor) = edit_point {
                        self.finish_insert_edit_point(anchor, window, cx);
                    }
                    if changed && let Some(recheck) = recheck {
                        self.offer_log_recheck(recheck, cx);
                    }
                }
                Err(error) => {
                    picker.error = Some(error);
                    self.settle_refused_inline(window, cx);
                    cx.notify();
                }
            }
            return;
        }
        let Phase::Configure(entry, form) = &picker.phase else {
            return;
        };
        if form.input.read(cx).is_composing() {
            return;
        }
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        match form.apply(
            entry,
            draft,
            &picker.target,
            &self.document_session,
            picker.filter.locale,
            cx,
        ) {
            Ok(()) => {
                if !form.changes_step() {
                    self.set_heard(Msg::AddedLog);
                }
                self.close_picker(window, cx);
                if let Some(anchor) = edit_point {
                    self.finish_insert_edit_point(anchor, window, cx);
                }
            }
            Err(message) => {
                picker.error = Some(message);
                window.focus(&picker.phase.focus_handle(cx), cx);
                cx.notify();
            }
        }
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_busy || self.form_waits(cx) || self.property.is_some() {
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
                // The previously focused node or Undo button may have disappeared.
                self.focus_selection(window, cx);
                self.set_notice(Msg::EditUndone, false);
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
        if self.file_busy || self.form_waits(cx) || self.property.is_some() {
            return;
        }
        if (self.close_menu(window, cx) || self.camera_focus.contains_focused(window, cx))
            && view == View::Steps
        {
            window.focus(&self.steps_focus, cx);
        }
        let continuation = self.take_reveal_view_switch(view, window, cx);
        if self.document.editable().is_some_and(|draft| {
            draft.view != view || (view == View::Flowchart && draft.direction() != orientation)
        }) {
            self.retire_focus_camera_return();
        }
        self.cancel_navigation();
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        let orientation_changed = view == View::Flowchart && draft.direction() != orientation;
        if draft.view != view || orientation_changed {
            cx.stop_active_drag(window);
            self.scroll.set_offset(Point::default());
        }
        match view {
            View::Flowchart if orientation_changed => {
                self.navigation.direction_margin = Default::default();
                let key = draft.document().id().as_str().to_owned();
                draft.orient(orientation);
                if self.choices.direction(&key).is_some() {
                    self.choose(|choices| choices.remember_direction(key, orientation));
                }
            }
            View::Flowchart => draft.select_view(view),
            View::Steps => draft.select_view(View::Steps),
        }
        self.finish_reveal_view_switch(continuation, window, cx);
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
            let mut order: Vec<_> = settings.controls.iter().collect();
            // Recovery appears before Cancel and Apply. Shift-Tab from English
            // must still reach Apply even when the file is corrupt.
            if settings.has_recovery() {
                order[settings::CANCEL..].rotate_right(1);
            }
            cycle(&order, window, cx);
            settings.reveal_setting_row(window);
            return;
        }
        if let Some(edit) = &self.property {
            let input = edit.input.focus_handle(cx);
            let log_stops = edit
                .log
                .as_ref()
                .map(|log| log.field_order(&edit.input, cx));
            let mut controls = if let Some(stops) = &log_stops {
                stops
                    .iter()
                    .filter(|stop| stop.is_rendered(window))
                    .collect()
            } else {
                edit.file_info
                    .as_ref()
                    .map_or_else(|| vec![&input], |edit| edit.focus_controls(&input, window))
            };
            controls.extend([&edit.cancel, &edit.apply]);
            let navigation =
                edit.json.as_ref().map(|pin| &pin.navigation).filter(|nav| {
                    nav.jump.is_rendered(window) && !edit.input.read(cx).is_composing()
                });
            if let Some(nav) = navigation {
                controls.push(&nav.jump);
            }
            cycle(&controls, window, cx);
            if let Some(log) = &edit.log {
                log.reveal_focus(&edit.input, window, cx);
                cx.notify();
            }
            if let Some(nav) = navigation
                && nav.jump.is_focused(window)
            {
                nav.jump_scroll.scroll_to(window, cx);
                cx.on_next_frame(window, |_, _, cx| cx.notify());
            }
            return;
        }
        if self.dismiss_picker_family_menu(window, cx)
            || self.dismiss_table_form_list(window, cx)
            || self.dismiss_field_list(window, cx)
            || !self.leave_inline_by_tab(backward, window, cx)
        {
            return;
        }
        if self.tab_in_step_form(backward, window, cx) {
            return;
        }
        if let Some(picker) = self.picker.as_ref().filter(|_| self.form_waits(cx)) {
            if let Some(grouping) = &picker.grouping {
                let mut owned = grouping.focus_controls();
                owned.extend([picker.cancel.clone(), picker.submit.clone()]);
                let controls: Vec<_> = owned.iter().collect();
                cycle(&controls, window, cx);
                grouping.reveal_focus(window);
                cx.notify();
                return;
            }
            if let Some(form) = &picker.table_form {
                let mut owned = self.stops_in_head(window);
                owned.extend(form.stops(cx));
                owned.extend(picker.leaving.discard.clone());
                // A value has a button for variables only when there are some.
                owned.retain(|stop| stop.is_rendered(window));
                owned.extend([picker.cancel.clone(), picker.submit.clone()]);
                let controls: Vec<_> = owned.iter().collect();
                cycle(&controls, window, cx);
                form.reveal_focus(window, cx);
                cx.notify();
                return;
            }
            if let Some(predicate) = &picker.predicate {
                let mut owned = predicate.focus_controls(cx);
                owned.extend([picker.cancel.clone(), picker.submit.clone()]);
                let controls: Vec<_> = owned.iter().collect();
                cycle(&controls, window, cx);
                predicate.reveal_focus(window, cx);
                cx.notify();
                return;
            }
            if let Some(preview) = &picker.action_preview {
                let mut controls =
                    vec![&picker.preview_edit_search, &picker.cancel, &picker.submit];
                if let Some(field) = preview.reading_tab_stop(window) {
                    controls.push(field);
                }
                cycle(&controls, window, cx);
                if preview.reveal_reading_focus(window) {
                    cx.notify();
                }
                return;
            }
            let mut controls = match &picker.phase {
                Phase::Search(search) => {
                    let mut controls = vec![search.focus_handle(cx), picker.group.clone()];
                    controls.extend(picker.search_stops(window, cx));
                    controls
                }
                Phase::Configure(_, form) => form.editor.field_order(&form.input, cx),
                Phase::Bindings(form) => form.controls(cx),
                Phase::Loop(form) => form.controls(cx),
                Phase::Call(form) => form.controls(cx),
            };
            // The head comes before the fields, so the last field leads to
            // Cancel and Add.
            controls.splice(0..0, self.configuration_back_focus(window, cx));
            if !picker.searching() {
                controls.splice(0..0, self.stops_in_head(window));
                controls.extend(picker.leaving.discard.clone());
                controls.push(picker.cancel.clone());
                if picker.offers_commit() {
                    controls.push(picker.submit.clone());
                }
            }
            cycle(&controls.iter().collect::<Vec<_>>(), window, cx);
            if let Phase::Bindings(form) = &picker.phase {
                form.navigated(window, cx);
            }
            if picker.searching() {
                let results = picker.search_results(cx);
                if let Some(index) = results
                    .iter()
                    .position(|e| e.can_insert() && picker.result_focus(e).is_focused(window))
                {
                    self.reveal_picker_result(picker, &results, index);
                    cx.notify();
                }
            } else {
                picker.reveal_focus(window, cx);
                cx.notify();
            }
            return;
        }
        if backward {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
        self.reveal_library_focus(window, cx);
        self.reveal_binding(window, cx);
        self.reveal_edit_all_focus(window, cx);
        self.reveal_typed_condition_focus(window, cx);
        if self.step_menu_focus.is_focused(window) {
            self.reveal_selected_step_menu(window);
            return;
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

    fn reveal_edit_all_focus(&self, window: &mut Window, cx: &App) {
        // Reveal the whole measured button without moving an already visible control.
        if self.edit_all_focus.is_focused(window)
            && self.edit_all_focus.is_rendered(window)
            && !self.blocked(cx)
            && self.show_panel(Panel::Properties, window)
            && let Some(target) = self.edit_all_bounds.get()
        {
            self.scroll_properties_to(target, window);
        }
    }

    /// Bring a control of Properties into view, moving no more than needed.
    fn scroll_properties_to(&self, target: Bounds<Pixels>, window: &mut Window) {
        Self::scroll_to_control(&self.binding_scroll.scroll, target, window);
    }

    fn scroll_to_control(scroll: &ScrollHandle, target: Bounds<Pixels>, window: &mut Window) {
        let viewport = scroll.bounds();
        let offset = scroll.offset();
        let dy = if target.top() < viewport.top() {
            viewport.top() - target.top()
        } else {
            (viewport.bottom() - target.bottom()).min(px(0.))
        };
        if dy != px(0.) {
            let y = (offset.y + dy).clamp(-scroll.max_offset().y, px(0.));
            scroll.set_offset(point(offset.x, y));
            window.refresh();
        }
    }

    fn reveal(&self, target: Bounds<Pixels>, window: &mut Window) {
        let viewport = self.clear_view();
        let padding = px(8.);
        let dx = (viewport.left() + padding - target.left()).max(px(0.))
            - (target.right() - viewport.right() + padding).max(px(0.));
        let dy = (viewport.top() + padding - target.top()).max(px(0.))
            - (target.bottom() - viewport.bottom() + padding).max(px(0.));
        if dx != px(0.) || dy != px(0.) {
            self.retire_focus_camera_return();
            self.scroll.set_offset(self.scroll.offset() + point(dx, dy));
            window.refresh();
        }
    }

    fn canvas_control(
        &self,
        key: String,
        node: Option<&lensweft_editor::Id>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> (Stateful<Div>, CanvasControl) {
        self.canvas_control_on(button(theme, key.clone()), key, node, cx)
    }

    fn canvas_control_on(
        &self,
        element: Stateful<Div>,
        key: String,
        node: Option<&lensweft_editor::Id>,
        cx: &Context<Self>,
    ) -> (Stateful<Div>, CanvasControl) {
        let mut controls = self.canvas_controls.borrow_mut();
        let control = controls
            .entry(key.clone())
            .or_insert_with(|| CanvasControl::new(node, cx.focus_handle().tab_stop(true)));
        control.drawn = true;
        let control = control.clone();
        let bounds = control.bounds.clone();
        let element = element.track_focus(&control.focus).relative().child(
            canvas(move |current, _, _| bounds.set(current), |_, (), _, _| {})
                .absolute()
                .inset_0(),
        );
        (element, control)
    }

    fn apply_theme(&mut self, dark: bool, cx: &mut App) {
        self.dark = dark;
        ui::apply_theme(dark, cx);
    }

    fn system_theme_changed(&mut self, dark: bool, cx: &mut Context<Self>) {
        if !self.follows_system_theme || dark == self.dark {
            return;
        }
        // An open Settings page moves along, unless a choice was made there.
        if let Some(settings) = &mut self.settings {
            settings.system_theme_changed(dark);
        }
        self.apply_theme(dark, cx);
        cx.notify();
    }

    fn document_label(&self) -> String {
        let title = self.document.title();
        match self.document.editable() {
            Some(draft) if draft.is_dirty() => self.locale.format(Pattern::UnsavedTitle { title }),
            Some(_) => title,
            None => self.locale.format(Pattern::ReadOnlyTitle { title }),
        }
    }

    /// The left panel, the workflow and Properties, with Results below the last
    /// two.
    fn workbench_body(
        &self,
        shell: &Shell,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let layout = &shell.layout;
        let right = layout.panel(Side::Right).mode == Mode::Docked;
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .children(self.disk_conflict_bar(shell.font / metrics::BODY, theme, cx))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .pb(px(layout.chrome.status as f32))
                    .when(layout.panel(Side::Left).mode == Mode::Docked, |body| {
                        body.child(self.panel_view(Panel::Actions, shell, theme, cx))
                    })
                    .pl(px(layout.side_strip_width(Side::Left) as f32))
                    .pr(px(
                        (layout.side_strip_width(Side::Right) + shell.beside) as f32
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .child(
                                div().flex().flex_1().min_w_0().min_h_0().child(
                                    match &self.document {
                                        Document::Editable(_) => div()
                                            .relative()
                                            .flex()
                                            .flex_col()
                                            .flex_1()
                                            .min_h_0()
                                            .min_w_0()
                                            .child(self.canvas_face(shell, window, cx))
                                            .into_any_element(),
                                        Document::ReadOnly { path, workflow } => self
                                            .read_only_view(
                                                path,
                                                read_only_message(workflow, self.locale),
                                                shell,
                                                theme,
                                                cx,
                                            )
                                            .into_any_element(),
                                    },
                                ),
                            )
                            .children(self.results_dock(shell, theme, cx).map(|dock| {
                                // It ends where the panel above it ends.
                                let edge = px(layout.gutter as f32);
                                TabPlace::Below.wrap(div().flex_none().mx(edge).child(dock))
                            })),
                    )
                    .when(right, |body| {
                        body.child(TabPlace::Beside.wrap(self.panel_view(
                            Panel::Properties,
                            shell,
                            theme,
                            cx,
                        )))
                    })
                    .children(self.closed_panel_toggles(layout, theme, cx))
                    .when_some(layout.drawer, |body, side| {
                        // Keep the drawer itself occluding, but expose the visible gaps
                        // behind its scrim for the duration of an Actions drag.
                        body.child(
                            div()
                                .absolute()
                                .inset_0()
                                .when(side != Side::Left || !cx.has_active_drag(), |d| d.occlude())
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        window.prevent_default();
                                        if !this.blocked(cx) {
                                            this.dismiss_layout(window, cx);
                                        }
                                    }),
                                ),
                        )
                        .child(self.panel_view(
                            if side == Side::Left {
                                Panel::Actions
                            } else {
                                Panel::Properties
                            },
                            shell,
                            theme,
                            cx,
                        ))
                    })
                    .children(
                        self.placing_dock(shell, theme, cx)
                            .map(|dock| TabPlace::Below.wrap(dock)),
                    )
                    .children(
                        self.notice_view(shell, theme, cx)
                            .map(|notice| TabPlace::Below.wrap(notice)),
                    ),
            )
    }

    /// Actions or Data, below their two tabs.
    fn left_panel(
        &self,
        draft: Option<&Draft>,
        width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .h_full()
            .child(
                div()
                    // Keys that edit a step, such as Delete, never act from here.
                    .key_context("PanelHeader")
                    .flex()
                    .items_center()
                    .gap_1()
                    .flex_none()
                    .h(px(adaptive::PANEL_HEAD))
                    .px(px(adaptive::TOGGLE_INSET))
                    .child(self.panel_toggle(Panel::Actions, true, theme, cx))
                    .child(self.left_tabs(theme, cx))
                    .child(self.dock_heading(if self.data_open() {
                        data_page::TITLE
                    } else {
                        Msg::Actions
                    })),
            )
            .map(|panel| match self.data_page_view(width, theme, cx) {
                Some(data) => panel.child(data),
                None => panel.child(self.library(draft, theme, cx)),
            })
    }

    fn step_text_input(
        &self,
        draft: &Draft,
        value: &str,
        json: bool,
        cx: &mut Context<Self>,
    ) -> Entity<TextInput> {
        if json {
            let label = self.locale.label(Msg::FieldSource);
            let caret = draft.selected_node().and_then(|node| {
                let variables = draft.document().variables();
                let assessment = portable_json_draft::assess(node, variables)?;
                portable_json_draft::syntax_location(node, variables, assessment)
                    .map(|location| location.byte_offset)
            });
            cx.new(|cx| {
                let mut input = TextInput::multiline(self.theme(), value, label, label, cx)
                    .with_diagnostic_caret();
                input.enable_logical_line_navigation();
                match caret {
                    Some(offset) => input.with_initial_caret(offset),
                    None => input,
                }
            })
        } else {
            cx.new(|cx| {
                let mut input = TextInput::multiline(
                    self.theme(),
                    value,
                    self.locale.label(Msg::EnterMessage),
                    self.locale.label(Msg::MessageRequired),
                    cx,
                )
                .with_log_query();
                input.set_inline_slot(log_parts::editing_parts(draft).is_some());
                input
            })
        }
    }

    fn edit_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_busy || self.form_waits(cx) || self.property.is_some() {
            return;
        }
        // A value of the workflow that cannot be is repaired first.
        if self.saved_value_holds(window, cx) || self.begin_current_file_info(window, cx) {
            return;
        }
        self.close_menu(window, cx);
        self.cancel_resize();
        cx.stop_active_drag(window);
        let Some(draft) = self.document.editable() else {
            return;
        };
        let tail;
        let (target, value, json_output) = if let Some((target, value)) = draft.message_target() {
            (target, value, None)
        } else if let Some(parts) = log_parts::editing_parts(draft)
            && let Some(target) = draft.binding_target()
        {
            let start = parts
                .iter()
                .rposition(|p| p.reference().is_some())
                .map_or(0, |i| i + 1);
            let text = parts[start..]
                .iter()
                .filter_map(|p| match p {
                    lensweft_editor::MessagePart::Literal(s) => Some(s.as_str()),
                    _ => None,
                })
                .collect::<String>();
            tail = text;
            (target, tail.as_str(), None)
        } else if let Some(node) = draft.selected_node()
            && let Some((value, output)) =
                portable_json_draft::editable_text(node, draft.document().variables())
            && let Some(target) = draft.binding_target()
        {
            (target, value, Some(output.clone()))
        } else {
            return;
        };
        let input = self.step_text_input(draft, value, json_output.is_some(), cx);
        let json = json_output.map(|output| JsonTextEditPin {
            session: Rc::clone(&self.document_session),
            output,
            navigation: JsonEditorNavigation {
                jump: cx.focus_handle().tab_stop(true),
                jump_scroll: gpui::ScrollAnchor::for_handle(self.binding_scroll.scroll.clone()),
                input_scroll: gpui::ScrollAnchor::for_handle(self.binding_scroll.scroll.clone()),
            },
            _staged_syntax_watch: cx.observe(&input, |studio, changed, cx| {
                if studio
                    .property
                    .as_ref()
                    .is_some_and(|edit| edit.json.is_some() && edit.input == changed)
                {
                    cx.notify();
                }
            }),
        });
        window.focus(&input.focus_handle(cx), cx);
        self.property = Some(MessageEdit {
            log: json.is_none().then(|| {
                log_parts::Editor::new(
                    draft,
                    Rc::clone(&self.document_session),
                    &input,
                    self.locale,
                    cx,
                )
            }),
            json,
            file_info: None,
            standalone_repair: None,
            cancel: cx.focus_handle().tab_stop(true),
            apply: cx.focus_handle().tab_stop(true),
            target,
            input,
            error: None,
        });
        cx.notify();
    }

    fn finish_message(&mut self, apply: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &self.property else {
            return;
        };
        if self.file_busy || edit.input.read(cx).is_composing() {
            return;
        }
        if edit.file_info.is_some() {
            self.finish_file_info(apply, window, cx);
            return;
        }
        if edit
            .standalone_repair
            .as_ref()
            .is_some_and(|continuation| !continuation.matches_log(self, &edit.target))
        {
            self.property = None;
            self.set_notice(Msg::FormStale, true);
            window.focus(self.trigger(Side::Right, window), cx);
            cx.notify();
            return;
        }
        let recheck = apply
            .then(|| {
                edit.standalone_repair
                    .as_ref()
                    .and_then(|receipt| receipt.standalone_log_recheck(self, &edit.target))
            })
            .flatten();
        let mut changed_log = false;
        if apply {
            let Some(edit) = &mut self.property else {
                return;
            };
            let Some(draft) = self.document.editable_mut() else {
                return;
            };
            let value = edit.input.read(cx).value();
            let is_json = edit.json.is_some();
            let result = if let Some(pin) = &edit.json {
                if !Self::json_text_pin_matches(pin, &self.document_session, draft, &edit.target) {
                    // The staged editor is no longer mounted at its original
                    // binding. Retire it rather than focusing an invisible input.
                    self.property = None;
                    self.set_notice(Msg::FormStale, true);
                    window.focus(self.trigger(Side::Right, window), cx);
                    cx.notify();
                    return;
                }
                // The field is Text. JSON syntax is advisory, never an
                // Apply gate or a substitute for the existing Editor check.
                draft.set_saved_parse_json_literal(&edit.target, value, self.locale)
            } else if let Some(log) = &edit.log {
                log.apply(
                    draft,
                    &self.document_session,
                    &edit.target,
                    value,
                    self.locale,
                )
            } else {
                draft.set_message(&edit.target, value)
            };
            match result {
                Ok(true) => {
                    changed_log = !is_json;
                    self.set_notice(
                        if is_json {
                            Msg::ActionUpdated
                        } else {
                            Msg::UpdatedLog
                        },
                        false,
                    );
                }
                Ok(false) => {}
                Err(message) => {
                    edit.error = Some(message);
                    window.focus(&edit.input.focus_handle(cx), cx);
                    cx.notify();
                    return;
                }
            }
        }
        let edit = self.property.take();
        if changed_log && let Some(recheck) = recheck {
            self.offer_log_recheck(recheck, cx);
        }
        if let Some(edit) = edit
            && !apply
            && edit.cancel.is_rendered(window)
            && let Some(continuation) = edit.standalone_repair
            && continuation.restore(self, window, cx)
        {
            return;
        }
        if self.show_panel(Panel::Properties, window) {
            window.focus(&self.message_focus, cx);
        } else {
            window.focus(self.trigger(Side::Right, window), cx);
        }
        cx.notify();
    }

    fn json_text_pin_matches(
        pin: &JsonTextEditPin,
        session: &Rc<()>,
        draft: &Draft,
        target: &BindingTarget,
    ) -> bool {
        Rc::ptr_eq(&pin.session, session)
            && draft.binding_target().as_ref() == Some(target)
            && draft
                .selected_node()
                .and_then(|node| {
                    portable_json_draft::editable_text(node, draft.document().variables())
                })
                .is_some_and(|(_, output)| output == &pin.output)
    }

    fn showing_json_text_edit(&self, draft: &Draft) -> bool {
        self.property.as_ref().is_some_and(|edit| {
            edit.json.as_ref().is_some_and(|pin| {
                Self::json_text_pin_matches(pin, &self.document_session, draft, &edit.target)
            })
        })
    }

    fn jump_to_staged_json_error(
        &mut self,
        painted: &Rc<()>,
        byte_offset: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.property.as_ref() else {
            return;
        };
        let Some(pin) = edit.json.as_ref() else {
            return;
        };
        let nav = &pin.navigation;
        let Some(draft) = self.document.editable() else {
            return;
        };
        if !w.is_window_active()
            || self.file_busy
            || self.settings.is_some()
            || self.form_waits(cx)
            || self.palette.is_some()
            || !self.show_panel(Panel::Properties, w)
            || !self.showing_json_text_edit(draft)
            || !nav.jump.is_rendered(w)
        {
            return;
        }
        if edit.input.update(cx, |input, cx| {
            input.focus_diagnostic_caret(painted, byte_offset, w, cx)
        }) {
            w.focus(&edit.input.focus_handle(cx), cx);
            nav.input_scroll.scroll_to(w, cx);
            cx.on_next_frame(w, |_, _, cx| cx.notify());
        }
    }

    fn staged_json_syntax(
        &self,
        edit: &MessageEdit,
        pin: &JsonTextEditPin,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let input = edit.input.read(cx);
        let locale = self.locale;
        let heading = locale.label(Msg::Source("Staged JSON syntax", "Cú pháp JSON đang sửa"));
        let (summary, location) = if input.is_composing() {
            (
                locale.label(Msg::Source(
                    "Finish composing text to check syntax.",
                    "Hoàn tất nhập văn bản để kiểm tra cú pháp.",
                )),
                None,
            )
        } else {
            let value = input.value();
            let assessment = portable_json_draft::assess_literal(value);
            let location = portable_json_draft::literal_syntax_location(value, assessment);
            (locale.label(assessment.message()), location)
        };
        div()
            .id("json-staged-syntax")
            .debug_selector(|| "json-staged-syntax".into())
            .role(Role::Status)
            .aria_label(format!("{heading} · {summary}"))
            .flex()
            .flex_col()
            .min_w_0()
            .gap_1()
            .child(div().text_color(rgb(theme.muted)).child(heading))
            .child(div().min_w_0().whitespace_normal().child(summary))
            .when_some(location, |status, location| {
                let position = location.problem.message(locale);
                let jump = input.caret_epoch().map(|painted| {
                    let nav = &pin.navigation;
                    let offset = location.byte_offset;
                    let name = locale.label(Msg::Source("Go to error", "Đến vị trí lỗi"));
                    // A new source generation is a new hitbox identity even
                    // when editing away and back to the same text.
                    let id = (
                        ElementId::from(&nav.jump),
                        format!("{:p}", Rc::as_ptr(&painted)),
                    );
                    button(theme, id)
                        .debug_selector(|| "json-staged-go-to-error".into())
                        .track_focus(&nav.jump)
                        .anchor_scroll(Some(nav.jump_scroll.clone()))
                        .aria_label(format!("{name} · {position}"))
                        .px_2()
                        .child(name)
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.jump_to_staged_json_error(&painted, offset, w, c);
                        }))
                });
                status
                    .child(
                        div()
                            .id("json-staged-position")
                            .debug_selector(|| "json-staged-position".into())
                            .role(Role::Label)
                            .aria_label(position.clone())
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(position),
                    )
                    .children(jump)
            })
    }

    fn message_field(
        &self,
        value: &str,
        theme: Theme,
        draft: &Draft,
        is_json: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        if let Some(edit) = &self.property
            && edit.file_info.is_none()
            && edit.json.is_some() == is_json
            && (!is_json || self.showing_json_text_edit(draft))
        {
            return div()
                .flex()
                .flex_col()
                .gap_2()
                .key_context("MessageEditor")
                .child(if let Some(pin) = &edit.json {
                    div()
                        .id("json-edit-source-scroll-anchor")
                        .anchor_scroll(Some(pin.navigation.input_scroll.clone()))
                        .child(edit.input.clone())
                        .into_any_element()
                } else if let Some(editor) = self.log_controls(edit, draft, theme, cx) {
                    editor.into_any_element()
                } else {
                    edit.input.clone().into_any_element()
                })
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
                        .child(self.locale.label(Msg::MessageNewline)),
                )
                .child(
                    crate::ui::dialog::footer()
                        .child(
                            crate::ui::dialog::secondary(theme, button(theme, "cancel-message"))
                                .debug_selector(|| "cancel-message".into())
                                .track_focus(&edit.cancel)
                                .when_some(
                                    edit.log.as_ref().and_then(|log| {
                                        log.scroll_reveal(&edit.cancel, &edit.input, cx)
                                    }),
                                    |button, reveal| button.relative().child(reveal),
                                )
                                .key_context("PickerCancel")
                                .px_2()
                                .child(self.locale.label(Msg::Cancel))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.finish_message(false, window, cx)
                                })),
                        )
                        .child(
                            crate::ui::dialog::primary(theme, button_base(theme, "apply-message"))
                                .debug_selector(|| "apply-message".into())
                                .track_focus(&edit.apply)
                                .when_some(
                                    edit.log.as_ref().and_then(|log| {
                                        log.scroll_reveal(&edit.apply, &edit.input, cx)
                                    }),
                                    |button, reveal| button.relative().child(reveal),
                                )
                                .key_context("MessageApply")
                                .px_2()
                                .child(self.locale.label(Msg::Apply))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.finish_message(true, window, cx)
                                })),
                        ),
                )
                .when_some(edit.json.as_ref(), |body, pin| {
                    body.child(self.staged_json_syntax(edit, pin, theme, cx))
                })
                .into_any_element();
        }
        let label = self.locale.label(if is_json {
            Msg::FormEditBinding
        } else {
            Msg::EditMessage
        });
        let selector = if is_json {
            "edit-json-text"
        } else {
            "edit-message"
        };
        if is_json {
            // Preserve the existing JSON presentation and its separate typed authoring route.
            div()
                .child(
                    button(theme, selector)
                        .debug_selector(move || selector.into())
                        .key_context("MessageValue")
                        .track_focus(&self.message_focus)
                        .px_2()
                        .aria_label(label)
                        .child(label)
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(EditMessage), cx)
                        }),
                )
                .into_any_element()
        } else {
            // One field: a press on the words edits them, and the button in
            // it puts a variable in their place.
            let words = if value.is_empty() {
                self.locale.label(Msg::EmptyText).to_owned()
            } else {
                value.to_owned()
            };
            div()
                .relative()
                .child(
                    file_form::field_anatomy::named_property_control(theme, selector)
                        .debug_selector(move || selector.into())
                        .key_context("MessageValue")
                        .track_focus(&self.message_focus)
                        .w_full()
                        .min_w_0()
                        .h_auto()
                        .min_h(px(metrics::BUTTON))
                        .py(px(6.))
                        .pl_2()
                        .pr(px(36.))
                        .cursor_text()
                        .aria_label(format!("{label}: {words}"))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .line_clamp(4)
                                .text_ellipsis()
                                .when(value.is_empty(), |words| words.text_color(rgb(theme.muted)))
                                .child(words),
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.edit_message(window, cx))),
                )
                .children(
                    log_parts::saved(draft)
                        .is_none()
                        .then(|| self.log_source_button(draft, theme, cx))
                        .flatten()
                        .map(|insert| div().absolute().top(px(2.)).right(px(2.)).child(insert)),
                )
                .into_any_element()
        }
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

    /// The field control a saved step's Action has of its own, if any.
    fn dedicated_step_properties(
        &self,
        draft: &Draft,
        action: &Action,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<(&'static str, AnyElement)> {
        let locale = self.locale;
        if let Some(value) = self.saved_table_properties(draft, action, theme, cx) {
            let settings = Msg::Source("Settings", "Cài đặt");
            Some((locale.label(settings), value))
        } else if let Some(value) = self.saved_text_properties(draft, action, theme, cx) {
            let settings = Msg::Source("Settings", "Cài đặt");
            Some((locale.label(settings), value))
        } else if let Some(value) = self.saved_formula_properties(draft, action, theme, cx) {
            let settings = Msg::Source("Settings", "Cài đặt");
            Some((locale.label(settings), value))
        } else if let Some(value) = self.saved_script_properties(draft, action, theme, cx) {
            let settings = Msg::Source("Settings", "Cài đặt");
            Some((locale.label(settings), value))
        } else if let Some(value) = self.saved_read_properties(draft, action, theme, cx) {
            let settings = Msg::Source("Settings", "Cài đặt");
            Some((locale.label(settings), value))
        } else if let Some(value) = self.file_info_properties(draft, theme, cx) {
            Some((locale.label(Msg::FieldPath), value))
        } else if let Some(value) = self.saved_rename_properties(draft, action, theme, cx) {
            Some((locale.label(Msg::Execution), value))
        } else if let Some(value) = self.saved_file_write_text_path_properties(draft, theme, cx) {
            Some((locale.label(Msg::Execution), value))
        } else if let Some(value) = self.saved_file_list_properties(draft, action, theme, cx) {
            Some((locale.label(Msg::Execution), value))
        } else if let Some(value) = self.saved_file_transfer_properties(draft, action, theme, cx) {
            Some((locale.label(Msg::Execution), value))
        } else if let Some(value) =
            self.saved_date_format_pattern_properties(draft, action, theme, cx)
        {
            Some((locale.label(Msg::Execution), value))
        } else if let Some(value) = self.saved_date_parse_input_properties(draft, action, theme, cx)
        {
            Some((locale.label(Msg::Execution), value))
        } else if let Some(value) = self.saved_excel_read_destination_properties(draft, theme, cx) {
            Some((locale.label(Msg::Execution), value))
        } else if let Some(value) = self.saved_map_columns_destination_properties(draft, theme, cx)
        {
            Some((locale.label(Msg::Execution), value))
        } else if let Some(value) = self.saved_format_destination_properties(draft, theme, cx) {
            Some((locale.label(Msg::Execution), value))
        } else if let Some(value) = self.saved_regex_input_properties(draft, theme, cx) {
            Some((locale.label(Msg::Execution), value))
        } else {
            None
        }
    }

    fn properties_panel(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        if self.check_open() {
            return self.check_panel(draft, theme, cx);
        }
        self.tab_stops_at_ways(true);
        if !draft.additional_steps.is_empty() {
            let content = self.shared_properties(draft, theme, cx);
            return div()
                .flex()
                .flex_col()
                .size_full()
                .flex_none()
                .child(self.properties_head(self.group_heading(draft), theme, cx))
                .child(self.properties_body(draft, content, theme, cx));
        }
        let shown = { self.only_shows_step(draft) }
            .then(|| self.shown_action_step(draft, theme, cx))
            .flatten();
        let content = if let Some(shown) = shown {
            shown
        } else if let Some(parts) = log_parts::editing_parts(draft) {
            div()
                .p_3()
                .children(self.step_notes(draft, theme, cx))
                .child(self.message_field(
                    &log_parts::summary(draft, &parts, self.locale),
                    theme,
                    draft,
                    false,
                    cx,
                ))
        } else if let Some(Node::Action {
            action: action @ Action::Catalog(node),
            ..
        }) = draft.selected_node()
            && !table_form::holds_read(action)
            && let Some(entry) = binding_entry(action)
        {
            self.binding_properties(draft, entry, node.bindings(), theme, cx)
        } else if let Some(Node::Action {
            action: action @ Action::Catalog(_),
            ..
        }) = draft.selected_node()
            && self
                .dedicated_step_properties(draft, action, theme, cx)
                .is_none()
            && let Some(panel) = self.saved_step_properties(draft, theme, cx)
        {
            panel
        } else if let Some(node) = draft.selected_node() {
            let locale = self.locale;
            let registered = match node {
                Node::Action {
                    action: action @ Action::Catalog(_),
                    ..
                } => crate::catalog::registered_entry(action.id(), action.version()),
                _ => None,
            };
            let (label, value) = match node {
                Node::Action {
                    action: Action::Log { message },
                    ..
                } => (
                    locale.label(Msg::Source(MESSAGE_LABEL, MESSAGE_VI)),
                    self.message_field(message, theme, draft, false, cx),
                ),
                Node::Action {
                    action: identity @ Action::Catalog(action),
                    ..
                } if identity.id() == LOG.id => {
                    let variable = match action.bindings().inputs.get("message") {
                        Some(lensweft_editor::Input::Variable(id)) => {
                            let mut all = draft.document().variables().iter();
                            all.find(|variable| &variable.id == id)
                        }
                        _ => None,
                    };
                    (
                        locale.label(Msg::Source(MESSAGE_LABEL, MESSAGE_VI)),
                        self.log_source_field(draft, variable, theme, cx)
                            .map_or_else(
                                || gpui::Empty.into_any_element(),
                                IntoElement::into_any_element,
                            ),
                    )
                }
                Node::Action {
                    action: action @ Action::Catalog(_),
                    ..
                } => {
                    let status = execution_status(action, locale);
                    let known = registered.is_some();
                    let (label, value) = self
                        .dedicated_step_properties(draft, action, theme, cx)
                        .unwrap_or_else(|| {
                            let value = if portable_json_draft::editable_text(
                                node,
                                draft.document().variables(),
                            )
                            .is_some()
                            {
                                // No dormant rendering of the raw selected source.
                                self.message_field(status, theme, draft, true, cx)
                            } else if known {
                                self.read_only_step_fields(draft, theme, cx)
                                    .unwrap_or_else(|| gpui::Empty.into_any_element())
                            } else {
                                Self::property_value(status, theme).into_any_element()
                            };
                            (locale.label(Msg::Execution), value)
                        });
                    // The shared notice already says how the step executes, and
                    // a panel with nothing but settings needs no name for them.
                    let settings = locale.label(Msg::Source("Settings", "Cài đặt"));
                    let label =
                        if label == settings || known && label == locale.label(Msg::Execution) {
                            ""
                        } else {
                            label
                        };
                    (label, value)
                }
                Node::ForEach { .. } => ("", self.loop_properties(draft, node, theme, cx)),
                Node::Try { id, retry, .. } => (
                    locale.label(try_step::TIMES),
                    self.try_properties(draft, id, *retry, theme, cx),
                ),
                Node::Control { kind, .. } => (
                    locale.label(Msg::Source("What it does", "Tác dụng")),
                    Self::property_value(locale.label(library::control_description(*kind)), theme)
                        .into_any_element(),
                ),
                Node::Call { .. } => ("", self.call_properties(draft, node, theme, cx)),
                Node::IfV2 { condition, .. } => (
                    locale.label(match condition {
                        lensweft_editor::IfV2Condition::Rules(_) => Msg::ConditionTitle,
                        _ => Msg::BooleanCondition,
                    }),
                    self.typed_condition_properties(draft, condition, theme, cx),
                ),
                Node::If { condition, .. } => {
                    let value = *condition;
                    let target = draft.binding_target().expect("selected condition");
                    let toggle =
                        move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                            if this.blocked(cx) || !this.show_panel(Panel::Properties, window) {
                                return;
                            }
                            let Some(draft) = this.document.editable_mut() else {
                                return;
                            };
                            let result = draft
                                .set_binding(&target, lensweft_editor::Binding::Condition(!value));
                            match result {
                                Ok(true) => this.set_notice(Msg::ConditionChanged, false),
                                Ok(false) => (),
                                Err(_) => this.set_notice(Msg::ConditionReselect, true),
                            }
                            cx.notify();
                        };
                    let text = if value {
                        locale.label(Msg::True)
                    } else {
                        locale.label(Msg::False)
                    };
                    let label = locale.label(Msg::BooleanCondition);
                    let activate = toggle.clone();
                    (
                        label,
                        button(theme, "if-condition")
                            .track_focus(&self.condition_focus)
                            .key_context("ActivateChoice")
                            .debug_selector(|| "if-condition".into())
                            .aria_label(format!("{label} · {text}"))
                            .px_2()
                            .child(text)
                            .child(Icon::Right.glyph(theme.ink))
                            .on_action(cx.listener(move |this, _: &ActivateChoice, w, cx| {
                                activate(this, w, cx)
                            }))
                            .on_click(cx.listener(move |this, _, w, cx| toggle(this, w, cx)))
                            .into_any_element(),
                    )
                }
            };
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .px_3()
                .pb_3()
                .gap_2()
                .children(self.step_notes(draft, theme, cx))
                .child(
                    div()
                        .when(!label.is_empty(), |pane| {
                            pane.child(div().mb_1().text_color(rgb(theme.muted)).child(label))
                        })
                        .child(value),
                )
                .when_some(
                    // The existing advisory describes committed Text, not the
                    // currently staged input. Do not show it as live validation.
                    if self.showing_json_text_edit(draft) {
                        None
                    } else {
                        portable_json_draft::assess(node, draft.document().variables())
                    },
                    |pane, assessment| {
                        let location = portable_json_draft::syntax_location(
                            node,
                            draft.document().variables(),
                            assessment,
                        );
                        pane.child(
                            div()
                                .id("json-literal-syntax")
                                .debug_selector(|| "json-literal-syntax".into())
                                .role(Role::Status)
                                .child(
                                    div()
                                        .mb_1()
                                        .text_color(rgb(theme.muted))
                                        .child(locale.label(Msg::JsonLiteralSyntax)),
                                )
                                .child(Self::property_value(
                                    locale.label(assessment.message()),
                                    theme,
                                ))
                                .when_some(location, |status, location| {
                                    let position = location.problem.message(locale);
                                    status.child(
                                        div()
                                            .id("json-literal-position")
                                            .debug_selector(|| "json-literal-position".into())
                                            .role(Role::Label)
                                            .aria_label(position.clone())
                                            .mt_1()
                                            .text_size(px(metrics::CAPTION))
                                            .text_color(rgb(theme.muted))
                                            .child(position),
                                    )
                                }),
                        )
                    },
                )
        } else {
            self.flow_summary(draft, theme, cx)
        };
        div()
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .h_full()
            .child(self.properties_head(self.step_title(draft, theme, cx), theme, cx))
            .child(self.scope_header(draft, theme, cx))
            .when_some(
                self.saved_request_input_properties(draft, theme, cx),
                |pane, request| pane.child(div().flex_none().px_3().py_2().child(request)),
            )
            .when_some(
                self.saved_parse_json_source_property(draft, theme, cx),
                |pane, source| pane.child(div().flex_none().px_3().py_2().child(source)),
            )
            .when_some(
                self.saved_parse_json_destination_property(draft, theme, cx),
                |pane, destination| pane.child(div().flex_none().px_3().py_2().child(destination)),
            )
            .when_some(
                self.saved_set_variable_text_destination_property(draft, theme, cx),
                |pane, destination| pane.child(div().flex_none().px_3().py_2().child(destination)),
            )
            // Keep the typed editor entry outside the scrollable field list.
            // The compact drawer must not focus or paint it below its own clip.
            .when(
                draft.selected_node().is_some_and(|node| {
                    typed_json_binding::selected(node, draft.document().variables()).is_some()
                }),
                |pane| {
                    pane.child(
                        div()
                            .flex_none()
                            .px_3()
                            .py_2()
                            .child(self.typed_json_property(draft, theme, cx)),
                    )
                },
            )
            // The explicit return belongs to the Properties visit, not a
            // field row that may be clipped in a compact drawer.
            .when_some(self.use_return_button(theme, cx), |pane, action| {
                pane.child(div().flex_none().px_3().py_1().child(action))
            })
            .child(self.properties_body(draft, content, theme, cx))
    }

    fn properties_body(
        &self,
        draft: &Draft,
        content: Div,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let rail_size = px(ui::SCROLLBAR_GUTTER);
        // A reopened document or another selected step must not inherit a
        // live scrollbar drag, even if it paints at the same position.
        let rail_id = ElementId::Name(
            format!(
                "properties-scrollbar-{:p}-{}-{}",
                Rc::as_ptr(&self.document_session),
                draft.document().revision(),
                draft.selected.as_ref().map_or("", Id::as_str),
            )
            .into(),
        );
        // Field and Data Lens reveal still use this single canonical viewport.
        let scroll = self.binding_scroll.scroll.clone();
        let overflow = scroll.max_offset().y >= px(1.);
        let after_layout = scroll.clone();
        let owner = cx.entity().downgrade();
        div()
            .relative()
            .flex()
            .flex_1()
            .min_h_0()
            // Keep a stable gutter beside, never over, the typed controls.
            // Keeping the width fixed also avoids wrapping/overflow oscillation.
            .pr(rail_size)
            .child(
                div()
                    .id("properties-scroll")
                    .debug_selector(|| "properties-scroll".into())
                    .track_scroll(&scroll)
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(self.scope_details(draft, theme))
                    .child(content),
            )
            .when(overflow, |body| {
                body.child(
                    div()
                        .id("properties-scrollbar-track")
                        .debug_selector(|| "properties-scrollbar-track".into())
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .w(rail_size)
                        // Scroll without any focusable ancestor
                        // taking default mouse focus from the typed field.
                        .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                        .child(ui::scrollbar(
                            rail_id,
                            gpui_component::scroll::ScrollbarAxis::Vertical,
                            &scroll,
                        )),
                )
            })
            .child(
                // ScrollHandle gets real bounds during the scrolling child's
                // prepaint. Settle only when the painted overflow state differs;
                // never call refresh while drawing or run a polling frame loop.
                canvas(
                    move |_, w, _| {
                        if (after_layout.max_offset().y >= px(1.)) != overflow {
                            w.on_next_frame(move |_, app| {
                                let _ = owner.update(app, |_, cx| cx.notify());
                            });
                        }
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .size(px(0.)),
            )
    }

    fn slot(
        &self,
        target: Target,
        place: GapPlace,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let key = target.key();
        // Where the action under the pointer or the keyboard would go.
        let aimed = self.library_goes.as_deref() == Some(key.as_str());
        // A run keeps the workflow still, so nothing asks for a step then.
        let still = self.in_memory.is_none();
        let (last, words) = match place {
            GapPlace::Line(_, zoom) => {
                let last = target.ends_workflow() && still;
                (last, last && flowchart_paint::show_detail(zoom))
            }
            GapPlace::Row { last, .. } => (last && still, last && still),
        };
        // The mark on a line answers the pointer itself. The empty style asks
        // for a new frame when the pointer comes or goes.
        let element = if !words {
            button_base(theme, key.clone()).hover(|style| style)
        } else {
            button(theme, key.clone())
        };
        let (element, control) = self.canvas_control_on(element, key.clone(), None, cx);
        if let Some(control) = self.canvas_controls.borrow_mut().get_mut(&key) {
            control.target = Some(target.clone());
        }
        // Both typed drop handlers share the rendered hitbox, including pan,
        // zoom and clipping. Only the matching payload can consume a release.
        let lands =
            (!words && matches!(place, GapPlace::Row { .. })).then(steps_place::Lands::default);
        let element = self.reorder_gap(element, &target, lands.clone(), theme, cx);
        let element = self.file_drop_zone(element, Some(target.slot.clone()), false, cx);
        let description = target.description(self.locale);
        let click_target = target.clone();
        let palette_target = target.clone();
        let focus = control.focus.clone();
        let add = Msg::Source("Add a step", "Thêm bước");
        let slot = target.slot.clone();
        let menu_place = target.key();
        let offer = self.offer(&target).filter(|_| !cx.has_active_drag());
        let name = match &offer {
            Some(offer) => offer.words.clone(),
            None => { self.locale }
                .label(if last { add } else { Msg::AddAction })
                .to_owned(),
        };
        let element = self.library_gap(element, target, lands.clone(), theme, cx);
        element
            .aria_label(format!("{name}. {description}"))
            .on_action(cx.listener(move |this, _: &SearchCommands, window, cx| {
                this.open_palette(Some(palette_target.clone()), window, cx)
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_gap_menu(&menu_place, Some(event.position), window, cx);
                }),
            )
            .h(px(32.))
            .map(|element| match (place, lands, &offer) {
                (GapPlace::Line(_, zoom), _, Some(offer)) => {
                    let orientation = { self.document.editable() }
                        .map_or(Orientation::Vertical, |d| d.direction());
                    let words = words || paste_places::worded(zoom, orientation);
                    paste_places::offered(element, offer, zoom, words, theme)
                }
                (GapPlace::Row { level, .. }, Some(_), Some(offer)) => {
                    paste_places::offered_row(element, offer, level, theme)
                }
                (GapPlace::Row { .. }, None, Some(offer)) => {
                    paste_places::offered(element, offer, 1., true, theme).px_3()
                }
                (GapPlace::Line(ink, zoom), _, None) if !words => element
                    .justify_center()
                    .rounded_full()
                    .child(flowchart_paint::gap(
                        focus,
                        ink,
                        zoom,
                        (last, self.library_preview(aimed)),
                        theme,
                    )),
                (GapPlace::Line(_, zoom), _, None) => element
                    .justify_center()
                    .rounded_full()
                    .gap(px(4. * zoom))
                    .bg(rgb(if aimed { theme.selection } else { theme.node }))
                    .border_color(rgb(if aimed {
                        theme.accent
                    } else {
                        theme.button_edge
                    }))
                    .when(aimed, |place| place.border_dashed())
                    .text_size(px(flowchart_paint::caption_size(metrics::CAPTION, zoom)))
                    .whitespace_nowrap()
                    .child(Icon::Plus.glyph(theme.ink).size(px(14. * zoom.max(0.85))))
                    .child(self.locale.label(add)),
                (
                    GapPlace::Row {
                        level,
                        below_branch,
                        ..
                    },
                    Some(lands),
                    None,
                ) => self.thin_gap(
                    element,
                    &slot,
                    (focus, aimed),
                    lands,
                    (level, below_branch),
                    (theme, cx),
                ),
                (GapPlace::Row { level, .. }, None, None) => {
                    // The end of the workflow is the one place that always
                    // asks for a step. The ends of branches stay quiet.
                    let end = level.depth() == 0;
                    element
                        .rounded(px(metrics::CONTROL_RADIUS))
                        .pl(px(10.))
                        .pr_3()
                        .gap(px(6.))
                        .text_size(px(metrics::CAPTION))
                        .when(end, |place| {
                            place.border_dashed().border_color(rgb(theme.button_edge))
                        })
                        .when(!end, |place| place.text_color(rgb(theme.muted)))
                        .when(aimed, |place| {
                            place
                                .bg(rgb(theme.selection))
                                .border_dashed()
                                .border_color(rgb(theme.accent))
                        })
                        .child(Icon::Plus.glyph(theme.ink).size(px(14.)))
                        .child(self.locale.label(add))
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.put_in_place(&click_target, window, cx) {
                    return;
                }
                this.open_picker(
                    click_target.clone(),
                    Some(control.focus.clone()),
                    true,
                    window,
                    cx,
                );
            }))
    }

    /// What a step does, in one line, and the same for a screen reader where that
    /// says less.
    fn step_words(&self, draft: &Draft, node: &Node) -> (String, Option<String>) {
        let words;
        let mut aloud = None;
        let detail = match node {
            Node::Action {
                action: Action::Catalog(step),
                ..
            } if step.message_parts().is_some() => {
                words = log_parts::summary(
                    draft,
                    step.message_parts().unwrap_or_default(),
                    self.locale,
                );
                &words
            }
            // Never the id of an action: a step without a line of its own says
            // what it uses, or that it does not run.
            Node::Action {
                action: Action::Catalog(_),
                ..
            } => {
                let support = library::RunSupport::of_node(draft.document(), node);
                words = support
                    .runs()
                    .then(|| flowchart_node_output::uses(draft, node, self.locale))
                    .flatten()
                    .map(|(shown, said)| {
                        aloud = Some(said);
                        shown
                    })
                    .unwrap_or_else(|| self.locale.label(support.short()).to_owned());
                &words
            }
            Node::If { condition, .. } => self.locale.label(flowchart_card::always(*condition)),
            Node::IfV2 { condition, .. } => {
                words = flowchart_card::condition_words(draft, condition, self.locale);
                &words
            }
            Node::Try { retry, .. } => {
                words = crate::model::retry_words(*retry, self.locale);
                &words
            }
            Node::Call { .. } => {
                words = crate::model::call_words(draft, node, self.locale);
                &words
            }
            Node::ForEach { items, .. } => {
                let caption = loop_form::caption(draft, items, node.loop_locals(), self.locale);
                words = match self.run_loop_progress(node.id()) {
                    Some(progress) => format!("{caption} · {progress}"),
                    None => caption,
                };
                &words
            }
            Node::Control { kind, .. } => self.locale.label(match kind {
                Control::Continue => Msg::Source("Next iteration", "Sang lượt tiếp theo"),
                Control::Break => Msg::Source("Exit loop", "Thoát vòng lặp"),
                Control::Stop => Msg::Source("End run", "Kết thúc lần chạy"),
            }),
            _ => node_detail(node),
        };
        (detail.to_owned(), aloud)
    }

    fn node_button(
        &self,
        draft: &Draft,
        node: &Node,
        scope: &str,
        presentation: NodePresentation,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = node.id().clone();
        let (row, zoom, flow_ordinal) = match presentation {
            NodePresentation::Step { index, depth, .. } => (Some((index, depth)), 1., None),
            NodePresentation::Flow { scale, ordinal, .. } => (None, scale, Some(ordinal)),
        };
        let (columns, quiet, digits) = match presentation {
            NodePresentation::Step {
                columns,
                quiet,
                digits,
                ..
            } => (columns, quiet, digits),
            NodePresentation::Flow { passed, .. } => (steps_place::Columns::Step, passed, 0),
        };
        let away = matches!(presentation, NodePresentation::Flow { away: true, .. });
        let title = draft.localized_title(node, self.locale).to_owned();
        let wrap_step_title = row.is_some() && self.comfortable;
        let step_height = self.step_row_height();
        let (detail, aloud) = self.step_words(draft, node);
        let detail = detail.as_str();
        let named = flowchart_node_output::known(draft, node, self.locale);
        let output = named.as_deref().map(flowchart_node_output::Named::caption);
        let narrow_card =
            matches!(presentation, NodePresentation::Flow { width, .. } if width < 180.);
        let detailed_flow = row.is_none() && flowchart_paint::show_detail(zoom);
        // At a stop only one card is lit: the one that waits.
        let selected = self.marks_step(draft, &id) && self.navigation.held.get().is_none();
        let (element, control) =
            self.canvas_control(format!("node-{}", id.as_str()), Some(&id), theme, cx);
        let painted = DraftPin::for_draft(&self.document_session, draft);
        let view = draft.view;
        let element = self.reorder_source(element, node, &title, theme, cx);
        let context_id = id.clone();
        let folded = self.folded_words(draft, node).is_some();
        let inside = folded.then(|| self.inside_mark(std::slice::from_ref(node)));
        let refused = self.refused_mark(draft, &id);
        let mark = refused.or(inside.flatten()).or_else(|| {
            self.running_mark(&id)
                .map(|mark| flowchart_card::RunMark {
                    kind: "node",
                    label: mark.label(self.locale),
                    glyph: mark.glyph(theme),
                    ended: false,
                })
                .or_else(|| {
                    let mark = self.run_terminal_mark(&id)?;
                    Some(flowchart_card::RunMark {
                        kind: "terminal",
                        label: mark.label(self.locale),
                        glyph: mark.glyph(theme),
                        ended: mark.ended(),
                    })
                })
                .or_else(|| self.check_mark(node, folded))
        });
        let evidence = row
            .is_none()
            .then(|| self.canvas_evidence(node))
            .flatten()
            .unwrap_or_default();
        let mark = if evidence.stop {
            Some(flowchart_card::RunMark {
                kind: "terminal",
                label: self.locale.label(Msg::Source("Stopped", "Đã dừng")),
                glyph: (Icon::Stop, theme.muted),
                ended: false,
            })
        } else {
            mark
        };
        let counts = row.is_none().then(|| self.filter_counts(node)).flatten();
        let said = aloud.as_deref().unwrap_or(detail);
        let mut accessible_label = if let Some((row, _)) = row {
            let step = self.locale.format(Pattern::StepPosition { row });
            format!("{step}. {title}. {said}. {scope}")
        } else if let Some(ordinal) = flow_ordinal {
            let step = self.locale.format(Pattern::StepPosition { row: ordinal });
            format!("{step}. {title}. {said}. {scope}")
        } else {
            format!("{title}. {said}. {scope}")
        };
        if let Some((name, value)) = &evidence.row {
            accessible_label.push_str(&format!(". {name} {value}"));
        }
        if let Some(time) = &evidence.time {
            accessible_label.push_str(&format!(". {time}"));
        }
        if let Some(mark) = mark {
            accessible_label.push_str(". ");
            accessible_label.push_str(mark.label);
        }
        if let Some((kept, removed)) = counts {
            accessible_label.push_str(&format!(
                ". {} {kept} · {} {removed}",
                self.locale.label(Msg::Source("Kept", "Giữ")),
                self.locale.label(Msg::Source("Removed", "Bỏ"))
            ));
        }
        if draft.stops_before(&id) {
            accessible_label.push_str(". ");
            accessible_label.push_str(self.locale.label(stop_marks::STOPS));
        }
        // What runs a subflow shows its steps, and where a run stopped in them.
        let inside = self.inside(draft, node);
        let stopped = { inside.as_ref() }.and_then(|inside| inside.stopped.clone());
        let reached = (matches!(node, Node::Call { .. }) && (row.is_none() || inside.is_some()))
            .then(|| subflow_card::CardData::for_draft(&self.card_data, draft))
            .and_then(|data| self.reached_aloud(data.reached(node.id())));
        for words in stopped.iter().chain(&reached) {
            accessible_label.push_str(". ");
            accessible_label.push_str(words);
        }
        if let Some(output) = &output {
            accessible_label.push_str(". ");
            accessible_label.push_str(output);
        }
        let folded_words = self.folded_words(draft, node);
        if let Some(words) = &folded_words {
            accessible_label.push_str(". ");
            accessible_label.push_str(words);
        }
        let naming = self.step_name_input(&id, cx);
        let room = match presentation {
            NodePresentation::Flow { width, .. } => width,
            NodePresentation::Step { .. } => 0.,
        };
        let inside = inside.filter(|_| detailed_flow && !narrow_card && naming.is_none());
        let holds = inside.is_some();
        let chooses_id = id.clone();
        // What such a card opens is the steps that it shows. Its form has a
        // button of its own in Properties.
        let runs_subflow = draft.called(node).is_some();
        let chooses = cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
            // Enter opens the step that is chosen already, like a double click.
            let chosen = this.document.editable().is_some_and(|draft| {
                draft.selected.as_ref() == Some(&chooses_id) && draft.additional_steps.is_empty()
            });
            let opens = match event {
                gpui::ClickEvent::Mouse(click) => click.down.click_count == 2,
                _ => chosen,
            };
            this.select_painted_card(
                event.modifiers(),
                (&chooses_id, view, &painted, &control.focus),
                window,
                cx,
            );
            let modifiers = event.modifiers();
            if opens && !modifiers.control && !modifiers.shift {
                match runs_subflow {
                    true => this.open_subflow(subflow_canvas::Origin::Card, window, cx),
                    false => this.edit_step(window, cx),
                }
            }
        });
        let moves = self.locale.label(Msg::Source(
            "Ctrl+Up or Ctrl+Down moves to the previous or next step in this sequence.",
            "Ctrl+Mũi tên lên hoặc xuống chuyển đến bước trước hoặc tiếp theo trong cùng nhánh.",
        ));
        // Far from the window nobody sees its face. The keyboard and a screen
        // reader still find the step.
        if away && naming.is_none() {
            return element
                .aria_label(accessible_label)
                .aria_description(moves)
                .when(steps_fold::holds_steps(node), |step| {
                    step.aria_expanded(!self.puts_away(draft, node.id()))
                })
                .aria_keyshortcuts("Control+ArrowUp Control+ArrowDown")
                .aria_selected(selected)
                .w_full()
                .on_click(chooses);
        }
        let output_detail = output.clone().unwrap_or_else(|| detail.to_owned());
        // Across, no line is long enough to name a table beside it.
        let across = draft.direction() == Orientation::Horizontal;
        let card_detail = match &named {
            Some(named) if !across => named.line(),
            _ => output_detail.clone(),
        };
        let middle = !across
            && named
                .as_ref()
                .is_some_and(|named| named.cut_in_the_middle());
        // A wide row names the result in a column of its own.
        let row_named = named
            .as_deref()
            .filter(|_| columns > steps_place::Columns::Step);
        let row_detail = match row_named {
            Some(named) => named.goes_in().unwrap_or_default(),
            None => output_detail.clone(),
        };
        let row_detail = match &folded_words {
            Some(words) if row_detail.is_empty() => words.clone(),
            Some(words) => format!("{row_detail} · {words}"),
            None => row_detail,
        };
        let results = row_named.and_then(|named| {
            steps_place::results(id.as_str(), &named.results, columns, self.locale, theme)
        });
        // The whole text of a card that shortens it, and the word for its mark.
        let tooltip_label = flowchart_card::tip(
            &title,
            &output_detail,
            output
                .as_ref()
                .map(|_| library::RunSupport::of_node(draft.document(), node)),
            mark.map(|mark| mark.label),
            self.locale,
        );
        let tooltip_label =
            { stopped.into_iter() }.fold(tooltip_label, |label, words| format!("{label}\n{words}"));
        // The pale card and its dashed line say it, as in Steps the heading does.
        let passed = row.is_none() && (quiet || evidence.skipped);
        let mark = mark.filter(|_| !passed);
        // A chosen step is read, so it keeps its colours.
        let pale = passed && !selected;
        let opens = (row.is_none() && !narrow_card && naming.is_none())
            .then(|| self.card_opens(draft, node, zoom, theme))
            .flatten();
        // The name of a card grows no more, and the card has more to show.
        let (whole, zoom) = (zoom, flowchart_paint::letters(zoom));
        let long = whole > zoom && opens.is_none();
        let (top, rows) = opens.map(|open| (open.top, open.rows)).unzip();
        let name_id = id.clone();
        let names = cx.listener(move |s, event: &gpui::ClickEvent, w, c| {
            if event.click_count() == 2 && s.names_step(&name_id, w, c) {
                c.stop_propagation();
            }
        });
        let (wrap_name, clock) = evidence
            .time
            .as_deref()
            .map_or((detailed_flow, None), |time| {
                flowchart_run::title_clock(&title, time, room, whole, cx)
            });
        let tooltip_label = match &evidence.time {
            Some(time) => format!("{tooltip_label}\n{time}"),
            None => tooltip_label,
        };
        let visual_title = div()
            .font_weight(FontWeight::SEMIBOLD)
            .when(quiet, |title| title.text_color(rgb(theme.muted)))
            .child(title);
        let visual_title = if row.is_some() {
            let selector = format!("steps-title-{}", id.as_str());
            visual_title
                .id(selector.clone())
                .debug_selector(move || selector)
                .on_click(names)
                // What the step does follows its name.
                .flex_none()
                .max_w(gpui::relative(0.6))
                // Keep two lines in the same comfortable row to preserve
                // indentation, scroll anchoring and drag slot geometry.
                .when(wrap_step_title, |title| {
                    title.min_w_0().line_height(px(16.)).line_clamp(2)
                })
                .when(!wrap_step_title, |title| title.truncate())
                .into_any_element()
        } else {
            let selector = format!("flowchart-title-{}", id.as_str());
            visual_title
                .id(selector.clone())
                .debug_selector(move || selector)
                .on_click(names)
                // Keep clear of the step number in the card's corner. Its text
                // stops shrinking at the legible size, so reserve that size.
                .mr(px(flow_ordinal
                    .filter(|_| self.choices.numbers && mark.is_none())
                    .map_or(0., |ordinal| {
                        let digits = ordinal.to_string().len() as f32;
                        flowchart_paint::caption_size(11., zoom) * 0.7 * digits + 12.
                    })))
                .when(wrap_name, |name| {
                    name.flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .line_height(px(17. * zoom.max(0.85)))
                        .line_clamp(2)
                })
                .when(!wrap_name, |name| name.truncate())
                .into_any_element()
        };
        let writes = naming.is_some();
        let instrument = matches!(presentation, NodePresentation::Flow { values: true, .. })
            && detailed_flow
            && !narrow_card
            && !writes
            && top.is_none();
        let visual_title = naming.unwrap_or(visual_title);
        element
            .aria_label(accessible_label)
            // A row of Steps has room for its texts, except for the values.
            // Its menu is read without the words of the step over it.
            .when(
                self.menu.is_none() && (row.is_none() || output.is_some()),
                |element| {
                    element.tooltip(move |_, cx| {
                        cx.new(|_| rail::RailTip::flow_node(tooltip_label.clone(), theme))
                            .into()
                    })
                },
            )
            .aria_description(moves)
            .when(steps_fold::holds_steps(node), |step| {
                step.aria_expanded(!self.puts_away(draft, node.id()))
            })
            .aria_keyshortcuts(if view == View::Steps {
                "Control+ArrowUp Control+ArrowDown Control+Space Shift+ArrowUp Shift+ArrowDown"
            } else {
                "Control+ArrowUp Control+ArrowDown"
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &gpui::MouseDownEvent, w, c| {
                    c.stop_propagation();
                    this.open_node_menu(Some((&context_id, event.position)), w, c);
                }),
            )
            .aria_selected(selected)
            .when(row.is_some(), |step| step.h(px(step_height)))
            .w_full()
            .px(px(10. * whole))
            .when(row.is_some(), |step| step.pr(px(30.)).gap(px(8.)))
            .when(row.is_none(), |card| {
                card.when(mark.is_some() && !instrument, |card| {
                    card.pr(px(30. * zoom.max(0.75)))
                })
                .gap(px(10. * zoom))
            })
            .text_size(px(if row.is_some() {
                metrics::BODY
            } else {
                flowchart_paint::title_size(metrics::BODY, zoom)
            }))
            .line_height(px(18. * zoom.max(0.85)))
            .min_w_0()
            .map(|element| {
                if row.is_none() {
                    let card = flowchart_card::base(element, whole, theme);
                    return card.when_some(top, |card, top| card.items_start().pt(px(top)));
                }
                element.when(selected, |step| step.bg(rgb(theme.selection)))
            })
            .when_some(row, |element, (index, depth)| {
                let selector = format!("steps-number-{}", id.as_str());
                element.aria_level(depth + 1).child(
                    div()
                        .debug_selector(move || selector)
                        .flex_none()
                        .min_w(px((digits as f32 * 9.).max(18.)))
                        .text_right()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(index.to_string()),
                )
            })
            .map(|element| {
                let icon = node_icon(node);
                let size = px(16. * zoom.max(0.75));
                let selector = format!("designer-glyph-{}-{}", id.as_str(), icon.asset());
                let tone = theme.tone(node_family(node));
                let tint = tone.ink;
                let glyph = div()
                    .id(selector.clone())
                    .debug_selector(move || selector)
                    .flex_none()
                    .size(size)
                    .child(icon.glyph(tint).size(size));
                let tile = {
                    // The tile gives each step a face that is found at a glance.
                    let (side, radius) = match row {
                        Some(_) => (26., metrics::CONTROL_RADIUS),
                        None if instrument => (22. * zoom, 6. * zoom),
                        None => (34. * zoom.max(0.6), metrics::CARD_RADIUS * zoom),
                    };
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(narrow_card || (holds && !instrument), |tile| tile.hidden())
                        .size(px(side))
                        .rounded(px(radius))
                        .when(quiet, |tile| tile.opacity(if passed { 0.4 } else { 0.6 }))
                        .bg(rgb(tone.fill))
                        .child(glyph)
                };
                if instrument {
                    let header = div()
                        .w_full()
                        .flex_none()
                        .flex()
                        .relative()
                        .items_center()
                        .min_h(px(if clock.is_some() { 34. } else { 22. } * zoom))
                        .gap(px(7. * zoom))
                        .when(mark.is_some() || clock.is_some(), |header| {
                            header.pr(px(if clock.is_some() || self.choices.numbers {
                                50. * zoom.max(0.85)
                            } else {
                                22. * zoom.max(0.75)
                            }))
                        })
                        .child(tile)
                        .child(visual_title)
                        .when_some(clock, |header, time| {
                            header.child(
                                div()
                                    .debug_selector(|| format!("flowchart-time-{}", id.as_str()))
                                    .absolute()
                                    .right_0()
                                    .bottom_0()
                                    .flex_none()
                                    .text_size(px(flowchart_paint::caption_size(11., zoom)))
                                    .text_color(rgb(theme.muted))
                                    .child(time.to_owned()),
                            )
                        });
                    let card = element
                        .flex_col()
                        .items_start()
                        .justify_start()
                        .pt(px(9. * zoom))
                        .gap(px(5. * zoom))
                        .child(header);
                    if let Some(inside) = inside.filter(|i| i.stopped.is_some()) {
                        let room = (room - 20.) * whole;
                        return card.child(inside.view(id.as_str(), room, zoom, theme));
                    }
                    let face = flowchart_values::Face::new(
                        draft,
                        node,
                        named.as_deref(),
                        detail,
                        self.locale,
                    );
                    return card.child(
                        face.observed(evidence.row.as_ref(), counts.is_some())
                            .view(id.as_str(), zoom, theme, counts, self.locale)
                            .when(pale, |v| v.opacity(0.7)),
                    );
                }
                element.child(tile).child(
                    div()
                        .flex()
                        .when(row.is_none(), |label| label.flex_col())
                        .when(row.is_some(), |label| {
                            label.items_center().gap_3().h(px(step_height))
                        })
                        .min_w_0()
                        .flex_1()
                        .when(pale, |label| label.opacity(0.7))
                        .child(visual_title)
                        .when(row.is_some() && !writes, |label| {
                            let selector = format!("steps-detail-{}", id.as_str());
                            label.child(
                                div()
                                    .id(selector.clone())
                                    .debug_selector(move || selector)
                                    .min_w_0()
                                    .flex_1()
                                    .text_size(px(metrics::CAPTION))
                                    .text_color(rgb(theme.muted))
                                    .truncate()
                                    .child(row_detail),
                            )
                        })
                        .children(inside.map(|inside| {
                            let room = (room - 20.) * whole - 24. * zoom;
                            inside
                                .view(id.as_str(), room, zoom, theme)
                                .mt(px(3. * zoom))
                        }))
                        .when(detailed_flow && !writes && !holds, |label| {
                            let prefix = if output.is_some() {
                                "flowchart-node-output"
                            } else {
                                "flowchart-detail"
                            };
                            let selector = format!("{prefix}-{}", id.as_str());
                            label.child(
                                div()
                                    .id(selector.clone())
                                    .debug_selector(move || selector)
                                    .text_size(px(flowchart_paint::caption_size(
                                        metrics::CAPTION,
                                        zoom,
                                    )))
                                    .line_height(px(16. * zoom.max(0.85)))
                                    .text_color(rgb(theme.muted))
                                    .when(long, |detail| detail.whitespace_normal().line_clamp(3))
                                    .when(!long, |detail| {
                                        detail.truncate().when(middle, Styled::text_ellipsis_middle)
                                    })
                                    .child(card_detail),
                            )
                        }),
                )
            })
            .children(results)
            .children(rows)
            .when_some(
                flow_ordinal.filter(|_| self.choices.numbers && flowchart_paint::show_detail(zoom)),
                |card, ordinal| {
                    let selector = format!("flowchart-number-{}-{ordinal}", id.as_str());
                    // The number names the step in Steps, Properties and run reports.
                    card.child(
                        div()
                            .id(selector.clone())
                            .debug_selector(move || selector)
                            .absolute()
                            .top(px(5. * zoom))
                            .right(px(if mark.is_some() {
                                26. * zoom
                            } else {
                                6. * zoom
                            }))
                            .px(px(5. * zoom))
                            .rounded(px(metrics::CHIP_RADIUS * zoom))
                            .bg(rgb(theme.hover))
                            .text_size(px(flowchart_paint::caption_size(12., zoom)))
                            .line_height(px(14. * zoom.max(0.85)))
                            .text_color(rgb(theme.muted))
                            .child(ordinal.to_string()),
                    )
                },
            )
            .map(|element| {
                if row.is_none() {
                    return flowchart_card::state(
                        element,
                        id.as_str(),
                        selected,
                        mark,
                        whole,
                        theme,
                    );
                }
                element.children(mark.map(|mark| mark.view(id.as_str(), 1., theme)))
            })
            .on_click(chooses)
    }

    #[cfg(test)]
    fn activate_painted_canvas_card(
        &mut self,
        (id, view, painted, focus): (&Id, View, &DraftPin, &FocusHandle),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_painted_card(Default::default(), (id, view, painted, focus), window, cx);
    }

    fn select_painted_card(
        &mut self,
        modifiers: gpui::Modifiers,
        (id, view, painted, focus): (&Id, View, &DraftPin, &FocusHandle),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opens_properties = Self::compact(window)
            && self.workbench.drawer != Some(Side::Left)
            && !self.show_panel(Panel::Properties, window);
        // Wide and compact cards both act on the exact visit that painted them.
        if self.blocked(cx)
            || !window.is_window_active()
            || !focus.is_rendered(window)
            || !self.document.editable().is_some_and(|draft| {
                draft.view == view && painted.matches_draft(&self.document_session, draft)
            })
        {
            return;
        }
        if self.property.is_none()
            && let Some(draft) = self.document.editable_mut()
        {
            draft.select_steps(id, modifiers.control, modifiers.shift);
            self.retire_branch_caller();
            if !modifiers.control && !modifiers.shift {
                self.follow_step(id, window, cx);
            }
            if view == View::Steps && (modifiers.control || modifiers.shift) {
                window.focus(focus, cx);
            }
            if opens_properties && !modifiers.control && !modifiers.shift {
                self.workbench.drawer = Some(Side::Right);
                self.drawer_from = Some(focus.clone());
                self.focus_properties_entry(window, cx);
            }
        }
        cx.notify();
    }

    /// The arms that the last run did not come by, an outer one with all that
    /// lies in it.
    fn passed_arms(&self, arms: &[crate::graph::Arm]) -> Vec<bool> {
        let mut passed: Vec<bool> = Vec::with_capacity(arms.len());
        for arm in arms {
            let outer = arm.outer.is_some_and(|outer| passed[outer]);
            passed.push(outer || self.run_passed_by(&arm.steps));
        }
        passed
    }

    fn literal_conditions(nodes: &[Node], conditions: &mut HashMap<Id, bool>) {
        for node in nodes {
            match node {
                Node::If {
                    id,
                    condition,
                    then_body,
                    else_body,
                } => {
                    conditions.insert(id.clone(), *condition);
                    Self::literal_conditions(then_body, conditions);
                    Self::literal_conditions(else_body, conditions);
                }
                Node::IfV2 {
                    id,
                    condition: lensweft_editor::IfV2Condition::Literal(value),
                    then_body,
                    else_body,
                } => {
                    conditions.insert(id.clone(), *value);
                    Self::literal_conditions(then_body, conditions);
                    Self::literal_conditions(else_body, conditions);
                }
                _ => {
                    for (_, children) in node.arms() {
                        Self::literal_conditions(children, conditions);
                    }
                }
            }
        }
    }

    fn flowchart(
        &self,
        draft: &Draft,
        layout: &camera::Layout,
        // The zoom, the window's reach and where it looks.
        (z, reach, offset): (f32, (f32, f32), Point<Pixels>),
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let orientation = draft.direction();

        let graph = layout.borrow_dependent();
        // Keep a margin around the window for the next frame.
        let far = |at: (f32, f32), size: (f32, f32)| {
            let beyond = |at: f32, size: f32, offset: Pixels, reach: f32| {
                let at = at * z + f32::from(offset);
                at + size * z < -AWAY || at > reach + AWAY
            };
            beyond(at.0, size.0, offset.x, reach.0) || beyond(at.1, size.1, offset.y, reach.1)
        };
        let passed = self.passed_arms(&graph.arms);
        let is_passed = |arm: Option<usize>| arm.is_some_and(|arm| passed[arm]);
        // The other arm was passed by, so the run went along this one.
        let parent = |arm: &crate::graph::Arm| arm.steps.scope.last().map(|s| s.parent.clone());
        let forks: std::collections::HashSet<_> = (graph.arms.iter().zip(&passed))
            .filter(|(_, passed)| **passed)
            .map(|(arm, _)| parent(arm))
            .collect();
        let went: Vec<bool> = (graph.arms.iter().zip(&passed))
            .map(|(arm, passed)| !passed && forks.contains(&parent(arm)))
            .collect();
        // A literal condition is known before a run. Only quiet its wire,
        // without claiming execution or disabling authoring in either arm.
        let literal_conditions = &layout.borrow_owner().conditions;
        let mut skipped = Vec::with_capacity(graph.arms.len());
        for arm in &graph.arms {
            let literal = arm.steps.scope.last().and_then(|step| {
                literal_conditions.get(&step.parent).copied().map(|value| {
                    matches!(
                        (value, step.branch),
                        (true, Branch::Else) | (false, Branch::Then)
                    )
                })
            }) == Some(true);
            skipped.push(literal || arm.outer.is_some_and(|outer| skipped[outer]));
        }
        // While a run waits, what it has not come to yet stands back.
        let stands_back = |node: &Node| {
            self.is_ahead(node.id())
                || (!self.run_goes_on()
                    && matches!(
                        self.run_terminal_mark(node.id()),
                        Some(in_memory_run::run_summary::TerminalMark::NotTaken)
                    ))
        };
        let flows = &layout.borrow_owner().flows;
        let ink = |source: crate::graph::Source<'_>, arm: Option<usize>| {
            let passed = is_passed(arm) || arm.is_some_and(|arm| skipped[arm]);
            let color = if passed || source.is_some_and(|node| self.leads_ahead(node.id())) {
                theme.control_outline
            } else {
                flows.ink(source, theme)
            };
            flowchart_paint::Ink {
                color,
                passed,
                between_rows: false,
            }
        };
        let connectors = Self::graph_paths(graph, orientation, z, ink, far);
        let folds = graph.folds.clone();
        let frames = graph
            .frames
            .iter()
            .filter(|f| !far(f.origin, f.size))
            .map(|frame| {
                let passed = is_passed(frame.arm);
                self.frame_under(draft, frame, &folds, (z, passed), theme)
            });
        let frames: Vec<_> = frames.collect();
        // The fold buttons stand over the cards, on the edge where the line leaves.
        let tags: Vec<_> = graph
            .items
            .iter()
            .filter(|item| flowchart_paint::show_detail(z) && !far(item.origin, item.size))
            .filter_map(|item| {
                use step_blocks::Fold;
                let (what, count) = match item.kind {
                    Kind::Node(node, _) if steps_fold::holds_steps(node) => {
                        let folded = folds.holds(node);
                        let inside = folded.then(|| steps_fold::steps_inside(node));
                        (Fold::Step(node.id().clone()), (folded, inside))
                    }
                    Kind::Block(_, at) => {
                        let id = folds.blocks[at].0.id.clone();
                        (Fold::Block(id), (true, None))
                    }
                    _ => return None,
                };
                let ((x, y), (w, h)) = (item.origin, item.size);
                let edge = match orientation {
                    Orientation::Vertical => (x + w / 2., y + h),
                    Orientation::Horizontal => (x + w, y + h / 2.),
                };
                let edge = (edge.0 * z, edge.1 * z);
                Some(self.fold_tag(what, count, edge, theme, cx))
            })
            .collect();
        let dots = |far: &dyn Fn((f32, f32), (f32, f32)) -> bool| -> Vec<AnyElement> {
            let items = graph
                .items
                .iter()
                .filter(|item| !far(item.origin, item.size));
            let dot = |item: &crate::graph::Item| {
                let Kind::Node(node, _) = item.kind else {
                    return None;
                };
                let shown = flowchart_paint::show_detail(z) || draft.stops_before(node.id());
                if !shown || self.editing_child() {
                    return None;
                }
                // A line comes in at the middle when the steps go across.
                let down = match orientation {
                    Orientation::Vertical => 0.5,
                    Orientation::Horizontal => 0.82,
                };
                let edge = (item.origin.0 * z, (item.origin.1 + item.size.1 * down) * z);
                Some(self.stop_dot(draft, node.id(), edge, theme, cx))
            };
            items.filter_map(dot).collect()
        };
        // The words of a place take the room of the name beside the line.
        let places =
            self.placing.is_some() && paste_places::worded(z, orientation) && !cx.has_active_drag();
        let dots = dots(&far);
        let incoming = self
            .run_goes_on()
            .then(|| {
                graph.items.iter().find_map(|item| {
                    let Kind::Node(node, _) = item.kind else {
                        return None;
                    };
                    if far(item.origin, item.size)
                        || self.running_mark(node.id()) != Some(in_memory_run::RunningMark::Now)
                    {
                        return None;
                    }
                    flowchart_run::incoming(
                        graph,
                        orientation,
                        node.id(),
                        z,
                        theme,
                        cx.reduce_motion(),
                    )
                })
            })
            .flatten();
        let data = subflow_card::CardData::for_draft(&self.card_data, draft);
        let tables: Vec<_> = graph
            .items
            .iter()
            .filter_map(|item| match item.kind {
                Kind::Node(node, _)
                    if !places && !is_passed(item.arm) && !far(item.origin, item.size) =>
                {
                    let line = (
                        item.origin.0 + item.size.0 / 2.,
                        item.origin.1 + item.size.1,
                    );
                    let line = (line.0 * z, line.1 * z);
                    if (folds.values && (self.last_run().is_none() || self.last_run_is_old()))
                        || self.gives_what_stands_there(node)
                    {
                        return None;
                    }
                    self.step_tables(draft, node, data.passed_on(node.id()), (line, z), theme, cx)
                }
                _ => None,
            })
            .collect();
        let threads = self
            .in_memory
            .is_none()
            .then(|| self.step_threads(draft, &graph.items, &data.writers, z, theme, cx))
            .flatten();
        // Beside the cards of the main way only: the ways of an If have no room.
        let beside: Vec<_> = graph
            .items
            .iter()
            .filter(|item| {
                orientation == Orientation::Vertical
                    && item.arm.is_none()
                    && !far(item.origin, item.size)
            })
            .filter_map(|item| match item.kind {
                Kind::Node(node @ Node::Call { .. }, _) => {
                    let edge = (
                        (item.origin.0 + item.size.0) * z,
                        (item.origin.1 + item.size.1 / 2.) * z,
                    );
                    self.reached_beside(node, data.reached(node.id()), edge, z, theme)
                }
                _ => None,
            })
            .collect();
        let mut authored_ordinal = 0;
        let lit = self.lit_data(draft).filter(|_| self.in_memory.is_none());
        #[cfg(test)]
        self.navigation.cards.set(0);
        let mut distant = Vec::new();
        let items = graph.items.iter().cloned().map(|item| {
            let (x, y) = item.origin;
            let (w, h) = item.size;
            let (mut x, mut y, mut w, mut h) = (x * z, y * z, w * z, h * z);
            match item.kind {
                Kind::Node(..)
                    if folds.values && !flowchart_paint::show_detail(z) && h > 64. * z =>
                {
                    y += (h - 64. * z) / 2.;
                    h = 64. * z;
                }
                Kind::Slot(ref target) => {
                    let last = target.ends_workflow() && self.in_memory.is_none();
                    let place = flowchart_paint::gap_place((x, y, w, h), z, last, orientation);
                    (x, y, w, h) = (place.x, place.y, place.width, place.height);
                    if last {
                        let part = flowchart_paint::letters(z) / z;
                        let (wide, high) = (w * part, h * part);
                        (x, y) = (x + (w - wide) / 2., y + (h - high) / 2.);
                        (w, h) = (wide, high);
                    }
                    if places && self.offer(target).is_some() {
                        let wide = paste_places::PILL * z;
                        x -= (wide - w) / 2.;
                        w = wide;
                    }
                }
                // The line comes to its edge, however large the canvas is.
                Kind::Start | Kind::End => {
                    let start = matches!(item.kind, Kind::Start);
                    let part = flowchart_paint::letters(z) / z;
                    let (wide, high) = (w * part, h * part);
                    let ends = |size: f32, now: f32| if start { size - now } else { 0. };
                    match orientation {
                        Orientation::Vertical => {
                            x += (w - wide) / 2.;
                            y += ends(h, high);
                        }
                        Orientation::Horizontal => {
                            x += ends(w, wide);
                            y += (h - high) / 2.;
                        }
                    }
                    (w, h) = (wide, high);
                }
                Kind::Join => {
                    let visible = flowchart_paint::join_port(x, y, w, h);
                    (x, y, w, h) = (visible.x, visible.y, visible.width, visible.height);
                }
                _ => {}
            }
            if far(item.origin, item.size)
                && let Some(place) = self.far_place(&item.kind, ((x, y), (w, h)), &mut distant, cx)
            {
                if let Kind::Node(node, _) = item.kind {
                    authored_ordinal += 1;
                    if folds.holds(node) {
                        authored_ordinal += steps_fold::steps_inside(node);
                    }
                }
                return place;
            }
            #[cfg(test)]
            if matches!(item.kind, Kind::Node(..)) {
                self.navigation.cards.update(|n| n + 1);
            }
            let is_end = matches!(item.kind, Kind::End);
            let ahead = match item.kind {
                Kind::Node(node, _) => stands_back(node),
                Kind::Block(steps, _) => steps.iter().all(stands_back),
                Kind::End => item.source.is_some_and(|node| self.leads_ahead(node.id())),
                _ => false,
            };
            let holds = matches!(item.kind, Kind::Node(Node::Call { .. }, _))
                && flowchart_paint::show_detail(z)
                && !is_passed(item.arm);
            // What the steps do with the one chosen in Data; none leaves them pale.
            let does = lit.as_ref().and_then(|lit| {
                let (steps, folded) = match item.kind {
                    Kind::Node(node, _) => (std::slice::from_ref(node), folds.holds(node)),
                    Kind::Block(steps, _) => (steps, true),
                    _ => return None,
                };
                Some((lit.family(), lit.words(steps, folded, self.locale)))
            });
            let leaves = match item.kind {
                Kind::Node(node, _) => self.moves_away(node.id()),
                Kind::Block(steps, _) => steps.iter().all(|node| self.moves_away(node.id())),
                _ => false,
            };
            let content = match item.kind {
                Kind::Block(steps, at) => {
                    let ordinal = authored_ordinal + 1;
                    authored_ordinal += step_blocks::all_steps(steps);
                    let shown = step_blocks::Shown {
                        block: &folds.blocks[at].0,
                        steps,
                        folded: true,
                        ordinal,
                    };
                    let passed = is_passed(item.arm);
                    let face = step_blocks::BlockFace::Card {
                        zoom: flowchart_paint::letters(z),
                        passed,
                    };
                    self.block_face(draft, shown, face, theme, cx)
                }
                Kind::Name(at) => {
                    let block = &folds.blocks[at].0;
                    let place = block.steps.first().and_then(|id| draft.root().locate(id));
                    let Some((sequence, first)) = place else {
                        return faces::Place::Draw(gpui::Empty.into_any_element());
                    };
                    let shown = step_blocks::Shown {
                        block,
                        steps: &sequence.nodes[first..first + block.steps.len()],
                        folded: false,
                        ordinal: authored_ordinal + 1,
                    };
                    let face = step_blocks::BlockFace::Name { zoom: z };
                    self.block_face(draft, shown, face, theme, cx)
                }
                Kind::Start | Kind::End => {
                    let start = matches!(item.kind, Kind::Start);
                    let label =
                        self.locale
                            .label(if start { Msg::FlowStart } else { Msg::FlowEnd });
                    Self::flowchart_terminal(
                        start,
                        label.into(),
                        flowchart_paint::letters(z),
                        theme,
                    )
                }
                Kind::Node(node, scope) => {
                    authored_ordinal += 1;
                    let ordinal = authored_ordinal;
                    if folds.holds(node) {
                        authored_ordinal += steps_fold::steps_inside(node);
                    }
                    self.node_button(
                        draft,
                        node,
                        self.locale.label(scope),
                        NodePresentation::Flow {
                            values: folds.values,
                            width: item.size.0,
                            scale: z,
                            ordinal,
                            passed: is_passed(item.arm),
                            away: far(item.origin, item.size),
                        },
                        theme,
                        cx,
                    )
                    .h_full()
                    .into_any_element()
                }
                Kind::Slot(target) => self
                    .slot(
                        target,
                        GapPlace::Line(
                            ink(item.source, item.arm).color,
                            flowchart_paint::letters(z),
                        ),
                        theme,
                        cx,
                    )
                    .w_full()
                    .h_full()
                    .into_any_element(),
                Kind::Ghost => self
                    .landing_card(theme, cx)
                    .unwrap_or_else(|| self.ghost_card(z, theme, cx)),
                // Too small for the text: Steps and the card still say it.
                Kind::Branch(label)
                    if (label == crate::graph::LOOP_CAPTION
                        || label == crate::graph::LOOP_EXIT_CAPTION)
                        && !flowchart_paint::show_detail(z) =>
                {
                    gpui::Empty.into_any_element()
                }
                Kind::Branch(label) if label == crate::graph::LOOP_CAPTION => {
                    flowchart_paint::loop_caption(orientation, self.locale.label(label), z)
                        .text_color(rgb(theme.muted))
                        .into_any_element()
                }
                Kind::Branch(label) if label == crate::graph::LOOP_EXIT_CAPTION => {
                    flowchart_paint::loop_caption(orientation, self.locale.label(label), z)
                        .debug_selector(|| "flowchart-loop-exit".into())
                        .text_color(rgb(theme.muted))
                        .into_any_element()
                }
                Kind::Branch(label) => flowchart_paint::branch_caption(
                    orientation,
                    label == Msg::FlowThen || label == crate::model::TRY_ARM,
                    self.locale.label(label),
                    z,
                )
                .map(|name| {
                    if item.arm.is_some_and(|arm| went[arm]) {
                        return name
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.ink));
                    }
                    name.text_color(rgb(theme.muted))
                })
                .into_any_element(),
                Kind::Join => div()
                    .debug_selector(|| "flowchart-merge-port".into())
                    .size_full()
                    .rounded_full()
                    .bg(rgb(ink(item.source, item.arm).color))
                    .into_any_element(),
            };
            faces::Place::Draw(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(h))
                    .line_height(px(18. * z))
                    .when(is_end, |terminal| {
                        terminal.debug_selector(|| "flowchart-end".into())
                    })
                    .when(leaves, |step| step.opacity(0.4))
                    .when(matches!(does, Some((_, None))), |step| step.opacity(0.82))
                    .when(ahead, |step| step.opacity(0.55))
                    .children(
                        holds
                            .then(|| subflow_card::sheets(z, theme))
                            .into_iter()
                            .flatten(),
                    )
                    .child(content)
                    .children(does.and_then(|(family, words)| {
                        flowchart_card::data_pill(words?, family, z, theme)
                    }))
                    .into_any_element(),
            )
        });
        let items = layout.borrow_owner().stops.mount(items);
        // The same world origin serves every distant Tab stop. Publish their
        // bounds in one prepaint instead of laying out a canvas inside each.
        let locations = (!distant.is_empty()).then(|| {
            canvas(
                move |bounds, _, _| {
                    for (slot, rect) in distant {
                        slot.set(Bounds::new(rect.origin + bounds.origin, rect.size));
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0()
            .into_any_element()
        });
        Self::flowchart_frame(
            graph.size,
            z,
            (frames, connectors),
            incoming
                .into_iter()
                .chain(threads)
                .chain(tables)
                .chain(beside)
                .chain(items)
                .chain(locations)
                .chain(dots)
                .chain(tags),
        )
    }

    /// What is far from the window keeps its place for the keyboard and no more.
    /// None: it is drawn whole, for a screen reader or because it has the
    /// keyboard there.
    fn far_place(
        &self,
        kind: &Kind<'_>,
        ((x, y), (w, h)): ((f32, f32), (f32, f32)),
        distant: &mut Vec<DistantControl>,
        cx: &Context<Self>,
    ) -> Option<faces::Place> {
        let (key, node, target) = match kind {
            Kind::Node(node, _) if self.step_name_input(node.id(), cx).is_none() => (
                format!("node-{}", node.id().as_str()),
                Some(node.id()),
                None,
            ),
            Kind::Slot(target) => (target.key(), None, Some(target)),
            Kind::Branch(_) if self.faces.reader.passes(None) => {
                return Some(faces::Place::Draw(gpui::Empty.into_any_element()));
            }
            _ => return None,
        };
        let mut controls = self.canvas_controls.borrow_mut();
        let control = controls
            .entry(key)
            .or_insert_with(|| CanvasControl::new(node, cx.focus_handle().tab_stop(true)));
        if !self.faces.reader.passes(Some(&control.focus)) {
            return None;
        }
        control.drawn = true;
        control.target = target.cloned();
        distant.push((
            control.bounds.clone(),
            Bounds::new(point(px(x + 1.), px(y + 1.)), size(px(w - 2.), px(h - 2.))),
        ));
        Some(faces::Place::Stop(control.focus.clone()))
    }

    fn flowchart_terminal(start: bool, label: SharedString, z: f32, theme: Theme) -> AnyElement {
        let icon = if start { Icon::Start } else { Icon::Stop };
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6. * z))
            .bg(rgb(theme.workspace))
            .border_1()
            .border_color(rgb(theme.border))
            .rounded_full()
            .text_size(px(flowchart_paint::caption_size(metrics::CAPTION, z)))
            .text_color(rgb(theme.muted))
            .child(icon.glyph(theme.muted).size(px(14. * z)))
            .when(z >= 0.75, |d| d.child(label))
            .into_any_element()
    }

    fn graph_paths(
        graph: &Graph,
        orientation: Orientation,
        z: f32,
        ink: impl Fn(crate::graph::Source<'_>, Option<usize>) -> flowchart_paint::Ink,
        far: impl Fn((f32, f32), (f32, f32)) -> bool,
    ) -> AnyElement {
        let (bx, by, dx, dy) = match orientation {
            Orientation::Vertical => (0., -7., 4., 0.),
            Orientation::Horizontal => (-7., 0., 0., 4.),
        };
        // A loop's return line meets its card from the side.
        let side = (by, bx, dy, dx);
        let rise = (0., 7., 4., 0.);
        let arrows = graph
            .arrows
            .iter()
            .map(|arrow| (arrow, (bx, by, dx, dy)))
            .chain(graph.returns.iter().map(|arrow| (arrow, side)))
            .chain(graph.rises.iter().map(|arrow| (arrow, rise)))
            .filter(|(arrow, _)| flowchart_paint::show_arrowheads(z) && !far(arrow.tip, (8., 8.)))
            .map(|(arrow, (bx, by, dx, dy))| {
                let (x, y) = (arrow.tip.0 * z, arrow.tip.1 * z);
                let corners = [
                    (x, y),
                    (x + bx + dx, y + by + dy),
                    (x + bx - dx, y + by - dy),
                ];
                (corners, ink(arrow.source, arrow.arm))
            })
            .collect();
        Self::flowchart_paths(
            graph
                .segments
                .iter()
                .filter(|line| {
                    let ((x, y), (u, v)) = (line.from, line.to);
                    !far((x.min(u), y.min(v)), ((x - u).abs(), (y - v).abs()))
                })
                .map(|line| {
                    let ((x1, y1), (x2, y2)) = (line.from, line.to);
                    let mut ink = ink(line.source, line.arm);
                    ink.passed |= line.quiet;
                    ink.between_rows = line.between_rows;
                    (((x1 * z, y1 * z), (x2 * z, y2 * z)), ink)
                })
                .collect(),
            arrows,
            graph.segments.len() + graph.arrows.len() + graph.returns.len() + graph.rises.len(),
        )
    }

    fn flowchart_paths(
        segments: Vec<(flowchart_paint::Line, flowchart_paint::Ink)>,
        arrows: Vec<(flowchart_paint::ArrowHead, flowchart_paint::Ink)>,
        _route_count: usize,
    ) -> AnyElement {
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                // Use the actual GPUI paint clip after scrolling, rather than
                // a stale model viewport. Nodes and insertion controls keep their
                // stable focus/hit geometry even when their routes are offscreen.
                let mask = window.content_mask().bounds;
                #[cfg(test)]
                let mut counts = flowchart_paint::PaintCounts {
                    total: _route_count.max(segments.len() + arrows.len()),
                    ..Default::default()
                };
                for ((from, to), ink) in segments {
                    #[cfg(test)]
                    {
                        counts.built += 1;
                    }
                    let mut quad = flowchart_paint::connector_quad(from, to);
                    if ink.between_rows {
                        quad.y += (quad.height - 1.) / 2.;
                        quad.height = 1.;
                    }
                    let origin = bounds.origin + point(px(quad.x), px(quad.y));
                    let extent = size(px(quad.width), px(quad.height));
                    let wire = Bounds::new(origin, extent);
                    if !flowchart_paint::intersects_clip(wire, mask) {
                        continue;
                    }
                    #[cfg(test)]
                    {
                        counts.submitted += 1;
                    }
                    let color = gpui::Hsla::from(rgb(ink.color)).opacity(if ink.between_rows {
                        0.55
                    } else {
                        1.
                    });
                    if ink.passed {
                        for dash in flowchart_paint::dashes(wire, mask) {
                            window.paint_quad(fill(dash, color));
                        }
                    } else {
                        window.paint_quad(fill(wire, color));
                    }
                }
                for ([(x, y), (lx, ly), (rx, ry)], ink) in arrows {
                    #[cfg(test)]
                    {
                        counts.built += 1;
                    }
                    // A conservative 1 DIP guard includes antialiased triangle edges.
                    let left = x.min(lx).min(rx) - 1.;
                    let top = y.min(ly).min(ry) - 1.;
                    let right = x.max(lx).max(rx) + 1.;
                    let bottom = y.max(ly).max(ry) + 1.;
                    let arrow = Bounds::new(
                        bounds.origin + point(px(left), px(top)),
                        size(px(right - left), px(bottom - top)),
                    );
                    if !flowchart_paint::intersects_clip(arrow, mask) {
                        continue;
                    }
                    let mut path = PathBuilder::fill();
                    path.move_to(bounds.origin + point(px(x), px(y)));
                    path.line_to(bounds.origin + point(px(lx), px(ly)));
                    path.line_to(bounds.origin + point(px(rx), px(ry)));
                    path.close();
                    if let Ok(path) = path.build() {
                        #[cfg(test)]
                        {
                            counts.submitted += 1;
                        }
                        window.paint_path(path, rgb(ink.color));
                    }
                }
                #[cfg(test)]
                flowchart_paint::record_paint(counts);
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    fn flowchart_frame(
        extent: (f32, f32),
        scale: f32,
        (frames, connectors): (Vec<AnyElement>, AnyElement),
        items: impl IntoIterator<Item = AnyElement>,
    ) -> Div {
        let (w, h) = (px(extent.0 * scale), px(extent.1 * scale));
        div().flex().w_full().h_full().min_w(w).min_h(h).child(
            div()
                .relative()
                .flex_none()
                .mx_auto()
                .my_auto()
                .w(w)
                .h(h)
                .children(frames)
                .child(connectors)
                .children(items),
        )
    }

    fn steps_rows(
        &self,
        draft: &Draft,
        projected: Vec<steps_projection::Row<'_>>,
        (indexed, columns): (bool, steps_place::Columns),
        theme: Theme,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        use steps_place::Beside;
        use steps_projection::Row;
        let flows = flowchart_node_output::Flows::new(
            draft,
            projected.iter().filter_map(|row| match row {
                Row::Node { node, .. } => Some(*node),
                Row::Block { steps, .. } => steps.last(),
                _ => None,
            }),
        );
        let last = projected.iter().rev().find_map(|row| match row {
            Row::Node { ordinal, .. } => Some(*ordinal),
            Row::Block { ordinal, steps, .. } => Some(ordinal + step_blocks::all_steps(steps) - 1),
            _ => None,
        });
        let digits = last.unwrap_or_default().to_string().len();
        // For each level around the present row: the last run passed it by.
        let mut passed = vec![false];
        projected
            .into_iter()
            .map(|row| {
                let key = row.key();
                let leaves = match &row {
                    Row::Node { node, .. } => self.moves_away(node.id()),
                    Row::Block { steps, .. } => { steps.iter() }.all(|n| self.moves_away(n.id())),
                    _ => false,
                };
                let (rails, start, content) = match row {
                    Row::Slot {
                        target,
                        level,
                        last,
                        below_branch,
                        rails,
                    } => {
                        let quiet = passed[level.depth()];
                        let rails = steps_place::rails(
                            level,
                            rails,
                            Beside::Place,
                            (quiet, false),
                            &flows,
                            theme,
                        );
                        let place = GapPlace::Row {
                            level,
                            last,
                            below_branch,
                        };
                        let ghost = (self.ghost_place() == Some(&target.slot))
                            .then(|| self.ghost_row(theme, cx))
                            .flatten();
                        let slot = self.slot(target, place, theme, cx);
                        let content = if last && self.in_memory.is_none() {
                            // The end of the workflow stands a little apart.
                            div().flex().when(level.depth() == 0, |place| place.pt_2())
                        } else {
                            // The words go while a run holds the workflow still.
                            // Their room stays, so that no row moves.
                            let height = match (last, level.depth()) {
                                (false, _) => steps_place::THIN,
                                (true, 0) => 40.,
                                (true, _) => 32.,
                            };
                            div().relative().h(px(height))
                        };
                        let thin = !last || self.in_memory.is_some();
                        let content = content.w_full().child(slot);
                        let content = match ghost {
                            Some(ghost) => div()
                                .w_full()
                                .min_w_0()
                                .when(thin, |row| row.pl(px(level.start())))
                                .child(ghost)
                                .child(content),
                            None => content,
                        };
                        let start = if thin { 0. } else { level.start() };
                        (rails.into_any_element(), start, content.into_any_element())
                    }
                    Row::Heading {
                        sequence,
                        level,
                        rails,
                    } => {
                        let depth = level.depth();
                        let skipped = passed[depth] || self.run_passed_by(&sequence);
                        passed.truncate(depth + 1);
                        passed.push(skipped);
                        let rails = steps_place::rails(
                            level,
                            rails,
                            Beside::Branch,
                            (passed[depth], skipped),
                            &flows,
                            theme,
                        );
                        let content =
                            self.steps_branch_heading(draft, &sequence, skipped, theme, cx);
                        (
                            rails.into_any_element(),
                            level.child().start(),
                            content.into_any_element(),
                        )
                    }
                    Row::Block {
                        block,
                        folded,
                        steps,
                        level,
                        ordinal,
                        rails,
                        ..
                    } => {
                        let depth = level.depth();
                        let quiet = passed[depth];
                        passed.truncate(depth + 1);
                        passed.push(quiet);
                        let selected = draft.chooses(&block) && self.ghost_place().is_none();
                        let node = steps.last().expect("a block has steps");
                        let rails = steps_place::rails(
                            level,
                            rails,
                            Beside::Step { node, selected },
                            (quiet, false),
                            &flows,
                            theme,
                        );
                        let shown = step_blocks::Shown {
                            block: &block,
                            steps,
                            folded,
                            ordinal,
                        };
                        let face = step_blocks::BlockFace::Row;
                        (
                            rails.into_any_element(),
                            level.start(),
                            self.block_face(draft, shown, face, theme, cx),
                        )
                    }
                    Row::Node {
                        node,
                        scope,
                        level,
                        ordinal,
                        rails,
                        ..
                    } => {
                        let quiet = passed[level.depth()];
                        let selected = self.marks_step(draft, node.id());
                        let rails = steps_place::rails(
                            level,
                            rails,
                            Beside::Step { node, selected },
                            (quiet, false),
                            &flows,
                            theme,
                        );
                        let rails = div().absolute().inset_0().child(rails).when(
                            steps_fold::holds_steps(node),
                            |rails| {
                                let rail = (level.rail(), quiet);
                                rails.child(self.fold_button(draft, node, rail, theme, cx))
                            },
                        );
                        // Between the line and the number of the step.
                        let dot = (!self.editing_child()).then(|| {
                            let edge = (4., self.step_row_height() / 2.);
                            self.stop_dot(draft, node.id(), edge, theme, cx)
                        });
                        let content = div()
                            .relative()
                            .flex()
                            .items_center()
                            .w_full()
                            .min_w_0()
                            .child(div().flex_1().min_w_0().child(self.node_button(
                                draft,
                                node,
                                self.locale.label(scope),
                                NodePresentation::Step {
                                    index: ordinal,
                                    depth: level.depth(),
                                    columns,
                                    quiet,
                                    digits,
                                },
                                theme,
                                cx,
                            )))
                            .child(self.selected_step_menu(draft, node, theme, cx))
                            .children(dot);
                        (
                            rails.into_any_element(),
                            level.start(),
                            content.into_any_element(),
                        )
                    }
                };
                div()
                    .debug_selector(move || key)
                    .when(leaves, |row| row.opacity(0.4))
                    .when(indexed, |row| row.flex_none().w_full())
                    .relative()
                    .flex()
                    .min_w_0()
                    .pl(px(start))
                    .child(rails)
                    .child(content)
                    .into_any_element()
            })
            .collect()
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.menu.take() else {
            return false;
        };
        self.navigation.layout_reveal = None;
        let trigger = match menu {
            Menu::Node => {
                self.node_menu = None;
                self.focus_selection(window, cx);
                cx.notify();
                return true;
            }
            Menu::Layout => &self.layout_trigger,
            Menu::Zoom => self.zoom_trigger(cx),
            Menu::File => &self.file_trigger,
            Menu::Run => &self.run_menu_trigger,
            Menu::Step => &self.properties_menu,
            Menu::Place => &self.place_menu_closed(),
        };
        window.focus(trigger, cx);
        cx.notify();
        true
    }

    fn designer(
        &self,
        draft: &Draft,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        // The controls stand in the lower left corner, whatever opens beside or
        // under the graph: a second press finds them where the first did.
        let strip = self.overview_bottom_height(shell);
        // The map in its own strip has the controls in it.
        let under = match draft.view == View::Flowchart && strip <= 0. {
            true => shell.canvas_bar(),
            false => 0.,
        };
        // Where a panel leaves some of the canvas free, it goes on behind it.
        let (behind, below) = match draft.view {
            View::Flowchart if strip <= 0. => self.canvas_behind(shell),
            _ => (0., 0.),
        };
        let (right, under) = (behind, under + below);
        self.navigation.edges.set((right, under));
        self.navigation.buttons.set(None);
        let mut zoom = None;
        let mut indexed_rows = None;
        self.steps_scroll_rows.borrow_mut().take();
        let view = match draft.view {
            View::Flowchart => {
                self.navigation.rows.set(self.row_width(draft, shell));
                self.navigation.dock_lane.set(
                    (shell.layout.panel(Side::Right).mode == Mode::Docked)
                        .then_some(shell.graph_viewport().0),
                );
                let canvas = shell.layout.canvas;
                let held = self.held_ground((canvas.w as f32 + right, canvas.h as f32 + under));
                let layout = self.canvas_layout_graph(draft);
                let graph = layout.borrow_dependent();
                let viewport = self.graph_viewport_with_overview(shell);
                let z = held.map_or_else(
                    || self.camera.scale(graph.size, viewport),
                    |(pose, _)| pose.zoom,
                );
                self.navigation.extent.set(graph.size);
                zoom = Some(z);
                let reach = (canvas.w as f32, canvas.h as f32);
                let (width, height) = (graph.size.0 * z, graph.size.1 * z);
                let offset = held.map_or_else(
                    || {
                        // GPUI clamps the scroll handle in prepaint, after culling.
                        // The aperture and content have the same trailing padding.
                        let offset = self.scroll.offset();
                        point(
                            offset.x.clamp(px((viewport.0 - width).min(0.)), px(0.)),
                            offset.y.clamp(px((viewport.1 - height).min(0.)), px(0.)),
                        )
                    },
                    |(pose, _)| point(px(pose.start.0), px(pose.start.1)),
                );
                let flow = self.flowchart(draft, &layout, (z, reach, offset), theme, cx);
                // The canvas goes on behind the controls. Leave enough room
                // to scroll its ends fully into view.
                if let Some((_, (across, down))) = held {
                    let flow = flow
                        .min_w(px(width + 2. * across))
                        .min_h(px(height + 2. * down))
                        .px(px(across))
                        .py(px(down));
                    Some(flow.into_any_element())
                } else {
                    Some(
                        flow.min_w(px(width + right))
                            .min_h(px(height + under))
                            .pr(px(right))
                            .pb(px(under))
                            .into_any_element(),
                    )
                }
            }
            View::Steps => {
                let pane = shell.layout.canvas.w;
                let projected = steps_projection::rows(
                    draft.root(),
                    &self.shown_folds(draft),
                    steps_indent::Indent::root(pane),
                );
                let columns = steps_place::Columns::fit(pane, &projected);
                if projected.len() > 80 {
                    let index = steps_projection::ScrollRows::new(
                        DraftPin::for_draft(&self.document_session, draft),
                        &projected,
                    );
                    let receipt = index.paint_receipt();
                    self.steps_scroll_rows.replace(Some(index));
                    indexed_rows = Some((
                        self.steps_rows(draft, projected, (true, columns), theme, cx),
                        receipt,
                    ));
                    None
                } else {
                    Some(
                        div()
                            .px(px(steps_indent::Indent::SIDE_INSET))
                            .pt_3()
                            .pb_3()
                            .flex()
                            .flex_col()
                            .w_full()
                            .children(self.steps_rows(
                                draft,
                                projected,
                                (false, columns),
                                theme,
                                cx,
                            ))
                            .into_any_element(),
                    )
                }
            }
        };
        // Size the scroll aperture from the measured body, not the graph
        // or list's intrinsic height. A relative h_full in this flex pane
        // can otherwise resolve to the full content and admit no scrolling.
        let pane_height = shell.layout.canvas.h as f32;
        // Rows reach both edges, where the buttons of closed panels stand.
        let head = if draft.view == View::Steps && adaptive::has_closed_panel(&shell.layout) {
            adaptive::PANEL_HEAD
        } else {
            0.
        };
        let scroll_height = if draft.view == View::Flowchart {
            self.graph_viewport_with_overview(shell).1
        } else {
            (pane_height - head).max(0.)
        };
        let scroll = div()
            .id("designer-scroll")
            .debug_selector(|| "designer-scroll".into())
            .flex_none()
            .w_full()
            .min_w_0()
            .min_h_0()
            .h(px(scroll_height + under))
            .overflow_scroll()
            .track_scroll(&self.scroll)
            .map(|scroll| self.watch_library_drag(scroll, cx))
            .map(|scroll| self.file_drop_zone(scroll, None, false, cx))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::step_box_start))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::open_canvas_menu))
            .on_scroll(cx.listener(Self::wheel_sideways))
            .when_some(view, |scroll, view| scroll.child(view))
            .when_some(indexed_rows, |scroll, (rows, receipt)| {
                scroll
                    .flex()
                    .flex_col()
                    .px(px(steps_indent::Indent::SIDE_INSET))
                    .child(div().flex_none().h(px(12.)))
                    .children(rows)
                    .child(
                        div().relative().flex_none().h(px(metrics::SPACE_12)).child(
                            // GPUI records direct child bounds before prepainting
                            // its children. This sentinel certifies their exact
                            // current row projection, including same-count edits.
                            canvas(move |_, _, _| receipt.set(true), |_, (), _, _| {})
                                .absolute()
                                .size(px(0.)),
                        ),
                    )
            });
        let scroll = if draft.view == View::Flowchart {
            let (width, height) = self.graph_viewport_with_overview(shell);
            div()
                .flex_none()
                .map(|frame| match strip > 0. {
                    true => frame.relative(),
                    false => frame.absolute().top_0().left_0(),
                })
                .w(px(width + right))
                .h(px(height + under))
                .overflow_hidden()
                .children(zoom.map(|zoom| {
                    let start = self.navigation.held.get().map(|pose| pose.start);
                    flowchart_paint::grid(
                        (self.scroll.clone(), start),
                        self.navigation.extent.get(),
                        (right, under),
                        zoom,
                        theme,
                    )
                }))
                .child(scroll)
                .children(self.landing_gap(theme, cx))
                .child(self.sideways_bar(cx))
                .into_any_element()
        } else {
            scroll.into_any_element()
        };
        div()
            .relative()
            .flex()
            .flex_col_reverse()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .max_h(px(pane_height))
            .bg(rgb(if draft.view == View::Steps {
                theme.workspace
            } else {
                theme.canvas
            }))
            .pt(px(head))
            .when(strip > 0., |designer| {
                // A real sibling below graph paint, not an occluding floating
                // map. Search retains the reserved geometry until return.
                let bar = shell.canvas_bar();
                designer.child(
                    self.overview_bottom_strip(shell, theme, cx)
                        .unwrap_or_else(|| {
                            div()
                                .id("overview-strip-reserved")
                                .flex_none()
                                .h(px(strip + bar))
                        }),
                )
            })
            .child(TabPlace::Steps.wrap(scroll))
            .children(self.drop_message(false))
            .children(self.run_strip(draft, shell, theme, cx))
            .when_some(zoom, |designer, zoom| {
                let measured = self.navigation.buttons.clone();
                designer.child(
                    div()
                        .id("designer-camera-strip")
                        .debug_selector(|| "designer-camera-strip".into())
                        .absolute()
                        .bottom_0()
                        .left(px(12.))
                        .h(px(shell.canvas_bar()))
                        .flex()
                        .items_center()
                        // Nothing between the two groups reaches the canvas.
                        .occlude()
                        .child(
                            canvas(
                                move |bounds, _, _| measured.set(Some(bounds)),
                                |_, (), _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        )
                        .child(self.canvas_layout(Some(zoom), shell, theme, cx)),
                )
            })
            // After the steps, so the dots of the ground stay below it.
            .children(self.canvas_tools(draft, shell, theme, cx))
            .children(self.empty_workflow_hint(draft, shell, theme, cx))
            .children(self.step_box_view(theme))
    }

    fn picker(
        &self,
        picker: &Picker,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        if let Some(form) = &picker.table_form {
            return self.table_form_sheet(picker, form, window, cx);
        }
        let preview = picker.action_preview.as_ref();
        let searching = picker.searching() && preview.is_none();
        let locale = picker.filter.locale;
        let predicate = picker.predicate.as_ref();
        let predicate_offers = if searching {
            self.native_predicate_offer_buttons(picker, theme, cx)
        } else {
            // Retire the old search rows while even an equivalent query
            // is hidden under a live preview or configuration.
            picker.predicate_offer_epoch.borrow_mut().fill(None);
            picker.columns_offer_epoch.take();
            Vec::new()
        };
        let grouping = picker.grouping.as_ref();
        let grouping_offer = if searching {
            self.native_grouping_offer(picker, theme, cx)
        } else {
            picker.grouping_offer_epoch.take();
            None
        };
        let table_choice = (!predicate_offers.is_empty() || grouping_offer.is_some())
            .then(|| self.table_choice_button(picker, theme, cx))
            .flatten();
        let show_regular_results = (predicate_offers.is_empty() && grouping_offer.is_none())
            || !picker.search_results(cx).is_empty();
        let edit = match &picker.phase {
            _ if picker.saved_table.is_some() => Some(
                locale
                    .label(Msg::Source("Edit step", "Sửa bước"))
                    .to_owned(),
            ),
            Phase::Bindings(form) if form.of_step() => Some(form.edit_title(locale)),
            Phase::Call(_) => Some(locale.label(call_form::TITLE).to_owned()),
            Phase::Loop(form) if form.editing() => Some(
                locale
                    .label(Msg::Source("Edit loop", "Sửa vòng lặp"))
                    .to_owned(),
            ),
            _ => None,
        };
        let add = locale.label(Msg::AddAction);
        let mode = edit.as_deref().unwrap_or(add);
        let head = (!searching).then(|| self.picker_head(picker, theme));
        let title = head.as_ref().map_or_else(
            || mode.to_owned(),
            |(_, name)| match name == mode {
                true => name.clone(),
                false => format!("{mode} · {name}"),
            },
        );
        let short = locale.label(form_place::ADD);
        let commit = if preview.is_some() {
            locale.label(Msg::Source("Configure", "Cấu hình"))
        } else if edit.is_some() {
            locale.label(Msg::Apply)
        } else {
            short
        };
        let batch_label = match &picker.phase {
            Phase::Bindings(form) => form.batch_label(locale, false),
            _ => None,
        };
        let commit = batch_label.as_deref().unwrap_or(commit).to_owned();
        let cancel = if picker.leaving.pending.is_some() {
            locale.label(Msg::TableFormKeepEditing)
        } else if batch_label.is_some() {
            locale.label(Msg::CancelEscape)
        } else if preview.is_some() {
            locale.label(Msg::Back)
        } else {
            locale.label(Msg::Cancel)
        };
        let hosted = self.form_is_open();
        let bounds = self.form_bounds(window);
        let spot = self.picker_spot(picker, window);
        let (width, height) = match hosted {
            true => (bounds.size.width, bounds.size.height),
            false => (spot.room.width, spot.room.height),
        };
        let place = self.picker_place(&picker.target, locale);
        // Steps that this place and these words can take beside the actions.
        let offers =
            (table_choice.is_some() || !predicate_offers.is_empty() || grouping_offer.is_some())
                .then(|| {
                    div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .px_2()
                        .pt_1()
                        .children(table_choice)
                        .children(predicate_offers)
                        .children(grouping_offer)
                });
        let form = div()
            .id("insert-picker")
            .debug_selector(|| "insert-picker".into())
            .role(Role::Dialog)
            .aria_label(title.clone())
            .when(!searching, |dialog| dialog.aria_description(place.clone()))
            .when(
                searching && picker.search_results(cx).iter().any(|row| row.can_insert()),
                |dialog| {
                    dialog
                        .aria_keyshortcuts("Control+Up")
                        .aria_description(locale.label(Msg::Source(
                            "From an action result, press Ctrl+Up to return to Search.",
                            "Tại kết quả hành động, nhấn Ctrl+Mũi tên lên để quay lại ô tìm kiếm.",
                        )))
                },
            )
            .on_action(cx.listener(Self::escape_question))
            .key_context(if searching {
                "ActionPicker ActionSearch"
            } else if batch_label.is_some() {
                "ActionPicker ActionConfiguration SharedFieldEdit"
            } else {
                "ActionPicker ActionConfiguration"
            })
            .occlude()
            .flex()
            .flex_col()
            .w(width)
            .max_h(height)
            .bg(rgb(theme.workspace))
            .rounded(px(metrics::DIALOG_RADIUS))
            .shadow(theme.lifted())
            .child(if searching {
                // One line: where the step goes.
                div()
                    .flex_none()
                    .px_3()
                    .pt_3()
                    .pb_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(
                        div()
                            .id("picker-place")
                            .truncate()
                            .tooltip(commands::tip(theme, &place))
                            .child(place),
                    )
                    .into_any_element()
            } else {
                let (icon, name) = head.unwrap_or_else(|| (div(), title.clone()));
                let again = self.configuration_back_button(picker, theme, cx);
                self.head_of_form(icon, (name, place), again, theme, cx)
            })
            .when(searching, |form| {
                form.child(
                    div()
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .debug_selector(|| "picker-search-body".into())
                        .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
                            match event.keystroke.key.as_str() {
                                "pageup" | "pagedown" => s.page_picker_result(event, w, c),
                                "up" | "down" if event.keystroke.modifiers.modified() => {
                                    s.return_to_picker_search(event, w, c)
                                }
                                "up" | "down" => s.step_picker_result(event, w, c),
                                _ => {}
                            }
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .debug_selector(|| "picker-search-controls".into())
                                .gap_1()
                                .px_3()
                                .pb_1()
                                .child(div().flex_1().min_w_0().child(picker.field()))
                                .child(self.picker_family_controls(picker, theme, cx)),
                        )
                        .children(offers)
                        .when(show_regular_results, |search| {
                            search.child(self.picker_results(picker, theme, window, cx))
                        }),
                )
            })
            .when_some(preview, |form, preview| {
                form.child(self.picker_action_schema(preview, theme, cx))
            })
            .when_some(predicate, |form, predicate| {
                form.child(self.native_predicate_fields(predicate, locale, theme, cx))
            })
            .when_some(grouping, |form, grouping| {
                form.child(self.native_grouping_fields(grouping, theme, cx))
            })
            .map(|form| match &picker.phase {
                Phase::Bindings(bindings) => form
                    .child(self.binding_fields(bindings, height, window, locale, theme, cx))
                    .children(file_form::binding_notice(bindings, locale, theme)),
                Phase::Loop(fields) => form.child(self.loop_fields(picker, fields, theme, cx)),
                Phase::Call(fields) => form.child(self.call_fields(fields, theme, cx)),
                _ => form,
            })
            .map(|body| {
                let Phase::Configure(_, form) = &picker.phase else {
                    return body;
                };
                body.child(
                    div()
                        .id("log-add-fields")
                        .debug_selector(|| "log-add-fields".into())
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&form.scroll)
                        .gap_1()
                        .px_4()
                        .py_2()
                        .child(
                            div()
                                .debug_selector(|| "log-add-message-label".into())
                                .font_weight(FontWeight::MEDIUM)
                                .child(locale.label(Msg::Source(MESSAGE_LABEL, MESSAGE_VI))),
                        )
                        .child(
                            div()
                                .text_size(px(metrics::TITLE))
                                .child(self.log_insert_controls(form, theme, cx)),
                        ),
                )
            })
            // Keep validation feedback visible even when the last field is below the fold.
            .when_some(picker.error, |form, error| {
                form.child(
                    div()
                        .id("picker-error")
                        .flex_none()
                        .px_3()
                        .pb_1()
                        .role(Role::Alert)
                        .aria_label(error)
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.danger))
                        .child(error),
                )
            })
            // Escape and a press outside close the search.
            .when(!searching, |form| {
                let browser_strategy_open = self.browser_strategy_menu().is_some();
                let asked = picker.leaving.pending.is_some();
                let row = ui::dialog::footer()
                    .when(preview.is_some(), |footer| {
                        footer.child(self.picker_preview_edit_search(picker, theme, cx))
                    })
                    .children(self.discard_button(picker, theme, cx))
                    .child(
                        crate::ui::dialog::secondary(theme, button(theme, "cancel-insert"))
                            .when(hosted, |el| el.border_0())
                            .debug_selector(move || {
                                let id = if asked { "form-keep" } else { "cancel-insert" };
                                id.into()
                            })
                            .key_context(if browser_strategy_open {
                                "ActivateChoice"
                            } else {
                                "PickerCancel"
                            })
                            .track_focus(&picker.cancel)
                            .px_3()
                            .aria_label(cancel)
                            .child(cancel)
                            .when(browser_strategy_open, |button| {
                                // Escape can dismiss the menu while the Cancel button has focus.
                                let painted = picker.cancel.clone();
                                button.on_action(cx.listener(
                                    move |this, _: &ActivateChoice, window, cx| {
                                        if this.picker.as_ref().is_some_and(|current| {
                                            current.cancel == painted
                                                && painted.is_rendered(window)
                                                && !current.is_composing(cx)
                                        }) && !this.dismiss_picker_action_preview(window, cx)
                                        {
                                            this.cancel_or_keep(window, cx);
                                        }
                                    },
                                ))
                            })
                            .on_click(cx.listener({
                                let painted = picker.cancel.clone();
                                move |this, _, window, cx| {
                                    if this.picker.as_ref().is_some_and(|current| {
                                        current.cancel == painted && painted.is_rendered(window)
                                    }) && !this.dismiss_picker_action_preview(window, cx)
                                    {
                                        this.cancel_or_keep(window, cx);
                                    }
                                }
                            })),
                    )
                    .when_some(predicate, |footer, predicate| {
                        footer.child(crate::ui::dialog::primary_with_hover(
                            theme,
                            self.native_predicate_submit_button(picker, predicate, theme, cx),
                        ))
                    })
                    .when_some(grouping, |footer, grouping| {
                        footer.child(crate::ui::dialog::primary_with_hover(
                            theme,
                            self.native_grouping_submit(picker, grouping, theme, cx),
                        ))
                    })
                    .when(
                        !searching
                            && !picker.authorizing_tabular_insert()
                            && picker.offers_commit(),
                        |footer| {
                            footer.child(
                                crate::ui::dialog::primary(
                                    theme,
                                    button_base(theme, "commit-insert"),
                                )
                                .debug_selector(|| "commit-insert".into())
                                .key_context("PickerCommit")
                                .track_focus(&picker.submit)
                                .aria_label(commit.clone())
                                .child(commit)
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        if matches!(
                                            this.picker.as_ref().map(|picker| &picker.phase),
                                            Some(Phase::Configure(..))
                                        ) {
                                            this.submit(window, cx);
                                        } else {
                                            window.dispatch_action(Box::new(Submit), cx);
                                        }
                                    },
                                )),
                            )
                        },
                    );
                form.children(self.form_foot(picker, row, theme, cx))
            });
        if hosted {
            let form = form.absolute().left(bounds.left()).top(bounds.top());
            let form = self.step_form_scope(form.h(bounds.size.height));
            return div()
                .absolute()
                .inset_0()
                .children(self.beside_layer(picker, window, cx))
                .child(if self.shows_step_form() {
                    form.into_any_element()
                } else {
                    let over = usize::from(!picker.family_menu_open);
                    deferred(form).with_priority(over).into_any_element()
                })
                .into_any_element();
        }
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
                    div()
                        .absolute()
                        .inset_0()
                        .child(self.follow_place(spot, cx))
                        .child(
                            anchored()
                                .anchor(spot.corner)
                                .position(spot.at)
                                .snap_to_window_with_margin(px(metrics::SPACE_12))
                                .child(form),
                        ),
                )
                // While open, paint the stock deferred family menu after
                // its Picker parent at the same priority, not behind it.
                .with_priority(usize::from(!picker.family_menu_open)),
            )
            .into_any_element()
    }
}

impl Render for Studio {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.frame_face()
    }
}

impl Studio {
    /// Everything in the window.
    fn frame(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if !cx.has_active_drag() {
            self.landing = None;
        }
        self.note_who_moved_the_focus(window, cx);
        self.retire_stale_screens(window, cx);
        self.settle_window_frame(window);
        if let Some(picker) = &mut self.picker {
            picker.settle_answers(cx);
        }
        if self.ghost_place().is_some() && self.picker.as_mut().is_some_and(Picker::takes_place) {
            self.show_ghost(window, cx);
        }
        self.settle_form_room(window, cx);
        self.settle_library(window, cx);
        self.settle_folds(window, cx);
        if !cx.has_active_drag() {
            self.drop_hint = None;
        }
        let screen = self.screen(window, cx);
        let screen = match self.intake_overlay(cx) {
            Some(overlay) => div()
                .relative()
                .size_full()
                .child(screen)
                .child(deferred(overlay))
                .into_any_element(),
            None => screen,
        };
        let frame = self.framed(screen, window, cx);
        let zoom = self.zoom_view(self.theme());
        div()
            .relative()
            .size_full()
            .child(frame)
            .children(self.open_disk_notice(cx))
            .children(zoom.map(|zoom| deferred(zoom).with_priority(4)))
            .children(
                self.web_manager
                    .clone()
                    .map(|manager| deferred(manager).with_priority(3)),
            )
            .into_any_element()
    }

    /// The focus outline belongs to the keyboard. What a press reached keeps
    /// none, also when a key comes after it.
    fn note_who_moved_the_focus(&mut self, window: &Window, cx: &App) {
        let now = window.focused(cx);
        if now != self.focus_seen.0 {
            self.focus_seen = (now, !window.last_input_was_keyboard());
        }
        crate::style::focus_came_from_pointer(self.focus_seen.1);
    }

    /// Another screen lies in front of the workbench.
    fn is_covered(&self) -> bool {
        self.home.is_some()
            || self.subflow_canvas.is_some()
            || self.smart_layout_preview.is_some()
            || self.binding_lens.is_some()
            || self.variables.is_some()
            || self.live_presentation.is_some()
            || self.test_panel.is_some()
            || self.debugger.is_some()
    }

    /// Which screen is open has to be settled before the room for it is.
    fn retire_stale_screens(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.track_notice(cx);
        self.reconcile_placing(window);
        self.reconcile_typed_condition(window, cx);
        if self
            .in_memory
            .as_ref()
            .is_some_and(|panel| !panel.current(self))
        {
            // Retiring this exact visit cancels only its run and drops all results.
            self.in_memory = None;
        }
        self.retire_results();
        if self.in_memory.is_none() {
            self.reconcile_smart_layout_preview(window, cx);
        }
    }

    /// The one screen that is open.
    fn screen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(panel) = &self.in_memory {
            // The run has its own frame, without the notices.
            self.recheck_height.set(0.);
            return self.in_memory_view(panel, window, cx);
        }
        if let Some(visit) = &self.subflow_canvas {
            if visit.editing() || visit.current(self) {
                return self.subflow_screen(visit, window, cx);
            }
            self.subflow_canvas = None;
            self.focus_selection(window, cx);
        }
        if let Some(preview) = &self.smart_layout_preview {
            return self
                .smart_layout_preview_view(preview, window, cx)
                .into_any_element();
        }
        if let Some(home) = &self.home {
            self.recheck_height.set(0.);
            return self.with_home_drop(self.home_view(home, window, cx), cx);
        }
        self.reconcile_right_side(window);
        self.reconcile_inline(window, cx);
        self.reconcile_library_family_menu(window);
        self.reconcile_properties_scope(window, cx);
        self.reconcile_step_details(window, cx);
        self.settle_step_form(window, cx);
        self.prune_log_recheck();
        self.refresh_check(window, cx);
        self.refresh_data(window, cx);
        self.prune_authored_use_return();
        if let Some(edit) = &self.typed_json_edit {
            return self.typed_json_modal(edit, window, cx).into_any_element();
        }
        if let Some(panel) = &self.binding_lens
            && !self.binding_lens_is_contextual(panel, window)
        {
            return self
                .binding_lens_view(panel, self.theme(), false, window, cx)
                .into_any_element();
        }
        if let Some(form) = &self.variables
            && !self.variables_over_workbench()
        {
            return self
                .variables_view(form, self.theme(), window, cx)
                .into_any_element();
        }
        if let Some(panel) = &self.live_presentation {
            return self
                .live_presentation_view(panel, self.theme(), window, cx)
                .into_any_element();
        }
        if let Some(panel) = &self.test_panel {
            return self.test_view(panel, self.theme(), cx).into_any_element();
        }
        if let Some(panel) = &self.debugger {
            return self.debugger_view(panel, window, cx).into_any_element();
        }
        #[cfg(all(test, target_os = "linux"))]
        if let Some(draft) = self.document.editable_mut()
            && draft.step.is_some()
            && !csv_step::eligible(draft)
        {
            draft.step = None;
        }
        let theme = self.theme();
        let draft = self.document.editable();
        let library_revision = draft.map(|d| d.document().revision());
        let scale = cx.text_scale_factor();
        #[cfg(test)]
        let scale = cx
            .try_global::<StudioHeaderTestScale>()
            .map_or(scale, |s| s.0);
        let log_recheck = self.log_recheck_view(theme, cx);
        let notices = usize::from(log_recheck.is_some());
        self.recheck_height
            .set(notices as f32 * draft_test::RECHECK_HEIGHT);
        let shell = if let Some(aperture) = self.contextual_lens_workbench_aperture(window) {
            self.measure_shell_in_aperture(window, scale, aperture)
        } else {
            self.measure_shell(window, scale)
        };
        let step_form = self.shows_step_form();
        let behind = self.draw_form_behind(window, cx);
        // The bar stays as it is when the lens takes a part of the workbench.
        let lens_width = self.docked_lens_width(window);
        let bar_shell = lens_width.map(|_| self.measure_shell(window, scale));
        if let Some(view) =
            self.results_table_screen(bar_shell.as_ref().unwrap_or(&shell), theme, cx)
        {
            return view;
        }
        use palette::Command as Cmd;
        let mut key_context = gpui::KeyContext::default();
        key_context.add(if self.settings.is_some() {
            "Appearance"
        } else if self.results_have_keys(window, cx) {
            "Results"
        } else {
            "Studio"
        });
        if self.sheet.table_escape_down {
            key_context.add("TableEscape");
        }
        let root = div()
            .id("lensweft-studio")
            .on_action(cx.listener(|this, _: &CheckDraft, w, c| this.execute(Cmd::Test, w, c)))
            .map(|root| {
                #[cfg(test)]
                let root = root.on_action(cx.listener(|this, _: &SimulateDraft, w, c| {
                    if !this.blocked(c) {
                        this.check_draft(w, c)
                    }
                }));
                root
            })
            .on_action(cx.listener(|this, _: &RunInMemory, w, c| {
                this.run_key(in_memory_run::Reach::All, w, c)
            }))
            .on_action(cx.listener(|this, _: &StepByStep, w, c| this.step_key(w, c)))
            .on_action(
                cx.listener(|this, _: &RunUpToStep, w, c| match this.run_target() {
                    Some(step) => this.run_key(in_memory_run::Reach::UpTo(step), w, c),
                    None => this.execute(Cmd::RunUpTo, w, c),
                }),
            )
            .capture_key_up(cx.listener(Self::run_key_up))
            .capture_any_mouse_down(cx.listener(Self::press_beside_step_form))
            .on_action(
                cx.listener(|this, _: &ToggleFocus, window, cx| this.toggle_focus(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ToggleProperties, window, cx| {
                this.toggle_panel(Panel::Properties, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextRegion, w, c| this.next_region(false, w, c)))
            .on_action(cx.listener(|this, _: &PreviousRegion, w, c| this.next_region(true, w, c)))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.sheet.table_escape_down
                    && event.keystroke.key == "escape"
                    && event.keystroke.modifiers == gpui::Modifiers::default()
                {
                    if !this.sheet.table_escape_goes_on(event.is_held) {
                        window.dispatch_action(Box::new(Dismiss), cx);
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                if this.results_have_keys(window, cx) {
                    // The keys of the flowchart do nothing outside it.
                } else if this.binding_lens.is_none() {
                    if this.placing_key(event, window, cx)
                        || this.step_selection_key(event, window, cx)
                    {
                        window.prevent_default();
                        cx.stop_propagation();
                        return;
                    }
                    this.space_down(event, window, cx);
                } else {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .capture_key_up(cx.listener(|this, event: &gpui::KeyUpEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.table_escape_up(window, cx);
                }
                if this.binding_lens.is_none() {
                    // A held Space moves the canvas and has to end first.
                    this.space_up(event, window, cx);
                    if this.placing_key_up(event, window, cx) {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                } else {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(Self::pointer_events(cx))
            .role(Role::Application)
            .aria_label("Lensweft Studio")
            .size_full()
            .relative()
            .flex()
            .bg(rgb(theme.ground))
            .text_color(rgb(theme.ink))
            .font(crate::style::interface_font())
            .text_size(px(metrics::BODY))
            .line_height(px(18.))
            .track_focus(&self.focus)
            .key_context(key_context)
            .on_action(
                cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ChooseSetting, window, cx| {
                this.choose_focused_setting(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ReturnBranchCaller, w, c| {
                this.return_from_focused_branch_caller(w, c);
            }))
            .on_action(cx.listener(|this, _: &ToggleActions, window, cx| {
                this.toggle_panel(Panel::Actions, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &NextLibraryResult, w, c| this.move_library(false, w, c)),
            )
            .on_action(
                cx.listener(|this, _: &PreviousLibraryResult, w, c| this.move_library(true, w, c)),
            )
            .on_action(cx.listener(move |this, _: &AddLibraryResult, window, cx| {
                if let Some(revision) = library_revision {
                    this.add_library_result(revision, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Tab, window, cx| this.focus_step(false, window, cx)))
            .on_action(
                cx.listener(|this, _: &BackTab, window, cx| this.focus_step(true, window, cx)),
            )
            .on_action(cx.listener(|this, _: &NodeMenu, w, c| this.open_node_menu(None, w, c)))
            .on_action(
                cx.listener(|this, _: &MoveEarlier, w, c| this.action_shortcut(Cmd::Earlier, w, c)),
            )
            .on_action(
                cx.listener(|this, _: &MoveLater, w, c| this.action_shortcut(Cmd::Later, w, c)),
            )
            .on_action(
                cx.listener(|this, _: &DeleteAction, w, c| this.action_shortcut(Cmd::Delete, w, c)),
            )
            .on_action(cx.listener(|this, _: &DuplicateAction, w, c| {
                this.action_shortcut(Cmd::Duplicate, w, c)
            }))
            .on_action(
                cx.listener(|this, _: &RenameStep, w, c| {
                    this.action_shortcut(Cmd::RenameStep, w, c)
                }),
            )
            .on_action(
                cx.listener(|this, _: &CopySteps, w, c| this.steps_shortcut(Cmd::CopySteps, w, c)),
            )
            .on_action(
                cx.listener(|this, _: &CutSteps, w, c| this.steps_shortcut(Cmd::CutSteps, w, c)),
            )
            .on_action(
                cx.listener(|this, _: &PasteSteps, w, c| {
                    this.steps_shortcut(Cmd::PasteSteps, w, c)
                }),
            )
            .on_action(
                cx.listener(|this, _: &MakeBlock, w, c| this.action_shortcut(Cmd::MakeBlock, w, c)),
            )
            .on_action(
                cx.listener(|this, _: &TakeApart, w, c| this.action_shortcut(Cmd::TakeApart, w, c)),
            )
            .on_action(cx.listener(|this, _: &ToggleStop, w, c| {
                let cmd = match this.can_mark(true) {
                    true => Cmd::StopBefore,
                    false => Cmd::NoStopBefore,
                };
                this.action_shortcut(cmd, w, c);
            }))
            .on_action(cx.listener(|this, _: &ToggleFold, w, c| {
                let folded = { this.document.editable() }.and_then(Draft::fold_target);
                if let Some((_, folded)) = folded {
                    let cmd = if folded { Cmd::Unfold } else { Cmd::Fold };
                    this.action_shortcut(cmd, w, c);
                }
            }))
            .on_action(cx.listener(|this, _: &SelectAllSteps, w, c| {
                this.steps_shortcut(Cmd::SelectAll, w, c)
            }))
            .on_action(cx.listener(|this, _: &InsertAfter, window, cx| {
                this.execute(Cmd::Insert, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &ChooseResult, window, cx| this.choose_result(window, cx)),
            )
            .on_action(cx.listener(|this, _: &Submit, window, cx| {
                if !this.log_picker_key(true, window, cx) {
                    this.submit(window, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &EditMessage, window, cx| this.edit_message(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ApplyMessage, window, cx| {
                if !this.log_picker_key(true, window, cx) {
                    this.finish_message(true, window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &SearchCommands, window, cx| {
                this.open_palette(None, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FindStep, window, cx| this.find_step(window, cx)))
            .on_action(cx.listener(|this, _: &NextCommand, _, cx| this.move_command(false, cx)))
            .on_action(cx.listener(|this, _: &PreviousCommand, _, cx| this.move_command(true, cx)))
            .on_action(
                cx.listener(|this, _: &RunCommand, window, cx| this.run_command(None, window, cx)),
            )
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                // An edge being dragged goes back to where it was, before
                // the window forgets what it was dragging.
                if this.workbench.drag.is_some() {
                    this.cancel_resize();
                    cx.stop_active_drag(window);
                    cx.notify();
                    return;
                }
                if this.log_picker_key(false, window, cx) {
                    return;
                }
                if this.step_box_cancel(cx) {
                    return;
                }
                if this.cancel_typed_condition(window, cx) {
                    return;
                }
                if this.cancel_contextual_search(window, cx) {
                    return;
                }
                // Escape closes a menu and leaves the map beside it open.
                if this.menu.is_none() && this.cancel_navigation() {
                    cx.notify();
                    return;
                }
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
                if !this.form_waits(cx) && this.stop_placing(window, cx) {
                    return;
                }
                if !this.form_waits(cx) && this.dismiss_results(window, cx) {
                    return;
                }
                if this.dismiss_library_family_menu(window, cx)
                    || this.dismiss_picker_family_menu(window, cx)
                    || this.dismiss_table_form_list(window, cx)
                    || this.dismiss_field_list(window, cx)
                    || this.dismiss_picker_action_preview(window, cx)
                {
                    return;
                }
                if let Some(picker) = &this.picker
                    && (this.form_waits(cx) || this.step_form_has_keys(window, cx))
                {
                    let over = (this.workbench.drawer == Some(Side::Right)
                        || Self::compact(window))
                        && !this.form_waits(cx)
                        && !picker.changed(cx);
                    if !picker.is_composing(cx) && !this.dismiss_browser_strategy(window, cx) {
                        if over {
                            // It only shows the step, and goes with the panel
                            // that lies over the workflow.
                            this.leave_step_form(window, cx);
                            this.dismiss_layout(window, cx);
                        } else {
                            this.cancel_picker(window, cx);
                        }
                    }
                    return;
                }
                if this.workbench.drag.is_none()
                    && (this.library_rows.values().any(|f| f.is_focused(window))
                        || this.library_families.focused(window).is_some())
                {
                    window.focus(&this.library_search.focus_handle(cx), cx);
                    return;
                }
                if this.workbench.drag.is_none()
                    && this.library_search.focus_handle(cx).is_focused(window)
                {
                    if this.library_search.is_composing(cx) {
                        return;
                    }
                    if this.workbench.drawer != Some(Side::Left) {
                        window.focus(this.trigger(Side::Left, window), cx);
                        return;
                    }
                }
                if this.close_check(window, cx) {
                    return;
                }
                if let Some(draft) = this.document.editable_mut()
                    && !draft.additional_steps.is_empty()
                {
                    draft.additional_steps.clear();
                    cx.notify();
                    return;
                }
                // Results open by themselves after a run, so they go from here
                // too, when nothing lies above them.
                if this.sheet.results && this.workbench.drawer.is_none() {
                    this.close_results(window, cx);
                    return;
                }
                this.dismiss_layout(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenFileMenu, w, c| this.open_menu(Menu::File, w, c)))
            .on_action(cx.listener(|this, _: &OpenRunMenu, w, c| this.open_menu(Menu::Run, w, c)))
            .on_action(cx.listener(|this, _: &OpenLayout, w, c| this.open_menu(Menu::Layout, w, c)))
            .on_action(cx.listener(|this, _: &ChooseMenu, w, c| {
                if let Some(i) = this.menu_items.iter().position(|f| f.is_focused(w)) {
                    this.choose_menu(i, w, c)
                }
            }))
            .on_action(cx.listener(|this, _: &Fit, w, c| this.execute(Cmd::Fit, w, c)))
            .on_action(cx.listener(|this, _: &NextThreads, _, c| {
                match this.threads_reason() {
                    Some(reason) => this.set_notice(reason, false),
                    None => this.show_threads(this.choices.threads.next(), c),
                }
                c.notify();
            }))
            .on_action(cx.listener(|this, _: &ResetZoom, w, c| this.reset_zoom(w, c)))
            .on_action(cx.listener(|this, _: &ZoomIn, w, c| this.change_zoom(Some(0.1), w, c)))
            .on_action(cx.listener(|this, _: &ZoomOut, w, c| this.change_zoom(Some(-0.1), w, c)))
            .on_action(cx.listener(|this, _: &Flowchart, w, c| this.execute(Cmd::Flowchart, w, c)))
            .on_action(cx.listener(|this, _: &Undo, w, c| this.execute(Cmd::Undo, w, c)))
            .on_action(
                cx.listener(|this, _: &RedoIfEdit, w, c| this.execute(Cmd::RedoIfEdit, w, c)),
            )
            .on_action(cx.listener(|this, _: &Vertical, w, c| this.execute(Cmd::Vertical, w, c)))
            .on_action(
                cx.listener(|this, _: &Horizontal, w, c| this.execute(Cmd::Horizontal, w, c)),
            )
            .on_action(cx.listener(|this, _: &OneLine, w, c| this.execute(Cmd::OneLine, w, c)))
            .on_action(cx.listener(|this, _: &Steps, w, c| {
                let draft = this.document.editable();
                let shown = draft.is_some_and(|draft| draft.view == View::Steps);
                this.execute(Cmd::Steps, w, c);
                // Asked for while it shows, the list takes the keyboard.
                if shown && !this.blocked(c) && this.property.is_none() {
                    // In a small window a panel lies over the list.
                    this.workbench.drawer = None;
                    this.focus_selection(w, c);
                }
            }))
            .on_action(cx.listener(|this, _: &NewWorkflow, w, c| this.execute(Cmd::New, w, c)))
            .on_action(cx.listener(|this, _: &Open, w, c| this.execute(Cmd::Open, w, c)))
            .on_action(cx.listener(|this, _: &Save, w, c| this.execute(Cmd::Save, w, c)))
            .on_action(cx.listener(|this, _: &SaveAs, w, c| this.execute(Cmd::SaveAs, w, c)))
            .on_action(
                cx.listener(|this, _: &FocusWorkflow, window, cx| this.focus_workflow(window, cx)),
            )
            .flex_row()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.shell_bar(bar_shell.as_ref().unwrap_or(&shell), theme, cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .when_some(lens_width, |below, width| below.pr(px(width)))
                            .child(self.workbench_body(&shell, theme, window, cx))
                            .children(log_recheck.map(|bar| TabPlace::Below.wrap(bar))),
                    ),
            )
            // The chosen step is part of the workspace: menus, commands and
            // settings open over it. A form that adds a step stands above all.
            .when_some(
                self.picker
                    .as_ref()
                    .filter(|_| step_form && !self.editing_inline()),
                |root, picker| root.child(self.beside_bar(self.picker(picker, theme, window, cx))),
            )
            .children(behind.map(|form| self.beside_bar(form)))
            .when(self.menu.is_some(), |root| {
                root.child(
                    div()
                        .id("menu-backdrop")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_menu(window, cx);
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_menu(window, cx);
                            }),
                        ),
                )
                .children(self.bar_over_menu_backdrop(cx))
            })
            .when_some(
                self.menu
                    .filter(|menu| matches!(menu, Menu::Node | Menu::Step | Menu::Place)),
                |root, menu| root.child(self.choice_menu(menu, &shell, theme, cx)),
            )
            .when_some(self.settings.as_ref(), |root, settings| {
                root.child(self.below_bar(self.appearance(settings, theme, cx)))
            })
            .when_some(self.palette.as_ref(), |root, palette| {
                root.child(self.below_bar(self.command_palette(palette, theme, cx)))
            })
            .when_some(
                self.picker
                    .as_ref()
                    .filter(|_| !step_form && !self.editing_inline()),
                |root, picker| {
                    let form = self.picker(picker, theme, window, cx);
                    root.child(match self.form_is_open() {
                        true => self.beside_bar(form),
                        false => self.below_bar(form),
                    })
                },
            );
        if let Some(panel) = &self.binding_lens {
            self.contextual_binding_lens(panel, root, theme, window, cx)
                .into_any_element()
        } else if let Some(form) = &self.variables {
            // A sibling, so its keys never reach the workbench commands.
            div()
                .relative()
                .size_full()
                .child(root)
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .child(self.below_bar(self.variables_view(form, theme, window, cx))),
                )
                .into_any_element()
        } else {
            root.into_any_element()
        }
    }
}

fn button(theme: Theme, id: impl Into<ElementId>) -> Stateful<Div> {
    button_base(theme, id).hover(move |style| style.bg(rgb(theme.hover)))
}

fn button_base(theme: Theme, id: impl Into<ElementId>) -> Stateful<Div> {
    ui::parts::action_base(theme, id)
}

fn toggled(active: bool) -> Toggled {
    if active {
        Toggled::True
    } else {
        Toggled::False
    }
}

fn execution_status(action: &Action, locale: Locale) -> &'static str {
    use lensweft_catalog::Availability;
    match lensweft_catalog::availability(action.id(), Some(action.version())) {
        Availability::Unsupported => locale.label(Msg::Unsupported),
        Availability::UnknownId | Availability::UnknownVersion | Availability::Structural => {
            locale.label(Msg::Unavailable)
        }
    }
}

fn node_icon(node: &Node) -> Icon {
    match node {
        Node::If { .. } | Node::IfV2 { .. } => Icon::Branch,
        Node::ForEach { .. } => library::library_icon(&crate::catalog::LOOP),
        Node::Try { .. } => library::icons::glyph("control.try").unwrap_or(Icon::Branch),
        Node::Control { kind, .. } => {
            library::icons::glyph(kind.catalog_id()).unwrap_or(Icon::Branch)
        }
        Node::Call { .. } => Icon::Actions,
        Node::Action {
            action: Action::Log { .. },
            ..
        } => Icon::Log,
        Node::Action {
            action: action @ Action::Catalog(_),
            ..
        } => crate::catalog::registered_entry(action.id(), action.version())
            .map(library::library_icon)
            .or_else(|| library::icons::glyph(action.id()))
            .unwrap_or(Icon::Actions),
    }
}

/// The family that colours a step's tile and the line leaving it.
fn node_family(node: &Node) -> crate::style::Family {
    match node {
        Node::Control { .. }
        | Node::If { .. }
        | Node::IfV2 { .. }
        | Node::ForEach { .. }
        | Node::Try { .. } => crate::style::Family::Logic,
        Node::Call { .. } => crate::style::Family::Neutral,
        Node::Action { action, .. } => library::icons::family(action.id()),
    }
}

#[cfg(test)]
mod literal_condition_tests {
    use super::*;

    #[test]
    fn literal_conditions_are_collected_once_across_nested_arms() {
        let id = |key: &str| Id::new(key).unwrap();
        let nested = Node::If {
            id: id("nested"),
            condition: false,
            then_body: vec![],
            else_body: vec![],
        };
        let dynamic = Node::IfV2 {
            id: id("dynamic"),
            condition: lensweft_editor::IfV2Condition::Variable(id("flag")),
            then_body: vec![nested],
            else_body: vec![],
        };
        let root = Node::If {
            id: id("root"),
            condition: true,
            then_body: vec![dynamic],
            else_body: vec![],
        };
        let mut conditions = HashMap::new();
        Studio::literal_conditions(&[root], &mut conditions);
        assert_eq!(conditions.get(&id("root")), Some(&true));
        assert_eq!(conditions.get(&id("nested")), Some(&false));
        assert!(!conditions.contains_key(&id("dynamic")));
    }
}
