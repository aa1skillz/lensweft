#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod catalog;
#[path = "ui/code_editor.rs"]
pub mod code_editor;
#[cfg(test)]
mod dv21_preview_test;
pub mod floating_controller;
mod graph;
#[cfg(test)]
mod import_disclosure_test;
mod input;
mod invoice;
#[path = "ui/value_preview.rs"]
pub mod value_preview;
pub mod inspection {
    include!("ui/inspection.rs");
    impl Inspection {
        pub(crate) fn selected_id(&self, cx: &App) -> Option<u64> {
            selected(self.0.read(cx))
        }

        pub(crate) fn restore_selected_id(&self, id: u64, cx: &mut App) {
            self.0.update(cx, |state, cx| restore(state, Some(id), cx));
        }

        pub(crate) fn watch<T: 'static>(&self, cx: &mut Context<T>) -> gpui::Subscription {
            cx.observe(&self.0, |_, _, cx| cx.notify())
        }

        #[cfg(all(test, target_os = "linux"))]
        pub(crate) fn check_csv_fixture(&self, cx: &gpui::App) {
            let grid = self.0.read(cx).delegate();
            assert_eq!(
                grid.sample.rows.iter().map(|r| r.id).collect::<Vec<_>>(),
                [2, 4, 5]
            );
            assert!(grid.label(0, 0) == "\"007\"" && grid.label(0, 1) == "\"Đỗ, An\"");
            assert!(grid.sample.headers[2].0 == "•••");
            assert!(grid.sample.rows.iter().all(|r| r.cells[2].is_none()));
            assert!(grid.tsv(0).is_none());
        }
    }
    include!("ui/inspection_heading_tests.rs");
}
mod model;
mod run_log;
mod saved_date_parse;
mod script;
mod studio;
pub mod style;
mod today;
mod ui;
pub use ui::parts;
mod wave_k_presentation;
mod workbench;

use gpui::{
    App, AppContext, Bounds, TaskExt, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use studio::Studio;

fn main() {
    // A script of a workflow runs in its own process, which is this program.
    lensweft_script::worker_if_asked();
    gpui_platform::application()
        .with_assets(style::Assets)
        .run(|cx: &mut App| {
            if std::env::args_os().skip(1).eq(["--invoice-demo"]) {
                gpui_component::init(cx);
                inspection::project_theme(false, cx);
                cx.on_window_closed(|cx, _| cx.quit()).detach();
                cx.open_window(
                    WindowOptions {
                        titlebar: Some(TitlebarOptions {
                            title: Some("Lensweft Studio · Preview 7 · B02".into()),
                            ..Default::default()
                        }),
                        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                            None,
                            size(px(940.), px(620.)),
                            cx,
                        ))),
                        window_min_size: Some(size(px(800.), px(460.))),
                        ..Default::default()
                    },
                    |window, cx| cx.new(|cx| invoice::InvoiceDemo::new(window, cx)),
                )
                .detach_and_log_err(cx);
                return;
            }
            ui::init_studio_kit(cx);
            studio::bind_keys(cx);
            input::bind_keys(cx);
            ui::prompt::install(cx);
            let bounds = Bounds::centered(None, size(px(1320.), px(820.)), cx);
            let mut options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Lensweft Studio".into()),
                    // The bar holds the window buttons there.
                    appears_transparent: studio::window_frame::OWN_FRAME,
                    traffic_light_position: None,
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(640.), px(430.))),
                app_id: Some("com.lensweft.studio".into()),
                ..Default::default()
            };
            let preferences = studio::preferences::StartupRead::local(&mut options, cx);
            // Show Home while a workflow passed on the command line is read.
            let file = std::env::args_os().nth(1).map(std::path::PathBuf::from);
            cx.open_window(options, move |window, cx| {
                cx.new(|cx| {
                    let mut studio = Studio::with_defaults(window, cx);
                    studio.start_preferences(preferences, window, cx);
                    match file {
                        Some(path) => studio.start_with(path, window, cx),
                        None => studio.start_at_home(window, cx),
                    }
                    studio
                })
            })
            .detach_and_log_err(cx);
            #[cfg(feature = "devtools")]
            gpui_devtools::init_with(
                gpui_devtools::Config::default().key_binding(Some("ctrl-alt-i")),
                cx,
            );
            cx.activate(true);
        });
}
