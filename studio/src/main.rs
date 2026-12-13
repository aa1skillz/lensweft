#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod catalog;
pub mod csv_preview;
mod graph;
mod input;
mod model;
mod studio;
pub mod style;
mod ui;
mod workbench;

use gpui::{
    App, AppContext, Bounds, TaskExt, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use studio::Studio;

fn main() {
    gpui_platform::application()
        .with_assets(style::Assets)
        .run(|cx: &mut App| {
            studio::bind_keys(cx);
            input::bind_keys(cx);
            let bounds = Bounds::centered(None, size(px(1320.), px(820.)), cx);
            let source = studio::preferences::Store::local();
            let mut options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Lensweft Studio".into()),
                    appears_transparent: false,
                    traffic_light_position: None,
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(640.), px(430.))),
                app_id: Some("com.lensweft.studio".into()),
                ..Default::default()
            };
            studio::preferences::placement::configure(&mut options, &source, cx);
            cx.open_window(options, move |window, cx| {
                cx.new(|cx| Studio::with_preferences(window, cx, source))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
