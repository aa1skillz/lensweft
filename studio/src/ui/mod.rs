//! Studio owns picker commands and draft state. HeroGPUI edits the search query only.
use crate::{
    catalog::Locale,
    style::{Theme, metrics},
};
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, IntoElement, Subscription, px, rgb,
};
use herogpui_components::{Input, InputState};
use herogpui_theme::{Theme as HeroTheme, ThemeProvider};

pub fn apply_theme(dark: bool, cx: &mut App) {
    let (base, colors) = if dark {
        (HeroTheme::dark(), Theme::DARK)
    } else {
        (HeroTheme::light(), Theme::LIGHT)
    };
    let theme = HeroTheme::builder("lensweft", base)
        .background(rgb(colors.workspace).into())
        .foreground(rgb(colors.ink).into())
        .accent(rgb(colors.accent).into())
        .focus(rgb(colors.focus).into())
        .field(rgb(colors.canvas).into(), rgb(colors.ink).into())
        .field_border(rgb(colors.control_outline).into())
        .field_placeholder(rgb(colors.muted).into())
        .field_radius(px(metrics::CONTROL_RADIUS))
        .build();
    if cx.has_global::<ThemeProvider>() {
        herogpui_theme::set_theme(theme, cx);
    } else {
        ThemeProvider::init_with(theme, cx);
    }
}

pub struct ActionSearch {
    state: Entity<InputState>,
    _watch: Subscription,
}

impl ActionSearch {
    pub fn new<T: 'static>(cx: &mut Context<T>) -> Self {
        let state = cx.new(|cx| InputState::new(cx));
        let watch = cx.observe(&state, |_, _, cx| cx.notify());
        Self {
            state,
            _watch: watch,
        }
    }

    pub fn field(&self, locale: Locale) -> impl IntoElement + use<> {
        let label = locale.label(["Search actions", "Tìm kiếm hành động"]);
        Input::new(&self.state)
            .accessibility_id("lensweft.action-picker.search")
            .aria_label(label)
            .placeholder(label)
            .full_width()
            .height(px(metrics::BUTTON))
            .text_size(px(metrics::BODY))
            .radius(px(metrics::CONTROL_RADIUS))
    }

    pub fn value<'a>(&self, cx: &'a App) -> &'a str {
        self.state.read(cx).value()
    }

    pub fn is_composing(&self, cx: &App) -> bool {
        self.state.read(cx).is_composing()
    }

    #[cfg(test)]
    pub fn selection(&self, cx: &App) -> Option<(usize, usize)> {
        self.state.read(cx).selection()
    }
}

impl Focusable for ActionSearch {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.focus_handle(cx)
    }
}
