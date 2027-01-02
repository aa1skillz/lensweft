//! Whether this version can run a step or only edit it. The runtime's own
//! registry is the one source: Studio keeps no list of its own. This informs.
//! It never lets a step run; every run still checks the whole workflow.
use super::*;
use lensweft_editor::WorkflowDocument;
use lensweft_runtime::runtime_v1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::studio) enum RunSupport {
    Runs,
    EditOnly,
    WindowsOnly,
    WebWindowsOnly,
    /// The action runs, but not with a value that this step holds.
    ValueRefused,
}

/// Studio offers confirmed HTTP GET only with the Windows transport.
pub(in crate::studio) fn runs_action(id: &str, version: u32) -> bool {
    if runtime_v1::needs_python(id, version) {
        return cfg!(windows);
    }
    runtime_v1::is_supported(id, version)
        && !runtime_v1::needs_person(id, version)
        && (!runtime_v1::needs_web(id, version) || cfg!(windows))
}

impl RunSupport {
    fn when(runs: bool) -> Self {
        if runs { Self::Runs } else { Self::EditOnly }
    }

    fn action(id: &str, version: u32) -> Self {
        if !cfg!(windows) {
            if runtime_v1::needs_python(id, version) {
                return Self::WindowsOnly;
            }
            if runtime_v1::needs_web(id, version) {
                return Self::WebWindowsOnly;
            }
        }
        Self::when(runs_action(id, version))
    }

    pub(in crate::studio) fn of(entry: &Entry) -> Self {
        if entry.is_control() {
            // The steps in a Try are judged one by one.
            let is_try = entry.id == crate::catalog::TRY_ID;
            return Self::when(is_try || runtime_v1::is_supported_control(entry.id));
        }
        Self::action(entry.id, entry.version)
    }

    pub(in crate::studio) fn of_node(document: &WorkflowDocument, node: &Node) -> Self {
        if let Node::Action { action, .. } = node
            && runtime_v1::refused_option(document, action).is_some()
        {
            return Self::ValueRefused;
        }
        Self::when(match node {
            Node::Action { action, .. } => return Self::action(action.id(), action.version()),
            Node::Control { kind, .. } => runtime_v1::is_supported_control(kind.catalog_id()),
            Node::If { .. } | Node::IfV2 { .. } => runtime_v1::is_supported_control("control.if"),
            Node::ForEach { .. } => runtime_v1::is_supported_control(crate::catalog::LOOP_ID),
            // Its steps are judged one by one, where the run is checked.
            Node::Try { .. } | Node::Call { .. } => true,
        })
    }

    pub(in crate::studio) fn runs(self) -> bool {
        self == Self::Runs
    }

    pub(in crate::studio) const fn sentence(self) -> Msg {
        match self {
            Self::Runs => Msg::Source("Runs in this version", "Chạy được ở phiên bản này"),
            Self::WebWindowsOnly => super::super::web_run::WINDOWS_ONLY,
            Self::EditOnly => Msg::Source(
                "This version can edit this step but not run it yet",
                "Phiên bản này sửa được bước này nhưng chưa chạy được",
            ),
            Self::WindowsOnly => super::super::python_choice::WINDOWS_ONLY,
            Self::ValueRefused => Msg::Source(
                "This version cannot run this step with the values it has now",
                "Phiên bản này không chạy được bước này với các giá trị hiện tại",
            ),
        }
    }

    pub(in crate::studio) const fn short(self) -> Msg {
        match self {
            Self::Runs => self.sentence(),
            Self::EditOnly => Msg::Source("Cannot run yet", "Chưa chạy được"),
            Self::WindowsOnly | Self::WebWindowsOnly => {
                Msg::Source("Windows only", "Chỉ trên Windows")
            }
            Self::ValueRefused => {
                Msg::Source("Cannot run as set", "Chưa chạy được với giá trị này")
            }
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Runs => Icon::Start,
            Self::EditOnly | Self::WindowsOnly | Self::WebWindowsOnly | Self::ValueRefused => {
                Icon::CannotRun
            }
        }
    }

    /// The line under a step's name in Properties.
    pub(in crate::studio) fn line(self, theme: Theme, locale: Locale) -> Stateful<Div> {
        let text = locale.label(self.sentence());
        div()
            .id("properties-support-notice")
            .debug_selector(|| "r4-properties-support-notice".into())
            .role(Role::Label)
            .aria_label(text)
            .flex()
            .items_start()
            .gap_1()
            .min_w_0()
            .text_size(px(metrics::CAPTION))
            .text_color(rgb(theme.muted))
            .child(
                self.icon()
                    .glyph(theme.muted)
                    .size(px(12.))
                    .flex_none()
                    .mt(px(2.)),
            )
            .child(div().min_w_0().flex_1().child(text))
    }
}
