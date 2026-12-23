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
use gpui::{Context, FontWeight, KeyDownEvent, Modifiers, Role, div, point, prelude::*, px, rgb};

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
        let advice_page_owner =
            (preview.is_some() && !in_lab).then(|| settings.controls[PREVIEW_CANCEL].clone());
        let advice_paging_hint = locale.label(Msg::Source(
            "Read the preview advice with Page Up and Page Down.",
            "Dùng Page Up và Page Down để đọc hết hướng dẫn xem thử.",
        ));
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
        let footer = crate::ui::dialog::footer().p_3();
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
                        .debug_selector(|| "run-preview-advice".into())
                        .text_color(rgb(theme.muted))
                        .child(locale.label(Msg::RunPresentationAdvice)),
                );
            footer
                .child(
                    crate::ui::dialog::secondary(
                        theme,
                        control(
                            "run-preview-cancel",
                            PREVIEW_CANCEL,
                            locale.label(Msg::Cancel),
                            None,
                            false,
                            Role::Button,
                        ),
                    )
                    .when(!in_lab, |d| {
                        d.aria_description(advice_paging_hint)
                            .aria_keyshortcuts("PageUp PageDown")
                            .tooltip(super::commands::tip(theme, advice_paging_hint))
                    }),
                )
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
                .when_some(settings.execution_back(), |d, to| {
                    d.flex_wrap().child(self.workspace_back_button(
                        to,
                        &settings.controls[WORKSPACE_BACK],
                        theme,
                        cx,
                    ))
                })
                .child(crate::ui::dialog::secondary(
                    theme,
                    control(
                        "run-setting-cancel",
                        CANCEL,
                        locale.label(Msg::Cancel),
                        None,
                        false,
                        Role::Button,
                    ),
                ))
                .child(crate::ui::dialog::primary_with_hover(
                    theme,
                    control(
                        "run-setting-apply",
                        APPLY,
                        locale.label(Msg::Apply),
                        None,
                        true,
                        Role::Button,
                    ),
                ))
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
        .when_some(advice_page_owner, |dialog, painted| {
            dialog.capture_key_down(
                cx.listener(move |studio, event: &KeyDownEvent, window, cx| {
                    let down = match event.keystroke.key.as_str() {
                        "pagedown" => true,
                        "pageup" => false,
                        _ => return,
                    };
                    if event.keystroke.modifiers != Modifiers::default()
                        || !painted.is_focused(window)
                        || !painted.is_rendered(window)
                    {
                        return;
                    }
                    let Some(settings) = studio.settings.as_ref().filter(|settings| {
                        settings.run.preview.is_some()
                            && !settings.is_lab_run()
                            && settings.controls.get(PREVIEW_CANCEL) == Some(&painted)
                    }) else {
                        return;
                    };

                    // Keep focus on the fixed Cancel footer, outside the scroller.
                    // Only the current passive advice viewport moves; no draft,
                    // preference, trial choice, modal navigation, or command changes.
                    let scroll = &settings.scroll;
                    let clip = scroll.bounds();
                    if clip.size.height <= px(0.) {
                        return;
                    }
                    let before = scroll.offset();
                    let page = (clip.size.height - px(18.)).max(px(1.));
                    let travel = if down { -page } else { page };
                    let y = (before.y + travel).clamp(-scroll.max_offset().y, px(0.));
                    if y != before.y {
                        scroll.set_offset(point(before.x, y));
                        window.refresh();
                    }
                    cx.stop_propagation();
                }),
            )
        })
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

#[cfg(all(test, target_os = "linux"))]
mod passive_advice_tests {
    use super::*;
    use crate::catalog::Locale;
    use gpui::{
        Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, size,
    };

    fn frame(test: &mut VisualTestContext) {
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
    }

    #[gpui::test]
    fn compact_vi_passive_preview_pages_all_advice_without_moving_cancel(cx: &mut TestAppContext) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(352.), px(320.)));
        studio.update_in(test, |s, w, c| {
            s.locale = Locale::Vi;
            s.apply_theme(true, c);
            w.activate_window();
            w.focus(&s.search_trigger, c);
        });
        frame(test);
        let stable = studio.read_with(test, |s, _| {
            let draft = s.document.editable().unwrap();
            (draft.workflow_bytes(), draft.editor().history_state())
        });

        test.simulate_keystrokes("ctrl-k");
        test.simulate_input("settings.execution");
        test.simulate_keystrokes("enter");
        frame(test);
        assert!(test.debug_bounds("execution-settings-dialog").is_some());
        test.simulate_keystrokes("tab tab tab enter");
        frame(test);
        assert!(test.debug_bounds("run-presentation-preview").is_some());
        test.simulate_keystrokes("tab tab tab");
        frame(test);

        let (caller, body, opener) = test.update(|w, c| {
            let s = studio.read(c);
            let settings = s.settings.as_ref().unwrap();
            let handle = &settings.controls[PREVIEW_CANCEL];
            assert!(handle.is_focused(w) && handle.is_rendered(w));
            assert!(!settings.is_lab_run());
            assert!(settings.run.preview.is_some());
            (
                handle.clone(),
                settings.scroll.bounds(),
                s.search_trigger.clone(),
            )
        });
        let cancel = test
            .debug_bounds("run-preview-cancel")
            .expect("SETUP: fixed Cancel painted");
        let dialog = test
            .debug_bounds("run-presentation-preview")
            .expect("SETUP: passive Preview painted");
        assert!(
            dialog.contains(&cancel.center()) && cancel.center().y >= body.bottom(),
            "SETUP: Cancel is in the fixed footer outside the scrolling body",
        );

        let wheel = |test: &mut VisualTestContext, delta: f32| {
            test.simulate_event(ScrollEvent {
                position: body.center(),
                modifiers: Modifiers::default(),
                delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
                ..Default::default()
            });
            frame(test);
        };
        let advice = |test: &mut VisualTestContext| {
            test.debug_bounds("run-preview-advice")
                .expect("SETUP: existing localized advice must be painted")
        };
        let offset = |test: &mut VisualTestContext| {
            studio.read_with(test, |s, _| s.settings.as_ref().unwrap().scroll.offset())
        };
        wheel(test, 800.);
        let initial = offset(test);
        let initial_advice = advice(test);
        let clipped = initial_advice.bottom() - body.bottom();
        assert!(
            initial.y == px(0.) && clipped > px(2.) && clipped < body.size.height - px(18.),
            "SETUP: actual advice tail clips by {clipped:?} at the top and fits one page advance",
        );
        // Confirm that this isn't a static/unreachable clipping bug: ordinary
        // wheel scrolling reaches the existing exact paragraph in place.
        wheel(test, -800.);
        assert!(
            offset(test).y < initial.y - px(2.) && advice(test).bottom() <= body.bottom() + px(1.),
            "SETUP: existing mouse scroll must reveal the same advice tail",
        );
        assert_eq!(test.debug_bounds("run-preview-cancel"), Some(cancel));
        wheel(test, 800.);
        assert_eq!(offset(test), initial);

        test.simulate_keystrokes("shift-pagedown");
        frame(test);
        assert_eq!(offset(test), initial);
        test.simulate_keystrokes("pagedown");
        frame(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let settings = s.settings.as_ref().unwrap();
            assert_eq!(settings.controls.get(PREVIEW_CANCEL), Some(&caller));
            assert!(caller.is_focused(w) && caller.is_rendered(w));
            let trial = settings.run.preview.as_ref().unwrap();
            assert!(trial.mode.is_none() && !trial.remember);
            assert_eq!(s.run_presentation_preference(), PresentationPreference::Ask);
            assert!(s.lab_run.is_none() && s.live_presentation.is_none());
            assert!(s.wave_k_observation.is_none() && s.floating_window_id(c).is_none());
            let draft = s.document.editable().unwrap();
            assert_eq!(
                (draft.workflow_bytes(), draft.editor().history_state()),
                stable
            );
        });
        let viewed = advice(test);
        let moved = offset(test);
        assert_eq!(test.debug_bounds("run-preview-cancel"), Some(cancel));
        assert!(
            moved.y < initial.y - px(2.) && viewed.bottom() <= body.bottom() + px(1.),
            "PASSIVE_PREVIEW_ADVICE_TAIL_NOT_REACHABLE_BY_KEYBOARD: before={initial_advice:?}, after={viewed:?}, body={body:?}, offset={moved:?}",
        );

        test.simulate_keystrokes("pageup");
        frame(test);
        assert_eq!(offset(test), initial);
        assert_eq!(test.debug_bounds("run-preview-cancel"), Some(cancel));
        assert_eq!(advice(test), initial_advice);
        test.simulate_keystrokes("enter");
        frame(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let settings = s.settings.as_ref().unwrap();
            assert!(settings.run.preview.is_none() && settings.controls[PREVIEW].is_focused(w));
        });
        test.simulate_keystrokes("escape");
        frame(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.settings.is_none() && opener.is_focused(w));
            assert_eq!(s.run_presentation_preference(), PresentationPreference::Ask);
        });
    }
}
