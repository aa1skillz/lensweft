//! The ordered paths chosen in Browse. The typed literal owns the saved format.
use super::*;
use crate::ui::{
    form_controls::file_stage,
    parts::{Button, Density, Parts, State},
};
use lensweft_wait::{Deadline, StopSignal};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

#[derive(Default)]
pub(super) struct FileRows {
    controls: Vec<[FocusHandle; 3]>,
    admitted: HashSet<String>,
    pages: HashMap<String, usize>,
    inspection: Option<Inspection>,
}

struct Inspection {
    token: Rc<()>,
    stop: StopSignal,
}

impl Drop for Inspection {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

pub(super) fn counted(
    locale: Locale,
    count: usize,
    singular: &str,
    plural: &str,
    vi: &str,
) -> String {
    let unit = match locale {
        Locale::En if count == 1 => singular,
        Locale::En => plural,
        Locale::Vi => vi,
    };
    format!("{} {unit}", locale.quantity(count))
}

struct PdfRowDrag {
    field: usize,
    origin: FocusHandle,
}

struct PdfRowGhost {
    name: SharedString,
    theme: Theme,
}

impl Render for PdfRowGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded(px(crate::style::metrics::CHIP_RADIUS))
            .px_2()
            .py_1()
            .bg(rgb(self.theme.panel))
            .text_color(rgb(self.theme.ink))
            .child(self.name.clone())
    }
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
                let len = files.controls.len();
                files
                    .controls
                    .iter()
                    .enumerate()
                    .flat_map(move |(index, keys)| {
                        Edit::ALL
                            .into_iter()
                            .zip(keys)
                            .filter_map(move |(edit, key)| {
                                edit.available(index, len).then_some(key)
                            })
                    })
            })
    }
}

impl Studio {
    pub(super) fn inspect_merge_pdf_files(
        &mut self,
        field: usize,
        paths: Vec<String>,
        chosen: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(files) = self
            .open_binding_form()
            .filter(|form| form.entry.id == "pdf.merge")
            .and_then(|form| form.path_browse.rows[field].as_mut())
            .and_then(|browse| browse.files.as_mut())
        else {
            return;
        };
        for path in chosen.iter().filter_map(|path| path.to_str()) {
            files.admitted.insert(path.to_owned());
            files.pages.remove(path);
        }
        let paths: Vec<_> = paths
            .into_iter()
            .filter(|path| files.admitted.contains(path) && !files.pages.contains_key(path))
            .collect();
        let token = Rc::new(());
        let stop = StopSignal::default();
        files.inspection = Some(Inspection {
            token: token.clone(),
            stop: stop.clone(),
        });
        let read = cx.background_spawn(async move {
            let control = Arc::new(stop.control());
            let deadline = Deadline::after(Duration::from_secs(5)).expect("fixed budget");
            paths
                .into_iter()
                .take_while(|_| control.check().is_ok() && !deadline.remaining().is_zero())
                .filter_map(|path| {
                    let pages = super::pdf_intake::pages(path.clone(), control.clone(), deadline)
                        .ok()??;
                    Some((path, pages))
                })
                .collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |studio, cx| {
            let pages = read.await;
            let _ = studio.update_in(cx, |studio, _, cx| {
                let files = studio
                    .open_binding_form()
                    .filter(|form| form.entry.id == "pdf.merge")
                    .and_then(|form| form.path_browse.rows[field].as_mut())
                    .and_then(|browse| browse.files.as_mut());
                if let Some(files) = files.filter(|files| {
                    files
                        .inspection
                        .as_ref()
                        .is_some_and(|job| Rc::ptr_eq(&job.token, &token))
                }) {
                    files.inspection = None;
                    files.pages.extend(
                        pages
                            .into_iter()
                            .filter(|(path, _)| files.admitted.contains(path)),
                    );
                    cx.notify();
                }
            });
        })
        .detach();
    }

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
        let merge = form.entry.id == "pdf.merge";
        let total_pages = paths
            .iter()
            .map(|path| files.pages.get(path).copied())
            .sum::<Option<usize>>();
        let file_count = paths.len();
        let mut list = div()
            .id(("chosen-files", field))
            .role(Role::List)
            .flex()
            .flex_col()
            .gap_1()
            .children(
                (!merge)
                    .then(|| self.path_browse_button(form, field, theme, cx))
                    .flatten(),
            )
            .children(form.path_browse.note(field, theme));
        for (index, (path, keys)) in paths.into_iter().zip(&files.controls).enumerate() {
            let caption = if merge {
                path.rsplit(['/', '\\']).next().unwrap_or(&path)
            } else {
                &path
            };
            let name = caption.replace(['\n', '\r', '\t'], " ");
            let mut row = div()
                .id(("chosen-file", index))
                .debug_selector(move || format!("chosen-file-{index}"))
                .role(Role::ListItem)
                .aria_label(path.clone())
                .flex()
                .items_center()
                .min_w_0()
                .gap_1()
                .when(merge, |row| {
                    let origin = keys[Edit::Remove as usize].clone();
                    let target = origin.clone();
                    let ghost = file_stage::shorten(&name, 25);
                    row.group("merge-file")
                        .cursor_pointer()
                        .child(div().flex_none().text_color(rgb(theme.muted)).child("⠿"))
                        .child(
                            div()
                                .w(px(21.))
                                .flex_none()
                                .text_color(rgb(theme.muted))
                                .child(locale.quantity(index + 1)),
                        )
                        .on_drag(PdfRowDrag { field, origin }, move |_, _, _, c| {
                            c.new(|_| PdfRowGhost {
                                name: ghost.clone().into(),
                                theme,
                            })
                        })
                        .drag_over::<PdfRowDrag>(move |style, _, _, _| {
                            style.bg(rgb(theme.selection))
                        })
                        .on_drop(cx.listener(move |s, drag: &PdfRowDrag, w, c| {
                            if drag.field == field && w.is_window_active() {
                                s.edit_file_rows(
                                    field,
                                    Edit::Remove,
                                    &drag.origin,
                                    Some(&target),
                                    w,
                                    c,
                                );
                            }
                        }))
                })
                .child({
                    let filename = if merge {
                        file_stage::filename(name)
                    } else {
                        div().truncate().child(name)
                    };
                    filename
                        .id(("chosen-file-name", index))
                        .flex_1()
                        .min_w_0()
                        .tooltip(super::super::super::commands::tip(theme, &path))
                })
                .children(files.pages.get(&path).map(|pages| {
                    div()
                        .flex_none()
                        .text_color(rgb(theme.muted))
                        .child(counted(locale, *pages, "page", "pages", "trang"))
                }));
            for (edit, key) in Edit::ALL.into_iter().zip(keys) {
                let (id, words, glyph) = edit.button();
                let label = locale.label(words);
                let enabled = edit.available(index, files.controls.len());
                let painted = key.clone();
                let pressed = key.clone();
                let parts = if enabled {
                    parts
                } else {
                    parts.state(State::Disabled(label))
                };
                let button = parts
                    .action(key, Button::Icon, format!("{label} · {path}"))
                    .debug_selector(move || format!("chosen-file-{id}-{index}"))
                    .flex_none()
                    .when(merge && !matches!(edit, Edit::Remove), |button| {
                        button
                            .opacity(0.)
                            .group_hover("merge-file", |button| button.opacity(1.))
                            .focus(|button| button.opacity(1.))
                    })
                    .child(glyph)
                    .when(enabled, |button| {
                        button
                            .tooltip(super::super::super::commands::tip(theme, label))
                            .track_focus(key)
                            .when(merge, |button| {
                                button.key_context("ActivateChoice").on_action(cx.listener(
                                    move |this, _: &ActivateChoice, w, cx| {
                                        this.edit_file_rows(field, edit, &pressed, None, w, cx);
                                    },
                                ))
                            })
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.edit_file_rows(field, edit, &painted, None, w, cx);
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
        if merge {
            list = list.child(self.path_browse_button_named(
                form,
                field,
                Msg::Source("Add files", "Thêm tệp"),
                theme,
                cx,
            )?);
            if file_count > 0 {
                let files = counted(locale, file_count, "file", "files", "tệp");
                let words = total_pages.map_or(files.clone(), |pages| {
                    format!(
                        "{files}, {}",
                        counted(locale, pages, "page", "pages", "trang")
                    )
                });
                list = list.child(
                    div()
                        .debug_selector(move || {
                            format!("merge-file-total-{file_count}-{}", total_pages.unwrap_or(0))
                        })
                        .text_color(rgb(theme.muted))
                        .child(words),
                );
            }
        }
        Some(list.into_any_element())
    }

    fn edit_file_rows(
        &mut self,
        field: usize,
        edit: Edit,
        painted: &FocusHandle,
        target: Option<&FocusHandle>,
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
        let focus = if let Some(target) = target {
            let Some(to) = files
                .controls
                .iter()
                .position(|keys| &keys[Edit::Remove as usize] == target)
            else {
                return;
            };
            if to == index || form.entry.id != "pdf.merge" {
                return;
            }
            let path = paths.remove(index);
            let controls = files.controls.remove(index);
            paths.insert(to, path);
            files.controls.insert(to, controls);
            painted.clone()
        } else {
            match edit {
                Edit::Remove => {
                    let removed = paths.remove(index);
                    files.admitted.remove(&removed);
                    files.pages.remove(&removed);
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
