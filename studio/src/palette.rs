// Workspace command search is distinct from the slot-bound action picker.
use super::choices::Threads;
use super::in_memory_run::Reach;
use super::{DraftPin, Studio};
use crate::catalog::Msg;
use crate::{
    catalog::fold_search,
    input::TextInput,
    model::{ActionTarget, Draft, Target, View},
    style::{Theme, metrics},
};
use gpui::{
    App, Context, ElementId, Entity, FocusHandle, Focusable, MouseButton, Role, Subscription,
    Window, div, prelude::*, px, rgb,
};
use lensweft_editor::{Branch, Orientation};
use std::rc::Rc;

#[path = "step_finder.rs"]
mod step_finder;

struct BranchReturnChoice {
    caller: Rc<super::camera::BranchCaller>,
}

struct CameraReturnChoice {
    restore: Rc<super::camera::FitReturn>,
}

pub(super) struct Palette {
    /// It looks for a step, not for a command.
    steps: bool,
    input: Entity<TextInput>,
    restore: FocusHandle,
    target: Option<Target>,
    action: Option<ActionTarget>,
    draft_pin: Option<DraftPin>,
    reveal: Option<Rc<super::camera::FitSelectionPaint>>,
    branch_return: Option<Rc<BranchReturnChoice>>,
    camera_return: Option<Rc<CameraReturnChoice>>,
    overview_return: Option<super::camera::OverviewSearchReturn>,
    pub(super) resources_return: Option<super::settings::ResourcesSearchReturn>,
    selected: usize,
    scroll: gpui::ScrollHandle,
    _watch: Subscription,
    _bounds: Subscription,
}

impl Palette {
    pub(super) fn reserves_bottom_overview(&self) -> bool {
        self.overview_return
            .as_ref()
            .is_some_and(|receipt| receipt.reserves_bottom_strip())
    }

    pub(super) fn composing(&self, cx: &App) -> bool {
        self.input.read(cx).is_composing()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Command {
    Home,
    New,
    Insert,
    Earlier,
    Later,
    Delete,
    Duplicate,
    EditStep,
    RenameStep,
    ShowData,
    EarlierRuns,
    FindStep,
    StepNumbers,
    ThreadsOfStep,
    AllThreads,
    NoThreads,
    CopySteps,
    CutSteps,
    PasteSteps,
    SelectAll,
    Undo,
    RedoIfEdit,
    Open,
    Save,
    SaveAs,
    Steps,
    Vertical,
    Horizontal,
    OneLine,
    FitSelection,
    FitBlock,
    ActualSize,
    ZoomLarger,
    ZoomSmaller,
    LayoutPreview,
    Focus,
    Actions,
    Inspector,
    Flowchart,
    Fit,
    RevealSelected,
    FocusSelected,
    FocusCameraNavigation,
    ReturnBranchCaller,
    ReturnCameraPose,
    EnterThen,
    EnterElse,
    MakeBlock,
    TakeApart,
    MakeSubflow,
    StopBefore,
    NoStopBefore,
    Fold,
    Unfold,
    FoldOthers,
    UnfoldAll,
    Appearance,
    ExecutionSettings,
    Manager,
    Templates,
    Welcome,
    Resources,
    About,
    Operations,
    LiveExecution,
    RunAll,
    RunUpTo,
    StepByStep,
    Test,
    Debugger,
    Data,
    Variables,
    /// For the step that Properties shows, from its own menu.
    AllFields,
    WhereUsed(usize),
    AboutStep,
    TestPortableText,
    TestPortableSplit,
}

use Command::*;

const COMMANDS: &[(Command, &str, Msg, &str)] = &[
    (
        Insert,
        "edit.insert_after",
        Msg::InsertAfter,
        "add action thêm hành động",
    ),
    (Earlier, "edit.move_up", Msg::MoveEarlier, "alt+up"),
    (Later, "edit.move_down", Msg::MoveLater, "alt+down"),
    (Delete, "edit.delete", Msg::Delete, "delete"),
    (
        Duplicate,
        "edit.duplicate",
        Msg::Source("Duplicate step", "Nhân bản bước"),
        "duplicate action nhân bản hành động",
    ),
    (
        EditStep,
        "edit.step",
        Msg::Source("Edit step", "Sửa bước"),
        "edit change form open sửa đổi mở biểu mẫu",
    ),
    (
        RenameStep,
        "edit.rename",
        Msg::Source("Rename", "Đổi tên"),
        "name label step tên nhãn bước",
    ),
    (
        ShowData,
        "edit.show-data",
        Msg::Source("Show data", "Xem dữ liệu"),
        "result table rows output kết quả bảng hàng",
    ),
    (
        EarlierRuns,
        "run.earlier",
        Msg::Source("Earlier runs", "Lượt chạy trước"),
        "history log results runs lịch sử nhật ký kết quả",
    ),
    (
        CopySteps,
        "edit.copy",
        Msg::Source("Copy", "Sao chép"),
        "copy step sao chép bước",
    ),
    (
        CutSteps,
        "edit.cut",
        super::paste_places::MOVE,
        "cut move step cắt chuyển bước",
    ),
    (
        PasteSteps,
        "edit.paste",
        Msg::Source("Paste", "Dán"),
        "paste step dán bước",
    ),
    (
        SelectAll,
        "edit.select-all",
        Msg::Source("Select all steps", "Chọn tất cả các bước"),
        "choose every step chọn hết bước",
    ),
    (
        FindStep,
        "edit.find_step",
        step_finder::TITLE,
        "find search go to number tìm bước số",
    ),
    (Undo, "edit.undo", Msg::Undo, "ctrl+z"),
    (
        RedoIfEdit,
        "edit.redo-if",
        Msg::Source("Redo", "Làm lại"),
        "ctrl+shift+z",
    ),
    (
        Home,
        "view.home",
        Msg::Source("Home", "Trang chủ"),
        "home start recent templates trang chủ bắt đầu gần đây mẫu",
    ),
    (
        New,
        "file.new",
        Msg::Source("New workflow", "Quy trình mới"),
        "new blank empty create mới trống tạo",
    ),
    (Open, "file.open", Msg::OpenWorkflow, "ctrl+o"),
    (Save, "file.save", Msg::SaveWorkflow, "ctrl+s"),
    (SaveAs, "file.save_as", Msg::SaveAs, "ctrl+shift+s"),
    (Actions, "view.actions", Msg::ToggleActions, "library"),
    (
        Inspector,
        "view.inspector",
        Msg::ToggleProperties,
        "inspector",
    ),
    (
        Appearance,
        "view.appearance",
        Msg::Appearance,
        "settings theme text size cài đặt chủ đề cỡ chữ",
    ),
    (
        About,
        "help.about",
        Msg::AboutTitle,
        "version build phiên bản bản dựng",
    ),
    (Flowchart, "view.flowchart", Msg::Flowchart, ""),
    (Fit, "view.fit", Msg::FitWorkflow, "f zoom thu phóng"),
    (
        FitSelection,
        "view.fit-selection",
        Msg::Source("Fit selection", "Vừa bước đã chọn"),
        "zoom selected step thu phóng bước đã chọn",
    ),
    (
        FitBlock,
        "view.fit-current-block",
        Msg::Source("Fit current block", "Vừa nhánh hiện tại"),
        "zoom branch loop thu phóng nhánh vòng lặp",
    ),
    (ZoomLarger, "view.zoom-in", Msg::ZoomIn, "zoom in phóng to"),
    (
        ZoomSmaller,
        "view.zoom-out",
        Msg::ZoomOut,
        "zoom out thu nhỏ",
    ),
    (
        ActualSize,
        "view.actual-size",
        Msg::Source("Zoom to 100%", "Thu phóng về 100%"),
        "reset actual size đặt lại cỡ thật",
    ),
    (
        LayoutPreview,
        "view.layout-preview",
        Msg::Source("Layout preview…", "Xem trước bố cục…"),
        "smart arrange compact sắp xếp gọn",
    ),
    (
        RevealSelected,
        "view.reveal-selected",
        Msg::Source("Reveal selected step", "Hiện bước đã chọn"),
        "locate selected step current zoom tìm bước đã chọn giữ thu phóng",
    ),
    (
        FocusSelected,
        "view.focus-selected",
        Msg::Source("Focus selected step", "Đặt tiêu điểm vào bước đã chọn"),
        "focus keyboard selected card tiêu điểm bàn phím bước đã chọn",
    ),
    (
        FocusCameraNavigation,
        "view.focus-camera-navigation",
        Msg::Source(
            "Focus camera navigation",
            "Đặt tiêu điểm vào điều hướng sơ đồ",
        ),
        "pan zoom camera keyboard cuộn thu phóng tiêu điểm sơ đồ",
    ),
    (
        ReturnBranchCaller,
        "view.return-branch-step",
        Msg::Source(
            "Return to previous branch step",
            "Về bước trước trong nhánh",
        ),
        "return exact child previous step alt+right quay về bước trước trong nhánh",
    ),
    (
        EnterThen,
        "view.enter-then",
        Msg::Source("Go to first Yes step", "Đến bước đầu nhánh Có"),
        "branch first then navigate bước đầu nhánh nếu đúng",
    ),
    (
        EnterElse,
        "view.enter-else",
        Msg::Source("Go to first No step", "Đến bước đầu nhánh Không"),
        "branch first else navigate bước đầu nhánh nếu sai",
    ),
    (
        ReturnCameraPose,
        "view.return-from-local-fit",
        Msg::Source("Return to previous view", "Về góc nhìn trước"),
        "return camera before local fit original pan zoom về vị trí thu phóng trước",
    ),
    (Steps, "view.steps", Msg::Steps, "alt+3"),
    (
        MakeBlock,
        "edit.make-block",
        Msg::Source("Put together in a block", "Gom thành khối"),
        "group block collapse name nhóm gộp khối gọn",
    ),
    (
        TakeApart,
        "edit.take-apart",
        Msg::Source("Take the block apart", "Tháo khối"),
        "ungroup dissolve block bỏ nhóm tách khối",
    ),
    (
        MakeSubflow,
        "edit.make-subflow",
        Msg::Source("Make a subflow", "Gom thành quy trình con"),
        "extract group workflow reuse steps tách quy trình con gom bước dùng lại",
    ),
    (
        StopBefore,
        "run.stop-before",
        super::stop_marks::STOP,
        "breakpoint mark pause debug điểm dừng đánh dấu gỡ lỗi f9",
    ),
    (
        NoStopBefore,
        "run.no-stop-before",
        super::stop_marks::NO_STOP,
        "breakpoint mark remove clear debug bỏ điểm dừng gỡ lỗi f9",
    ),
    (
        Fold,
        "view.fold",
        Msg::Source("Fold the steps inside", "Gập các bước bên trong"),
        "collapse if loop outline thu gọn nhánh vòng lặp",
    ),
    (
        Unfold,
        "view.unfold",
        Msg::Source("Unfold the steps inside", "Mở các bước bên trong"),
        "expand if loop outline mở rộng nhánh vòng lặp",
    ),
    (
        FoldOthers,
        "view.fold-others",
        Msg::Source("Fold everything else", "Gập mọi phần khác"),
        "collapse focus path outline thu gọn nhánh khác",
    ),
    (
        UnfoldAll,
        "view.unfold-all",
        Msg::Source("Unfold everything", "Mở tất cả"),
        "expand all outline mở rộng tất cả",
    ),
    (
        Debugger,
        "view.debugger",
        Msg::DebuggerReview,
        "debugger breakpoint gỡ lỗi điểm dừng",
    ),
    (
        Data,
        "view.data",
        super::data_page::TITLE,
        "table column data item value rows bảng cột mục dữ liệu giá trị hàng",
    ),
    (
        Variables,
        "view.variables",
        Msg::Variables,
        "local add data item output thêm mục dữ liệu đầu ra",
    ),
    (
        LiveExecution,
        "view.live_execution",
        super::live_presentation::TITLE,
        "observe runtime operation status theo dõi thực thi",
    ),
    (
        RunAll,
        "run.all",
        Msg::Source("Run", "Chạy"),
        "start execute play bắt đầu thực thi chạy ctrl+f5",
    ),
    (
        RunUpTo,
        "run.up_to",
        Msg::Source("Run up to the chosen step", "Chạy đến bước đã chọn"),
        "until here part stop after chạy đến đây một phần ctrl+f10",
    ),
    (
        StepByStep,
        "run.step_by_step",
        Msg::Source("Step by step", "Từng bước một"),
        "debug debugger pause next gỡ lỗi dừng bước kế f10",
    ),
    (
        Test,
        "draft.test",
        super::check::TITLE,
        "validate problems errors test kiểm tra lỗi f5",
    ),
    (
        ExecutionSettings,
        "settings.execution",
        Msg::RunPresentationMenu,
        "execution settings run presentation preferences cài đặt thực thi chế độ chạy",
    ),
    (
        Operations,
        "workspace.operations",
        Msg::OpsTitle,
        "operations workers schedules availability vận hành lịch chạy máy thực thi",
    ),
    // Keep the established layout commands at the end of generic search.
    (
        Manager,
        "workspace.manager",
        Msg::Manager,
        "manager recent switch quản lý gần đây",
    ),
    (
        Templates,
        "workspace.templates",
        Msg::NavTemplates,
        "templates new blank workflow mẫu mới trống",
    ),
    (
        Welcome,
        "help.welcome",
        Msg::Welcome,
        "welcome start chào mừng",
    ),
    (
        Resources,
        "help.resources",
        Msg::Resources,
        "help resources trợ giúp tài nguyên",
    ),
    (
        StepNumbers,
        "view.step_numbers",
        Msg::Source("Step numbers", "Số thứ tự bước"),
        "show hide number order hiện ẩn số",
    ),
    (
        ThreadsOfStep,
        "view.threads_of_step",
        Msg::Source("Threads of the chosen step", "Sợi nối của bước đang chọn"),
        "threads data tables lines show sợi nối dữ liệu bảng hiện",
    ),
    (
        AllThreads,
        "view.all_threads",
        Msg::Source("Threads of every step", "Sợi nối của mọi bước"),
        "threads data tables lines show all sợi nối dữ liệu bảng hiện tất cả",
    ),
    (
        NoThreads,
        "view.no_threads",
        Msg::Source("No threads", "Không hiện sợi nối"),
        "threads data tables lines hide off sợi nối dữ liệu bảng ẩn tắt",
    ),
    (
        Vertical,
        "view.vertical",
        Msg::Vertical,
        "down direction vertical layout flowchart hướng dọc sơ đồ alt+1",
    ),
    (
        Horizontal,
        "view.horizontal",
        Msg::Horizontal,
        "horizontal across layout flowchart ngang sơ đồ alt+2",
    ),
    (
        OneLine,
        "view.one_line",
        Msg::Source("One line", "Một hàng"),
        "across direction horizontal long layout flowchart hướng ngang dài sơ đồ",
    ),
    (Focus, "view.focus", Msg::FocusMode, "focus"),
    (
        TestPortableText,
        "draft.test_portable_text",
        Msg::PortableTextTest,
        "pure text trim replace sanitize test portable thử văn bản",
    ),
    (
        TestPortableSplit,
        "draft.test_portable_split",
        Msg::PortableSplitTest,
        "pure text split test portable thử tách văn bản",
    ),
];

/// Preserve broad bilingual/alias matches, but prefer an exact label, ID or
/// shortcut when the user presses Enter. Ties retain the registry order.
fn search_rank(query: &str, id: &str, labels: Msg, aliases: &str, shortcut: &str) -> Option<u8> {
    if query.is_empty() {
        return Some(0);
    }
    let labels = crate::catalog::Locale::ALL.map(|l| fold_search(l.label(labels)));
    let shortcut = fold_search(shortcut);
    if query == id || query == shortcut || labels.iter().any(|label| label == query) {
        return Some(0);
    }
    if labels.iter().any(|label| label.starts_with(query)) {
        return Some(1);
    }
    let searchable = format!(
        "{id} {} {} {shortcut}",
        labels.join(" "),
        fold_search(aliases)
    );
    let words: Vec<_> = searchable
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    if query
        .split_whitespace()
        .all(|term| words.iter().any(|word| word.starts_with(term)))
    {
        return Some(2);
    }
    query
        .split_whitespace()
        .all(|term| searchable.contains(term))
        .then_some(3)
}

impl Command {
    fn authored_branch(self) -> Option<Branch> {
        match self {
            EnterThen => Some(Branch::Then),
            EnterElse => Some(Branch::Else),
            _ => None,
        }
    }

    pub(super) fn available_for(self, target: Option<&ActionTarget>) -> bool {
        match self {
            Earlier => target.is_some_and(|t| t.earlier.is_some()),
            Later => target.is_some_and(|t| t.later.is_some()),
            Delete | Duplicate => target.is_some(),
            _ => true,
        }
    }

    pub(super) fn id(self) -> &'static str {
        match self {
            AllFields => return "step.all-fields",
            WhereUsed(_) => return "step.where-used",
            AboutStep => return "step.about",
            _ => (),
        }
        COMMANDS
            .iter()
            .find(|row| row.0 == self)
            .expect("registered toolbar command")
            .1
    }
    pub(super) fn label(self, locale: crate::catalog::Locale) -> &'static str {
        locale.label(match self {
            Appearance => Msg::AppearanceMenu,
            Inspector => Msg::Properties,
            Actions => Msg::Actions,
            Focus => Msg::Focus,
            Insert => Msg::Insert,
            AllFields => Msg::FormEditAllMenu,
            WhereUsed(_) => super::binding_lens::WHERE_USED,
            AboutStep => super::file_form::ABOUT_ACTION,
            _ => {
                COMMANDS
                    .iter()
                    .find(|row| row.0 == self)
                    .expect("registered command")
                    .2
            }
        })
    }
    pub(super) fn shortcut(self) -> &'static str {
        match self {
            Test => "F5",
            RunAll => "Ctrl+F5",
            RunUpTo => "Ctrl+F10",
            StepByStep => "F10",
            Focus => "Ctrl+Alt+F",
            Actions => "Ctrl+B",
            Inspector => "Ctrl+Alt+B",
            Insert => "A",
            Earlier => "Alt+Up",
            Later => "Alt+Down",
            Delete => "Delete",
            Duplicate => "Ctrl+D",
            EditStep => "Enter",
            RenameStep => "F2",
            FindStep => "Ctrl+F",
            CopySteps => "Ctrl+C",
            CutSteps => "Ctrl+X",
            PasteSteps => "Ctrl+V",
            SelectAll => "Ctrl+A",
            Undo => "Ctrl+Z",
            RedoIfEdit => "Ctrl+Shift+Z",
            New => "Ctrl+N",
            Open => "Ctrl+O",
            Save => "Ctrl+S",
            SaveAs => "Ctrl+Shift+S",
            Steps => "Alt+3",
            Vertical => "Alt+1",
            Horizontal => "Alt+2",
            OneLine => "Alt+4",
            Fold | Unfold => "Ctrl+.",
            StopBefore | NoStopBefore => "F9",
            MakeBlock => "Ctrl+G",
            TakeApart => "Ctrl+Shift+G",
            Fit => "F",
            ActualSize => "Ctrl+0",
            ZoomLarger => "Ctrl+=",
            ZoomSmaller => "Ctrl+-",
            ReturnBranchCaller => "Alt+Right",
            _ => "",
        }
    }
}

impl Command {
    /// Which threads this one shows.
    pub(super) fn threads(self) -> Option<Threads> {
        Some(match self {
            ThreadsOfStep => Threads::Chosen,
            AllThreads => Threads::All,
            NoThreads => Threads::None,
            _ => return None,
        })
    }
}

impl Studio {
    pub(super) fn show_threads(&mut self, threads: Threads, cx: &mut Context<Self>) {
        self.choose(|choices| choices.threads = threads);
        cx.notify();
    }

    pub(super) fn open_palette(
        &mut self,
        slot: Option<Target>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_search(slot, false, window, cx);
    }

    fn open_search(
        &mut self,
        slot: Option<Target>,
        steps: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The key of the other list goes there with a new question.
        if let Some(palette) = &self.palette
            && palette.steps != steps
            && !palette.composing(cx)
        {
            self.close_palette(window, cx);
        }
        if self.library_search.is_composing(cx)
            || self.file_busy
            || !self.leave_inline(window, cx)
            || self.form_waits(cx)
            || self.palette.is_some()
        {
            return;
        }
        if let Some(edit) = &self.property {
            let focus = edit.input.focus_handle(cx);
            self.set_notice(Msg::SearchFinishEdit, false);
            window.focus(&focus, cx);
            cx.notify();
            return;
        }
        // Commands act on the workflow, so the search stands in front of it.
        if self.home.is_some() {
            if self.nothing_open {
                self.start_example(super::onboarding::Example::Blank, window, cx);
            }
            self.leave_home(window, cx);
        }
        self.close_menu(window, cx);
        self.cancel_resize();
        cx.stop_active_drag(window);
        let restore = window.focused(cx).unwrap_or_else(|| self.focus.clone());
        let action = self.document.editable().and_then(|d| d.action_target());
        let target = slot.or_else(|| {
            self.document
                .editable()
                .map(|draft| draft.target_after_selection())
        });
        let (hint, title) = if steps {
            (step_finder::PLACEHOLDER, step_finder::TITLE)
        } else {
            (Msg::SearchCommands, Msg::SearchCommands)
        };
        let (hint, title) = (self.locale.label(hint), self.locale.label(title));
        let input = cx.new(|cx| TextInput::new(self.theme(), hint, title, cx));
        let watch = cx.observe(&input, |this, _, cx| {
            if let Some(palette) = &mut this.palette {
                palette.selected = 0;
                palette.scroll.scroll_to_item(0);
                cx.notify();
            }
        });
        // Re-expose the keyboard choice when the list gets shorter. Keep
        // pointer scrolling independent between resizes, and stop on close.
        let bounds = cx.observe_window_bounds(window, |this, _, cx| {
            if let Some(palette) = &this.palette {
                palette.scroll.scroll_to_item(palette.selected);
                cx.notify();
            }
        });
        let reveal = self.fit_selection_paint(cx).map(Rc::new);
        let branch_return = self
            .paint_branch_caller(window, cx)
            .map(|caller| Rc::new(BranchReturnChoice { caller }));
        let camera_return = self
            .paint_camera_palette_return(window, cx)
            .map(|restore| Rc::new(CameraReturnChoice { restore }));
        let overview_return = self.suspend_overview_for_search(window, cx);
        window.focus(&input.focus_handle(cx), cx);
        self.palette = Some(Palette {
            steps,
            input,
            restore,
            target,
            action,
            draft_pin: DraftPin::current(self),
            reveal,
            branch_return,
            camera_return,
            overview_return,
            resources_return: None,
            selected: 0,
            scroll: gpui::ScrollHandle::new(),
            _watch: watch,
            _bounds: bounds,
        });
        cx.notify();
    }

    pub(super) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_palette_with_intent(false, window, cx);
    }

    pub(super) fn cancel_contextual_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(palette) = self.palette.as_ref().filter(|palette| {
            palette.overview_return.is_some() || palette.resources_return.is_some()
        }) else {
            return false;
        };
        if !palette.composing(cx) {
            self.close_palette_with_intent(true, window, cx);
        }
        true
    }

    fn close_palette_with_intent(
        &mut self,
        canceled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut palette) = self.palette.take() else {
            return;
        };
        if canceled
            && let Some(receipt) = palette.resources_return.take()
            && self.resume_resources_after_search(receipt, window, cx)
        {
            cx.notify();
            return;
        }
        let overview = palette.overview_return.take();
        if canceled
            && let Some(overview) = overview
            && self.resume_overview_after_search(overview, window, cx)
        {
            cx.notify();
            return;
        }
        window.focus(
            if palette.restore.is_rendered(window) {
                &palette.restore
            } else {
                &self.focus
            },
            cx,
        );
        cx.notify();
    }

    fn matching_commands(
        &self,
        palette: &Palette,
        cx: &App,
    ) -> Vec<(Command, &'static str, &'static str)> {
        let query = fold_search(palette.input.read(cx).value());
        let query = query.split_whitespace().collect::<Vec<_>>().join(" ");
        let draft = self.document.editable();
        let mut results: Vec<_> = COMMANDS
            .iter()
            .filter(|(command, _, _, _)| match command {
                Home | Open | Focus | Actions | Inspector | Appearance | About | Manager
                | Templates | Welcome | Resources | ExecutionSettings | LiveExecution
                | Operations => true,
                Fit | ActualSize | ZoomLarger | ZoomSmaller => {
                    draft.is_some_and(|d| d.view == View::Flowchart)
                }
                LayoutPreview => {
                    draft.is_some_and(|d| d.view == View::Flowchart)
                        && self.layout_preview_reason().is_none()
                }
                ThreadsOfStep | AllThreads | NoThreads => {
                    draft.is_some() && self.threads_reason().is_none()
                }
                FitBlock => palette
                    .reveal
                    .as_ref()
                    .is_some_and(|paint| self.fits_a_block(paint)),
                RevealSelected | FocusSelected | FocusCameraNavigation | FitSelection => {
                    palette.reveal.is_some() && draft.is_some_and(|d| d.view == View::Flowchart)
                }
                ReturnBranchCaller => palette.branch_return.as_ref().is_some_and(|paint| {
                    self.current_branch_caller()
                        .is_some_and(|current| Rc::ptr_eq(&current, &paint.caller))
                }),
                ReturnCameraPose => {
                    palette.camera_return.is_some()
                        && draft.is_some_and(|d| d.view == View::Flowchart)
                }
                EnterThen | EnterElse => command.authored_branch().is_some_and(|branch| {
                    palette
                        .reveal
                        .as_ref()
                        .is_some_and(|paint| self.branch_entry_target(paint, branch).is_some())
                }),
                TestPortableText => {
                    draft.is_some_and(|d| super::portable_draft::eligible(d.document()))
                }
                TestPortableSplit => {
                    draft.is_some_and(|d| super::portable_split_draft::eligible(d.document()))
                }
                Earlier | Later | Delete | Duplicate => {
                    command.available_for(palette.action.as_ref())
                }
                CopySteps | CutSteps | PasteSteps => self.group_reason(*command).is_none(),
                EditStep => self.can_edit_step(),
                RenameStep => self.can_rename(),
                MakeBlock | TakeApart => self.block_reason(*command).is_none(),
                MakeSubflow => self.subflow_reason().is_none(),
                StopBefore | NoStopBefore => self.can_mark(*command == StopBefore),
                // Step by step took its place. Its code goes away on its own.
                Debugger => cfg!(test),
                ShowData => self.step_with_data().is_some(),
                EarlierRuns => draft.is_some() && self.has_run_list(),
                RunUpTo => self.run_target().is_some(),
                SelectAll => draft.is_some_and(|d| !d.root().nodes.is_empty()),
                Fold | Unfold | FoldOthers | UnfoldAll => {
                    draft.is_some_and(|d| d.fold_commands().any(|useful| useful == *command))
                }
                Undo => draft.is_some_and(|d| d.editor().can_undo()),
                RedoIfEdit => draft.is_some_and(Draft::can_redo_if_edit),
                _ => draft.is_some(),
            })
            .filter_map(|&(command, id, labels, aliases)| {
                let rank = search_rank(&query, id, labels, aliases, command.shortcut())?;
                Some((rank, (command, id, self.locale.label(labels))))
            })
            .collect();
        results.sort_by_key(|(rank, _)| *rank);
        results.into_iter().map(|(_, row)| row).collect()
    }

    pub(super) fn move_command(&mut self, back: bool, cx: &mut Context<Self>) {
        let Some(palette) = &self.palette else { return };
        let count = if palette.steps {
            self.matching_steps(palette, cx).len()
        } else {
            self.matching_commands(palette, cx).len()
        };
        if count == 0 || palette.composing(cx) {
            return;
        }
        let index = (palette.selected + if back { count - 1 } else { 1 }) % count;
        palette.scroll.scroll_to_item(index);
        self.palette.as_mut().unwrap().selected = index;
        cx.notify();
    }

    pub(super) fn run_command(
        &mut self,
        clicked: Option<Command>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(palette) = &self.palette else { return };
        if palette.composing(cx) || self.property.is_some() || self.file_busy {
            return;
        }
        if palette.steps {
            self.go_to_match(None, window, cx);
            return;
        }
        let results = self.matching_commands(palette, cx);
        let Some(&(command, _, _)) = clicked.map_or_else(
            || results.get(palette.selected),
            |command| results.iter().find(|row| row.0 == command),
        ) else {
            return;
        };
        if command == Duplicate
            && !palette
                .draft_pin
                .as_ref()
                .is_some_and(|pin| pin.matches(self))
        {
            self.close_palette(window, cx);
            self.set_notice(Msg::SearchStale, true);
            return;
        }
        if matches!(command, Earlier | Later | Delete | Duplicate | Undo)
            && (palette.action != self.document.editable().and_then(|d| d.action_target())
                || !self
                    .document
                    .editable()
                    .zip(palette.target.as_ref())
                    .is_some_and(|(d, t)| {
                        *d.document().id() == t.slot.workflow
                            && d.document().revision() == t.slot.revision
                    }))
        {
            self.close_palette(window, cx);
            return;
        }
        let target = palette.target.clone();
        let restore = palette.restore.clone();
        let reveal = palette.reveal.clone();
        let branch_return = palette.branch_return.clone();
        let camera_return = palette.camera_return.clone();
        self.close_palette(window, cx);
        match command {
            ReturnCameraPose => {
                if let Some(paint) = camera_return {
                    self.run_camera_palette_return(&paint.restore, window, cx);
                }
            }
            ReturnBranchCaller => {
                if let Some(paint) = branch_return {
                    self.return_to_branch_caller(&paint.caller, window, cx);
                }
            }
            RevealSelected | FocusSelected | FocusCameraNavigation | FitSelection | FitBlock => {
                if let Some(paint) = reveal {
                    match command {
                        FitSelection => self.fit_selection(&paint, window, cx),
                        FitBlock => self.fit_block(&paint, window, cx),
                        FocusSelected => self.focus_camera_selection(&paint, window, cx),
                        FocusCameraNavigation => self.focus_camera_navigation(&paint, window, cx),
                        _ => self.reveal_camera_selection(&paint, window, cx),
                    }
                }
            }
            EnterThen | EnterElse => {
                if let (Some(paint), Some(branch)) = (reveal, command.authored_branch()) {
                    self.enter_painted_branch(&paint, branch, window, cx);
                }
            }
            Appearance => self.open_settings_for(restore, window, cx),
            ExecutionSettings => self.open_execution_settings(restore, window, cx),
            LiveExecution => self.open_live_presentation(Some(restore), window, cx),
            Insert => {
                let Some((draft, target)) = self.document.editable().zip(target) else {
                    return;
                };
                if target.slot.workflow != *draft.document().id()
                    || target.slot.revision != draft.document().revision()
                {
                    self.set_notice(Msg::SearchStale, true);
                    return;
                }
                self.insert_at(target, Some(restore), window, cx)
            }
            TestPortableText | TestPortableSplit => {
                if !self
                    .document
                    .editable()
                    .zip(target.as_ref())
                    .is_some_and(|(draft, target)| {
                        target.slot.workflow == *draft.document().id()
                            && target.slot.revision == draft.document().revision()
                    })
                {
                    self.set_notice(Msg::SearchStale, true);
                    cx.notify();
                    return;
                }
                self.execute(command, window, cx);
            }
            _ => self.execute(command, window, cx),
        }
    }

    pub(super) fn execute(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(command, Undo | RedoIfEdit)
            && self.add_port_history(command == RedoIfEdit, window, cx)
        {
            return;
        }
        if self.finish_step_name(command != Undo, window, cx) && command == Undo {
            return;
        }
        // A value of the workflow that cannot be is still there to repair.
        let held = match command {
            Undo => self.undo_in_saved_value(window, cx),
            // Show a hidden draft before validation can send focus to it.
            Data if self.data_needs_reveal(window) => false,
            _ => self.saved_value_holds(window, cx),
        };
        if held {
            return;
        }
        // Undo in an open field must not reach past it into the document.
        if self.editing_inline() && (command == Undo || !self.leave_inline(window, cx)) {
            return;
        }
        if command == Undo && self.step_form_changed(cx) || !self.leave_inline(window, cx) {
            return;
        }
        if self.blocked(cx) {
            return;
        }
        match command {
            Debugger => self.open_debugger(window, cx),
            RunAll => self.run_as(Reach::All, None, window, cx),
            StepByStep => self.run_as(Reach::StepByStep, None, window, cx),
            RunUpTo => match (self.run_target(), self.reason(RunUpTo)) {
                (Some(step), None) => self.run_as(Reach::UpTo(step), None, window, cx),
                _ => {
                    self.set_notice(super::commands::CHOOSE_ONE, false);
                    cx.notify();
                }
            },
            Data => self.bring_data(window, cx),
            Variables => self.open_variables(window, cx),
            Test => {
                if self.reason(Test).is_some() {
                    // After the modal/busy guard, only a read-only workflow
                    // disables Test. Keep any outstanding error in its place.
                    if !self.error {
                        self.status = super::Notice::ReadOnlyTest;
                        cx.notify();
                    }
                } else {
                    self.open_check(window, cx);
                }
            }
            TestPortableText => {
                self.test_portable_text();
                cx.notify();
            }
            TestPortableSplit => {
                self.test_portable_split();
                cx.notify();
            }
            Appearance => self.open_settings(window, cx),
            ExecutionSettings => {
                let restore = window.focused(cx).unwrap_or_else(|| self.focus.clone());
                self.open_execution_settings(restore, window, cx);
            }
            Home => self.open_home(window, cx),
            About => self.open_about(window, cx),
            Manager => self.open_manager(window, cx),
            Templates => self.open_templates(window, cx),
            Welcome => self.open_welcome(window, cx),
            Resources => self.open_resources(window, cx),
            Operations => self.open_operations(window, cx),
            LiveExecution => self.open_live_presentation(window.focused(cx), window, cx),
            Insert => self.insert_after(window, cx),
            Actions => self.toggle_panel(super::Panel::Actions, window, cx),
            Inspector => self.toggle_panel(super::Panel::Properties, window, cx),
            Flowchart => {
                if let Some(draft) = self.document.editable() {
                    self.set_view(View::Flowchart, draft.direction(), window, cx)
                }
            }
            Fit => self.change_zoom(None, window, cx),
            ActualSize => self.reset_zoom(window, cx),
            ZoomLarger => self.change_zoom(Some(0.1), window, cx),
            ZoomSmaller => self.change_zoom(Some(-0.1), window, cx),
            LayoutPreview => self.open_layout_preview(window, cx),
            FitSelection | FitBlock => {
                if let Some(paint) = self.fit_selection_paint(cx).map(Rc::new) {
                    if command == FitBlock {
                        self.fit_block(&paint, window, cx);
                    } else {
                        self.fit_selection(&paint, window, cx);
                    }
                }
            }
            RevealSelected => {
                if let Some(paint) = self.fit_selection_paint(cx) {
                    self.reveal_camera_selection(&paint, window, cx);
                }
            }
            // Focus needs the captured Layout or Search receipt, never a
            // fresh selection from a generic command dispatch.
            FocusSelected | FocusCameraNavigation => {}
            // These routes require the exact Command Search receipt; the
            // keyboard branch return has its separate focused-card handler.
            EnterThen | EnterElse | ReturnBranchCaller | ReturnCameraPose => {}
            Earlier | Later | Delete | Duplicate => self.edit_action(command, window, cx),
            CopySteps | CutSteps => self.group_command(command, window, cx),
            PasteSteps => self.paste_copied(None, window, cx),
            SelectAll => self.choose_all(window, cx),
            EditStep => self.edit_step(window, cx),
            RenameStep => self.start_step_name(window, cx),
            ShowData => self.show_step_data(window, cx),
            EarlierRuns => self.open_earlier_runs(window, cx),
            FindStep => self.find_step(window, cx),
            ThreadsOfStep | AllThreads | NoThreads => {
                if let Some(threads) = command.threads() {
                    self.show_threads(threads, cx);
                }
            }
            StepNumbers => {
                self.choose(|choices| choices.numbers = !choices.numbers);
                cx.notify();
            }
            MakeBlock | TakeApart => self.block_command(command, window, cx),
            MakeSubflow => self.make_subflow(window, cx),
            StopBefore | NoStopBefore => self.mark_chosen(command == StopBefore, cx),
            Fold | Unfold | FoldOthers | UnfoldAll => self.fold_command(command, window, cx),
            AllFields | WhereUsed(_) | AboutStep => self.step_command(command, window, cx),
            Undo => self.undo(window, cx),
            RedoIfEdit => self.redo_if_edit(window, cx),
            Focus => self.toggle_focus(window, cx),
            New => self.start_example(super::onboarding::Example::Blank, window, cx),
            Open => self.open_file(window, cx),
            Save | SaveAs => self.save_file(command == SaveAs, window, cx),
            Steps => self.set_view(View::Steps, Orientation::Vertical, window, cx),
            Vertical => self.set_view(View::Flowchart, Orientation::Vertical, window, cx),
            Horizontal | OneLine => self.lay_across(command == OneLine, window, cx),
        }
    }

    fn test_portable_text(&mut self) {
        use super::portable_draft::{PreviewError, eligible, test_literal_draft};

        // Run only the actual in-memory draft. Never extract a selected node,
        // reopen a document path, or persist a runtime result into the draft.
        let Some(draft) = self.document.editable().filter(|d| eligible(d.document())) else {
            return;
        };
        let result = draft
            .portable_test_wire()
            .map_err(|error| {
                if matches!(error, lensweft_editor::workflow::WorkflowError::TooLarge) {
                    PreviewError::TooLarge
                } else {
                    PreviewError::Invalid
                }
            })
            .and_then(|wire| test_literal_draft(&wire));
        let (status, error) = match result {
            Ok(0) => (Msg::PortableTextEmpty, false),
            Ok(_) => (Msg::PortableTextComplete, false),
            Err(PreviewError::Unsupported) => (Msg::PortableTextUnsupported, true),
            Err(PreviewError::NeedsLiteral) => (Msg::PortableTextLiteral, true),
            Err(PreviewError::Invalid) => (Msg::PortableTextInvalid, true),
            Err(PreviewError::TooLarge) => (Msg::PortableTextLimit, true),
            Err(PreviewError::Stopped) => (Msg::PortableTextStopped, true),
        };
        self.set_notice(status, error);
    }

    fn test_portable_split(&mut self) {
        use super::portable_draft::PreviewError;
        use super::portable_split_draft::{eligible, test_literal_split};

        let Some(draft) = self.document.editable().filter(|d| eligible(d.document())) else {
            return;
        };
        let result = draft
            .portable_test_wire()
            .map_err(|error| {
                if matches!(error, lensweft_editor::workflow::WorkflowError::TooLarge) {
                    PreviewError::TooLarge
                } else {
                    PreviewError::Invalid
                }
            })
            .and_then(|wire| test_literal_split(&wire));
        match result {
            Ok(count) => {
                self.status = super::Notice::PortableSplitComplete { count };
                self.error = false;
            }
            Err(error) => self.set_notice(
                match error {
                    PreviewError::Unsupported => Msg::PortableSplitUnsupported,
                    PreviewError::NeedsLiteral => Msg::PortableTextLiteral,
                    PreviewError::Invalid => Msg::PortableSplitInvalid,
                    PreviewError::TooLarge => Msg::PortableSplitLimit,
                    PreviewError::Stopped => Msg::PortableTextStopped,
                },
                true,
            ),
        }
    }

    pub(super) fn command_palette(
        &self,
        palette: &Palette,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let results = if palette.steps {
            Vec::new()
        } else {
            self.matching_commands(palette, cx)
        };
        let title = self.locale.label(if palette.steps {
            step_finder::TITLE
        } else {
            Msg::SearchCommands
        });
        let count = if palette.steps {
            self.matching_steps(palette, cx).len()
        } else {
            results.len()
        };
        let navigation = if palette.composing(cx) {
            self.locale.label(Msg::SearchComposing)
        } else {
            self.locale.label(Msg::SearchShortcuts)
        };
        let empty = self.locale.label(Msg::SearchEmpty);
        let retry = self.locale.label(Msg::SearchHint);
        let body = div()
            .id("command-palette")
            .debug_selector(|| "command-palette".into())
            .role(Role::Dialog)
            .aria_label(title)
            .aria_description(if count == 0 { retry } else { navigation })
            .key_context("CommandPalette")
            .occlude()
            .flex()
            .flex_col()
            .w(px(440.))
            .max_w_full()
            .min_h_0()
            .p_3()
            .gap_2()
            .bg(rgb(theme.workspace))
            .border_1()
            .border_color(rgb(theme.control_outline))
            .rounded(px(metrics::DIALOG_RADIUS))
            .shadow_lg()
            .when(self.document.editable().is_some(), |body| {
                body.child(self.search_tabs(palette.steps, theme, cx))
            })
            .child(
                div()
                    .debug_selector(|| "command-search".into())
                    .flex_none()
                    .child(palette.input.clone()),
            );
        let body = if palette.steps {
            body.child(self.step_matches(palette, theme, cx))
        } else if count == 0 {
            body.child(
                div()
                    .id("command-empty")
                    .debug_selector(|| "command-empty".into())
                    .role(Role::Status)
                    .aria_label(empty)
                    .aria_description(retry)
                    .p_2()
                    .child(div().child(empty))
                    .child(div().text_color(rgb(theme.muted)).child(retry)),
            )
        } else {
            let rows = results
                .into_iter()
                .enumerate()
                .map(|(index, (command, id, label))| {
                    let selected = index == palette.selected;
                    let shortcut = command.shortcut();
                    let selection_paint =
                        (matches!(command, FocusSelected | FocusCameraNavigation)
                            || command.authored_branch().is_some())
                        .then(|| palette.reveal.clone())
                        .flatten();
                    let return_paint = (command == ReturnBranchCaller)
                        .then(|| palette.branch_return.clone())
                        .flatten();
                    let camera_paint = (command == ReturnCameraPose)
                        .then(|| palette.camera_return.clone())
                        .flatten();
                    let row_id = if let Some(paint) = &return_paint {
                        ElementId::NamedInteger(id.into(), Rc::as_ptr(paint) as usize as u64)
                    } else if let Some(paint) = &camera_paint {
                        ElementId::NamedInteger(id.into(), Rc::as_ptr(paint) as usize as u64)
                    } else {
                        selection_paint.as_ref().map_or_else(
                            || ElementId::from(id),
                            |paint| {
                                ElementId::NamedInteger(
                                    id.into(),
                                    Rc::as_ptr(paint) as usize as u64,
                                )
                            },
                        )
                    };
                    div()
                        .id(row_id)
                        .role(Role::ListBoxOption)
                        .aria_label(label)
                        // AccessKit uses a zero-based index; the footer uses human numbering.
                        .aria_position_in_set(index)
                        .aria_selected(selected)
                        .when(!shortcut.is_empty(), |row| row.aria_description(shortcut))
                        .when(selected, |row| {
                            row.debug_selector(|| "command-active".into())
                                .aria_active_descendant()
                                .bg(rgb(theme.selection))
                                .child(
                                    div()
                                        .absolute()
                                        .left_0()
                                        .top_1()
                                        .bottom_1()
                                        .w(px(metrics::FOCUS))
                                        .bg(rgb(theme.accent)),
                                )
                        })
                        .when(!selected, |row| {
                            row.hover(move |style| style.bg(rgb(theme.hover)))
                        })
                        .cursor_pointer()
                        .relative()
                        .flex()
                        .items_center()
                        .flex_none()
                        .h(px(self.row_height()))
                        .px_2()
                        .gap_2()
                        .child(div().flex_1().min_w_0().truncate().child(label))
                        .when(!shortcut.is_empty(), |row| {
                            row.child(
                                div()
                                    .flex_none()
                                    .text_size(px(metrics::CAPTION))
                                    .text_color(rgb(theme.muted))
                                    .child(shortcut),
                            )
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if selection_paint.as_ref().is_some_and(|paint| {
                                !this.palette.as_ref().is_some_and(|active| {
                                    active.reveal.as_ref().is_some_and(|p| Rc::ptr_eq(p, paint))
                                })
                            }) {
                                return;
                            }
                            if return_paint.as_ref().is_some_and(|paint| {
                                !this.palette.as_ref().is_some_and(|active| {
                                    active
                                        .branch_return
                                        .as_ref()
                                        .is_some_and(|p| Rc::ptr_eq(p, paint))
                                })
                            }) {
                                return;
                            }
                            if camera_paint.as_ref().is_some_and(|paint| {
                                !this.palette.as_ref().is_some_and(|active| {
                                    active
                                        .camera_return
                                        .as_ref()
                                        .is_some_and(|p| Rc::ptr_eq(p, paint))
                                })
                            }) {
                                return;
                            }
                            this.run_command(Some(command), window, cx)
                        }))
                });
            let commands = div()
                .id("command-results")
                .debug_selector(|| "command-results".into())
                .role(Role::ListBox)
                .aria_size_of_set(count)
                .aria_label(self.locale.label(Msg::Commands))
                .flex()
                .flex_col()
                .track_scroll(&palette.scroll)
                .min_h_0()
                .max_h(px(300.))
                .overflow_y_scroll()
                .children(rows);
            body.child(commands).child(
                div()
                    .debug_selector(|| "command-guidance".into())
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt_1()
                    .border_t_1()
                    .border_color(rgb(theme.border))
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(div().min_w_0().child(navigation))
                    .child(
                        div()
                            .flex_none()
                            .child(format!("{} / {count}", palette.selected + 1)),
                    ),
            )
        };
        div()
            .absolute()
            .inset_0()
            .p_3()
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .id("command-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            if !this.palette.as_ref().is_some_and(|p| p.composing(cx)) {
                                this.close_palette_with_intent(true, window, cx);
                            }
                        }),
                    ),
            )
            // It stays at the same place while the list gets longer or shorter.
            .child(div().h(gpui::relative(0.1)).min_h_0())
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rank(command: Command, query: &str) -> Option<u8> {
        let &(command, id, labels, aliases) = COMMANDS.iter().find(|row| row.0 == command).unwrap();
        search_rank(&fold_search(query), id, labels, aliases, command.shortcut())
    }

    #[test]
    fn command_search_ranks_bilingual_labels_shortcuts_and_matches() {
        assert!(rank(SaveAs, "Lưu thành") < rank(Save, "lưu"));
        assert_eq!(rank(SaveAs, "Ctrl+Shift+S"), Some(0));
        assert_eq!(rank(Save, "Ctrl+Shift+S"), None);
        assert_eq!(rank(Appearance, "giao dien"), Some(0));
        assert_eq!(rank(Appearance, "view.appearance"), Some(0));
        assert_eq!(rank(Appearance, "co chu"), Some(2));
        assert_eq!(rank(Appearance, "theme"), Some(2));
        assert_eq!(rank(Appearance, "pearance"), Some(3));
        assert_eq!(rank(Appearance, "unknown"), None);
        assert_eq!(rank(Insert, ""), Some(0));
        assert_eq!(Appearance.id(), "view.appearance");
        for cmd in [
            Horizontal,
            FitSelection,
            FitBlock,
            RevealSelected,
            FocusSelected,
            FocusCameraNavigation,
            LayoutPreview,
        ] {
            assert_eq!(rank(cmd, cmd.id()), Some(0));
            if !cmd.shortcut().is_empty() {
                assert_eq!(rank(cmd, cmd.shortcut()), Some(0));
            }
        }
    }

    #[gpui::test]
    fn f5_explains_read_only_without_starting_a_test(cx: &mut gpui::TestAppContext) {
        use crate::{catalog::Locale, model::Document};

        cx.update(super::super::bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(gpui::size(px(960.), px(600.)));
        cx.simulate_accessibility_activation();
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../crates/lensweft-editor/tests/fixtures");
        for (file, locale, message) in [
            ("future.lwflow", Locale::En, "Check · Read-only workflow"),
            (
                "advanced-v1.lwflow",
                Locale::Vi,
                "Kiểm tra · Quy trình chỉ đọc",
            ),
        ] {
            let path = fixtures.join(file);
            let original = std::fs::read(&path).unwrap();
            studio.update(cx, |s, _| s.locale = locale);
            cx.simulate_keystrokes("ctrl-o");
            cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
            cx.run_until_parked();
            cx.simulate_keystrokes("f5");
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.focus.is_focused(w) && !s.error && s.test_panel.is_none());
                assert_eq!(s.status_text().as_ref(), message);
                let Document::ReadOnly { workflow, .. } = &s.document else {
                    panic!("unsupported workflow became editable");
                };
                assert_eq!(workflow.original_bytes(), original);
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    let aria = &node["aria"];
                    aria["role"] == "Status"
                        && aria["label"]
                            .as_str()
                            .is_some_and(|s| s.starts_with(message))
                }));
            });
            assert_eq!(std::fs::read(path).unwrap(), original);
        }

        cx.simulate_keystrokes("ctrl-o");
        cx.simulate_path_prompt_response(|_| Some(vec![fixtures.join("studio-v1.lwflow")]));
        cx.run_until_parked();
        cx.simulate_keystrokes("f5");
        studio.read_with(cx, |s, _| {
            assert!(s.document.editable().is_some() && s.check_open());
        });
    }

    #[gpui::test]
    fn f5_read_only_notice_follows_applied_language(cx: &mut gpui::TestAppContext) {
        use crate::{catalog::Locale, model::Document};

        cx.update(|cx| {
            super::super::bind_keys(cx);
            crate::input::bind_keys(cx);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(gpui::size(px(960.), px(600.)));
        cx.simulate_accessibility_activation();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../crates/lensweft-editor/tests/fixtures/future.lwflow");
        let original = std::fs::read(&path).unwrap();
        cx.simulate_keystrokes("ctrl-o");
        cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        cx.run_until_parked();
        cx.simulate_keystrokes("f5");

        // Never press F5 again. Cancel must preserve the current notice;
        // applying Appearance must update both visible and accessible text.
        let en = "Check · Read-only workflow";
        let vi = "Kiểm tra · Quy trình chỉ đọc";
        for (keys, locale, expected) in [
            ("tab space escape", Locale::En, en),
            ("tab space shift-tab shift-tab enter", Locale::Vi, vi),
            ("shift-tab space shift-tab enter", Locale::En, en),
        ] {
            cx.simulate_keystrokes("ctrl-k t h e m e enter");
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.settings.is_none() && s.palette.is_none() && s.test_panel.is_none());
                assert!(s.focus.is_focused(w) && !s.error);
                assert_eq!(s.locale, locale);
                assert_eq!(s.status_text().as_ref(), expected);
                let Document::ReadOnly { workflow, .. } = &s.document else {
                    panic!("unsupported workflow became editable");
                };
                assert_eq!(workflow.original_bytes(), original);
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    let aria = &node["aria"];
                    aria["role"] == "Status"
                        && aria["label"]
                            .as_str()
                            .is_some_and(|s| s.starts_with(expected))
                }));
            });
        }
        assert_eq!(std::fs::read(path).unwrap(), original);
    }

    #[gpui::test]
    fn f5_respects_modal_busy_and_error_priority(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            super::super::bind_keys(cx);
            crate::input::bind_keys(cx);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../crates/lensweft-editor/tests/fixtures/future.lwflow");
        cx.simulate_keystrokes("ctrl-o");
        cx.simulate_path_prompt_response(|_| Some(vec![path]));
        cx.run_until_parked();
        let opened = studio.read_with(cx, |s, _| {
            assert!(s.document.editable().is_none() && !s.error);
            s.status_text()
        });
        cx.simulate_keystrokes("ctrl-k f5");
        studio.read_with(cx, |s, _| {
            assert!(s.palette.is_some() && s.test_panel.is_none());
            assert_eq!(s.status_text(), opened);
        });
        cx.simulate_keystrokes("escape ctrl-o f5");
        studio.read_with(cx, |s, _| {
            assert!(s.file_busy && s.test_panel.is_none());
            assert_eq!(s.status_text(), opened);
        });

        let dir = tempfile::tempdir().unwrap();
        cx.simulate_path_prompt_response(|_| Some(vec![dir.path().join("missing.lwflow")]));
        cx.run_until_parked();
        let error = studio.read_with(cx, |s, _| {
            assert!(s.error && !s.file_busy);
            s.status_text()
        });
        cx.simulate_keystrokes("f5");
        studio.read_with(cx, |s, _| {
            assert!(s.error && s.test_panel.is_none() && s.document.editable().is_none());
            assert_eq!(s.status_text(), error);
        });
    }

    #[gpui::test]
    fn command_palette_opens_appearance_from_a_vietnamese_query(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            super::super::bind_keys(cx);
            crate::input::bind_keys(cx);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.simulate_keystrokes("ctrl-k");
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.simulate_input("giao dien");
        studio.read_with(cx, |studio, cx| {
            let results = studio.matching_commands(studio.palette.as_ref().unwrap(), cx);
            assert!(results.first().is_some_and(|row| row.0 == Appearance));
        });
        cx.simulate_keystrokes("enter");
        studio.read_with(cx, |studio, _| {
            assert!(studio.palette.is_none());
            assert!(studio.settings.is_some());
        });
    }
}

#[cfg(test)]
#[path = "palette/interaction_test.rs"]
mod interaction_test;
