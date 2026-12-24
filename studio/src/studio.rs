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
use lensweft_editor::{Action, Branch, Id, Node, Orientation};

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
#[path = "commands.rs"]
mod commands;
#[path = "date_parse_properties.rs"]
mod date_parse_properties;
#[path = "debugger.rs"]
mod debugger;
#[path = "disk_conflict.rs"]
mod disk_conflict;
#[path = "empty_workflow.rs"]
mod empty_workflow;
#[path = "flow_summary.rs"]
mod flow_summary;
#[path = "panel_strip_label.rs"]
mod panel_strip_label;
#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "status_clarity_test.rs"]
mod status_clarity_test;
#[path = "typed_condition_editor.rs"]
mod typed_condition_editor;
use crate::workbench::{Mode, Side, State};
use adaptive::Shell;
use camera::Camera;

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
#[path = "tabular_authoring/grouping.rs"]
mod grouping_picker;
#[path = "tabular_authoring/join.rs"]
mod join_picker;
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
#[path = "picker_result_paging.rs"]
mod picker_result_paging;
#[path = "picker_typed_if.rs"]
mod picker_typed_if;
#[path = "predicate_picker.rs"]
mod predicate_picker;
#[cfg(all(test, target_os = "linux"))]
#[path = "studio_predicate_test.rs"]
mod predicate_test;
#[path = "sort_picker.rs"]
mod sort_picker;
#[cfg(all(test, target_os = "linux"))]
#[path = "studio_sort_test.rs"]
mod sort_test;
#[path = "step_selection.rs"]
mod step_selection;
use crate::catalog::binding_entry;
use file_form::BindingForm;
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
#[path = "lab_run.rs"]
mod lab_run;
#[path = "live_presentation.rs"]
pub(crate) mod live_presentation;
#[path = "onboarding.rs"]
mod onboarding;
#[path = "operations.rs"]
mod operations;
#[path = "outline.rs"]
mod outline;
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
#[path = "rail.rs"]
mod rail;
#[path = "reorder.rs"]
mod reorder;
#[path = "result_export.rs"]
mod result_export;
#[path = "run_presentation.rs"]
mod run_presentation;
#[path = "run_results.rs"]
mod run_results;
#[path = "run_rows.rs"]
mod run_rows;
#[path = "settings.rs"]
mod settings;
#[path = "shell_bar.rs"]
mod shell_bar;
#[path = "steps_branch_heading.rs"]
mod steps_branch_heading;
#[path = "steps_context_menu.rs"]
mod steps_context_menu;
#[path = "steps_indent.rs"]
mod steps_indent;
#[path = "steps_place.rs"]
mod steps_place;
#[path = "steps_projection.rs"]
mod steps_projection;
#[path = "tabular_authoring.rs"]
mod tabular_authoring;
#[path = "typed_json_binding.rs"]
mod typed_json_binding;
#[path = "typed_json_editor.rs"]
mod typed_json_editor;
#[path = "variables.rs"]
mod variables;
#[path = "variables_tab.rs"]
mod variables_tab;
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
        NextCommand,
        PreviousCommand,
        RunCommand,
        CheckDraft,
        RunInMemory,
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
        ToggleActions,
        OpenWorkflowOutline,
        ReturnBranchCaller,
        ToggleProperties,
        ToggleFocus,
        AddLibraryResult,
        NextLibraryResult,
        PreviousLibraryResult,
        InsertAfter,
        EditMessage,
        ApplyMessage,
        ChooseResult,
        ActivateChoice,
        NextGroup,
        SwitchLanguage,
        Submit,
        Dismiss,
        Undo,
        RedoIfEdit,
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
    let canvas_keys = Some(
        "Studio && !CommandPalette && !ActionPicker && !NodeMenu && !CanvasLayoutMenu && !CanvasZoomMenu && !FileMenu && !MessageEditor && !LibraryQuery && !LibraryRow && !LibraryFamily && !VariablesTab && !WorkflowOutline && !TypedConditionSearch",
    );
    // From a panel tab or collapse button these would edit a step out of context.
    // Navigation keys such as Alt+O keep working there.
    let step_edits = canvas_keys.map(|keys| format!("{keys} && !PanelHeader"));
    let step_edits = step_edits.as_deref();
    let workspace = Some("Studio && !CommandPalette && !LibraryQuery");
    cx.bind_keys([
        KeyBinding::new("enter", ToggleProperties, Some("PropertiesTrigger")),
        KeyBinding::new("space", ToggleProperties, Some("PropertiesTrigger")),
        KeyBinding::new("enter", ToggleFocus, Some("FocusTrigger")),
        KeyBinding::new("space", ToggleFocus, Some("FocusTrigger")),
        KeyBinding::new("ctrl-alt-f", ToggleFocus, context),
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
        KeyBinding::new("alt-o", OpenWorkflowOutline, canvas_keys),
        KeyBinding::new("alt-right", ReturnBranchCaller, canvas_keys),
        KeyBinding::new(
            "alt-o",
            OpenWorkflowOutline,
            Some("LibraryQuery || LibraryRow || LibraryFamily || VariablesTab || WorkflowOutline"),
        ),
        KeyBinding::new("up", PreviousLibraryResult, Some("LibraryRow")),
        KeyBinding::new("f5", CheckDraft, context),
        KeyBinding::new("ctrl-f5", RunInMemory, context),
        KeyBinding::new("ctrl-k", SearchCommands, context),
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
        KeyBinding::new("enter", OpenSettings, Some("SettingsTrigger")),
        KeyBinding::new("space", OpenSettings, Some("SettingsTrigger")),
        KeyBinding::new("enter", ChooseSetting, Some("Appearance")),
        KeyBinding::new("space", ChooseSetting, Some("Appearance")),
        KeyBinding::new("tab", Tab, Some("Appearance")),
        KeyBinding::new("shift-tab", BackTab, Some("Appearance")),
        KeyBinding::new("escape", Dismiss, Some("Appearance")),
        KeyBinding::new("escape", Dismiss, Some("RuntimeRunResults")),
        KeyBinding::new("enter", FocusWorkflow, Some("WorkflowRail")),
        KeyBinding::new("space", FocusWorkflow, Some("WorkflowRail")),
        KeyBinding::new("enter", OpenFileMenu, Some("FileTrigger")),
        KeyBinding::new("space", OpenFileMenu, Some("FileTrigger")),
        KeyBinding::new("down", OpenFileMenu, Some("FileTrigger")),
        KeyBinding::new("enter", OpenLayout, Some("LayoutTrigger")),
        KeyBinding::new("space", OpenLayout, Some("LayoutTrigger")),
        KeyBinding::new("down", OpenLayout, Some("LayoutTrigger")),
        KeyBinding::new("enter", ChooseMenu, Some("CommandItem")),
        KeyBinding::new("space", ChooseMenu, Some("CommandItem")),
        KeyBinding::new("enter", EditMessage, Some("MessageValue")),
        KeyBinding::new("space", EditMessage, Some("MessageValue")),
        KeyBinding::new("enter", ApplyMessage, Some("MessageEditor > PickerInput")),
        KeyBinding::new("enter", ApplyMessage, Some("MessageApply")),
        KeyBinding::new("space", ApplyMessage, Some("MessageApply")),
        KeyBinding::new("escape", Dismiss, context),
        KeyBinding::new("enter", ActivateChoice, Some("ActivateChoice")),
        KeyBinding::new("space", ActivateChoice, Some("ActivateChoice")),
        KeyBinding::new("enter", Submit, Some("PickerCommit")),
        KeyBinding::new("space", Submit, Some("PickerCommit")),
        KeyBinding::new("enter", Dismiss, Some("PickerCancel")),
        KeyBinding::new("space", Dismiss, Some("PickerCancel")),
        KeyBinding::new("enter", NextGroup, Some("PickerGroup")),
        KeyBinding::new("space", NextGroup, Some("PickerGroup")),
        KeyBinding::new("enter", SwitchLanguage, Some("PickerLanguage")),
        KeyBinding::new("space", SwitchLanguage, Some("PickerLanguage")),
        KeyBinding::new("enter", ChooseResult, Some("ActionSearch > Input")),
        KeyBinding::new("ctrl-enter", Submit, Some("SharedFieldEdit")),
        KeyBinding::new("enter", Submit, Some("ActionConfiguration > PickerInput")),
        KeyBinding::new("ctrl-z", Undo, workspace),
        KeyBinding::new("ctrl-shift-z", RedoIfEdit, step_edits),
        KeyBinding::new("ctrl-o", Open, workspace),
        KeyBinding::new("ctrl-s", Save, workspace),
        KeyBinding::new("ctrl-shift-s", SaveAs, workspace),
        KeyBinding::new("ctrl-0", ResetZoom, canvas_keys),
        KeyBinding::new("f", Fit, canvas_keys),
        KeyBinding::new("alt-1", Vertical, workspace),
        KeyBinding::new("alt-2", Horizontal, workspace),
        KeyBinding::new("alt-3", Steps, workspace),
    ]);
}

// Resolve static notices at display time, so switching languages never
// leaves the initial sample hint or a permission warning in the old locale.
// Recorded file details and external diagnostics are immutable snapshots.
enum Notice {
    Label(Msg),
    ReadOnlyTest,
    Detail(SharedString),
    PortableSplitComplete { count: usize },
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

impl DraftPin {
    fn current(studio: &Studio) -> Option<Self> {
        let draft = studio.document.editable()?;
        Some(Self::for_draft(&studio.document_session, draft))
    }

    fn for_draft(session: &Rc<()>, draft: &Draft) -> Self {
        Self {
            session: session.clone(),
            revision: draft.document().revision(),
            orientation: draft.editor().orientation(),
        }
    }

    fn matches_draft(&self, session: &Rc<()>, draft: &Draft) -> bool {
        Rc::ptr_eq(&self.session, session)
            && self.revision == draft.document().revision()
            && self.orientation == draft.editor().orientation()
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
    result_export: result_export::Job,
    // A pending Open owns file_busy until its own reply releases it. If a
    // future handoff retires Open early, it must clear this lease first.
    open_file_request: Option<Rc<()>>,
    read_only_controls: [FocusHandle; 3],
    disk_check: Rc<()>,
    disk_conflict: Option<disk_conflict::DiskConflict>,
    /// Height of the "Check again" notices in the current frame.
    recheck_height: std::cell::Cell<f32>,
    focus: FocusHandle,
    search_trigger: FocusHandle,
    /// We draw the window buttons ourselves. Tests can ask for either form.
    own_frame: bool,
    painted_title: String,
    bar_height: std::cell::Cell<f32>,
    palette: Option<palette::Palette>,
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
    run_recheck: Option<in_memory_run::RecheckNotice>,
    variables: Option<variables::Variables>,
    right_tabs: variables_tab::RightTabs,
    flow_summary_focus: FocusHandle,
    binding_lens: Option<binding_lens::Panel>,
    lens_focus: [FocusHandle; 5],
    binding_scroll: binding_lens::Anchors,
    properties_support: file_form::SupportDisclosure,
    debugger: Option<debugger::Panel>,
    test_trigger: FocusHandle,
    runtime_run_trigger: FocusHandle,
    in_memory: Option<in_memory_run::Panel>,
    in_memory_generation: u64,
    in_memory_history: Option<run_results::RunHistory>,
    run_log: Option<Rc<crate::run_log::Keeper>>,
    comfortable: bool,
    locale: Locale,
    layout_trigger: FocusHandle,
    smart_layout_preview: Option<smart_layout_preview::Preview>,
    camera_focus: FocusHandle,
    focus_trigger: FocusHandle,
    menu_items: [FocusHandle; 12],
    menu_scroll: ScrollHandle,
    file_trigger: FocusHandle,
    navigation: camera::Navigation,
    camera: Camera,
    menu: Option<Menu>,
    node_menu: Option<(crate::model::ActionTarget, Bounds<Pixels>)>,
    step_menu_focus: FocusHandle,
    steps_focus: FocusHandle,
    picker: Option<Picker>,
    message_focus: FocusHandle,
    condition_focus: FocusHandle,
    typed_condition_editor: Option<typed_condition_editor::TypedConditionEditor>,
    typed_condition_opener_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    scope_disclosure: properties_scope::Disclosure,
    file_focus: [FocusHandle; 5],
    edit_all_focus: FocusHandle,
    /// Where a press closed an inline field, for the control under it.
    inline_left: Option<Point<Pixels>>,
    /// The press that `follow_inline_press` has already acted on.
    inline_followed: Option<Point<Pixels>>,
    inline_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    loop_focus: [FocusHandle; 2],
    edit_all_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    property: Option<MessageEdit>,
    typed_json_edit: Option<typed_json_editor::Edit>,
    typed_json_focus: FocusHandle,
    typed_json_path_focus: FocusHandle,
    scroll: ScrollHandle,
    library_pressed: bool,
    reorder: Option<reorder::Press>,
    canvas_controls: RefCell<HashMap<String, CanvasControl>>,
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
    separators: [FocusHandle; 2],
    last_width: i32,
    last_height: i32,
    drag_start: Pixels,
    properties_trigger: FocusHandle,
    before_focus: Option<(FocusHandle, Option<Panel>)>,
    before_focus_drawer: Option<Side>,
    panel_focus: [FocusHandle; 2],
    outline: bool,
    outline_nav: outline::Outline,
    status: Notice,
    notice_epoch: u64,
    toast: shell_bar::Toast,
    error: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Node,
    File,
    Layout,
    Zoom,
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
        scale: f32,
        ordinal: usize,
    },
}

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

struct MessageEdit {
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
    Configure(&'static Entry, Entity<TextInput>),
    Loop(Box<loop_form::LoopForm>),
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
                    locale.label(Msg::EnterMessage),
                    locale.label(Msg::MessageRequired),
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
    restore_panel: Option<Panel>,
    phase: Phase,
    results: HashMap<(&'static str, u32), FocusHandle>,
    results_scroll: ScrollHandle,
    passive_results: FocusHandle,
    filter: Filter,
    language: FocusHandle,
    group: FocusHandle,
    family_menu_open: bool,
    authorable_only: bool,
    action_preview: Option<Rc<picker_action_preview::ActionPreview>>,
    configuration_return: Option<Rc<picker_search_navigation::ConfigurationReturn>>,
    saved_table:
        Option<lensweft_editor::workflow::column_identity::authoring_provider::SavedTableTarget>,
    /// The table a new table step reads, when the user chose another one.
    table_choice: Option<Id>,
    table_choice_focus: FocusHandle,
    sort: Option<sort_picker::SortPicker>,
    sort_offer_focus: FocusHandle,
    typed_if: picker_typed_if::IfOffer,
    predicate: Option<predicate_picker::PredicatePicker>,
    grouping: Option<grouping_picker::GroupingPicker>,
    join: Option<join_picker::JoinPicker>,
    grouping_offer_focus: [FocusHandle; 2],
    grouping_offer_epoch: std::cell::RefCell<[Option<Rc<grouping_picker::Offer>>; 2]>,
    predicate_offer_focus: [FocusHandle; 2],
    predicate_offer_epoch: std::cell::RefCell<[Option<Rc<predicate_picker::Offer>>; 2]>,
    preview_edit_search: FocusHandle,
    show_view_only: FocusHandle,
    widen_search: FocusHandle,
    standalone_repair: Option<draft_test::StandaloneRepairReturn>,
    run_repair: Option<in_memory_run::RepairOrigin>,
    cancel: FocusHandle,
    submit: FocusHandle,
    error: Option<&'static str>,
}

impl Focusable for Phase {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self {
            Self::Search(search) => search.focus_handle(cx),
            Self::Bindings(form) => form.controls(cx)[0].clone(),
            Self::Configure(_, input) => input.focus_handle(cx),
            Self::Loop(form) => form.first_focus(cx),
        }
    }
}

impl Picker {
    fn searching(&self) -> bool {
        !self.authorizing_tabular_insert() && matches!(self.phase, Phase::Search(_))
    }

    /// A loop form without any list has nothing to add.
    fn offers_commit(&self) -> bool {
        !matches!(&self.phase, Phase::Loop(form) if !form.ready())
    }

    fn authorizing_tabular_insert(&self) -> bool {
        self.sort.is_some()
            || self.predicate.is_some()
            || self.grouping.is_some()
            || self.join.is_some()
    }

    fn value<'a>(&self, cx: &'a App) -> &'a str {
        match &self.phase {
            Phase::Search(search) => search.value(cx),
            Phase::Bindings(_) | Phase::Loop(_) => "",
            Phase::Configure(_, input) => input.read(cx).value(),
        }
    }

    fn is_composing(&self, cx: &App) -> bool {
        if let Some(grouping) = &self.grouping {
            return grouping.is_composing(cx);
        }
        if let Some(predicate) = &self.predicate {
            return predicate.is_composing(cx);
        }
        match &self.phase {
            Phase::Search(search) => search.is_composing(cx),
            Phase::Bindings(form) => form.composing(cx),
            Phase::Configure(_, input) => input.read(cx).is_composing(),
            Phase::Loop(form) => form.is_composing(cx),
        }
    }

    fn field(&self, theme: Theme) -> AnyElement {
        match &self.phase {
            Phase::Bindings(_) | Phase::Loop(_) => {
                unreachable!("binding fields render together")
            }
            Phase::Search(search) => search
                .field(self.filter.locale, theme, "lensweft.action-picker.search")
                .into_any_element(),
            Phase::Configure(_, input) => input.clone().into_any_element(),
        }
    }

    fn result_focus(&self, entry: &Entry) -> &FocusHandle {
        &self.results[&(entry.id, entry.version)]
    }

    fn search_results(&self, cx: &App) -> Vec<&'static Entry> {
        let mut results = self.filter.results(self.value(cx));
        if self.authorable_only {
            results.retain(|entry| entry.can_insert());
        }
        // Preserve the established default choice and keyboard order when new
        // insert-only System offers are added to the grouped Library catalog.
        results.sort_by_key(|entry| {
            matches!(
                entry.id,
                crate::catalog::BUSINESS_ID
                    | crate::catalog::ENVIRONMENT_ID
                    | crate::catalog::NOTIFY_ID
            )
        });
        results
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
}

impl CanvasControl {
    fn new(node: Option<&lensweft_editor::Id>, focus: FocusHandle) -> Self {
        Self {
            node: node.cloned(),
            focus,
            bounds: Rc::default(),
            drawn: false,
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

    pub(crate) fn with_preferences(
        window: &mut Window,
        cx: &mut Context<Self>,
        mut source: Result<preferences::Store, ()>,
    ) -> Self {
        if let Ok(store) = &mut source {
            store.initial = Some(window.window_bounds());
        }
        let dark = system_is_dark(window);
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
                if returning.replace(false) {
                    this.check_disk(window, cx);
                }
            } else {
                returning.set(true);
                this.disk_check = Rc::new(());
                this.cancel_navigation();
                this.cancel_resize();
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
        let properties_support =
            file_form::SupportDisclosure::new(cx, binding_scroll.scroll.clone());
        let mut studio = Self {
            preferences: None,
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
            result_export: result_export::Job::default(),
            open_file_request: None,
            read_only_controls: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            disk_check: Rc::new(()),
            disk_conflict: None,
            recheck_height: std::cell::Cell::default(),
            focus,
            search_trigger: cx.focus_handle().tab_stop(true),
            own_frame: window_frame::PAINTED,
            painted_title: String::new(),
            bar_height: std::cell::Cell::new(metrics::BAR),
            palette: None,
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
            run_recheck: None,
            variables: None,
            right_tabs: variables_tab::RightTabs::new(cx),
            flow_summary_focus: cx.focus_handle().tab_stop(true),
            binding_lens: None,
            lens_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            binding_scroll,
            properties_support,
            debugger: None,
            test_trigger: cx.focus_handle().tab_stop(true),
            runtime_run_trigger: cx.focus_handle().tab_stop(true),
            in_memory: None,
            in_memory_generation: 0,
            in_memory_history: None,
            run_log: None,
            comfortable: false,
            locale: Locale::En,
            layout_trigger: cx.focus_handle().tab_stop(true),
            smart_layout_preview: None,
            camera_focus: cx.focus_handle(),
            focus_trigger: cx.focus_handle().tab_stop(true),
            menu_items: std::array::from_fn(|_| cx.focus_handle()),
            menu_scroll: ScrollHandle::new(),
            file_trigger: cx.focus_handle().tab_stop(true),
            navigation: Default::default(),
            camera: Camera::default(),
            menu: None,
            node_menu: None,
            step_menu_focus: cx.focus_handle().tab_stop(true),
            steps_focus: cx.focus_handle().tab_stop(true),
            picker: None,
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
            edit_all_bounds: Rc::default(),
            property: None,
            typed_json_edit: None,
            typed_json_focus: cx.focus_handle().tab_stop(true),
            typed_json_path_focus: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
            library_pressed: false,
            reorder: None,
            canvas_controls: RefCell::default(),
            steps_scroll_rows: RefCell::default(),
            dark,
            follows_system_theme: true,
            library_search: ActionSearch::new(cx),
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
            drag_start: px(0.),
            properties_trigger: cx.focus_handle().tab_stop(true),
            before_focus: None,
            before_focus_drawer: None,
            panel_focus: [cx.focus_handle(), cx.focus_handle()],
            outline: false,
            outline_nav: outline::Outline::new(cx),
            status: Notice::Label(Msg::SampleHint),
            notice_epoch: 0,
            toast: Default::default(),
            error: false,
        };
        studio.attach_preferences(source, cx);
        studio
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
            Notice::Detail(text) => text.clone(),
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

    fn set_status(&mut self, status: impl Into<SharedString>, error: bool) {
        self.status = Notice::Detail(status.into());
        self.notice_epoch += 1;
        self.error = error;
    }

    fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.file_busy || self.holds_close_for_save(window, cx) {
            return false;
        }
        // A refused value stays pending, so the question below still asks.
        self.leave_inline(window, cx);
        let pending_input = self.picker.as_ref().is_some_and(|picker| {
            matches!(picker.phase, Phase::Bindings(_) | Phase::Loop(_))
                || picker.sort.is_some()
                || picker.predicate.is_some()
                || picker.grouping.is_some()
                || picker.join.is_some()
                || !picker.searching() && (picker.is_composing(cx) || !picker.value(cx).is_empty())
        });
        if self.property.is_none()
            && self.variables.is_none()
            && !pending_input
            && !self.document.editable().is_some_and(Draft::is_dirty)
        {
            self.save_placement(window, cx);
            return true;
        }
        self.confirm_discard(
            self.locale.label(Msg::CloseDiscard),
            false,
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
        self.cancel_resize();
        self.file_busy = true;
        cx.notify();
        let mut buttons = vec![
            PromptButton::cancel(self.locale.label(Msg::Cancel)),
            PromptButton::new(self.locale.label(Msg::Discard)),
        ];
        let pin = offer_save.then(|| DraftPin::current(self)).flatten();
        let hint = if pin.is_some() {
            buttons.push(PromptButton::new(
                self.locale
                    .label(Msg::Source("Save and continue", "Lưu và tiếp tục")),
            ));
            Msg::Source(
                "Save this draft before switching, discard its changes, or cancel.",
                "Lưu bản nháp này trước khi chuyển, bỏ thay đổi hoặc chọn Hủy.",
            )
        } else {
            Msg::DiscardHint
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
        if self.file_busy
            || self.open_file_request.is_some()
            || self.picker.is_some()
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

    fn load_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.load_file_with_outcome(path, window, cx);
    }

    fn load_file_with_outcome(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.load_recent_or_file(path, None, window, cx)
    }

    fn load_recent_or_file(
        &mut self,
        path: PathBuf,
        relocated_from: Option<&Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match Document::open(path) {
            Ok(document) => {
                let title = document.title();
                let status = match document {
                    Document::Editable(_) => self.locale.format(Pattern::Opened { title }),
                    Document::ReadOnly { .. } => {
                        self.locale.format(Pattern::OpenedReadOnly { title })
                    }
                };
                self.replace_document(document, status, window, cx);
                self.remember_opened(relocated_from);
                true
            }
            Err(error) => {
                self.set_status(
                    self.locale.format(Pattern::OpenFailed {
                        error: error.to_string(),
                    }),
                    true,
                );
                false
            }
        }
    }

    fn replace_document(
        &mut self,
        document: Document,
        status: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.in_memory = None;
        self.in_memory_history = None;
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
            if let Some(sort) = &picker.sort {
                self.retire_native_sort(sort);
            }
            if let Some(predicate) = &picker.predicate {
                self.retire_native_predicate(predicate);
            }
            if let Some(grouping) = &picker.grouping {
                self.retire_native_grouping(grouping);
            }
        }
        self.tabular_metadata = None;
        self.known_columns = Default::default();
        self.looked = None;
        self.given_columns = Default::default();
        self.disk_check = Rc::new(());
        self.disk_conflict = None;
        self.document = document;
        self.document_session = Rc::new(());
        #[cfg(all(test, target_os = "linux"))]
        if let Some(draft) = self.document.editable_mut() {
            csv_step::select_shipped(draft);
        }
        self.retire_focus_camera_return();
        self.cancel_navigation();
        self.camera = Camera::default();
        self.before_focus = None;
        self.before_focus_drawer = None;
        self.workbench.drawer = None;
        self.canvas_controls.get_mut().clear();
        self.outline_nav.reset();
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
        if self.file_busy || self.picker.is_some() || self.property.is_some() {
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

    fn report_save(&mut self, result: &Result<(), WorkflowError>, cx: &App) {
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
                self.remember_workflow();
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
        self.restore_columns();
        cx.stop_active_drag(window);
        let theme = self.theme();
        let phase = if search {
            Phase::Search(Rc::new(ActionSearch::new(cx)))
        } else {
            Phase::configure(&LOG, theme, self.locale, cx)
        };
        let restore_panel = [Panel::Actions, Panel::Properties]
            .into_iter()
            .find(|panel| self.panel_focus[*panel as usize].contains_focused(window, cx));
        window.focus(&phase.focus_handle(cx), cx);
        self.picker = Some(Picker {
            target,
            anchor: position + point(px(10.), px(8.)),
            restore_focus,
            restore_panel,
            phase,
            results: self
                .library_rows
                .keys()
                .map(|&id| (id, cx.focus_handle().tab_stop(true)))
                .collect(),
            results_scroll: ScrollHandle::new(),
            passive_results: cx.focus_handle().tab_stop(true),
            filter: Filter {
                locale: self.locale,
                ..Filter::default()
            },
            language: cx.focus_handle().tab_stop(true),
            group: cx.focus_handle().tab_stop(true),
            family_menu_open: false,
            authorable_only: false,
            action_preview: None,
            configuration_return: None,
            saved_table: None,
            table_choice: None,
            table_choice_focus: cx.focus_handle().tab_stop(true),
            sort: None,
            sort_offer_focus: cx.focus_handle().tab_stop(true),
            typed_if: picker_typed_if::IfOffer::new(
                DraftPin::current(self).expect("editable picker"),
                cx,
            ),
            predicate: None,
            grouping: None,
            join: None,
            grouping_offer_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            grouping_offer_epoch: std::cell::RefCell::default(),
            predicate_offer_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            predicate_offer_epoch: std::cell::RefCell::default(),
            preview_edit_search: cx.focus_handle().tab_stop(true),
            show_view_only: cx.focus_handle().tab_stop(true),
            widen_search: cx.focus_handle().tab_stop(true),
            standalone_repair: None,
            run_repair: None,
            cancel: cx.focus_handle().tab_stop(true),
            submit: cx.focus_handle().tab_stop(true),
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
        if let Some(picker) = self.picker.take() {
            let composing = picker.is_composing(cx);
            if let Some(sort) = &picker.sort {
                self.retire_native_sort(sort);
            }
            if let Some(predicate) = &picker.predicate {
                self.retire_native_predicate(predicate);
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
                window.focus(&self.properties_trigger, cx);
                cx.on_next_frame(window, move |this, w, c| {
                    this.finish_collapsed_properties_cancel(receipt, field, true, w, c);
                });
                cx.notify();
                return;
            }
            if !explicitly_cancelled
                && !composing
                && self.outline_return_after_empty_arm_apply(
                    &picker.target,
                    picker.restore_focus.as_ref(),
                    window,
                    cx,
                )
            {
                return;
            }
            window.focus(
                picker
                    .restore_focus
                    .as_ref()
                    .filter(|f| f.is_rendered(window))
                    .unwrap_or_else(|| {
                        picker
                            .restore_panel
                            .map(|panel| self.trigger(panel.side()))
                            .unwrap_or(&self.focus)
                    }),
                cx,
            );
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
            || !self.properties_trigger.is_focused(window)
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
        let position = self.insertion_position(&target);
        self.open_picker(target, position, focused, true, window, cx);
    }

    fn insertion_position(&self, target: &Target) -> Point<Pixels> {
        self.canvas_controls
            .borrow()
            .get(&target.key())
            .map(|control| control.bounds.get().bottom_left())
            .filter(|position| self.clear_view().contains(position))
            .unwrap_or_else(|| self.clear_view().center())
    }

    fn choose_result(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self
            .picker
            .as_mut()
            .filter(|picker| picker.searching() && !picker.is_composing(cx))
        else {
            return;
        };
        if picker.typed_if.focus[0].is_rendered(window) {
            window.focus(&picker.typed_if.focus[0], cx);
            return;
        }
        let Some(entry) = picker.available(cx) else {
            return;
        };
        self.choose_entry(entry, window, cx);
    }

    fn choose_entry(&mut self, entry: &'static Entry, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .picker
            .as_ref()
            .is_some_and(|p| p.action_preview.is_some())
        {
            return;
        }
        if entry.is_loop() {
            self.configure_loop(window, cx);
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
                && matches!(&picker.phase, Phase::Bindings(form) if !form.editing())
            {
                // The old Search refusal does not describe the newly staged
                // action. Failed offers and current form errors still own
                // their existing notices.
                picker.error = None;
            }
            if let Some(picker) = self.picker.as_mut()
                && matches!(&picker.phase, Phase::Bindings(form) if !form.editing())
            {
                picker.configuration_return = returning;
            }
            return;
        }
        let theme = self.theme();
        let Some(picker) = self
            .picker
            .as_mut()
            .filter(|p| p.searching() && !p.is_composing(cx))
        else {
            return;
        };
        picker.phase = Phase::configure(entry, theme, picker.filter.locale, cx);
        window.focus(&picker.phase.focus_handle(cx), cx);
        cx.notify();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let recheck = self.picker.as_ref().and_then(|picker| {
            picker
                .standalone_repair
                .as_ref()?
                .standalone_typed_recheck(self)
        });
        let run_recheck = self.run_recheck_origin();
        let edit_point = self.picker.as_ref().and_then(|picker| match &picker.phase {
            Phase::Configure(..) => self.capture_insert_edit_point(&picker.target, window),
            Phase::Bindings(form) if !form.editing() => {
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
                            self.set_notice(Msg::ActionUpdated, false);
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
                    if changed && let Some(repaired) = run_recheck {
                        self.offer_run_recheck(repaired, cx);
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
                self.set_notice(Msg::AddedLog, false);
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
        if self.file_busy || self.picker.is_some() || self.property.is_some() {
            return;
        }
        if (self.close_menu(window, cx) || self.camera_focus.contains_focused(window, cx))
            && view == View::Steps
        {
            window.focus(&self.steps_focus, cx);
        }
        let continuation = self.take_reveal_view_switch(view, window, cx);
        if self.document.editable().is_some_and(|draft| {
            draft.view != view
                || (view == View::Flowchart && draft.editor().orientation() != orientation)
        }) {
            self.retire_focus_camera_return();
        }
        self.cancel_navigation();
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
            self.set_notice(Msg::LayoutChanged, false);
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
            let mut controls = edit
                .file_info
                .as_ref()
                .map_or_else(|| vec![&input], |edit| edit.focus_controls(&input, window));
            controls.extend([&edit.cancel, &edit.apply]);
            let navigation =
                edit.json.as_ref().map(|pin| &pin.navigation).filter(|nav| {
                    nav.jump.is_rendered(window) && !edit.input.read(cx).is_composing()
                });
            if let Some(nav) = navigation {
                controls.push(&nav.jump);
            }
            cycle(&controls, window, cx);
            if let Some(nav) = navigation
                && nav.jump.is_focused(window)
            {
                nav.jump_scroll.scroll_to(window, cx);
                cx.on_next_frame(window, |_, _, cx| cx.notify());
            }
            return;
        }
        if self.dismiss_picker_family_menu(window, cx)
            || !self.leave_inline_by_tab(backward, window, cx)
        {
            return;
        }
        if let Some(picker) = &self.picker {
            if let Some(sort) = &picker.sort {
                let mut controls: Vec<_> = sort.fields().iter().collect();
                controls.extend([&picker.cancel, &picker.submit]);
                cycle(&controls, window, cx);
                sort.reveal_focus(window);
                cx.notify();
                return;
            }
            if let Some(join) = &picker.join {
                let mut controls: Vec<_> = join.fields().iter().collect();
                controls.extend([&picker.cancel, &picker.submit]);
                cycle(&controls, window, cx);
                join.reveal(window);
                cx.notify();
                return;
            }
            if let Some(grouping) = &picker.grouping {
                let mut owned = grouping.focus_controls(cx);
                owned.extend([picker.cancel.clone(), picker.submit.clone()]);
                let controls: Vec<_> = owned.iter().collect();
                cycle(&controls, window, cx);
                grouping.reveal_focus(window, cx);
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
                    let mut controls = vec![
                        search.focus_handle(cx),
                        picker.group.clone(),
                        picker.language.clone(),
                    ];
                    controls.extend(
                        picker
                            .typed_if
                            .focus
                            .iter()
                            .filter(|f| f.is_rendered(window))
                            .cloned(),
                    );
                    if picker.table_choice_focus.is_rendered(window) {
                        controls.push(picker.table_choice_focus.clone());
                    }
                    if picker.sort_offer_focus.is_rendered(window) {
                        controls.push(picker.sort_offer_focus.clone());
                    }
                    controls.extend(
                        picker
                            .predicate_offer_focus
                            .iter()
                            .chain(&picker.grouping_offer_focus)
                            .filter(|focus| focus.is_rendered(window))
                            .cloned(),
                    );
                    for entry in picker
                        .search_results(cx)
                        .into_iter()
                        .filter(|e| e.can_insert())
                    {
                        if !picker.typed_if.focus[0].is_rendered(window) {
                            controls.push(picker.result_focus(entry).clone());
                        }
                    }
                    if picker_result_paging::scrollable_passive_results(&picker.search_results(cx))
                        && picker.passive_results.is_rendered(window)
                    {
                        controls.push(picker.passive_results.clone());
                    }
                    if picker.view_only_results_hidden(cx)
                        && picker.show_view_only.is_rendered(window)
                    {
                        controls.push(picker.show_view_only.clone());
                    } else if picker.has_search_recovery(cx)
                        && picker.widen_search.is_rendered(window)
                    {
                        controls.push(picker.widen_search.clone());
                    }
                    controls
                }
                Phase::Configure(_, input) => vec![input.focus_handle(cx)],
                Phase::Bindings(form) => form.controls(cx),
                Phase::Loop(form) => form.controls(cx),
            };
            if let Some(focus) = self.configuration_back_focus(window, cx) {
                controls.push(focus);
            }
            controls.push(picker.cancel.clone());
            if !picker.searching() && picker.offers_commit() {
                controls.push(picker.submit.clone());
            }
            cycle(&controls.iter().collect::<Vec<_>>(), window, cx);
            if picker.searching() {
                if let Some(index) = picker
                    .search_results(cx)
                    .iter()
                    .position(|e| e.can_insert() && picker.result_focus(e).is_focused(window))
                {
                    picker.results_scroll.scroll_to_item(index);
                    cx.notify();
                }
            } else if let Phase::Bindings(form) = &picker.phase {
                form.reveal_focus(window, cx);
                cx.notify();
            } else if let Phase::Loop(form) = &picker.phase {
                form.reveal_focus(window);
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
        self.reveal_outline_focus(window, cx);
        self.reveal_binding(window, cx);
        self.reveal_edit_all_focus(window, cx);
        self.reveal_typed_condition_focus(window, cx);
        self.reveal_properties_support(window, cx);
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
        let scroll = &self.binding_scroll.scroll;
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

    fn editor_body(&self, shell: &Shell, theme: Theme, cx: &Context<Self>) -> impl IntoElement {
        self.editor_body_above(shell, theme, 0., cx)
    }

    /// The same body with `reserve` DIP kept free below the Canvas only, so a
    /// Run dock can sit in the centre column while both panels keep full height.
    fn editor_body_above(
        &self,
        shell: &Shell,
        theme: Theme,
        reserve: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let layout = &shell.layout;
        div()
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
                        body.child(self.panel_view(Panel::Actions, layout, theme, cx))
                    })
                    .when(layout.side_strip_width(Side::Left) > 0, |body| {
                        body.child(self.collapsed_panel_strip(Panel::Actions, layout, theme, cx))
                    })
                    .child(match &self.document {
                        Document::Editable(draft) if reserve > 0. => div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .child(self.designer(draft, shell, theme, cx))
                            .child(div().flex_none().h(px(reserve)))
                            .into_any_element(),
                        Document::Editable(draft) => {
                            self.designer(draft, shell, theme, cx).into_any_element()
                        }
                        Document::ReadOnly { path, workflow } => self
                            .read_only_view(
                                path,
                                read_only_message(workflow, self.locale),
                                shell,
                                theme,
                                cx,
                            )
                            .into_any_element(),
                    })
                    .when(layout.panel(Side::Right).mode == Mode::Docked, |body| {
                        body.child(TabPlace::Beside.wrap(self.panel_view(
                            Panel::Properties,
                            layout,
                            theme,
                            cx,
                        )))
                    })
                    .when(layout.side_strip_width(Side::Right) > 0, |body| {
                        body.child(TabPlace::Beside.wrap(self.collapsed_panel_strip(
                            Panel::Properties,
                            layout,
                            theme,
                            cx,
                        )))
                    })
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
                            layout,
                            theme,
                            cx,
                        ))
                    })
                    .children(
                        self.notice_view(shell, reserve, theme, cx)
                            .map(|notice| TabPlace::Below.wrap(notice)),
                    ),
            )
    }

    // R4 owns reopening at the panel edge, not the execution toolbar.
    // A compact drawer keeps its strip aperture as a passive spacer while
    // the panel header owns the one active control.
    fn collapsed_panel_strip(
        &self,
        panel: Panel,
        layout: &crate::workbench::Layout,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let side = panel.side();
        let width = layout.side_strip_width(side) as f32;
        let (selector, toggle, name, reopen, chevron) = if panel == Panel::Actions {
            (
                "r4-actions-strip",
                "toggle-actions",
                Msg::Source("Actions", "Hành động"),
                Msg::Source("Show Actions panel", "Hiện bảng hành động"),
                "›",
            )
        } else {
            (
                "r4-properties-strip",
                "toggle-properties",
                Msg::Properties,
                Msg::Source("Show Properties panel", "Hiện bảng thuộc tính"),
                "‹",
            )
        };
        let label = self.locale.label(reopen);
        let name = self.locale.label(name);
        let selected = panel == Panel::Properties
            && self
                .document
                .editable()
                .is_some_and(|d| d.selected.is_some());
        div()
            .id(selector)
            .debug_selector(move || selector.into())
            .flex_none()
            .w(px(width))
            .px(px(2.))
            .when(layout.panel(side).mode != Mode::Overlay, |d| {
                d.child(
                    button(theme, format!("{toggle}-strip"))
                        .debug_selector(move || toggle.into())
                        .track_focus(self.trigger(side))
                        .key_context("ActivateChoice")
                        .aria_label(label)
                        .aria_expanded(false)
                        .tooltip(commands::tip(theme, label))
                        .w_full()
                        .h_full()
                        .flex_col()
                        .justify_start()
                        .items_center()
                        .py_1()
                        .gap_1()
                        .overflow_hidden()
                        // The dot sits beside the chevron, not above the name:
                        // an open run pane leaves this strip barely 110 DIP.
                        .child(
                            div()
                                .relative()
                                .flex_none()
                                .w_full()
                                .text_center()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(chevron)
                                .when(selected, |d| {
                                    d.child(
                                        div()
                                            .id("r4-properties-selected-dot")
                                            .debug_selector(|| "r4-properties-selected-dot".into())
                                            .absolute()
                                            .top_1()
                                            .right_1()
                                            .size(px(6.))
                                            .rounded_full()
                                            .bg(rgb(theme.accent)),
                                    )
                                }),
                        )
                        .child(panel_strip_label::vertical_name(
                            side,
                            name,
                            theme,
                            cx.text_scale_factor(),
                        ))
                        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                            s.toggle_panel(panel, w, c)
                        }))
                        .on_click(cx.listener(move |s, _, w, c| s.toggle_panel(panel, w, c))),
                )
            })
    }

    fn panel_header(
        &self,
        title: impl IntoElement,
        panel: Panel,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let (side, selector, name, chevron) = if panel == Panel::Actions {
            (
                Side::Left,
                "toggle-actions",
                Msg::Source("Collapse Actions panel", "Thu gọn bảng hành động"),
                "‹",
            )
        } else {
            (
                Side::Right,
                "toggle-properties",
                Msg::Source("Collapse Properties panel", "Thu gọn bảng thuộc tính"),
                "›",
            )
        };
        let caption = self.locale.label(name);
        div()
            // Keys that edit a step, such as Delete, never act from this header.
            .key_context("PanelHeader")
            .flex()
            .items_center()
            .flex_none()
            .h(px(44.))
            .pl_3()
            .pr(px(6.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                button(theme, ("close-panel", panel as usize))
                    .debug_selector(move || selector.into())
                    .track_focus(self.trigger(side))
                    .key_context("ActivateChoice")
                    .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| {
                        this.toggle_panel(panel, w, c)
                    }))
                    .aria_label(caption)
                    .aria_expanded(true)
                    .tooltip(commands::tip(theme, caption))
                    .w(px(metrics::BUTTON))
                    .justify_center()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.muted))
                            .child(chevron),
                    )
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
            let tab = run_rows::strip_tab(theme, ("library-tab", usize::from(outline)), active);
            #[cfg(all(test, target_os = "linux", debug_assertions))]
            let tab = tab.debug_selector(move || {
                if outline {
                    "a83-test-outline-tab".into()
                } else {
                    "a83-test-actions-tab".into()
                }
            });
            tab.aria_label(label)
                .aria_toggled(toggled(active))
                .child(label)
                .key_context("ActivateChoice")
                .when(outline, |tab| tab.aria_keyshortcuts("Alt+O"))
                .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| {
                    this.choose_outline(outline, w, c);
                }))
                .on_click(cx.listener(move |this, _, w, c| this.choose_outline(outline, w, c)))
        };
        div()
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .h_full()
            // R4 keeps one header row: the views name the panel themselves.
            .child(self.panel_header(
                if draft.is_some() {
                    div()
                        .h_full()
                        .flex()
                        .ml(px(-8.))
                        .child(tab(locale.label(Msg::Actions), false))
                        .child(tab(locale.label(Msg::Outline), true))
                        .into_any_element()
                } else {
                    locale.label(Msg::ActionLibrary).into_any_element()
                },
                Panel::Actions,
                theme,
                cx,
            ))
            .when_some(draft.filter(|_| self.outline), |panel, draft| {
                panel.child(self.workflow_outline(draft, theme, cx))
            })
            .when(!self.outline || draft.is_none(), |panel| {
                panel.child(self.library(draft, theme, cx))
            })
    }

    fn edit_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_busy || self.picker.is_some() || self.property.is_some() {
            return;
        }
        if self.begin_current_file_info(window, cx) {
            return;
        }
        self.close_menu(window, cx);
        self.cancel_resize();
        cx.stop_active_drag(window);
        let Some(draft) = self.document.editable() else {
            return;
        };
        let (target, value, json_output) = if let Some((target, value)) = draft.message_target() {
            (target, value, None)
        } else if let Some(node) = draft.selected_node()
            && let Some((value, output)) =
                portable_json_draft::editable_text(node, draft.document().variables())
            && let Some(target) = draft.binding_target()
        {
            (target, value, Some(output.clone()))
        } else {
            return;
        };
        let input = if json_output.is_some() {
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
                TextInput::multiline(
                    self.theme(),
                    value,
                    self.locale.label(Msg::EnterMessage),
                    self.locale.label(Msg::MessageRequired),
                    cx,
                )
            })
        };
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
            window.focus(&self.properties_trigger, cx);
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
                    window.focus(&self.properties_trigger, cx);
                    cx.notify();
                    return;
                }
                // The field is Text. JSON syntax is advisory, never an
                // Apply gate or a substitute for the existing Editor check.
                draft.set_saved_parse_json_literal(&edit.target, value, self.locale)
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
            window.focus(&self.properties_trigger, cx);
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
            || self.picker.is_some()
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
                                .key_context("PickerCancel")
                                .px_2()
                                .child(self.locale.label(Msg::Cancel))
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(Dismiss), cx)
                                }),
                        )
                        .child(
                            crate::ui::dialog::primary(theme, button_base(theme, "apply-message"))
                                .debug_selector(|| "apply-message".into())
                                .track_focus(&edit.apply)
                                .key_context("MessageApply")
                                .px_2()
                                .child(self.locale.label(Msg::Apply))
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(ApplyMessage), cx)
                                }),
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
        let edit = button(theme, selector)
            .debug_selector(move || selector.into())
            .key_context("MessageValue")
            .track_focus(&self.message_focus)
            .px_2()
            .aria_label(label)
            .child(label)
            .on_click(|_, window, cx| window.dispatch_action(Box::new(EditMessage), cx));
        let value = Self::property_value(value, theme);
        if is_json {
            // Preserve the existing JSON presentation and its separate typed authoring route.
            div().child(edit).into_any_element()
        } else {
            // A long saved Log message must not hide the only way to edit it.
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(edit)
                // Clicking the message itself edits it too, like other fields.
                .child(
                    value
                        .id("edit-message-value")
                        .debug_selector(|| "edit-message-value".into())
                        .cursor_text()
                        .hover(|style| style.border_color(rgb(theme.accent)))
                        .on_click(cx.listener(|this, _, window, cx| this.edit_message(window, cx))),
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
            Some((locale.label(Msg::Execution), value))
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
        if self.variables_tab_open() {
            return div()
                // Canvas keys such as Delete never reach the hidden step.
                .key_context("VariablesTab")
                .flex()
                .flex_col()
                .size_full()
                .flex_none()
                .child(self.panel_header(
                    self.right_panel_tabs(theme, cx),
                    Panel::Properties,
                    theme,
                    cx,
                ))
                .child(self.variables_tab(draft, theme, cx));
        }
        if !draft.additional_steps.is_empty() {
            let content = self.shared_properties(draft, theme, cx);
            return div()
                .flex()
                .flex_col()
                .size_full()
                .flex_none()
                .child(self.panel_header(
                    self.right_panel_tabs(theme, cx),
                    Panel::Properties,
                    theme,
                    cx,
                ))
                .child(self.properties_body(draft, content, theme, cx));
        }
        let content = if let Some(Node::Action {
            action: action @ Action::Catalog(node),
            ..
        }) = draft.selected_node()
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
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(self.message_field(message, theme, draft, false, cx))
                        .children(self.log_source_button(draft, theme, cx))
                        .into_any_element(),
                ),
                Node::Action {
                    action: identity @ Action::Catalog(action),
                    ..
                } if identity.id() == LOG.id => {
                    let name = match action.bindings().inputs.get("message") {
                        Some(lensweft_editor::Input::Variable(id)) => draft
                            .document()
                            .variables()
                            .iter()
                            .find(|variable| &variable.id == id)
                            .map_or_else(
                                || id.as_str().to_owned(),
                                |variable| variable.name.clone(),
                            ),
                        _ => String::new(),
                    };
                    (
                        locale.label(Msg::Source(MESSAGE_LABEL, MESSAGE_VI)),
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(Self::property_value(&name, theme))
                            .children(self.log_source_button(draft, theme, cx))
                            .into_any_element(),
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
                    // The shared notice already says how the step executes.
                    let label = if known && label == locale.label(Msg::Execution) {
                        ""
                    } else {
                        label
                    };
                    let value = match self.saved_all_button(draft, theme, cx) {
                        Some(edit) => div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .min_w_0()
                            .child(value)
                            .child(edit)
                            .into_any_element(),
                        None => value,
                    };
                    (label, value)
                }
                Node::ForEach { .. } => ("", self.loop_properties(draft, node, theme, cx)),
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
                            .child(Icon::Right.glyph(theme.accent))
                            .on_action(cx.listener(move |this, _: &ActivateChoice, w, cx| {
                                activate(this, w, cx)
                            }))
                            .on_click(cx.listener(move |this, _, w, cx| toggle(this, w, cx)))
                            .into_any_element(),
                    )
                }
            };
            // Below the supported height the step's control matters more than its title.
            let low = self.last_height < 430;
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .p_3()
                .gap_2()
                .child(match registered {
                    Some(entry) => self.step_heading(draft, entry, theme, cx),
                    None => div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .flex_none()
                                        .size(px(if low { 16. } else { 28. }))
                                        .rounded(px(metrics::CONTROL_RADIUS))
                                        .bg(rgb(theme.selection))
                                        .child(node_icon(node).glyph(theme.accent)),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .text_size(px(if low {
                                            metrics::BODY
                                        } else {
                                            metrics::TITLE
                                        }))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(draft.localized_title(node, locale).to_owned()),
                                ),
                        )
                        .child(
                            library::RunSupport::of_node(draft.document(), node)
                                .line(theme, locale),
                        ),
                })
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
                .children(self.properties_support_disclosure(draft, theme, cx))
        } else {
            self.flow_summary(draft, theme, cx)
        };
        div()
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .h_full()
            .child(self.panel_header(
                self.right_panel_tabs(theme, cx),
                Panel::Properties,
                theme,
                cx,
            ))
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
        let rail_size = px(8.);
        // A reopened document or another selected step must not inherit a
        // live Hero drag, even if it paints at the same position.
        let rail_id = ElementId::Name(
            format!(
                "properties-hero-scrollbar-{:p}-{}-{}",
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
                        // Let Hero scroll without any focusable ancestor
                        // taking default mouse focus from the typed field.
                        .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                        .child(
                            herogpui_components::scrollbar::Scrollbar::new(rail_id, scroll)
                                .track(rail_size)
                                .inset(px(1.))
                                .thumb_color(rgb(theme.muted))
                                .auto_hide(false),
                        ),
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
        let (element, control) = self.canvas_control_on(element, key, None, cx);
        // Both typed drop handlers share the rendered hitbox, including pan,
        // zoom and clipping. Only the matching payload can consume a release.
        let lands =
            (!words && matches!(place, GapPlace::Row { .. })).then(steps_place::Lands::default);
        let element = self.reorder_gap(element, &target, lands.clone(), theme, cx);
        let description = target.description(self.locale);
        let click_target = target.clone();
        let palette_target = target.clone();
        let focus = control.focus.clone();
        let add = Msg::Source("Add a step", "Thêm bước");
        let slot = target.slot.clone();
        let element = self.library_gap(element, target, lands.clone(), theme, cx);
        element
            .aria_label(format!(
                "{}. {description}",
                self.locale.label(if last { add } else { Msg::AddAction })
            ))
            .on_action(cx.listener(move |this, _: &SearchCommands, window, cx| {
                this.open_palette(Some(palette_target.clone()), window, cx)
            }))
            .h(px(32.))
            .map(|element| match (place, lands) {
                (GapPlace::Line(ink, zoom), _) if !words => element
                    .justify_center()
                    .rounded_full()
                    .child(flowchart_paint::gap(
                        focus,
                        ink,
                        zoom,
                        (last, self.library_preview(aimed)),
                        theme,
                    )),
                (GapPlace::Line(_, zoom), _) => element
                    .justify_center()
                    .rounded_full()
                    .gap(px(4. * zoom))
                    .bg(rgb(if aimed { theme.selection } else { theme.node }))
                    .border_color(rgb(if aimed {
                        theme.accent
                    } else {
                        theme.control_outline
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
                ) => self.thin_gap(
                    element,
                    &slot,
                    (focus, aimed),
                    lands,
                    (level, below_branch),
                    (theme, cx),
                ),
                (GapPlace::Row { level, .. }, None) => {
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
                            place
                                .border_dashed()
                                .border_color(rgb(theme.control_outline))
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
            NodePresentation::Flow { scale, ordinal } => (None, scale, Some(ordinal)),
        };
        let (columns, quiet, digits) = match presentation {
            NodePresentation::Step {
                columns,
                quiet,
                digits,
                ..
            } => (columns, quiet, digits),
            NodePresentation::Flow { .. } => (steps_place::Columns::Step, false, 0),
        };
        let title = draft.localized_title(node, self.locale).to_owned();
        let wrap_step_title = row.is_some() && self.comfortable;
        let step_height = self.step_row_height();
        let words;
        let detail = match node {
            Node::Action { action, .. } if binding_entry(action).is_some() => self
                .locale
                .label(library::RunSupport::of_node(draft.document(), node).short()),
            Node::If { condition, .. } => self.locale.label(flowchart_card::always(*condition)),
            Node::IfV2 { condition, .. } => {
                words = flowchart_card::condition_words(draft, condition, self.locale);
                &words
            }
            Node::ForEach { items, .. } => {
                let caption = loop_form::caption(draft, items, node.loop_locals(), self.locale);
                words = match self.run_loop_progress(&id) {
                    Some(progress) => format!("{caption} · {progress}"),
                    None => caption,
                };
                &words
            }
            _ => node_detail(node),
        };
        let named = flowchart_node_output::named(draft, node, self.locale);
        let output = named.as_ref().map(flowchart_node_output::Named::caption);
        let detailed_flow = row.is_none() && flowchart_paint::show_detail(zoom);
        let selected = draft.step_selected(&id);
        let (element, control) =
            self.canvas_control(format!("node-{}", id.as_str()), Some(&id), theme, cx);
        let painted = DraftPin::for_draft(&self.document_session, draft);
        let view = draft.view;
        let element = self.reorder_source(element, node, &title, theme, cx);
        let context_id = id.clone();
        let mark = self
            .run_observation_mark(&id)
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
            });
        let mut accessible_label = if let Some((row, _)) = row {
            let step = self.locale.format(Pattern::StepPosition { row });
            format!("{step}. {title}. {detail}. {scope}")
        } else if let Some(ordinal) = flow_ordinal {
            let step = self.locale.format(Pattern::StepPosition { row: ordinal });
            format!("{step}. {title}. {detail}. {scope}")
        } else {
            format!("{title}. {detail}. {scope}")
        };
        if let Some(mark) = mark {
            accessible_label.push_str(". ");
            accessible_label.push_str(mark.label);
        }
        if let Some(output) = &output {
            accessible_label.push_str(". ");
            accessible_label.push_str(output);
        }
        let output_detail = output.clone().unwrap_or_else(|| detail.to_owned());
        // A wide row names the result in a column of its own.
        let named = named.filter(|_| columns > steps_place::Columns::Step);
        let row_detail = match &named {
            Some(named) => named.sources.clone().unwrap_or_default(),
            None => output_detail.clone(),
        };
        let results = named.and_then(|named| {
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
        let visual_title = div()
            .font_weight(FontWeight::SEMIBOLD)
            .when(quiet, |title| title.text_color(rgb(theme.muted)))
            .child(title);
        let visual_title = if row.is_some() {
            let selector = format!("steps-title-{}", id.as_str());
            visual_title
                .id(selector.clone())
                .debug_selector(move || selector)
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
                // Keep clear of the step number in the card's corner. Its text
                // stops shrinking at the legible size, so reserve that size.
                .mr(px(flow_ordinal.map_or(0., |ordinal| {
                    let digits = ordinal.to_string().len() as f32;
                    flowchart_paint::caption_size(11., zoom) * 0.7 * digits + 4.
                })))
                .truncate()
                .into_any_element()
        };
        element
            .aria_label(accessible_label)
            // A row of Steps has room for its texts, except for the values.
            .when(row.is_none() || output.is_some(), |element| {
                element.tooltip(move |_, cx| {
                    cx.new(|_| rail::RailTip::flow_node(tooltip_label.clone(), theme))
                        .into()
                })
            })
            .aria_description(self.locale.label(Msg::Source(
                "Ctrl+Up or Ctrl+Down moves to the previous or next step in this sequence.",
                "Ctrl+Mũi tên lên hoặc xuống chuyển đến bước trước hoặc tiếp theo trong cùng nhánh.",
            )))
            .aria_keyshortcuts(if view==View::Steps {"Control+ArrowUp Control+ArrowDown Control+Space Shift+ArrowUp Shift+ArrowDown"}else{"Control+ArrowUp Control+ArrowDown"})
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
            .px(px(10. * zoom))
            .when(row.is_some(), |step| step.pr(px(30.)).gap(px(8.)))
            .when(row.is_none(), |card| {
                card.when(mark.is_some(), |card| card.pr(px(30. * zoom.max(0.75))))
                    .gap(px(10. * zoom))
            })
            .text_size(px(if row.is_some() { metrics::BODY } else {
                flowchart_paint::title_size(metrics::BODY, zoom)
            }))
            .line_height(px(18. * zoom.max(0.85)))
            .min_w_0()
            .map(|element| {
                if row.is_none() {
                    return flowchart_card::base(element, zoom, theme);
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
            .child({
                let icon=node_icon(node);
                let size=px(16.*zoom.max(0.75));
                let selector=format!("designer-glyph-{}-{}",id.as_str(),icon.asset());
                let tone = theme.tone(node_family(node));
                let tint = tone.ink;
                let glyph = div().id(selector.clone()).debug_selector(move || selector)
                    .flex_none().size(size)
                    .child(icon.glyph(tint).size(size));
                {
                    // The tile gives each step a face that is found at a glance.
                    let (side, radius) = match row {
                        Some(_) => (26., metrics::CONTROL_RADIUS),
                        None => (34. * zoom.max(0.6), metrics::CARD_RADIUS * zoom),
                    };
                    div().flex_none().flex().items_center().justify_center()
                        .size(px(side))
                        .rounded(px(radius))
                        .when(quiet, |tile| tile.opacity(0.6))
                        .bg(rgb(tone.fill))
                        .child(glyph)
                        .into_any_element()
                }
            })
            .child(
                div()
                    .flex()
                    .when(row.is_none(), |label| label.flex_col())
                    .when(row.is_some(), |label| {
                        label.items_center().gap_3().h(px(step_height))
                    })
                    .min_w_0()
                    .flex_1()
                    .child(visual_title)
                    .when(row.is_some(), |label| {
                        let selector = format!("steps-detail-{}", id.as_str());
                        label.child(div().id(selector.clone()).debug_selector(move || selector)
                            .min_w_0().flex_1()
                            .text_size(px(metrics::CAPTION)).text_color(rgb(theme.muted))
                            .truncate().child(row_detail))
                    })
                    .when(detailed_flow, |label| {
                        let prefix = if output.is_some() { "flowchart-node-output" } else { "flowchart-detail" };
                        let selector = format!("{prefix}-{}", id.as_str());
                        label.child(div().id(selector.clone()).debug_selector(move || selector)
                            .text_size(px(flowchart_paint::caption_size(metrics::CAPTION, zoom)))
                            .line_height(px(16.*zoom.max(0.85))).text_color(rgb(theme.muted))
                            .truncate().child(output_detail))
                    }),
            )
            .children(results)
            .when_some(flow_ordinal.filter(|_| flowchart_paint::show_detail(zoom)), |card, ordinal| {
                let selector = format!("flowchart-number-{}-{ordinal}", id.as_str());
                // The number names the step in Steps, Properties and run reports.
                card.child(div().id(selector.clone()).debug_selector(move || selector)
                    .absolute().top(px(5. * zoom)).right(px(9. * zoom))
                    .text_size(px(flowchart_paint::caption_size(11., zoom)))
                    .line_height(px(14. * zoom.max(0.85)))
                    .text_color(rgb(theme.muted))
                    .child(ordinal.to_string()))
            })
            .map(|element| {
                if row.is_none() {
                    return flowchart_card::state(element, id.as_str(), selected, mark, zoom, theme);
                }
                element.children(mark.map(|mark| mark.view(id.as_str(), 1., theme)))
            })
            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                this.select_painted_card(event.modifiers(),
                    (&id, view, &painted, &control.focus),
                    window,
                    cx,
                );
            }))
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
        let opens_properties = Self::compact(window) && self.workbench.drawer != Some(Side::Left);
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
            if view == View::Steps && (modifiers.control || modifiers.shift) {
                window.focus(focus, cx);
            }
            if opens_properties && !modifiers.control && !modifiers.shift {
                self.workbench.drawer = Some(Side::Right);
                self.focus_properties_entry(window, cx);
            }
        }
        cx.notify();
    }

    fn flowchart(
        &self,
        draft: &Draft,
        graph: Graph,
        z: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let orientation = draft.editor().orientation();

        let flows = flowchart_node_output::Flows::new(
            draft,
            graph.items.iter().filter_map(|item| match item.kind {
                Kind::Node(node, _) => Some(node),
                _ => None,
            }),
        );
        let (bx, by, dx, dy) = match orientation {
            Orientation::Vertical => (0., -7., 4., 0.),
            Orientation::Horizontal => (-7., 0., 0., 4.),
        };
        // A loop's return line meets its card from the side.
        let side = (by, bx, dy, dx);
        let arrows = graph
            .arrows
            .into_iter()
            .map(|arrow| (arrow, (bx, by, dx, dy)))
            .chain(graph.returns.into_iter().map(|arrow| (arrow, side)))
            .filter(|_| flowchart_paint::show_arrowheads(z))
            .map(|(arrow, (bx, by, dx, dy))| {
                let (x, y) = (arrow.tip.0 * z, arrow.tip.1 * z);
                let corners = [
                    (x, y),
                    (x + bx + dx, y + by + dy),
                    (x + bx - dx, y + by - dy),
                ];
                (corners, flows.ink(arrow.source, theme))
            })
            .collect();
        let connectors = Self::flowchart_paths(
            graph
                .segments
                .into_iter()
                .map(|line| {
                    let ((x1, y1), (x2, y2)) = (line.from, line.to);
                    (
                        ((x1 * z, y1 * z), (x2 * z, y2 * z)),
                        flows.ink(line.source, theme),
                    )
                })
                .collect(),
            arrows,
        );
        let mut authored_ordinal = 0;
        let items = graph.items.into_iter().map(|item| {
            let (x, y) = item.origin;
            let (w, h) = item.size;
            let (mut x, mut y, mut w, mut h) = (x * z, y * z, w * z, h * z);
            match item.kind {
                Kind::Slot(ref target) => {
                    let last = target.ends_workflow() && self.in_memory.is_none();
                    let place = flowchart_paint::gap_place((x, y, w, h), z, last, orientation);
                    (x, y, w, h) = (place.x, place.y, place.width, place.height);
                }
                Kind::Join => {
                    let visible = flowchart_paint::join_port(x, y, w, h);
                    (x, y, w, h) = (visible.x, visible.y, visible.width, visible.height);
                }
                _ => {}
            }
            let is_end = matches!(item.kind, Kind::End);
            let content = match item.kind {
                Kind::Start | Kind::End => {
                    let start = matches!(item.kind, Kind::Start);
                    let label =
                        self.locale
                            .label(if start { Msg::FlowStart } else { Msg::FlowEnd });
                    Self::flowchart_terminal(start, label.into(), z, theme)
                }
                Kind::Node(node, scope) => {
                    authored_ordinal += 1;
                    self.node_button(
                        draft,
                        node,
                        self.locale.label(scope),
                        NodePresentation::Flow {
                            scale: z,
                            ordinal: authored_ordinal,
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
                        GapPlace::Line(flows.ink(item.source, theme), z),
                        theme,
                        cx,
                    )
                    .w_full()
                    .h_full()
                    .into_any_element(),
                // Too small for the text: Steps, Outline and the card still say it.
                Kind::Branch(label)
                    if label == crate::graph::LOOP_CAPTION && !flowchart_paint::show_detail(z) =>
                {
                    gpui::Empty.into_any_element()
                }
                Kind::Branch(label) if label == crate::graph::LOOP_CAPTION => {
                    flowchart_paint::loop_caption(orientation, self.locale.label(label), z)
                        .text_color(rgb(theme.muted))
                        .into_any_element()
                }
                Kind::Branch(label) => flowchart_paint::branch_caption(
                    orientation,
                    label == Msg::FlowThen,
                    self.locale.label(label),
                    z,
                )
                .text_color(rgb(theme.muted))
                .into_any_element(),
                Kind::Join => div()
                    .debug_selector(|| "flowchart-merge-port".into())
                    .size_full()
                    .rounded_full()
                    .bg(rgb(flows.ink(item.source, theme)))
                    .into_any_element(),
            };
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
                .child(content)
        });
        Self::flowchart_frame(
            graph.size,
            z,
            connectors,
            items.map(IntoElement::into_any_element),
        )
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

    fn flowchart_paths(
        segments: Vec<(flowchart_paint::Line, u32)>,
        arrows: Vec<(flowchart_paint::ArrowHead, u32)>,
    ) -> AnyElement {
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                // Use the actual GPUI paint clip after scrolling, rather than
                // a stale model viewport. Nodes and insertion controls keep their
                // stable focus/hit geometry even when their routes are offscreen.
                let mask = window.content_mask().bounds;
                #[cfg(test)]
                let mut counts = flowchart_paint::PaintCounts::default();
                for ((from, to), ink) in segments {
                    #[cfg(test)]
                    {
                        counts.total += 1;
                    }
                    let quad = flowchart_paint::connector_quad(from, to);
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
                    window.paint_quad(fill(wire, rgb(ink)));
                }
                for ([(x, y), (lx, ly), (rx, ry)], ink) in arrows {
                    #[cfg(test)]
                    {
                        counts.total += 1;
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
                        window.paint_path(path, rgb(ink));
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
        connectors: AnyElement,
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
                _ => None,
            }),
        );
        let steps = projected
            .iter()
            .filter(|row| matches!(row, Row::Node { .. }))
            .count();
        let digits = steps.to_string().len();
        // For each level around the present row: the last run passed it by.
        let mut passed = vec![false];
        projected
            .into_iter()
            .map(|row| {
                let key = row.key();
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
                    Row::Node {
                        node,
                        scope,
                        level,
                        ordinal,
                        rails,
                        ..
                    } => {
                        let quiet = passed[level.depth()];
                        let selected = draft.step_selected(node.id());
                        let rails = steps_place::rails(
                            level,
                            rails,
                            Beside::Step { node, selected },
                            (quiet, false),
                            &flows,
                            theme,
                        );
                        let content = div()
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
                            .child(self.selected_step_menu(draft, node, theme, cx));
                        (
                            rails.into_any_element(),
                            level.start(),
                            content.into_any_element(),
                        )
                    }
                };
                div()
                    .debug_selector(move || key)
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
        // The buttons stand in the lower right corner, whatever opens beside or
        // under the graph: a second press finds them where the first did.
        let strip = self.overview_bottom_height(shell);
        let under = if draft.view == View::Flowchart && strip == 0. {
            shell.canvas_bar()
        } else {
            0.
        };
        self.navigation.under.set(under);
        self.navigation.buttons.set(None);
        let mut zoom = None;
        let mut indexed_rows = None;
        self.steps_scroll_rows.borrow_mut().take();
        let view = match draft.view {
            View::Flowchart => {
                let graph = Graph::new(draft.root(), draft.editor().orientation());
                let z = self
                    .camera
                    .scale(graph.size, self.graph_viewport_with_overview(shell));
                self.navigation.extent.set(graph.size);
                zoom = Some(z);
                // The canvas goes on behind the floating buttons, and its end
                // scrolls clear of them.
                let height = px(graph.size.1 * z + under);
                Some(
                    self.flowchart(draft, graph, z, theme, cx)
                        .min_h(height)
                        .pb(px(under))
                        .into_any_element(),
                )
            }
            View::Steps => {
                let pane = shell.layout.canvas.w;
                let projected =
                    steps_projection::rows(draft.root(), steps_indent::Indent::root(pane));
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
                            .py_3()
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
        let scroll_height = if draft.view == View::Flowchart {
            self.graph_viewport_with_overview(shell).1
        } else {
            pane_height
        };
        let side_width = self.overview_side_width(shell);
        let scroll = div()
            .id("designer-scroll")
            .debug_selector(|| "designer-scroll".into())
            .flex_none()
            .w_full()
            .when(side_width > 0., |scroll| {
                scroll.w(px(self.graph_viewport_with_overview(shell).0))
            })
            .min_w_0()
            .min_h_0()
            .h(px(scroll_height + under))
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
            .when_some(view, |scroll, view| scroll.child(view))
            .when_some(indexed_rows, |scroll, (rows, receipt)| {
                scroll
                    .flex()
                    .flex_col()
                    .px(px(steps_indent::Indent::SIDE_INSET))
                    .child(div().flex_none().h(px(12.)))
                    .children(rows)
                    .child(
                        div().relative().flex_none().h(px(12.)).child(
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
                .relative()
                .flex_none()
                .w(px(width))
                .h(px(height + under))
                .overflow_hidden()
                .children(zoom.map(|zoom| {
                    flowchart_paint::grid(
                        self.scroll.clone(),
                        self.navigation.extent.get(),
                        under,
                        zoom,
                        theme,
                    )
                }))
                .child(scroll)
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
            .when(!shell.layout.focus, |sheet| {
                sheet.rounded(px(metrics::CARD_RADIUS))
            })
            .children(self.canvas_tools(draft, shell, theme, cx))
            .when(strip > 0., |designer| {
                // A real sibling below graph paint, not an occluding floating
                // map. Search retains the reserved geometry until return.
                let bar = shell.canvas_bar();
                designer.child(
                    self.overview_bottom_strip(bar, theme, cx)
                        .unwrap_or_else(|| {
                            div()
                                .id("overview-strip-reserved")
                                .flex_none()
                                .h(px(strip + bar))
                        }),
                )
            })
            .child(TabPlace::Steps.wrap(if side_width > 0. {
                div()
                    .flex()
                    .flex_none()
                    .w_full()
                    .h(px(scroll_height + under))
                    .child(scroll)
                    .child(self.overview_side_column(theme, cx).unwrap_or_else(|| {
                        div()
                            .id("overview-side-reserved")
                            .flex_none()
                            .w(px(side_width))
                            .h_full()
                    }))
                    .into_any_element()
            } else {
                scroll
            }))
            .when(draft.view == View::Flowchart, |designer| {
                designer.child(
                    div()
                        .id("designer-camera-strip")
                        .debug_selector(|| "designer-camera-strip".into())
                        .absolute()
                        .bottom(px(metrics::SPACE_8))
                        .right(px(metrics::SPACE_8))
                        .child(self.canvas_layout(zoom, shell, theme, cx)),
                )
            })
            .children(self.empty_workflow_hint(draft, shell, theme, cx))
    }

    fn search_results(&self, picker: &Picker, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let locale = picker.filter.locale;
        let results = picker.search_results(cx);
        let passive = picker_result_paging::scrollable_passive_results(&results);
        let mut body = div()
            .id("picker-results")
            .debug_selector(|| "picker-search-aperture".into())
            .track_scroll(&picker.results_scroll)
            .flex()
            .flex_col()
            .gap_2()
            // The available compact height, not the result count, decides
            // whether these rows need to scroll. Preserve the >4-row cap.
            .when(!results.is_empty(), |list| {
                list.min_h_0().overflow_y_scroll()
            })
            .when(results.len() > 4, |list| list.h(px(172.)))
            .when(passive, |list| {
                list.track_focus(&picker.passive_results)
                    .role(Role::List)
                    .aria_label(locale.label(Msg::Source("View-only results", "Kết quả chỉ xem")))
                    .aria_keyshortcuts("PageUp PageDown Home End")
                    .focus_visible(move |style| theme.focus_ring(style))
            });
        if results.is_empty() {
            if let Some(recovery) = self.picker_search_recovery(picker, theme, cx) {
                return body.child(recovery);
            }
            return body.child(
                div()
                    .text_color(rgb(theme.muted))
                    .child(locale.label(Msg::NoMatchingActions)),
            );
        }
        let paged = results.len() > 4
            && results
                .iter()
                .filter(|row| row.can_insert())
                .nth(1)
                .is_some();
        for entry in results {
            let title = locale.label(entry.title);
            let group = locale.label(entry.group.labels());
            if entry.can_insert() {
                let icon = library::library_icon(entry);
                let offer = picker_action_preview::ActionPreview::offer(self, picker, entry, cx);
                let mut row = div().flex().items_center().min_w_0().flex_none().h(px(46.));
                let mut choice = button(theme, (entry.id, entry.version * 2))
                    .debug_selector(move || library::row_selector("picker", entry))
                    .flex_1()
                    .min_w_0()
                    .key_context("ActivateChoice")
                    .track_focus(picker.result_focus(entry))
                    .px_2()
                    .h(px(46.))
                    .aria_label(format!("{title}, {group}"))
                    .when(paged, |choice| choice.aria_keyshortcuts("PageUp PageDown"))
                    .child(icon.glyph(theme.accent))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(div().truncate().child(title))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(metrics::CAPTION))
                                    .text_color(rgb(theme.muted))
                                    .child(group),
                            ),
                    )
                    .on_action(cx.listener(move |this, _: &ActivateChoice, w, cx| {
                        this.choose_entry(entry, w, cx)
                    }))
                    .on_click(cx.listener(move |this, _, w, cx| this.choose_entry(entry, w, cx)));
                if let Some(offer) = offer {
                    let inspect =
                        locale.label(Msg::Source("Inspect action fields", "Xem trường hành động"));
                    let key_offer = offer.clone();
                    choice = choice
                        .aria_keyshortcuts(if paged { "F1 PageUp PageDown" } else { "F1" })
                        .aria_description(inspect)
                        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, w, c| {
                            if !event.is_held
                                && event.keystroke.key == "f1"
                                && !event.keystroke.modifiers.modified()
                                && this.open_picker_action_preview(&key_offer, w, c)
                            {
                                w.prevent_default();
                                c.stop_propagation();
                            }
                        }));
                    row = row.child(choice).child(
                        button(theme, (entry.id, entry.version * 2 + 1))
                            .debug_selector(move || library::row_selector("picker-fields", entry))
                            .tab_stop(false)
                            .justify_center()
                            .w(px(metrics::BUTTON))
                            .aria_label(format!("{inspect}: {title}"))
                            .child(Icon::Info.glyph(theme.accent).size(px(14.)))
                            .on_click(cx.listener(move |this, _, w, c| {
                                this.open_picker_action_preview(&offer, w, c);
                            })),
                    );
                } else {
                    row = row.child(choice);
                }
                body = body.child(row);
            } else {
                let view_only = locale.label(Msg::ViewOnly);
                let reason = locale.label(Msg::Source(
                    "Catalog reference only. You cannot add or configure this action in Studio.",
                    "Chỉ để tham khảo. Không thể thêm hoặc cấu hình hành động này trong Studio.",
                ));
                body = body.child(
                    div()
                        .id(gpui::SharedString::from(format!(
                            "picker-passive-row-{}@{}",
                            entry.id, entry.version
                        )))
                        .flex_none()
                        .px_2()
                        .text_color(rgb(theme.muted))
                        // Passive rows remain non-interactive even in mixed
                        // results; expose the same reason by pointer and AX.
                        .role(if passive { Role::ListItem } else { Role::Label })
                        .aria_label(format!("{title} · {group} · {view_only}"))
                        .aria_description(reason)
                        .tooltip(commands::tip(theme, reason))
                        .child(title)
                        .child(
                            div()
                                .text_size(px(metrics::CAPTION))
                                .child(format!("{group} · {view_only}")),
                        ),
                );
            }
        }
        body
    }

    fn picker(
        &self,
        picker: &Picker,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let preview = picker.action_preview.as_ref();
        let searching = picker.searching() && preview.is_none();
        let locale = picker.filter.locale;
        let sort = picker.sort.as_ref();
        let sort_offer = searching
            .then(|| self.native_sort_offer_button(picker, theme, cx))
            .flatten();
        let predicate = picker.predicate.as_ref();
        let predicate_offers = if searching {
            self.native_predicate_offer_buttons(picker, theme, cx)
        } else {
            // Retire the old search rows while even an equivalent query
            // is hidden under a live preview or configuration.
            picker.predicate_offer_epoch.borrow_mut().fill(None);
            Vec::new()
        };
        let typed_if = self.typed_if_offer(picker, theme, cx);
        let grouping = picker.grouping.as_ref();
        let grouping_offers = if searching {
            self.native_grouping_offers(picker, theme, cx)
        } else {
            picker.grouping_offer_epoch.borrow_mut().fill(None);
            Vec::new()
        };
        let table_choice =
            (sort_offer.is_some() || !predicate_offers.is_empty() || !grouping_offers.is_empty())
                .then(|| self.table_choice_button(picker, theme, cx))
                .flatten();
        let show_regular_results = typed_if.is_none()
            && ((sort_offer.is_none()
                && predicate_offers.is_empty()
                && grouping_offers.is_empty())
                || !picker.search_results(cx).is_empty());
        let edit = match &picker.phase {
            _ if picker.saved_table.is_some() => Some(
                locale
                    .label(Msg::Source("Edit table step", "Sửa bước bảng"))
                    .to_owned(),
            ),
            Phase::Bindings(form) if form.editing() => Some(form.edit_title(locale)),
            Phase::Loop(form) if form.editing() => Some(
                locale
                    .label(Msg::Source("Edit loop", "Sửa vòng lặp"))
                    .to_owned(),
            ),
            _ => None,
        };
        let add = locale.label(Msg::AddAction);
        let title = edit.as_deref().unwrap_or(add).to_owned();
        let commit = if preview.is_some() {
            locale.label(Msg::Source("Configure", "Cấu hình"))
        } else if edit.is_some() {
            locale.label(Msg::Apply)
        } else {
            add
        };
        let batch_label = match &picker.phase {
            Phase::Bindings(form) => form.batch_label(locale, false),
            _ => None,
        };
        let commit = batch_label.as_deref().unwrap_or(commit).to_owned();
        let back_to_library = searching
            && picker.restore_panel == Some(Panel::Actions)
            && !self.outline
            && self.show_panel(Panel::Actions, window)
            && picker
                .restore_focus
                .as_ref()
                .is_some_and(|focus| focus.is_rendered(window));
        let cancel = if batch_label.is_some() {
            locale.label(Msg::CancelEscape)
        } else if back_to_library {
            locale.label(Msg::Source("Back to Library", "Về thư viện"))
        } else if preview.is_some() {
            locale.label(Msg::Back)
        } else {
            locale.label(Msg::Cancel)
        };
        let margin = px(metrics::SPACE_12 * 2.);
        let viewport = window_frame::dialog_size(window);
        let edit_all_width = match &picker.phase {
            Phase::Bindings(form) => form.edit_all_sheet_width(),
            _ => None,
        };
        let wide_sheet =
            edit_all_width.is_some() && viewport.width >= px(900.) && viewport.height >= px(540.);
        let sheet_width = if wide_sheet {
            edit_all_width.unwrap_or(px(364.))
        } else {
            px(364.)
        };
        let field_cap = if wide_sheet { px(420.) } else { px(264.) };
        let form = div()
            .id("insert-picker")
            .debug_selector(|| "insert-picker".into())
            .role(Role::Dialog)
            .aria_label(title.clone())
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
            .w((viewport.width - margin).clamp(px(0.), sheet_width))
            .max_h((viewport.height - margin).max(px(0.)))
            .bg(rgb(theme.workspace))
            .rounded(px(metrics::DIALOG_RADIUS))
            .border_1()
            .border_color(rgb(theme.border))
            .shadow_lg()
            .child(
                div()
                    .flex_none()
                    .px_3()
                    .pt_3()
                    .pb_2()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(15.))
                            .child(title),
                    )
                    .when(edit.is_none(), |header| {
                        header.child(
                            div()
                                .text_size(px(metrics::CAPTION))
                                .text_color(rgb(theme.muted))
                                .child(picker.target.description(locale)),
                        )
                    }),
            )
            .when(searching, |form| {
                form.child(
                    div()
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .debug_selector(|| "picker-search-body".into())
                        .gap_2()
                        .p_3()
                        .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
                            if s.scroll_passive_picker_results(event, w, c) {
                                return;
                            }
                            match event.keystroke.key.as_str() {
                                "pageup" | "pagedown" => s.page_picker_result(event, w, c),
                                "up" => s.return_to_picker_search(event, w, c),
                                _ => {}
                            }
                        }))
                        .child(div().flex_none().child(picker.field(theme)))
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .debug_selector(|| "picker-search-controls".into())
                                .gap_2()
                                .child(self.picker_family_controls(picker, theme, cx))
                                .child(
                                    button(theme, "picker-language")
                                        .track_focus(&picker.language)
                                        .px_2()
                                        .aria_label(locale.label(Msg::PickerSwitchLanguage))
                                        .child(locale.label(Msg::SwitchLanguage))
                                        .key_context("PickerLanguage")
                                        .on_click(|_, window, cx| {
                                            window.dispatch_action(Box::new(SwitchLanguage), cx)
                                        }),
                                ),
                        )
                        .children(typed_if)
                        .children(table_choice)
                        .children(sort_offer)
                        .children(predicate_offers)
                        .children(grouping_offers)
                        .when(show_regular_results, |search| {
                            search.child(self.search_results(picker, theme, cx))
                        }),
                )
            })
            .when_some(preview, |form, preview| {
                form.child(self.picker_action_schema(preview, theme, cx))
            })
            .when_some(sort, |form, sort| {
                form.child(self.native_sort_fields(sort, locale, theme, cx))
            })
            .when_some(predicate, |form, predicate| {
                form.child(self.native_predicate_fields(predicate, locale, theme, cx))
            })
            .when_some(picker.join.as_ref(), |form, join| {
                form.child(self.join_fields(picker, join, theme, cx))
            })
            .when_some(grouping, |form, grouping| {
                form.child(self.native_grouping_fields(grouping, theme, cx))
            })
            .map(|form| match &picker.phase {
                Phase::Bindings(bindings) => {
                    form.child(self.binding_fields(bindings, field_cap, locale, theme, cx))
                }
                Phase::Loop(fields) => form.child(self.loop_fields(picker, fields, theme, cx)),
                _ => form,
            })
            .when(matches!(picker.phase, Phase::Configure(..)), |form| {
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
                                    locale.label(Msg::Source(MESSAGE_LABEL, MESSAGE_VI)),
                                    locale.label(Msg::Required)
                                )),
                        )
                        .child(picker.field(theme)),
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
            .child(
                ui::dialog::footer()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(rgb(theme.border))
                    .when(preview.is_some(), |footer| {
                        footer.child(self.picker_preview_edit_search(picker, theme, cx))
                    })
                    .when_some(
                        self.configuration_back_button(picker, theme, cx),
                        |footer, back| footer.child(back),
                    )
                    .child(
                        crate::ui::dialog::secondary(theme, button(theme, "cancel-insert"))
                            .debug_selector(|| "cancel-insert".into())
                            .key_context("PickerCancel")
                            .track_focus(&picker.cancel)
                            .px_3()
                            .aria_label(cancel)
                            .child(cancel)
                            .on_click(cx.listener({
                                let painted = picker.cancel.clone();
                                move |this, _, window, cx| {
                                    if this.picker.as_ref().is_some_and(|current| {
                                        current.cancel == painted && painted.is_rendered(window)
                                    }) && !this.dismiss_picker_action_preview(window, cx)
                                    {
                                        this.cancel_picker(window, cx);
                                    }
                                }
                            })),
                    )
                    .when_some(sort, |footer, sort| {
                        footer.child(crate::ui::dialog::primary_with_hover(
                            theme,
                            self.native_sort_submit_button(picker, sort, theme, cx),
                        ))
                    })
                    .when_some(predicate, |footer, predicate| {
                        footer.child(crate::ui::dialog::primary_with_hover(
                            theme,
                            self.native_predicate_submit_button(picker, predicate, theme, cx),
                        ))
                    })
                    .when_some(picker.join.as_ref(), |footer, join| {
                        footer.child(crate::ui::dialog::primary_with_hover(
                            theme,
                            self.join_submit(picker, join, theme, cx),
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
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(Submit), cx)
                                }),
                            )
                        },
                    ),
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
                deferred(if edit_all_width.is_some() {
                    // Edit All is a bounded centered sheet, never a
                    // click-anchor popover that drifts over the canvas footer.
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .debug_selector(|| "r4-edit-all-sheet".into())
                                .child(form),
                        )
                        .into_any_element()
                } else {
                    div()
                        .absolute()
                        .inset_0()
                        .child(
                            anchored()
                                .position(picker.anchor)
                                .snap_to_window_with_margin(px(metrics::SPACE_12))
                                .child(form),
                        )
                        .into_any_element()
                })
                // While open, paint the stock deferred family menu after
                // its Picker parent at the same priority, not behind it.
                .with_priority(usize::from(!picker.family_menu_open)),
            )
    }
}

impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.retire_stale_screens(window, cx);
        self.settle_window_frame(window);
        self.settle_library(window, cx);
        let screen = self.screen(window, cx);
        self.framed(screen, window, cx)
    }
}

impl Studio {
    /// Which screen is open has to be settled before the room for it is.
    fn retire_stale_screens(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.track_notice(cx);
        self.reconcile_typed_condition(window, cx);
        if self
            .in_memory
            .as_ref()
            .is_some_and(|panel| !panel.current(self))
        {
            // Retiring this exact visit cancels only its run and drops all results.
            self.in_memory = None;
        }
        if self.in_memory.is_none() {
            self.reconcile_smart_layout_preview(window, cx);
        }
    }

    /// The one screen that is open.
    fn screen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.reconcile_in_memory_dock_focus(window, cx);
        if let Some(panel) = &self.in_memory {
            // The dock view has its own frame, without the notices.
            self.recheck_height.set(0.);
            return self.in_memory_view(panel, window, cx);
        }
        if let Some(preview) = &self.smart_layout_preview {
            return self
                .smart_layout_preview_view(preview, window, cx)
                .into_any_element();
        }
        self.reconcile_right_tabs(window);
        self.reconcile_inline(window, cx);
        self.reconcile_library_family_menu(window);
        self.reconcile_properties_scope(window, cx);
        self.reconcile_properties_support(window, cx);
        self.prune_log_recheck();
        self.prune_run_recheck();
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
        for control in self.canvas_controls.get_mut().values_mut() {
            control.drawn = false;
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
        let run_recheck = self.run_recheck_view(theme, cx);
        let notices = [&log_recheck, &run_recheck].into_iter().flatten().count();
        self.recheck_height
            .set(notices as f32 * draft_test::RECHECK_HEIGHT);
        let shell = if let Some(aperture) = self.contextual_lens_workbench_aperture(window) {
            self.measure_shell_in_aperture(window, scale, aperture)
        } else {
            self.measure_shell(window, scale)
        };
        // The bar stays as it is when the lens takes a part of the workbench.
        let lens_width = self.docked_lens_width(window);
        let bar_shell = lens_width.map(|_| self.measure_shell(window, scale));
        use palette::Command as Cmd;
        let root = div()
            .id("lensweft-studio")
            .on_action(cx.listener(|this, _: &CheckDraft, w, c| this.execute(Cmd::Test, w, c)))
            .on_action(cx.listener(|this, _: &RunInMemory, w, c| {
                if this.leave_inline(w, c) {
                    this.run_in_memory(None, w, c)
                }
            }))
            .on_action(
                cx.listener(|this, _: &ToggleFocus, window, cx| this.toggle_focus(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ToggleProperties, window, cx| {
                this.toggle_panel(Panel::Properties, window, cx)
            }))
            .capture_key_down(cx.listener(|this, event, window, cx| {
                if this.binding_lens.is_none() {
                    if this.step_selection_key(event, window, cx) {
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
            .capture_key_up(cx.listener(|this, event, window, cx| {
                if this.binding_lens.is_none() {
                    this.space_up(event, window, cx);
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
            .on_action(cx.listener(|this, _: &OpenWorkflowOutline, w, c| {
                this.choose_outline(true, w, c);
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
            .on_action(cx.listener(|this, _: &InsertAfter, window, cx| {
                this.execute(Cmd::Insert, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextGroup, _, cx| {
                if let Some(picker) = this.picker.as_mut().filter(|p| p.searching()) {
                    picker.filter.next_group();
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &SwitchLanguage, _, cx| {
                if let Some(picker) = this.picker.as_mut().filter(|p| p.searching()) {
                    this.locale = picker.filter.locale.next();
                    picker.filter.locale = this.locale;
                    cx.notify();
                }
            }))
            .on_action(
                cx.listener(|this, _: &ChooseResult, window, cx| this.choose_result(window, cx)),
            )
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
                if this.dismiss_library_family_menu(window, cx)
                    || this.dismiss_picker_family_menu(window, cx)
                    || this.dismiss_picker_action_preview(window, cx)
                {
                    return;
                }
                if let Some(picker) = &this.picker {
                    if !picker.is_composing(cx) {
                        this.cancel_picker(window, cx);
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
                        window.focus(&this.library_trigger, cx);
                        return;
                    }
                }
                if this.dismiss_focused_docked_outline(window, cx) {
                    return;
                }
                if let Some(draft) = this.document.editable_mut()
                    && !draft.additional_steps.is_empty()
                {
                    draft.additional_steps.clear();
                    cx.notify();
                    return;
                }
                this.dismiss_layout(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenFileMenu, w, c| this.open_menu(Menu::File, w, c)))
            .on_action(cx.listener(|this, _: &OpenLayout, w, c| this.open_menu(Menu::Layout, w, c)))
            .on_action(cx.listener(|this, _: &ChooseMenu, w, c| {
                if let Some(i) = this.menu_items.iter().position(|f| f.is_focused(w)) {
                    this.choose_menu(i, w, c)
                }
            }))
            .on_action(cx.listener(|this, _: &Fit, w, c| this.execute(Cmd::Fit, w, c)))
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
            .on_action(cx.listener(|this, _: &Steps, w, c| this.execute(Cmd::Steps, w, c)))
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
                            .child(self.editor_body(&shell, theme, cx))
                            .children(log_recheck.map(|bar| TabPlace::Below.wrap(bar)))
                            .children(run_recheck.map(|bar| TabPlace::Below.wrap(bar))),
                    ),
            )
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
            .when(self.menu == Some(Menu::Node), |root| {
                root.child(self.choice_menu(Menu::Node, &shell, theme, cx))
            })
            .when_some(self.settings.as_ref(), |root, settings| {
                root.child(self.below_bar(self.appearance(settings, theme, cx)))
            })
            .when_some(self.palette.as_ref(), |root, palette| {
                root.child(self.below_bar(self.command_palette(palette, theme, cx)))
            })
            .when_some(
                self.picker.as_ref().filter(|_| !self.editing_inline()),
                |root, picker| root.child(self.below_bar(self.picker(picker, theme, window, cx))),
            );
        self.canvas_controls
            .get_mut()
            .retain(|_, control| control.drawn);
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
        Node::If { .. } | Node::IfV2 { .. } | Node::ForEach { .. } => crate::style::Family::Logic,
        Node::Action { action, .. } => library::icons::family(action.id()),
    }
}
