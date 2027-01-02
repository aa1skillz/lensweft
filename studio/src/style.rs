use std::borrow::Cow;

use gpui::{AssetSource, BoxShadow, SharedString, StyleRefinement, Styled, Svg, px, rgb, svg};

// Studio design tokens. Rules of use: docs/architecture/STUDIO_UI.md, Design rules.
// Logical dimensions. Text scaling and OS display scaling remain independent.
//
// The shared look, in short:
// - Space: 4 inside a group of icons, 8 between controls, 12 at the edge of a
//   sheet, 16 to 24 in a dialog, 14 between the groups of a form.
// - Corners: 5 for a mark, 8 for a control, 10 for a sheet or card, 12 for
//   what floats. A thing inside another never has the rounder corner.
// - Text: 12, 13, 16 and 20. Weight before size; no other size on the shell.
// - One accent, for what is chosen, the keyboard and the insertion point.
//   Hover changes the tone under a thing, `pressed` is one step further, and
//   neither moves it or changes its size.
// - Motion: nothing moves by itself, and a state changes at once. So there is
//   nothing to turn off for a person who asks for less motion.
pub mod metrics {
    pub const BAR: f32 = 48.;
    pub const TILE: f32 = 26.;
    pub const FIELD: f32 = 36.;
    pub const RAIL: f32 = 78.;
    pub const COMPACT_RAIL: f32 = 48.;
    pub const BUTTON: f32 = 32.;
    pub const CONTROL_RADIUS: f32 = 8.;
    /// Small marks inside a control or a card: a key cap, a step number.
    pub const CHIP_RADIUS: f32 = 5.;
    pub const GLYPH: f32 = 16.;
    pub const RAIL_GLYPH: f32 = 20.;
    /// Cards, and the sheets that lie on the ground: panels, Canvas, Results.
    pub const CARD_RADIUS: f32 = 10.;
    /// What floats above the sheets: dialogs, menus, popups.
    pub const DIALOG_RADIUS: f32 = 12.;
    pub const TOOLBAR: f32 = 44.;
    pub const DOCUMENT_TABS: f32 = 36.;
    pub const FOCUS: f32 = 2.;
    /// Between a control and its focus outline.
    pub const FOCUS_GAP: f32 = 1.;
    pub const SPACE_4: f32 = 4.;
    pub const SPACE_8: f32 = 8.;
    pub const SPACE_10: f32 = 10.;
    pub const SPACE_14: f32 = 14.;
    pub const SPACE_16: f32 = 16.;
    pub const SPACE_20: f32 = 20.;
    pub const SPACE_24: f32 = 24.;
    pub const FIELD_GAP: f32 = 5.;
    pub const SPACE_12: f32 = 12.;
    pub const ROW_COMFORTABLE: f32 = 36.;
    pub const ROW_COMPACT: f32 = 30.;
    pub const STEP_ROW: f32 = 40.;
    /// Room for a name of two lines.
    pub const STEP_ROW_COMFORTABLE: f32 = 48.;
    pub const CAPTION: f32 = 12.;
    pub const BODY: f32 = 13.;
    /// The one name a panel is about, such as the selected step.
    pub const TITLE: f32 = 16.;
    pub const HEADING: f32 = 20.;
    /// The one sentence of an empty page.
    pub const PAGE: f32 = 28.;
    pub const PAGE_LINE: f32 = 36.;
    pub const CAPTION_LINE: f32 = 16.;
    pub const BODY_LINE: f32 = 20.;
    pub const TITLE_LINE: f32 = 22.;
    pub const HEADING_LINE: f32 = 28.;
}

thread_local! {
    static POINTER_HAS_FOCUS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// GPUI shows the focus outline after any key, also on what a press reached.
/// Tell it before a frame is built who moved the focus last.
pub fn focus_came_from_pointer(pointer: bool) {
    POINTER_HAS_FOCUS.set(pointer);
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub ground: u32,
    pub run: u32,
    pub run_hover: u32,
    pub on_run: u32,
    pub workspace: u32,
    pub panel: u32,
    pub titlebar: u32,
    pub canvas: u32,
    pub border: u32,
    pub ink: u32,
    pub muted: u32,
    /// What the user chose, where the keyboard is, and the insertion point.
    pub accent: u32,
    pub selection: u32,
    /// Under the finger, while a control is held down.
    pub pressed: u32,
    pub danger: u32,
    pub node: u32,
    pub edge: u32,
    pub hover: u32,
    pub focus: u32,
    pub accent_on: u32,
    pub success: u32,
    pub warning: u32,
    pub grid: u32,
    pub control_outline: u32,
    /// Around a field to type in: the softest that still is three to one on
    /// what is in it and on what it lies.
    pub field_edge: u32,
    /// The edge of a button that has its words to be known by.
    pub button_edge: u32,
    pub meaningful_edge: u32,
    /// The wing of the logo, and nothing else.
    pub wing: u32,
}

/// Behind the letters that differ, in the light theme.
pub const DIFFERENCE: u32 = 0xfbe3ad;

/// The two tables of a comparison and what differs between them, wherever they
/// are drawn: on the canvas, over the table and in its rows.
#[derive(Clone, Copy)]
pub struct Yarn {
    pub tables: [u32; 2],
    pub differs: u32,
    pub same: u32,
}

impl Theme {
    pub const DARK: Self = Self {
        ground: 0x141718,
        run: 0x087f5b,
        run_hover: 0x077350,
        on_run: 0xffffff,
        workspace: 0x1d2123,
        panel: 0x252a2c,
        titlebar: 0x141718,
        canvas: 0x141718,
        border: 0x353b3c,
        ink: 0xeef0ec,
        muted: 0xabb4af,
        accent: 0x74aefc,
        selection: 0x23364f,
        pressed: 0x343b3d,
        danger: 0xff899e,
        node: 0x1d2123,
        edge: 0x838d89,
        hover: 0x2c3234,
        focus: 0x74aefc,
        accent_on: 0x151719,
        success: 0x76d6a0,
        warning: 0xf3b967,
        grid: 0x3a4143,
        control_outline: 0x828e89,
        field_edge: 0x6c7672,
        button_edge: 0x4b5456,
        meaningful_edge: 0x828e89,
        wing: 0x4fc99b,
    };
    pub const LIGHT: Self = Self {
        ground: 0xf3f4f1,
        run: 0x087f5b,
        run_hover: 0x077350,
        on_run: 0xffffff,
        workspace: 0xffffff,
        panel: 0xf4f5f2,
        titlebar: 0xf3f4f1,
        canvas: 0xf3f4f1,
        border: 0xdcdfd9,
        ink: 0x151719,
        muted: 0x535a57,
        accent: 0x1761c6,
        selection: 0xe3edfc,
        pressed: 0xe0e4de,
        danger: 0xaa143d,
        node: 0xffffff,
        edge: 0x737b77,
        hover: 0xedefeb,
        focus: 0x1761c6,
        accent_on: 0xffffff,
        success: 0x106437,
        warning: 0x7a4b0b,
        grid: 0xc4c9c1,
        control_outline: 0x7f8783,
        field_edge: 0x858d89,
        button_edge: 0xc6cbc4,
        meaningful_edge: 0x737b77,
        wing: 0x087f5b,
    };

    pub fn primary_hover(self) -> u32 {
        if self.ink == Self::DARK.ink {
            0xd8ded9
        } else {
            PRIMARY_HOVER
        }
    }

    pub fn run_pressed(self) -> u32 {
        0x066449
    }

    /// Where the keyboard is. Leave three DIP around a control for it. A press
    /// also gives the keyboard to a control, and draws nothing around it.
    pub fn outline(self, style: StyleRefinement) -> StyleRefinement {
        if POINTER_HAS_FOCUS.get() {
            return style;
        }
        style.shadow(vec![
            BoxShadow::new(px(0.), px(0.), rgb(self.focus).into())
                .spread_radius(px(metrics::FOCUS_GAP + metrics::FOCUS)),
            BoxShadow::new(px(0.), px(0.), rgb(self.workspace).into())
                .spread_radius(px(metrics::FOCUS_GAP)),
        ])
    }

    /// The edge of a field that takes what is typed, however it was reached.
    pub fn typing(self, style: StyleRefinement) -> StyleRefinement {
        style.border_color(rgb(self.accent))
    }

    /// What lies over the workbench: a hairline ring and a soft shadow. The
    /// ring is drawn around the part, so it takes no room from what is in it.
    pub fn lifted(self) -> Vec<BoxShadow> {
        let dark = self.ink == Self::DARK.ink;
        let ring = if dark { 0xffffff29 } else { 0x1517192e };
        let (near, far) = if dark { (0x66, 0x80) } else { (0x0d, 0x1f) };
        vec![
            BoxShadow::new(px(0.), px(0.), gpui::rgba(ring).into()).spread_radius(px(0.5)),
            BoxShadow::new(px(0.), px(1.), gpui::rgba(near).into()).blur_radius(px(3.)),
            BoxShadow::new(px(0.), px(8.), gpui::rgba(far).into()).blur_radius(px(28.)),
        ]
    }

    /// A panel over the canvas: the softest edge that still says where it ends.
    pub fn floats(self) -> Vec<BoxShadow> {
        let dark = self.ink == Self::DARK.ink;
        let ring = if dark { 0xffffff1f } else { 0x15171914 };
        let (near, far) = if dark { (0x55, 0x40) } else { (0x0a, 0x0d) };
        vec![
            BoxShadow::new(px(0.), px(0.), gpui::rgba(ring).into()).spread_radius(px(0.75)),
            BoxShadow::new(px(0.), px(1.), gpui::rgba(near).into()).blur_radius(px(2.)),
            BoxShadow::new(px(0.), px(4.), gpui::rgba(far).into()).blur_radius(px(16.)),
        ]
    }

    pub fn tone(self, family: Family) -> Tone {
        let (ink, fill) = match (self.ink == Self::DARK.ink, family) {
            (false, Family::Table) => (0x07665f, 0xdcf0ec),
            (false, Family::Text) => (0x3847ab, 0xe6e8fa),
            (false, Family::Logic) => (0x803689, 0xf5e5f6),
            (false, Family::File) => (0x804d00, 0xfaeed7),
            (false, Family::Number) => (0x366018, 0xe7f1dd),
            (true, Family::Table) => (0x5fd0c4, 0x143532),
            (true, Family::Text) => (0xa5afff, 0x262b52),
            (true, Family::Logic) => (0xe29bea, 0x3b2140),
            (true, Family::File) => (0xeab35c, 0x3a2b10),
            (true, Family::Number) => (0xa3d07c, 0x24331a),
            (_, Family::Neutral) => (self.muted, self.panel),
        };
        Tone { ink, fill }
    }

    pub fn yarn(self) -> Yarn {
        let tables = [Family::Table, Family::Text].map(|family| self.tone(family).ink);
        let (differs, same) = match self.ink == Self::DARK.ink {
            true => (0xf0a83c, 0x59625f),
            false => (0xd37a08, 0xbcc4be),
        };
        Yarn {
            tables,
            differs,
            same,
        }
    }

    /// A line on the Canvas that carries this kind of value. Calmer than the
    /// ink of the step it leaves, so the steps still lead.
    pub fn wire(self, family: Family) -> u32 {
        if family == Family::Neutral {
            return self.meaningful_edge;
        }
        let ink = self.tone(family).ink;
        [16, 8, 0].into_iter().fold(0, |mixed, shift| {
            let channel = |rgb: u32| (rgb >> shift) & 0xff;
            mixed | ((channel(ink) * 3 + channel(self.canvas)) / 4) << shift
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Table,
    Text,
    Logic,
    File,
    Number,
    Neutral,
}

#[derive(Clone, Copy)]
pub struct Tone {
    pub ink: u32,
    pub fill: u32,
}

pub const FAMILY: &str = if cfg!(windows) {
    "Segoe UI Variable Text"
} else {
    "DejaVu Sans"
};
pub const DISPLAY: &str = if cfg!(windows) {
    "Segoe UI Variable Display"
} else {
    FAMILY
};

pub fn interface_font() -> gpui::Font {
    // Keep the native platform's per-script fallback after Segoe UI.
    #[cfg(windows)]
    {
        static FALLBACK: std::sync::LazyLock<gpui::FontFallbacks> =
            std::sync::LazyLock::new(|| gpui::FontFallbacks::from_fonts(vec!["Segoe UI".into()]));
        gpui::Font {
            fallbacks: Some(FALLBACK.clone()),
            ..gpui::font(FAMILY)
        }
    }
    #[cfg(not(windows))]
    gpui::font(FAMILY)
}

/// Close on the title bar, as on every other window of the system.
pub const WINDOW_CLOSE: u32 = 0xc42b1c;
pub const WINDOW_CLOSE_PRESSED: u32 = 0xb22a1b;
pub const ON_WINDOW_CLOSE: u32 = 0xffffff;
pub const PRIMARY: u32 = 0x151719;
pub const PRIMARY_TEXT: u32 = 0xffffff;
pub const PRIMARY_HOVER: u32 = 0x323638;
pub const DIALOG_SCRIM: u32 = 0x00000066;
pub const MODAL_BACKDROP: u32 = 0x00000072;

impl Theme {
    pub fn focus_ring(self, style: StyleRefinement) -> StyleRefinement {
        self.outline(style)
    }

    pub fn primary_focus_ring(self, style: StyleRefinement) -> StyleRefinement {
        self.outline(style)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Workflow,
    Workflows,
    Runs,
    Queues,
    Schedules,
    Templates,
    Resources,
    Settings,
    Lock,
    Pin,
    File,
    Actions,
    /// The same with its panel filled in: the panel is open.
    ActionsOpen,
    Properties,
    PropertiesOpen,
    Steps,
    Canvas,
    FitWorkflow,
    TidyLayout,
    PreviewLayout,
    Focus,
    ViewMenu,
    Save,
    Edit,
    Check,
    Down,
    Right,
    Expanded,
    Collapsed,
    Enlarge,
    Reduce,
    FoldAll,
    UnfoldAll,
    /// Steps put together under a name.
    Block,
    Undo,
    Redo,
    Info,
    EnvironmentSettings,
    SystemSession,
    ChooseFolder,
    ChooseFile,
    NotificationBell,
    ConfirmationMessage,
    RequestInputForm,
    ClipboardRead,
    ClipboardWrite,
    Variable,
    RenameFile,
    CopyFile,
    MoveFile,
    ExcelCreateFile,
    PdfExport,
    PdfMerge,
    ZipArchive,
    CreateFolder,
    ListFolder,
    FormatText,
    Heading,
    Regex,
    Moon,
    Sun,
    Log,
    Warning,
    Hash,
    FileCheck,
    FileWriteText,
    Table,
    Spreadsheet,
    ExcelReadRange,
    Lookup,
    Key,
    MapColumns,
    Code,
    Shield,
    Json,
    Replace,
    Validate,
    Trim,
    Split,
    Calendar,
    CalendarAdd,
    Back,
    Globe,
    Refresh,
    Hourglass,
    Clock,
    Branch,
    Start,
    Stop,
    Pause,
    StepOver,
    RunTo,
    CannotRun,
    Plus,
    Close,
    Filter,
    Sort,
    Group,
    Combine,
    Deduplicate,
    Calculator,
    Equal,
    List,
    Toggle,
    More,
    Home,
    MarkBody,
    MarkWing,
    Search,
    TextIndex,
}

impl Icon {
    pub(crate) fn asset(self) -> &'static str {
        match self {
            Self::Workflow => "workflow.svg",
            Self::Workflows => "workflow-20.svg",
            Self::Runs => "runs-20.svg",
            Self::Queues => "queue-20.svg",
            Self::Schedules => "schedule-20.svg",
            Self::Templates => "templates-20.svg",
            Self::Resources => "resources-20.svg",
            Self::Settings => "settings-20.svg",
            Self::Lock => "lock.svg",
            Self::Pin => "pin.svg",
            Self::File => "file-text.svg",
            Self::Actions => "panel-left.svg",
            Self::ActionsOpen => "panel-left-open.svg",
            Self::Properties => "panel-right.svg",
            Self::PropertiesOpen => "panel-right-open.svg",
            Self::Steps => "checklist.svg",
            Self::Canvas => "canvas.svg",
            Self::FitWorkflow => "fit-workflow.svg",
            // Unmodified Lucide 1.43.0 masks from the pinned Kit assets, covered
            // by Studio's existing Lucide notice (`about.hbs`). One meaning each.
            Self::TidyLayout => "tidy-layout.svg",
            Self::PreviewLayout => "preview-layout.svg",
            Self::Focus => "focus-mode.svg",
            Self::ViewMenu => "view-menu.svg",
            Self::Save => "save.svg",
            Self::Edit => "edit.svg",
            Self::Check => "check.svg",
            Self::Down => "arrow-down.svg",
            Self::Right => "arrow-right.svg",
            Self::Expanded => "chevron-down.svg",
            Self::Collapsed => "chevron-right.svg",
            Self::Enlarge => "enlarge.svg",
            Self::Reduce => "reduce.svg",
            Self::FoldAll => "fold-all.svg",
            Self::UnfoldAll => "unfold-all.svg",
            Self::Block => "block.svg",
            Self::Undo => "undo.svg",
            Self::Redo => "redo.svg",
            Self::Info => "info.svg",
            Self::EnvironmentSettings => "settings.svg",
            Self::SystemSession => "user.svg",
            Self::ChooseFolder => "resources.svg",
            Self::ChooseFile => "file.svg",
            Self::NotificationBell => "bell.svg",
            Self::ConfirmationMessage => "message.svg",
            Self::RequestInputForm => "form.svg",
            Self::ClipboardRead => "clipboard-read.svg",
            Self::ClipboardWrite => "clipboard-write.svg",
            Self::Variable => "variable.svg",
            Self::RenameFile => "rename.svg",
            Self::CopyFile => "copy.svg",
            Self::MoveFile => "folder-move.svg",
            Self::ExcelCreateFile => "file-new.svg",
            Self::PdfExport => "export.svg",
            Self::PdfMerge => "merge.svg",
            Self::ZipArchive => "archive.svg",
            Self::CreateFolder => "folder-new.svg",
            Self::ListFolder => "folder-list.svg",
            Self::Heading => "heading.svg",
            Self::FormatText => "text.svg",
            Self::Regex => "regex.svg",
            Self::Moon => "moon.svg",
            Self::Sun => "sun.svg",
            Self::Log => "terminal.svg",
            Self::Warning => "warning.svg",
            Self::Hash => "hash.svg",
            Self::FileCheck => "file-check.svg",
            Self::FileWriteText => "edit.svg",
            Self::Table => "table.svg",
            Self::Spreadsheet => "spreadsheet.svg",
            Self::ExcelReadRange => "range.svg",
            Self::Lookup => "lookup.svg",
            Self::Key => "key.svg",
            Self::MapColumns => "map-columns.svg",
            Self::Code => "code.svg",
            Self::Shield => "shield.svg",
            Self::Json => "json.svg",
            Self::Replace => "replace.svg",
            Self::Validate => "validate.svg",
            Self::Trim => "trim.svg",
            Self::Split => "split.svg",
            Self::Calendar => "calendar.svg",
            Self::CalendarAdd => "calendar-add.svg",
            Self::Back => "arrow-left.svg",
            Self::Globe => "globe.svg",
            Self::Refresh => "refresh.svg",
            Self::Hourglass => "hourglass.svg",
            Self::Clock => "clock.svg",
            Self::Branch => "branch.svg",
            Self::Start => "play.svg",
            Self::Stop => "stop.svg",
            Self::Pause => "pause.svg",
            Self::StepOver => "step-over.svg",
            Self::RunTo => "play-to.svg",
            Self::CannotRun => "play-off.svg",
            Self::Plus => "plus.svg",
            Self::Close => "close.svg",
            Self::Filter => "filter.svg",
            Self::Sort => "sort.svg",
            Self::Group => "group.svg",
            Self::Combine => "combine.svg",
            Self::Deduplicate => "deduplicate.svg",
            Self::Calculator => "calculator.svg",
            Self::Equal => "equal.svg",
            Self::List => "list.svg",
            Self::Toggle => "toggle.svg",
            Self::More => "ellipsis.svg",
            Self::Home => "home.svg",
            Self::MarkBody => "mark-body.svg",
            Self::MarkWing => "mark-wing.svg",
            // Lucide, from the pinned gpui-kit-assets.
            Self::Search => "search.svg",
            Self::TextIndex => "text-index.svg",
        }
    }

    pub fn glyph(self, color: u32) -> Svg {
        let asset = self.asset();
        // The pinned -20 masks are separate rail optical masters, not scaled
        // body glyphs. Bind their default size at the reusable SVG builder.
        let size = if asset.ends_with("-20.svg") {
            metrics::RAIL_GLYPH
        } else {
            metrics::GLYPH
        };
        svg()
            .path(asset)
            .size(px(size))
            .flex_none()
            .text_color(rgb(color))
    }
}

pub struct Assets;

macro_rules! assets {
    ($($path:literal),+ $(,)?) => {
        impl AssetSource for Assets {
            fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
                Ok(match path {
                    $($path => Some(Cow::Borrowed(include_bytes!(concat!("../assets/", $path)))),)+
                    // Calendar and NumberInput icons from the pinned Kit bundle.
                    "icons/chevron-left.svg" => Some(Cow::Borrowed(include_bytes!(
                        "../../.gpui-kit/crates/assets/assets/icons/chevron-left.svg"
                    ))),
                    "icons/minus.svg" => Some(Cow::Borrowed(include_bytes!(
                        "../../.gpui-kit/crates/assets/assets/icons/minus.svg"
                    ))),
                    _ => None,
                })
            }

            fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
                Ok([$($path),+].into_iter()
                    .filter(|name| name.starts_with(path))
                    .map(SharedString::from)
                    .collect())
            }
        }
    };
}

// Keep full-color artwork out of Icon::glyph, which tints UI masks.
assets!(
    "lockup-horizontal_color-on-light.svg",
    "lockup-horizontal_color-on-dark.svg",
    "workflow.svg",
    "workflow-20.svg",
    "runs-20.svg",
    "queue-20.svg",
    "schedule-20.svg",
    "templates-20.svg",
    "resources-20.svg",
    "settings-20.svg",
    "lock.svg",
    "pin.svg",
    "file-text.svg",
    "panel-left.svg",
    "panel-left-open.svg",
    "panel-right.svg",
    "panel-right-open.svg",
    "checklist.svg",
    "canvas.svg",
    "fit-workflow.svg",
    "tidy-layout.svg",
    "preview-layout.svg",
    "focus-mode.svg",
    "view-menu.svg",
    "save.svg",
    "check.svg",
    "arrow-down.svg",
    "arrow-right.svg",
    "chevron-down.svg",
    "chevron-right.svg",
    "enlarge.svg",
    "reduce.svg",
    "fold-all.svg",
    "unfold-all.svg",
    "block.svg",
    "undo.svg",
    "redo.svg",
    "info.svg",
    "settings.svg",
    "user.svg",
    "resources.svg",
    "file.svg",
    "bell.svg",
    "message.svg",
    "form.svg",
    "clipboard-read.svg",
    "clipboard-write.svg",
    "variable.svg",
    "rename.svg",
    "copy.svg",
    "folder-move.svg",
    "file-new.svg",
    "export.svg",
    "merge.svg",
    "archive.svg",
    "folder-new.svg",
    "folder-list.svg",
    "text.svg",
    "heading.svg",
    "regex.svg",
    "moon.svg",
    "sun.svg",
    "terminal.svg",
    "warning.svg",
    "hash.svg",
    "file-check.svg",
    "edit.svg",
    "table.svg",
    "spreadsheet.svg",
    "range.svg",
    "lookup.svg",
    "key.svg",
    "map-columns.svg",
    "code.svg",
    "shield.svg",
    "json.svg",
    "replace.svg",
    "validate.svg",
    "trim.svg",
    "split.svg",
    "calendar.svg",
    "calendar-add.svg",
    "arrow-left.svg",
    "globe.svg",
    "refresh.svg",
    "hourglass.svg",
    "clock.svg",
    "branch.svg",
    "play.svg",
    "stop.svg",
    "pause.svg",
    "step-over.svg",
    "play-to.svg",
    "play-off.svg",
    "plus.svg",
    "close.svg",
    "filter.svg",
    "sort.svg",
    "group.svg",
    "combine.svg",
    "deduplicate.svg",
    "calculator.svg",
    "equal.svg",
    "list.svg",
    "toggle.svg",
    "ellipsis.svg",
    "home.svg",
    "mark-body.svg",
    "mark-wing.svg",
    "search.svg",
    "text-index.svg",
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_preserves_approved_optical_master_dimensions() {
        let tint = Theme::DARK.accent;
        for (icon, path, dip) in [
            (Icon::Workflows, "workflow-20.svg", 20.),
            (Icon::Runs, "runs-20.svg", 20.),
            (Icon::Queues, "queue-20.svg", 20.),
            (Icon::Schedules, "schedule-20.svg", 20.),
            (Icon::Templates, "templates-20.svg", 20.),
            (Icon::Resources, "resources-20.svg", 20.),
            (Icon::Settings, "settings-20.svg", 20.),
            (Icon::Workflow, "workflow.svg", 16.),
            (Icon::Actions, "panel-left.svg", 16.),
            (Icon::Close, "close.svg", 16.),
            (Icon::ExcelReadRange, "range.svg", 16.),
        ] {
            assert_eq!(icon.asset(), path);
            let master = Assets.load(path).unwrap().unwrap();
            let master = std::str::from_utf8(&master).unwrap();
            assert!(master.contains(&format!(r#"width="{dip}" height="{dip}""#)));
            let expected = StyleRefinement::default()
                .size(px(dip))
                .flex_none()
                .text_color(rgb(tint));
            let mut glyph = icon.glyph(tint);
            let actual = glyph.style();
            assert_eq!(actual.size, expected.size, "{path}: default optical DIP");
            assert_eq!(actual.text.color, expected.text.color);
            assert_eq!(actual.flex_grow, expected.flex_grow);
            assert_eq!(actual.flex_shrink, expected.flex_shrink);
        }
    }

    fn luminance(color: u32) -> f64 {
        let channel = |shift: u32| {
            let c = f64::from((color >> shift) & 255) / 255.;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }

    fn contrast(a: u32, b: u32) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_and_control_colours_meet_wcag_aa_on_every_surface() {
        for (name, t) in [("dark", Theme::DARK), ("light", Theme::LIGHT)] {
            let surfaces = [
                ("workspace", t.workspace),
                ("panel", t.panel),
                ("titlebar", t.titlebar),
                ("canvas", t.canvas),
                ("node", t.node),
                ("hover", t.hover),
                ("selection", t.selection),
                ("pressed", t.pressed),
            ];
            for family in [
                Family::Table,
                Family::Text,
                Family::Logic,
                Family::File,
                Family::Number,
                Family::Neutral,
            ] {
                let tone = t.tone(family);
                assert!(contrast(tone.ink, tone.fill) >= 4.5, "{family:?} tile");
                for (on, surface) in [("canvas", t.canvas), ("plus button", t.workspace)] {
                    let ratio = contrast(t.wire(family), surface);
                    assert!(ratio >= 3., "{name}: {family:?} line on {on} is {ratio:.2}");
                }
            }
            for fill in [t.run, t.run_hover, t.run_pressed()] {
                assert!(contrast(t.on_run, fill) >= 4.5);
            }
            // At rest Run stands out from the bar and the Canvas. Under the
            // pointer it goes darker and its white label carries it.
            assert!(contrast(t.canvas, t.run) >= 3. && contrast(t.titlebar, t.run) >= 3.);
            for (on, surface) in surfaces {
                for (role, text) in [
                    ("ink", t.ink),
                    ("muted", t.muted),
                    ("accent", t.accent),
                    ("danger", t.danger),
                    ("success", t.success),
                    ("warning", t.warning),
                ] {
                    let ratio = contrast(text, surface);
                    assert!(ratio >= 4.5, "{name}: {role} on {on} is {ratio:.2}");
                }
            }
            for (on, surface) in [
                ("workspace", t.workspace),
                ("panel", t.panel),
                ("canvas", t.canvas),
            ] {
                let ratio = contrast(t.field_edge, surface);
                assert!(
                    (3. ..4.).contains(&ratio),
                    "{name}: field on {on} is {ratio:.2}"
                );
            }
            // White on the accent, and the mark in a chosen box.
            assert!(contrast(t.accent_on, t.accent) >= 4.5, "{name}: on accent");
            for (on, surface) in &surfaces[..5] {
                for (role, line) in [
                    ("control outline", t.control_outline),
                    ("connector", t.meaningful_edge),
                    ("focus", t.focus),
                    ("accent", t.accent),
                ] {
                    let ratio = contrast(line, *surface);
                    assert!(ratio >= 3., "{name}: {role} on {on} is {ratio:.2}");
                }
            }
        }
        assert!(contrast(PRIMARY_TEXT, PRIMARY) >= 4.5);
        assert!(contrast(PRIMARY_TEXT, PRIMARY_HOVER) >= 4.5);
    }

    #[test]
    fn u1_layout_commands_do_not_share_a_glyph() {
        let mut seen = std::collections::HashMap::new();
        for icon in [
            Icon::Home,
            Icon::Workflow,
            Icon::Workflows,
            Icon::Canvas,
            Icon::FitWorkflow,
            Icon::TidyLayout,
            Icon::PreviewLayout,
            Icon::Focus,
            Icon::ViewMenu,
        ] {
            let mask = Assets.load(icon.asset()).unwrap().unwrap();
            let drawing = String::from_utf8(mask.into_owned()).unwrap();
            assert!(drawing.contains(r#"viewBox="0 0 24 24""#));
            let shapes = drawing.split_once('>').unwrap().1.to_owned();
            assert_eq!(seen.insert(shapes, icon.asset()), None, "{}", icon.asset());
        }
    }

    #[test]
    fn the_program_icon_covers_the_sizes_of_the_windows_shell() {
        let ico = include_bytes!("../assets/lensweft.ico");
        assert_eq!(ico.len(), 25_996); // the approved drawing
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 15, 0]);
        // ICO encodes 256 pixels as zero in each directory dimension.
        let sizes = [16, 20, 24, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96, 128, 0];
        let (entries, _) = ico[6..6 + sizes.len() * 16].as_chunks::<16>();
        for (entry, size) in entries.iter().zip(sizes) {
            assert_eq!(&entry[..2], &[size, size]);
            let length = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
            let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
            assert!(ico[offset..offset + length].starts_with(b"\x89PNG\r\n\x1a\n"));
        }
    }

    #[test]
    fn the_lockups_have_lettering_for_their_ground_and_one_wing() {
        for (surface, lettering, wing) in [
            ("light", "#151719", Theme::LIGHT.wing),
            ("dark", "#f6f7f5", Theme::DARK.wing),
        ] {
            let path = format!("lockup-horizontal_color-on-{surface}.svg");
            let bytes = Assets.load(&path).unwrap().unwrap();
            let svg = std::str::from_utf8(&bytes).unwrap();
            assert!(svg.contains(r#"width="504" height="100""#));
            // The body of the bird and the word, and one wing.
            assert_eq!(svg.matches(&format!("fill=\"{lettering}\"")).count(), 2);
            assert_eq!(svg.matches(&format!("fill=\"#{wing:06x}\"")).count(), 1);
            assert_eq!(svg.matches("fill=\"").count(), 3);
            // Outlines only, so no font has to be there.
            assert!(!svg.contains("<text"));
        }
    }

    #[test]
    fn primary_focus_separates_fill_without_moving_controls_in_both_themes() {
        let base = StyleRefinement::default()
            .border_1()
            .px_3()
            .bg(rgb(PRIMARY))
            .h(px(metrics::BUTTON));
        let focused = Theme::LIGHT.primary_focus_ring(base.clone());
        let normal = Theme::LIGHT.focus_ring(base.clone());
        assert_eq!(focused.border_widths, base.border_widths);
        assert_eq!(focused.padding, base.padding);
        assert_eq!(focused.size, base.size);
        assert_eq!(focused.background, base.background);
        assert_eq!(focused.border_color, normal.border_color);
        let layers = focused.box_shadow.unwrap();
        assert_eq!(layers, normal.box_shadow.unwrap());
        assert!(!layers[1].inset);
        assert_eq!(layers[1].color, rgb(PRIMARY_TEXT).into());
        assert_eq!(layers[1].spread_radius, px(1.));
        assert_eq!(layers[1].blur_radius, px(0.));
        let dark = Theme::DARK.primary_focus_ring(base.clone());
        let normal = Theme::DARK.focus_ring(base);
        assert_eq!(dark.border_color, normal.border_color);
        assert_eq!(dark.box_shadow, normal.box_shadow);

        for (lighter, darker) in [
            (Theme::LIGHT.workspace, Theme::LIGHT.focus),
            (PRIMARY_TEXT, Theme::LIGHT.focus),
            (PRIMARY_TEXT, PRIMARY),
            (PRIMARY_TEXT, PRIMARY_HOVER),
            (Theme::DARK.focus, Theme::DARK.workspace),
            (Theme::DARK.focus, PRIMARY),
            (Theme::DARK.focus, PRIMARY_HOVER),
        ] {
            assert!(contrast(lighter, darker) >= 3.);
        }
    }

    #[test]
    fn focus_is_paint_only_in_both_themes() {
        for (theme, focus, roles) in [
            (
                Theme::DARK,
                0x74aefc,
                [0x151719, 0x76d6a0, 0xf3b967, 0x3a4143, 0x828e89, 0x828e89],
            ),
            (
                Theme::LIGHT,
                0x1761c6,
                [0xffffff, 0x106437, 0x7a4b0b, 0xc4c9c1, 0x7f8783, 0x737b77],
            ),
        ] {
            assert_eq!(
                [
                    theme.accent_on,
                    theme.success,
                    theme.warning,
                    theme.grid,
                    theme.control_outline,
                    theme.meaningful_edge
                ],
                roles
            );
            assert_eq!(theme.focus, theme.accent);
            assert_ne!(theme.focus, theme.ink);
            let base = StyleRefinement::default()
                .border_1()
                .px_2()
                .h(px(metrics::BUTTON));
            let focused = theme.focus_ring(base.clone());
            assert_eq!(focused.border_widths, base.border_widths);
            assert_eq!(focused.padding, base.padding);
            assert_eq!(focused.size, base.size);
            assert_eq!(focused.border_color, base.border_color);
            let ring = focused.box_shadow.unwrap();
            assert_eq!(ring.len(), 2);
            assert!(!ring[0].inset && !ring[1].inset);
            assert_eq!(ring[1].color, rgb(theme.workspace).into());
            assert_eq!(ring[1].spread_radius, px(1.));
            assert_eq!(ring[0].color, rgb(focus).into());
            assert_eq!(ring[0].spread_radius, px(3.));
            assert_eq!(ring[0].blur_radius, px(0.));
        }
        assert_eq!(PRIMARY_TEXT, 0xffffff);
        assert_ne!(PRIMARY_TEXT, Theme::DARK.accent_on);
    }
}

#[cfg(test)]
mod adoption {
    use std::path::Path;

    // Track the remaining pre-design-system values, including nested modules.
    // The limits only decrease as screens adopt components.
    #[test]
    fn screen_style_budget() {
        fn walk(dir: &Path, radius: &mut usize, text: &mut usize) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    if !path.ends_with("ui") {
                        walk(&path, radius, text);
                    }
                    continue;
                }
                if path.extension().is_none_or(|ext| ext != "rs") || path.ends_with("style.rs") {
                    continue;
                }
                let source = std::fs::read_to_string(&path).unwrap();
                // Test data is not a screen; a seed may look like a colour.
                let screen = !path.to_string_lossy().ends_with("_test.rs");
                for (index, line) in source.lines().enumerate() {
                    let code = line.split("//").next().unwrap().replace(' ', "");
                    for suffix in code.split("0x").skip(1) {
                        let hex = suffix
                            .chars()
                            .take_while(|c| c.is_ascii_hexdigit() || *c == '_')
                            .filter(|c| *c != '_')
                            .count();
                        // Filesystem identifiers are not colours.
                        if screen
                            && matches!(hex, 6 | 8)
                            && !(path.ends_with("csv_receipt.rs") && code.contains("fstatfs("))
                        {
                            panic!(
                                "{}:{}: move the colour to style.rs",
                                path.display(),
                                index + 1
                            );
                        }
                    }
                    for (needle, count) in [
                        (".rounded(px(", &mut *radius),
                        (".text_size(px(", &mut *text),
                    ] {
                        *count += code
                            .split(needle)
                            .skip(1)
                            .filter(|s| s.starts_with(|c: char| c.is_ascii_digit()))
                            .count();
                    }
                    *radius += code.matches(".rounded_md()").count();
                }
            }
        }
        let (mut radius, mut text) = (0, 0);
        walk(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut radius,
            &mut text,
        );
        assert!(radius <= 4, "{radius} raw radii");
        assert!(text <= 3, "{text} raw text sizes");
    }
}
