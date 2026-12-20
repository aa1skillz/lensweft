//! FC-02 presentation preferences and a non-launching preview.
//! No workflow identity, grants, dispatch, or native window ownership.
use super::{
    Studio, button, button_base,
    settings::{Settings, dialog_shell},
    toggled,
};
use crate::{
    catalog::Msg,
    style::{Icon, PRIMARY, PRIMARY_HOVER, PRIMARY_TEXT, Theme, metrics},
};
use gpui::{Context, FontWeight, Role, div, prelude::*, px, rgb};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum PresentationPreference {
    #[default]
    Ask,
    Visible,
    Hidden,
}

impl PresentationPreference {
    pub(super) const ALL: [Self; 3] = [Self::Ask, Self::Visible, Self::Hidden];

    pub(super) fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.key() == key)
    }

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Visible => "visible",
            Self::Hidden => "hidden",
        }
    }

    pub(super) fn index(self) -> usize {
        match self {
            Self::Ask => 0,
            Self::Visible => 1,
            Self::Hidden => 2,
        }
    }

    fn label(self) -> Msg {
        match self {
            Self::Ask => Msg::RunPresentationAsk,
            Self::Visible => Msg::RunPresentationVisible,
            Self::Hidden => Msg::RunPresentationHidden,
        }
    }
}

pub(super) const PREVIEW: usize = PresentationPreference::ALL.len();
pub(super) const CANCEL: usize = PREVIEW + 1;
pub(super) const APPLY: usize = CANCEL + 1;
pub(super) const WORKSPACE_BACK: usize = APPLY + 1;
pub(super) const REMEMBER: usize = 2;
pub(super) const PREVIEW_CANCEL: usize = REMEMBER + 1;
#[cfg(test)]
pub(super) const LAB_CONFIRM: usize = PREVIEW_CANCEL + 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RunPresentation {
    Hidden,
    Visible,
}

#[derive(Default)]
pub(super) struct Preview {
    pub(super) mode: Option<RunPresentation>,
    pub(super) remember: bool,
}

pub(super) struct RunSettings {
    pub(super) default: PresentationPreference,
    pub(super) preview: Option<Preview>,
}

impl Studio {
    pub(super) fn execution_settings_dialog(
        &self,
        settings: &Settings,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = self.locale;
        let preview = settings.run.preview.as_ref();
        let in_lab = settings.is_lab_run();
        let title = locale.label(if in_lab {
            Msg::RunPresentationLabTitle
        } else if preview.is_some() {
            Msg::RunPresentationPreview
        } else {
            Msg::RunPresentationSettings
        });
        let control = |id: &'static str, index, label, active, primary, on_action_role: Role| {
            button_base(theme, id)
                .debug_selector(move || id.into())
                .role(on_action_role)
                .track_focus(&settings.controls[index])
                .aria_label(label)
                .border_color(rgb(theme.control_outline))
                .hover(move |style| {
                    style.bg(rgb(if primary { PRIMARY_HOVER } else { theme.hover }))
                })
                .h_auto()
                .min_h(px(metrics::BUTTON))
                .px_2()
                .py_1()
                .child(div().min_w_0().child(label))
                .when_some(active, |d, active| {
                    d.aria_toggled(toggled(active)).when(active, |d| {
                        d.bg(rgb(theme.selection))
                            .border_color(rgb(theme.accent))
                            .child(Icon::Check.glyph(theme.accent))
                    })
                })
                .when(primary, |d| {
                    d.bg(rgb(PRIMARY))
                        .text_color(rgb(PRIMARY_TEXT))
                        .focus_visible(move |d| theme.primary_focus_ring(d))
                })
                .on_click(cx.listener(move |this, _, w, c| this.choose_setting(index, w, c)))
        };
        let mut choices = div()
            .id("run-presentation-choices")
            .track_scroll(&settings.scroll)
            .overflow_y_scroll()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .py_1();
        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap_2()
            .flex_none()
            .p_3();
        let footer = if let Some(preview) = preview {
            for (index, (id, mode, label)) in [
                (
                    "run-preview-hidden",
                    RunPresentation::Hidden,
                    Msg::RunPresentationWithController,
                ),
                (
                    "run-preview-visible",
                    RunPresentation::Visible,
                    Msg::RunPresentationInStudio,
                ),
            ]
            .into_iter()
            .enumerate()
            {
                choices = choices.child(control(
                    id,
                    index,
                    locale.label(label),
                    Some(preview.mode == Some(mode)),
                    false,
                    Role::RadioButton,
                ));
            }
            choices = choices
                .child(control(
                    "run-preview-remember",
                    REMEMBER,
                    locale.label(Msg::RunPresentationRemember),
                    Some(preview.remember),
                    false,
                    Role::CheckBox,
                ))
                .child(
                    div()
                        .text_color(rgb(theme.muted))
                        .child(locale.label(Msg::RunPresentationAdvice)),
                );
            footer
                .child(control(
                    "run-preview-cancel",
                    PREVIEW_CANCEL,
                    locale.label(Msg::Cancel),
                    None,
                    false,
                    Role::Button,
                ))
                // No framework action or focus handle is supplied. A preview
                // cannot launch, create a controller, or consume a preference.
                .when(!in_lab, |d| {
                    d.child(
                        div()
                            .id("run-preview-unavailable")
                            .debug_selector(|| "run-preview-unavailable".into())
                            .text_color(rgb(theme.muted))
                            .child(locale.label(Msg::RunPresentationUnavailable)),
                    )
                })
                .when(in_lab, |d| {
                    #[cfg(test)]
                    if preview.mode.is_some() {
                        return d.child(control(
                            "run-lab-confirm",
                            LAB_CONFIRM,
                            locale.label(Msg::RunPresentationLabConfirm),
                            None,
                            true,
                            Role::Button,
                        ));
                    }
                    d.child(
                        div()
                            .text_color(rgb(theme.muted))
                            .child(locale.label(Msg::RunPresentationLabSelect)),
                    )
                })
        } else {
            for (id, value) in [
                ("run-setting-ask", PresentationPreference::Ask),
                ("run-setting-visible", PresentationPreference::Visible),
                ("run-setting-hidden", PresentationPreference::Hidden),
            ] {
                choices = choices.child(control(
                    id,
                    value.index(),
                    locale.label(value.label()),
                    Some(settings.run.default == value),
                    false,
                    Role::RadioButton,
                ));
            }
            choices = choices
                .child(
                    button(theme, "run-setting-preview")
                        .debug_selector(|| "run-setting-preview".into())
                        .track_focus(&settings.controls[PREVIEW])
                        .aria_label(locale.label(Msg::RunPresentationPreview))
                        .px_2()
                        .child(locale.label(Msg::RunPresentationPreview))
                        .on_click(cx.listener(|this, _, w, c| this.choose_setting(PREVIEW, w, c))),
                )
                .child(
                    div()
                        .text_color(rgb(theme.muted))
                        .child(locale.label(self.preference_access().notice())),
                );
            footer
                .child(control(
                    "run-setting-cancel",
                    CANCEL,
                    locale.label(Msg::Cancel),
                    None,
                    false,
                    Role::Button,
                ))
                .child(control(
                    "run-setting-apply",
                    APPLY,
                    locale.label(Msg::Apply),
                    None,
                    true,
                    Role::Button,
                ))
                .when_some(settings.execution_back(), |d, to| {
                    d.flex_wrap().child(self.workspace_back_button(
                        to,
                        &settings.controls[WORKSPACE_BACK],
                        theme,
                        cx,
                    ))
                })
        };

        dialog_shell(
            if in_lab {
                "run-lab-dialog"
            } else if preview.is_some() {
                "run-presentation-preview"
            } else {
                "execution-settings-dialog"
            },
            title,
            theme,
        )
        .child(
            div()
                .px_3()
                .pt_3()
                .pb_1()
                .flex_none()
                .child(
                    div()
                        .text_size(px(metrics::HEADING))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    div()
                        .text_color(rgb(theme.muted))
                        .child(locale.label(if in_lab {
                            Msg::RunPresentationLabHint
                        } else if preview.is_some() {
                            Msg::RunPresentationPreviewHint
                        } else {
                            Msg::RunPresentationDefault
                        })),
                ),
        )
        .child(choices)
        .child(footer)
    }
}
