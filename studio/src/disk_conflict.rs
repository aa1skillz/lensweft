//! What to do when Save finds that the open file changed or went away. Save
//! never overwrites it, so the choices are a new file or the one on disk.
use super::*;

/// One observed conflict, scoped to the open document.
pub(super) struct DiskConflict {
    session: Rc<()>,
    missing: bool,
    save_as: FocusHandle,
    reload: FocusHandle,
}

const CHANGED: Msg = Msg::Source(
    "This file changed on disk. Nothing was overwritten.",
    "Tệp này đã thay đổi trên đĩa. Chưa có gì bị ghi đè.",
);
const MISSING: Msg = Msg::Source(
    "This file was moved or deleted. Save your workflow to a new file.",
    "Tệp này đã bị di chuyển hoặc xóa. Hãy lưu quy trình vào tệp mới.",
);
const RELOAD: Msg = Msg::Source("Reload from disk", "Tải lại từ đĩa");
const RELOAD_DISCARDS: Msg = Msg::Source(
    "Reload the file from disk? This draft has unsaved changes.",
    "Tải lại tệp từ đĩa? Bản nháp này có thay đổi chưa lưu.",
);
const STATE_CHANGED: Msg = Msg::Source("Changed on disk", "Đã đổi trên đĩa");
const STATE_MISSING: Msg = Msg::Source("File not found", "Không tìm thấy tệp");

impl Studio {
    // Never compare against the serialized draft: unsaved edits and even
    // insignificant whitespace differ from the source that Save protects.
    pub(super) fn check_disk(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.document.path().map(Path::to_owned) else {
            return;
        };
        let check = self.disk_check.clone();
        let read =
            cx.background_spawn(async move { lensweft_editor::workflow::read_regular(&path) });
        cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            this.update_in(cx, |studio, window, cx| {
                if !Rc::ptr_eq(&check, &studio.disk_check) || !window.is_window_active() {
                    return;
                }
                let baseline = match &studio.document {
                    Document::Editable(draft) => draft.workflow_draft().source_bytes(),
                    Document::ReadOnly { workflow, .. } => Some(workflow.original_bytes()),
                };
                let missing = match result {
                    Ok(bytes) if Some(bytes.as_slice()) == baseline => {
                        if studio.open_disk_conflict().is_some() {
                            studio.leave_disk_conflict(true, window, cx);
                            studio.disk_conflict = None;
                            cx.notify();
                        }
                        return;
                    }
                    Ok(_) | Err(WorkflowError::TooLarge | WorkflowError::NotRegularFile) => false,
                    Err(WorkflowError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => true,
                    Err(_) => return,
                };
                studio.show_disk_conflict(missing, cx);
                studio.settle_disk_conflict_focus(window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn note_disk_conflict(&mut self, cx: &App) {
        // A file that cannot be inspected is not known to be gone.
        let Some(missing) = self
            .document
            .path()
            .map(|path| matches!(path.try_exists(), Ok(false)))
        else {
            self.disk_conflict = None;
            return;
        };
        self.show_disk_conflict(missing, cx);
    }

    fn show_disk_conflict(&mut self, missing: bool, cx: &App) {
        // Another refused Save keeps the controls, and so the keyboard, in place.
        let (save_as, reload) = self.open_disk_conflict().map_or_else(
            || {
                (
                    cx.focus_handle().tab_stop(true),
                    cx.focus_handle().tab_stop(true),
                )
            },
            |conflict| (conflict.save_as.clone(), conflict.reload.clone()),
        );
        self.disk_conflict = Some(DiskConflict {
            session: self.document_session.clone(),
            missing,
            save_as,
            reload,
        });
    }

    /// Reload goes away when the file does; its focus moves to what is left.
    pub(super) fn settle_disk_conflict_focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(conflict) = self.open_disk_conflict()
            && conflict.missing
            && conflict.reload.is_focused(window)
        {
            window.focus(&conflict.save_as, cx);
        }
    }

    /// The bar goes away with a successful Save; its focus must not go with it.
    pub(super) fn leave_disk_conflict(&self, saved: bool, window: &mut Window, cx: &mut App) {
        if saved
            && self.disk_conflict.as_ref().is_some_and(|conflict| {
                conflict.save_as.is_focused(window) || conflict.reload.is_focused(window)
            })
        {
            window.focus(&self.focus, cx);
        }
    }

    fn open_disk_conflict(&self) -> Option<&DiskConflict> {
        self.disk_conflict
            .as_ref()
            .filter(|conflict| Rc::ptr_eq(&conflict.session, &self.document_session))
    }

    /// Instead of "No unsaved changes", which is not the whole truth here.
    pub(super) fn disk_conflict_state(&self) -> Option<Msg> {
        self.open_disk_conflict().map(|conflict| {
            if conflict.missing {
                STATE_MISSING
            } else {
                STATE_CHANGED
            }
        })
    }

    /// Two lines of message, or none when there is nothing to say. A Run visit
    /// locks these choices, so the bar waits until it ends.
    pub(super) fn disk_conflict_height(&self, scale: f32) -> f32 {
        self.open_disk_conflict()
            .filter(|_| self.in_memory.is_none())
            .map_or(0., |_| (44. * scale).ceil())
    }

    pub(super) fn disk_conflict_bar(
        &self,
        scale: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let conflict = self
            .open_disk_conflict()
            .filter(|_| self.in_memory.is_none())?;
        let locale = self.locale;
        let message = locale.label(if conflict.missing { MISSING } else { CHANGED });
        let action = |focus: &FocusHandle, id: &'static str, label: Msg| {
            button(theme, focus)
                .debug_selector(move || id.into())
                .track_focus(focus)
                .key_context("ActivateChoice")
                .aria_label(locale.label(label))
                .px_2()
                .border_color(rgb(theme.control_outline))
                .child(locale.label(label))
        };
        Some(
            div()
                .id("disk-conflict")
                .debug_selector(|| "disk-conflict".into())
                .role(Role::Alert)
                .aria_label(message)
                .flex()
                .flex_none()
                .h(px(self.disk_conflict_height(scale)))
                .overflow_hidden()
                .items_center()
                .gap_2()
                .px_3()
                .bg(rgb(theme.panel))
                .border_b_1()
                .border_color(rgb(theme.warning))
                .child(Icon::Warning.glyph(theme.warning))
                .child(
                    div()
                        .debug_selector(|| "disk-conflict-message".into())
                        .flex_1()
                        .min_w_0()
                        .line_height(px(18. * scale))
                        .text_color(rgb(theme.ink))
                        .child(message),
                )
                .child(
                    action(&conflict.save_as, "disk-conflict-save-as", Msg::SaveAs)
                        .on_action(
                            cx.listener(|this, _: &ActivateChoice, w, c| {
                                this.save_file(true, w, c)
                            }),
                        )
                        .on_click(cx.listener(|this, _, w, c| this.save_file(true, w, c))),
                )
                .when(!conflict.missing, |bar| {
                    bar.child(
                        action(&conflict.reload, "disk-conflict-reload", RELOAD)
                            .on_action(cx.listener(|this, _: &ActivateChoice, w, c| {
                                this.reload_from_disk(w, c)
                            }))
                            .on_click(cx.listener(|this, _, w, c| this.reload_from_disk(w, c))),
                    )
                }),
        )
    }

    fn reload_from_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The same guards as Save: an open form or edit is finished first.
        if self.file_busy || self.picker.is_some() || self.property.is_some() {
            return;
        }
        let Some(path) = self
            .open_disk_conflict()
            .and_then(|_| self.document.path())
            .map(Path::to_owned)
        else {
            return;
        };
        if !self.document.editable().is_some_and(Draft::is_dirty) {
            return self.load_file(path, window, cx);
        }
        let session = self.document_session.clone();
        self.confirm_discard(
            self.locale.label(RELOAD_DISCARDS),
            false,
            window,
            cx,
            move |this, window, cx| {
                if Rc::ptr_eq(&session, &this.document_session) {
                    this.load_file(path, window, cx);
                } else {
                    this.report_stale_document_action();
                }
            },
        );
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "disk_conflict_test.rs"]
mod tests;
