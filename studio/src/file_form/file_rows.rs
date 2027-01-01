//! The ordered paths chosen in Browse. The typed literal owns the saved format.
use super::*;
use crate::ui::parts::{Button, Density, Parts, State};

#[derive(Default)]
pub(super) struct FileRows {
    controls: Vec<[FocusHandle; 3]>,
}

#[derive(Clone, Copy)]
enum Edit {
    Up,
    Down,
    Remove,
}

impl Edit {
    const ALL: [Self; 3] = [Self::Up, Self::Down, Self::Remove];

    fn button(self) -> (&'static str, Msg, &'static str) {
        match self {
            Self::Up => ("up", Msg::Source("Move up", "Đưa lên"), "↑"),
            Self::Down => ("down", Msg::Source("Move down", "Đưa xuống"), "↓"),
            Self::Remove => ("remove", Msg::Source("Remove", "Bỏ tệp"), "×"),
        }
    }

    fn available(self, index: usize, len: usize) -> bool {
        match self {
            Self::Up => index > 0,
            Self::Down => index + 1 < len,
            Self::Remove => true,
        }
    }
}

impl FileRows {
    pub(super) fn resize(&mut self, len: usize, cx: &App) {
        self.controls.resize_with(len, || {
            std::array::from_fn(|_| cx.focus_handle().tab_stop(true))
        });
    }
}

impl PathBrowse {
    pub(in crate::studio::file_form) fn has_file_rows(&self, field: usize) -> bool {
        one_field::lists()
            && self.rows[field]
                .as_ref()
                .is_some_and(|browse| browse.files.is_some())
    }

    pub(in crate::studio::file_form) fn file_controls(
        &self,
        field: usize,
    ) -> impl Iterator<Item = &FocusHandle> {
        self.rows[field]
            .as_ref()
            .filter(|_| one_field::lists())
            .and_then(|browse| browse.files.as_ref())
            .into_iter()
            .flat_map(|files| {
                files.controls.iter().enumerate().flat_map(|(index, keys)| {
                    Edit::ALL
                        .into_iter()
                        .zip(keys)
                        .filter_map(move |(edit, key)| {
                            edit.available(index, files.controls.len()).then_some(key)
                        })
                })
            })
    }
}

impl Studio {
    pub(in crate::studio::file_form) fn file_rows(
        &self,
        form: &BindingForm,
        field: usize,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if !form.path_browse.has_file_rows(field) {
            return None;
        }
        let browse = form.path_browse.rows[field].as_ref()?;
        let files = browse.files.as_ref()?;
        let raw = form.rows[field].literal()?.read(cx).value();
        let paths: Vec<String> = serde_json::from_str(raw).unwrap_or_default();
        let locale = self.locale;
        let parts = Parts::new(theme, Density::Compact);
        let mut list = div()
            .id(("chosen-files", field))
            .role(Role::List)
            .flex()
            .flex_col()
            .gap_1()
            .child(self.path_browse_button(form, field, theme, cx)?)
            .children(form.path_browse.note(field, theme));
        for (index, (path, keys)) in paths.into_iter().zip(&files.controls).enumerate() {
            let name: SharedString = path.replace(['\n', '\r', '\t'], " ").into();
            let mut row = div()
                .id(("chosen-file", index))
                .debug_selector(move || format!("chosen-file-{index}"))
                .role(Role::ListItem)
                .aria_label(path.clone())
                .flex()
                .items_center()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .tooltip(super::super::super::commands::tip(theme, &path))
                        .child(name),
                );
            for (edit, key) in Edit::ALL.into_iter().zip(keys) {
                let (id, words, glyph) = edit.button();
                let label = locale.label(words);
                let enabled = edit.available(index, files.controls.len());
                let click = key.clone();
                let keyboard = key.clone();
                let parts = if enabled {
                    parts
                } else {
                    parts.state(State::Disabled(label))
                };
                let button = parts
                    .action(key, Button::Icon, format!("{label} · {path}"))
                    .debug_selector(move || format!("chosen-file-{id}-{index}"))
                    .flex_none()
                    .child(glyph)
                    .tooltip(super::super::super::commands::tip(theme, label))
                    .when(enabled, |button| {
                        button
                            .track_focus(key)
                            .key_context("ActivateChoice")
                            .on_action(cx.listener(move |this, _: &ActivateChoice, w, cx| {
                                this.edit_file_rows(field, edit, &keyboard, w, cx);
                            }))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.edit_file_rows(field, edit, &click, w, cx);
                            }))
                    });
                row = row.child(
                    div()
                        .relative()
                        .flex_none()
                        .child(button)
                        .children(form.exact_control_reveal(key)),
                );
            }
            list = list.child(row);
        }
        Some(list.into_any_element())
    }

    fn edit_file_rows(
        &mut self,
        field: usize,
        edit: Edit,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_busy || !painted.is_rendered(window) {
            return;
        }
        let Some(form) = self.open_binding_form() else {
            return;
        };
        let Some(input) = form.rows.get(field).and_then(Row::literal).cloned() else {
            return;
        };
        let Some(browse) = form.path_browse.rows[field].as_mut() else {
            return;
        };
        let Some(files) = browse.files.as_mut() else {
            return;
        };
        let Some(index) = files
            .controls
            .iter()
            .position(|keys| &keys[edit as usize] == painted)
        else {
            return;
        };
        let Ok(mut paths) = serde_json::from_str::<Vec<String>>(input.read(cx).value()) else {
            return;
        };
        if paths.len() != files.controls.len() || !edit.available(index, paths.len()) {
            return;
        }
        let focus = match edit {
            Edit::Remove => {
                paths.remove(index);
                files.controls.remove(index);
                files
                    .controls
                    .get(index.min(paths.len().saturating_sub(1)))
                    .map_or_else(
                        || browse.focus.clone(),
                        |keys| keys[Edit::Remove as usize].clone(),
                    )
            }
            Edit::Up | Edit::Down => {
                let to = if matches!(edit, Edit::Up) {
                    index - 1
                } else {
                    index + 1
                };
                paths.swap(index, to);
                files.controls.swap(index, to);
                if edit.available(to, paths.len()) {
                    painted.clone()
                } else {
                    let other = if matches!(edit, Edit::Up) {
                        Edit::Down
                    } else {
                        Edit::Up
                    };
                    files.controls[to][other as usize].clone()
                }
            }
        };
        let raw = serde_json::to_string(&paths).expect("paths are strings");
        input.update(cx, |input, cx| input.restore_value(&raw, window, cx));
        form.path_browse.note = None;
        window.focus(&focus, cx);
        form.reveal_focus(window, cx);
        if let Some(picker) = &mut self.picker {
            picker.error = None;
        }
        cx.notify();
    }
}
