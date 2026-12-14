// Workspace preferences are independent of the workflow and its command history.
use super::{Studio, button_base, preferences::Access, toggled};
use crate::catalog::Msg;
use crate::{
    catalog::Locale,
    style::{PRIMARY, PRIMARY_HOVER, PRIMARY_TEXT, Theme, metrics},
};
use gpui::{Context, FocusHandle, FontWeight, MouseButton, Role, Window, div, prelude::*, px, rgb};

#[derive(Clone, Copy)]
enum Choice {
    Language(Locale),
    Dark(bool),
    Comfortable(bool),
    Cancel,
    Apply,
    Recover,
}

// Languages lead the keyboard order. The trailing actions stay stable
// relative to the last language, including the optional recovery action.
const THEME: usize = Locale::ALL.len();
const DENSITY: usize = THEME + 2;
pub(super) const CANCEL: usize = DENSITY + 2;
const APPLY: usize = CANCEL + 1;
pub(super) const RECOVER: usize = APPLY + 1;

fn choice(index: usize) -> Choice {
    match index {
        THEME => Choice::Dark(false),
        DENSITY => Choice::Comfortable(false),
        CANCEL => Choice::Cancel,
        APPLY => Choice::Apply,
        RECOVER => Choice::Recover,
        n if n == THEME + 1 => Choice::Dark(true),
        n if n == DENSITY + 1 => Choice::Comfortable(true),
        n => Choice::Language(Locale::ALL[n]),
    }
}

pub(super) struct Settings {
    restore: FocusHandle,
    pub(super) controls: Vec<FocusHandle>,
    locale: Locale,
    dark: bool,
    comfortable: bool,
}

impl Studio {
    pub(super) fn row_height(&self) -> f32 {
        if self.comfortable {
            metrics::ROW_COMFORTABLE
        } else {
            metrics::ROW_COMPACT
        }
    }

    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.library_search.is_composing(cx)
            || self.file_busy
            || self.property.is_some()
            || self.picker.is_some()
            || self.palette.is_some()
            || self.menu.is_some()
            || self.settings.is_some()
        {
            return;
        }
        self.cancel_resize();
        cx.stop_active_drag(window);
        let restore = if self.view_trigger.is_focused(window) {
            self.view_trigger.clone()
        } else {
            self.settings_trigger.clone()
        };
        let count = RECOVER + usize::from(self.preference_access() == Access::Corrupt);
        let controls: Vec<_> = (0..count).map(|_| cx.focus_handle()).collect();
        window.focus(&controls[self.locale.index()], cx);
        self.settings = Some(Settings {
            restore,
            controls,
            locale: self.locale,
            dark: self.dark,
            comfortable: self.comfortable,
        });
        cx.notify();
    }

    pub(super) fn close_settings(
        &mut self,
        apply: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(settings) = self.settings.take() else {
            return;
        };
        if apply {
            let changed = (self.locale, self.dark, self.comfortable)
                != (settings.locale, settings.dark, settings.comfortable);
            self.locale = settings.locale;
            self.comfortable = settings.comfortable;
            self.apply_theme(settings.dark, cx);
            if changed {
                self.save_preferences(true);
            }
        }
        window.focus(&settings.restore, cx);
        cx.notify();
    }

    pub(super) fn choose_focused_setting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self
            .settings
            .as_ref()
            .and_then(|s| s.controls.iter().position(|f| f.is_focused(window)))
        {
            self.choose_setting(index, window, cx);
        }
    }

    fn choose_setting(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = &mut self.settings else {
            return;
        };
        window.focus(&settings.controls[index], cx);
        match choice(index) {
            Choice::Language(locale) => settings.locale = locale,
            Choice::Dark(dark) => settings.dark = dark,
            Choice::Comfortable(value) => settings.comfortable = value,
            Choice::Recover => {
                self.close_settings(false, window, cx);
                self.reset_preferences(window, cx);
                return;
            }
            Choice::Cancel => return self.close_settings(false, window, cx),
            Choice::Apply => return self.close_settings(true, window, cx),
        }
        cx.notify();
    }

    pub(super) fn appearance(
        &self,
        settings: &Settings,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = self.locale;
        let title = locale.label(Msg::AppearanceTitle);
        let control = |index: usize, label: &'static str| {
            let active = match choice(index) {
                Choice::Language(value) => Some(settings.locale == value),
                Choice::Dark(value) => Some(settings.dark == value),
                Choice::Comfortable(value) => Some(settings.comfortable == value),
                Choice::Cancel | Choice::Apply | Choice::Recover => None,
            };
            button_base(theme, ("appearance", index))
                .track_focus(&settings.controls[index])
                .aria_label(label)
                .justify_center()
                .w(px(148.))
                .border_color(rgb(theme.control_outline))
                .hover(move |style| {
                    style.bg(rgb(if matches!(choice(index), Choice::Apply) {
                        PRIMARY_HOVER
                    } else {
                        theme.hover
                    }))
                })
                .when_some(active, |item, selected| {
                    item.aria_toggled(toggled(selected)).when(selected, |item| {
                        item.bg(rgb(theme.selection))
                            .border_color(rgb(theme.accent))
                            .child(crate::style::Icon::Check.glyph(theme.accent))
                    })
                })
                .when(matches!(choice(index), Choice::Apply), |item| {
                    item.bg(rgb(PRIMARY)).text_color(rgb(PRIMARY_TEXT))
                })
                .child(label)
                .on_click(
                    cx.listener(move |this, _, window, cx| this.choose_setting(index, window, cx)),
                )
        };
        let row = |label: &'static str, index, first, second: Option<&'static str>| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .flex_none()
                .child(div().flex_1().child(label))
                .child(control(index, first))
                .when_some(second, |row, name| row.child(control(index + 1, name)))
        };
        let dialog = div()
            .id("appearance-dialog")
            .role(Role::Dialog)
            .aria_label(title)
            .flex()
            .flex_col()
            .w(px(520.))
            .max_w_full()
            .max_h_full()
            .bg(rgb(theme.workspace))
            .border_1()
            .border_color(rgb(theme.control_outline))
            .rounded(px(metrics::DIALOG_RADIUS))
            .shadow_lg()
            .child(
                div()
                    .flex_none()
                    .p_4()
                    .text_size(px(metrics::HEADING))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                div()
                    .id("appearance-options")
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .px_4()
                    .py_2()
                    .children(Locale::ALL.chunks(2).enumerate().map(|(i, choices)| {
                        row(
                            if i == 0 {
                                locale.label(Msg::Language)
                            } else {
                                ""
                            },
                            i * 2,
                            choices[0].name(),
                            choices.get(1).copied().map(Locale::name),
                        )
                    }))
                    .child(row(
                        locale.label(Msg::Theme),
                        THEME,
                        locale.label(Msg::Light),
                        Some(locale.label(Msg::Dark)),
                    ))
                    .child(row(
                        locale.label(Msg::Density),
                        DENSITY,
                        locale.label(Msg::Compact),
                        Some(locale.label(Msg::Comfortable)),
                    ))
                    .child(
                        div()
                            .text_color(rgb(theme.muted))
                            .child(locale.label(self.preference_access().notice())),
                    )
                    .when(self.preference_access() == Access::Corrupt, |d| {
                        d.child(control(RECOVER, locale.label(Msg::PrefsRecover)).w_full())
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_end()
                    .gap_2()
                    .p_4()
                    .child(control(CANCEL, locale.label(Msg::Cancel)))
                    .child(control(APPLY, locale.label(Msg::Apply))),
            );
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(dialog)
    }
}
