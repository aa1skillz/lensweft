//! Bounded reads for the window. A timed-out OS call keeps its slot until it
//! actually returns. Preview reads cannot exhaust the slots for explicit Open.
use super::*;
use gpui::FutureExt as _;
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

const DEADLINE: Duration = Duration::from_secs(10);

pub(super) struct Slots {
    used: AtomicUsize,
    limit: usize,
}

impl Slots {
    const fn new(limit: usize) -> Self {
        Self {
            used: AtomicUsize::new(0),
            limit,
        }
    }

    fn take(self: &Arc<Self>) -> Option<Slot> {
        self.used
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                (used < self.limit).then_some(used + 1)
            })
            .ok()
            .map(|_| Slot(self.clone()))
    }
}

struct Slot(Arc<Slots>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.used.fetch_sub(1, Ordering::Relaxed);
    }
}

pub(super) struct Readers {
    pub(super) previews: Arc<Slots>,
    opens: Arc<Slots>,
    pub(super) startup: Arc<Slots>,
}

impl Default for Readers {
    fn default() -> Self {
        Self {
            previews: Arc::new(Slots::new(4)),
            opens: Arc::new(Slots::new(3)),
            startup: Arc::new(Slots::new(2)),
        }
    }
}

impl Studio {
    pub(super) fn read_recent<T: Send + 'static>(
        &self,
        cx: &App,
        path: PathBuf,
        read: impl FnOnce(PathBuf) -> T + Send + 'static,
    ) -> gpui::Task<Option<Option<T>>> {
        #[cfg(test)]
        if let Some((slow, delay)) = &self.fake_slow_preview
            && slow == &path
        {
            return read_disk(
                &self.disk_readers.previews,
                cx.background_executor(),
                *delay,
                move || preview_allowed(&path).then(|| read(path)),
            );
        }
        self.read_disk(&self.disk_readers.previews, cx, move || {
            preview_allowed(&path).then(|| read(path))
        })
    }
}

impl Studio {
    pub(super) fn read_disk<T: Send + 'static>(
        &self,
        slots: &Arc<Slots>,
        cx: &App,
        read: impl FnOnce() -> T + Send + 'static,
    ) -> gpui::Task<Option<T>> {
        let executor = cx.background_executor();
        #[cfg(test)]
        let delay = self.fake_slow_disk;
        #[cfg(not(test))]
        let delay = Duration::ZERO;
        read_disk(slots, executor, delay, read)
    }
}

fn read_disk<T: Send + 'static>(
    slots: &Arc<Slots>,
    executor: &gpui::BackgroundExecutor,
    delay: Duration,
    read: impl FnOnce() -> T + Send + 'static,
) -> gpui::Task<Option<T>> {
    let (slots, executor) = (slots.clone(), executor.clone());
    executor.clone().spawn(async move {
        let read = async {
            // Wait for capacity within the same deadline. A dropped waiter
            // never starts a read once its timer expires.
            let slot = loop {
                if let Some(slot) = slots.take() {
                    break slot;
                }
                executor.timer(Duration::from_millis(25)).await;
            };
            let (send, answer) = futures_channel::oneshot::channel();
            let work = move || {
                let _slot = slot;
                let _ = send.send(read());
            };
            #[cfg(test)]
            {
                let delay = executor.timer(delay);
                executor
                    .spawn(async move {
                        delay.await;
                        work();
                    })
                    .detach();
            }
            #[cfg(not(test))]
            {
                let _ = delay;
                std::thread::Builder::new()
                    .name("studio-disk-read".into())
                    .spawn(work)
                    .ok()?;
            }
            answer.await.ok()
        };
        read.with_timeout(DEADLINE, &executor).await.ok().flatten()
    })
}

/// Classify the path without opening it. On Windows, query only the drive root
/// so a mapped share is skipped even when its workflow path is unreachable.
fn preview_allowed(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::{
            os::windows::fs::MetadataExt,
            path::{Component, Prefix},
        };
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW,
        };

        let Some(Component::Prefix(prefix)) = path.components().next() else {
            return false;
        };
        let (Prefix::Disk(drive) | Prefix::VerbatimDisk(drive)) = prefix.kind() else {
            return false;
        };
        let root = [u16::from(drive), u16::from(b':'), u16::from(b'\\'), 0];
        // SAFETY: root is a null-terminated drive root in UTF-16.
        if !path.is_absolute() || !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 5 | 6)
        {
            return false;
        }
        // A directory on a local drive can redirect to a share. Inspect from
        // the root down so the preview does not traverse a reparse point.
        let parts: Vec<_> = path
            .ancestors()
            .take_while(|part| part.parent().is_some())
            .collect();
        for part in parts.into_iter().rev() {
            match part.symlink_metadata() {
                Ok(info) if info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
                _ => return false,
            }
        }
        true
    }
    #[cfg(not(windows))]
    {
        let name = path.as_os_str().to_string_lossy();
        path.is_absolute() && !name.starts_with("//") && !name.starts_with("\\\\")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Opened,
    Failed,
    Cancelled,
}

type Complete = Box<dyn FnOnce(&mut Studio, Outcome, &mut Window, &mut Context<Studio>)>;

pub(super) struct Request {
    path: PathBuf,
    relocated_from: Option<PathBuf>,
    complete: Complete,
}

pub(super) enum Opening {
    Reading {
        token: Rc<()>,
        name: String,
        visible: bool,
        _task: gpui::Task<()>,
        complete: Complete,
    },
    Retry {
        token: Rc<()>,
        request: Request,
    },
}

impl Studio {
    pub(super) fn load_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.load_recent_or_file(path, None, window, cx, |_, _, _, _| {});
    }

    pub(super) fn load_recent_or_file(
        &mut self,
        path: PathBuf,
        relocated_from: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
        complete: impl FnOnce(&mut Self, Outcome, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.begin_open(
            Request {
                path,
                relocated_from,
                complete: Box::new(complete),
            },
            window,
            cx,
        );
    }

    fn begin_open(&mut self, request: Request, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_child() {
            return;
        }
        let Request {
            path,
            relocated_from,
            complete,
        } = request;
        let session = self.document_session.clone();
        let pin = DraftPin::current(self);
        let token = Rc::new(());
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        let source = path.clone();
        let read = self.read_disk(&self.disk_readers.opens, cx, move || {
            lensweft_editor::workflow::column_identity::saved::open_for_authoring(source)
        });
        let soon = cx.background_executor().timer(Duration::from_millis(300));
        let notice_token = token.clone();
        cx.spawn_in(window, async move |studio, cx| {
            soon.await;
            let _ = studio.update_in(cx, |s, _, c| {
                if let Some(Opening::Reading { token, visible, .. }) = &mut s.opening
                    && Rc::ptr_eq(&notice_token, token)
                {
                    *visible = true;
                    c.notify();
                }
            });
        })
        .detach();
        let read_token = token.clone();
        let task = cx.spawn_in(window, async move |studio, cx| {
            let read = read.await;
            let _ = studio.update_in(cx, |s, w, c| {
                if !matches!(&s.opening, Some(Opening::Reading { token: active, .. }) if Rc::ptr_eq(&read_token, active)) {
                    return;
                }
                let Some(Opening::Reading { complete, .. }) = s.opening.take() else {
                    return;
                };
                c.notify();
                if !Rc::ptr_eq(&session, &s.document_session) {
                    return;
                }
                let workflow = match read {
                    None => {
                        s.opening = Some(Opening::Retry {
                            token: read_token,
                            request: Request { path, relocated_from, complete },
                        });
                        return;
                    }
                    Some(Err(error)) => {
                        if pin.as_ref().is_some_and(|pin| !pin.matches(s)) {
                            complete(s, Outcome::Cancelled, w, c);
                        } else {
                            s.set_status(s.locale.format(Pattern::OpenFailed { error: error.to_string() }), true);
                            complete(s, Outcome::Failed, w, c);
                        }
                        return;
                    }
                    Some(Ok(workflow)) => workflow,
                };
                if s.file_busy || s.editing_child() || s.picker.is_some()
                    || s.property.is_some() || s.typed_json_edit.is_some() || s.variables.is_some()
                    || s.in_memory.is_some() || !s.leave_inline(w, c) || !s.keep_saved_value(w, c)
                {
                    s.report_stale_document_action();
                    complete(s, Outcome::Cancelled, w, c);
                    return;
                }
                if pin.as_ref().is_some_and(|pin| !pin.matches(s)) {
                    if s.document.editable().is_some_and(Draft::is_dirty) {
                        // A new approval starts a fresh read of the requested path.
                        s.before_replacing(w, c, move |s, w, c| {
                            s.load_recent_or_file(path, relocated_from, w, c, complete);
                        });
                    } else {
                        s.report_stale_document_action();
                        complete(s, Outcome::Cancelled, w, c);
                    }
                    return;
                }
                let document = Document::from_opened(path, workflow);
                s.install_opened(document, relocated_from.as_deref(), w, c);
                complete(s, Outcome::Opened, w, c);
            });
        });
        self.opening = Some(Opening::Reading {
            token,
            name,
            visible: false,
            _task: task,
            complete,
        });
        cx.notify();
    }

    fn install_opened(
        &mut self,
        document: Document,
        relocated_from: Option<&Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = document.title();
        let status = match document {
            Document::Editable(_) => {
                Notice::Heard(self.locale.format(Pattern::Opened { title }).into())
            }
            Document::ReadOnly { .. } => {
                Notice::Detail(self.locale.format(Pattern::OpenedReadOnly { title }).into())
            }
        };
        self.replace_document(document, "", window, cx);
        self.status = status;
        self.remember_opened(relocated_from, cx);
    }

    /// Seeds a mounted test that examines the editor after loading a fixture.
    #[cfg(test)]
    pub(super) fn load_fixture(&mut self, path: PathBuf, w: &mut Window, c: &mut Context<Self>) {
        let document = Document::open(path).expect("valid workflow fixture");
        self.install_opened(document, None, w, c);
    }

    pub(super) fn cancel_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Opening::Reading { complete, .. }) = self.opening.take() {
            complete(self, Outcome::Cancelled, window, cx);
            cx.notify();
        }
    }

    fn activate_disk_notice(&mut self, token: &Rc<()>, w: &mut Window, c: &mut Context<Self>) {
        if self.file_busy {
            return;
        }
        match &self.opening {
            Some(Opening::Reading { token: active, .. }) if Rc::ptr_eq(token, active) => {
                self.cancel_open(w, c);
            }
            Some(Opening::Retry { token: active, .. }) if Rc::ptr_eq(token, active) => {
                if let Some(Opening::Retry { request, .. }) = self.opening.take() {
                    self.before_replacing(w, c, move |s, w, c| {
                        s.begin_open(request, w, c);
                    });
                    c.notify();
                }
            }
            _ => {}
        }
    }

    pub(super) fn has_open_notice(&self) -> bool {
        matches!(
            self.opening,
            Some(Opening::Reading { visible: true, .. } | Opening::Retry { .. })
        )
    }

    pub(super) fn open_disk_notice(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let (token, text, action) = match &self.opening {
            Some(Opening::Reading {
                token,
                name,
                visible: true,
                ..
            }) => (
                token,
                match self.locale {
                    Locale::En => format!("Opening {name}…"),
                    Locale::Vi => format!("Đang mở {name}…"),
                },
                Msg::Cancel,
            ),
            Some(Opening::Retry { token, .. }) => (
                token,
                self.locale
                    .label(Msg::Source(
                        "The workflow could not be opened within 10 seconds.",
                        "Không mở được quy trình trong vòng 10 giây.",
                    ))
                    .to_owned(),
                Msg::Source("Try again", "Thử lại"),
            ),
            _ => return None,
        };
        let token = token.clone();
        let keyboard = token.clone();
        let theme = self.theme();
        Some(
            div()
                .absolute()
                .bottom_3()
                .left_3()
                .right_3()
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("open-disk-notice")
                        .debug_selector(|| "open-disk-notice".into())
                        .role(Role::Status)
                        .aria_label(text.clone())
                        .flex()
                        .items_center()
                        .gap_3()
                        .min_w_0()
                        .pl_3()
                        .pr_1()
                        .py_1()
                        .rounded(px(metrics::CARD_RADIUS))
                        .border_1()
                        .border_color(rgb(theme.border))
                        .bg(rgb(theme.workspace))
                        .text_color(rgb(theme.ink))
                        .text_size(px(metrics::CAPTION))
                        .child(div().min_w_0().truncate().child(text))
                        .child(
                            button(theme, "open-disk-action")
                                .debug_selector(|| "open-disk-action".into())
                                .flex_none()
                                .px_2()
                                .py_1()
                                .child(self.locale.label(action))
                                .track_focus(&self.open_notice_focus)
                                .key_context("ActivateChoice")
                                .aria_label(self.locale.label(action))
                                .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                                .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                                    s.activate_disk_notice(&keyboard, w, c);
                                }))
                                .on_click(cx.listener(move |s, _, w, c| {
                                    s.activate_disk_notice(&token, w, c);
                                })),
                        ),
                )
                .into_any_element(),
        )
    }
}

#[test]
fn recent_preview_refuses_unc_paths() {
    assert!(!preview_allowed(Path::new(
        r"\\server\share\workflow.lwflow"
    )));
    assert!(!preview_allowed(Path::new(
        r"\\?\UNC\server\share\workflow.lwflow"
    )));
    assert!(!preview_allowed(Path::new(
        "//server/share/workflow.lwflow"
    )));
}
