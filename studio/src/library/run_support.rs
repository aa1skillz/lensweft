//! Whether this version can run a step or only edit it. The runtime's own
//! registry is the one source: Studio keeps no list of its own. This informs.
//! It never lets a step run; every run still checks the whole workflow.
use super::*;
use lensweft_runtime::runtime_v1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::studio) enum RunSupport {
    Runs,
    EditOnly,
}

impl RunSupport {
    fn when(runs: bool) -> Self {
        if runs { Self::Runs } else { Self::EditOnly }
    }

    pub(in crate::studio) fn of(entry: &Entry) -> Self {
        Self::when(if entry.is_loop() {
            runtime_v1::is_supported_control(entry.id)
        } else {
            runtime_v1::is_supported(entry.id, entry.version)
        })
    }

    pub(in crate::studio) fn of_node(node: &Node) -> Self {
        Self::when(match node {
            Node::Action { action, .. } => runtime_v1::is_supported(action.id(), action.version()),
            Node::If { .. } | Node::IfV2 { .. } => runtime_v1::is_supported_control("control.if"),
            Node::ForEach { .. } => runtime_v1::is_supported_control(crate::catalog::LOOP_ID),
        })
    }

    pub(in crate::studio) fn runs(self) -> bool {
        self == Self::Runs
    }

    pub(in crate::studio) const fn sentence(self) -> Msg {
        match self {
            Self::Runs => Msg::Source("Runs in this version", "Chạy được ở phiên bản này"),
            Self::EditOnly => Msg::Source(
                "This version can edit this step but not run it yet",
                "Phiên bản này sửa được bước này nhưng chưa chạy được",
            ),
        }
    }

    pub(in crate::studio) const fn short(self) -> Msg {
        match self {
            Self::Runs => self.sentence(),
            Self::EditOnly => Msg::Source("Edit only", "Chỉ sửa"),
        }
    }

    /// The short mark at the end of a Library row. The row's description and
    /// tooltip carry the sentence.
    pub(super) fn row_mark(self, theme: Theme, locale: Locale) -> AnyElement {
        match self {
            Self::Runs => Icon::Start
                .glyph(theme.muted)
                .size(px(12.))
                .into_any_element(),
            Self::EditOnly => div()
                .flex_none()
                .text_size(px(metrics::CAPTION))
                .text_color(rgb(theme.muted))
                .child(locale.label(self.short()))
                .into_any_element(),
        }
    }

    /// The line under a step's name in Properties.
    pub(in crate::studio) fn line(self, theme: Theme, locale: Locale) -> Stateful<Div> {
        let text = locale.label(self.sentence());
        let icon = match self {
            Self::Runs => Icon::Start,
            Self::EditOnly => Icon::Info,
        };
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
            .child(icon.glyph(theme.muted).size(px(12.)).flex_none().mt(px(2.)))
            .child(div().min_w_0().flex_1().child(text))
    }
}
