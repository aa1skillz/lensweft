//! Linux test harness for one shipped read-only step. The editor cannot author a publication,
//! profile or permission. A picker result supplies only a candidate name.
use super::*;
use crate::inspection::{self, Access, Inspection, Sample, Value};
use lensweft_editor::{
    Id, Input,
    workflow::{OpenedWorkflow, decode},
};
use lensweft_journal::read_step::{Outcome, ReadStep};
use lensweft_runtime::{GrantKey, ReadGrant, ReadRequest, SelectedFile, csv::host};
use lensweft_wait::{Deadline, StopSignal, WaitControl};
use sha2::{Digest, Sha256};
use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};

const PROFILE: &str = "local-csv-test-v1";
const TEMPLATE: &[u8] = include_bytes!("../samples/read-csv.lwflow");

// This immutable build input has no scripts, mutable assets or literal path.
// Use the editor's canonical bytes on both sides, including layout.
fn published() -> Option<&'static [u8]> {
    static WIRE: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    WIRE.get_or_init(|| {
        let OpenedWorkflow::Editable(flow) = decode(TEMPLATE).ok()? else {
            return None;
        };
        flow.to_bytes().ok()
    })
    .as_deref()
}

pub(super) fn select_shipped(draft: &mut Draft) {
    if draft.document().id().as_str() == "local_csv"
        && published().is_some_and(|wire| draft.matches_wire(wire))
    {
        draft.selected = Id::new("read").ok();
    }
}

pub(super) fn eligible(draft: &Draft) -> bool {
    draft.document().id().as_str() == "local_csv"
        && draft
            .selected
            .as_ref()
            .is_some_and(|id| id.as_str() == "read")
        && published().is_some_and(|wire| draft.matches_wire(wire))
}

pub(crate) struct Session {
    stop: StopSignal,
    control: Arc<WaitControl>,
    result: Option<(Inspection, usize, usize)>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

struct Run {
    control: Arc<WaitControl>,
    deadline: Deadline,
    dir: PathBuf,
}

impl Run {
    fn live(&self) -> bool {
        self.control.check().is_ok() && !self.deadline.remaining().is_zero()
    }

    fn current(&self, studio: &Studio) -> bool {
        self.live()
            && studio.document.editable().is_some_and(|draft| {
                draft
                    .step
                    .as_ref()
                    .is_some_and(|s| Arc::ptr_eq(&s.control, &self.control))
                    && eligible(draft)
            })
    }
}

struct Selection {
    scope: String,

    revision: [u8; 32],
    digest: [u8; 32],
}

impl Selection {
    fn key(&self) -> GrantKey {
        GrantKey {
            revision_hash: self.revision,
            profile_id: PROFILE.into(),
            capability: "file.read".into(),
            scope: self.scope.clone(),
            resource_digest: self.digest,
        }
    }
}

struct Output {
    sample: Sample,
    rows: usize,
    columns: usize,
}

// The journal records a commitment to the two decisions without retaining
// the path, the input or display strings. Never use a previous receipt to run.
fn admit(run: &Run, approved: &GrantKey, mask: &[bool]) -> Option<(ReadStep, std::fs::File)> {
    if !run.live() {
        return None;
    }
    let mut hash = Sha256::new();
    hash.update(b"lensweft/csv.read@1/test\0");
    hash.update(approved.revision_hash);
    hash.update(approved.resource_digest);
    for value in [&approved.profile_id, &approved.capability, &approved.scope] {
        hash.update((value.len() as u64).to_le_bytes());
        hash.update(value.as_bytes());
    }
    hash.update(mask.iter().copied().map(u8::from).collect::<Vec<_>>());
    let (directory, path) = private_receipt(run)?;
    if !run.live() {
        return None;
    }
    let step = ReadStep::begin(&path, &approved.revision_hash, &hash.finalize().into()).ok()?;
    Some((step, directory))
}

#[path = "csv_receipt.rs"]
mod receipt;
use receipt::private_receipt;

struct Approved {
    grant: Arc<ReadGrant>,
    display_key: GrantKey,
    mask: [bool; 2],
}

fn execute(run: &Run, approved: Approved) -> Option<host::QueuedDisplay<Output>> {
    let wire = published()?;
    let Approved {
        grant,
        display_key,
        mask,
    } = approved;
    let mask = &mask;
    let scope = display_key.scope.clone();
    let (journal, _directory) = admit(run, &display_key, mask)?;
    let result = (|| {
        let display = host::DisplayApproval::from_authority(display_key, &grant, mask).ok()?;
        let input = Input::FilePath(scope);
        let source = Id::new("source").ok()?;
        let request = ReadRequest {
            workflow: wire,
            profile_id: PROFILE,
            grant: Some(&grant),
            path_input: Some((&source, &input)),
            control: &run.control,
            deadline: run.deadline,
        };
        let pending = host::prepare(request, Some(&display), |bound, columns| {
            if bound.node_id.as_str() != "read" || bound.destination.as_str() != "rows" {
                return None;
            }
            let table = &bound.value;
            let headers: Vec<_> = table.columns().take(4).map(|c| c.name).collect();
            let access: Vec<_> = columns
                .iter()
                .map(|c| if *c { Access::Display } else { Access::Hidden })
                .collect();
            // End lines uniquely identify source records within this immutable
            // snapshot, including duplicates and quoted multiline records.
            let rows: Vec<_> = table
                .rows()
                .iter()
                .take(8)
                .map(|row| {
                    let cells: Vec<_> = row
                        .cells()
                        .iter()
                        .take(4)
                        .map(|s| Value::Text(s.as_str()))
                        .collect();
                    (row.end_line() as u64, cells)
                })
                .collect();
            let borrowed: Vec<_> = rows
                .iter()
                .map(|(id, cells)| (*id, cells.as_slice()))
                .collect();
            Some(Output {
                sample: Sample::new(&headers, &access, &borrowed)?,
                rows: table.rows().len(),
                columns: table.columns().len(),
            })
        })
        .ok()?;
        pending.queue(grant.clone(), run.control.clone()).ok()
    })();
    let outcome = if run.control.check().is_err() {
        Outcome::Cancelled
    } else if result.is_some() && run.live() {
        Outcome::Verified
    } else {
        Outcome::Failed
    };
    journal.finish(outcome).ok()?;
    result.filter(|_| run.live())
}

async fn ask(
    this: &gpui::WeakEntity<Studio>,
    cx: &mut gpui::AsyncWindowContext,
    run: &Run,
    message: &'static str,
    detail: String,
    approve: &'static str,
) -> bool {
    let Ok(Some(answer)) = this.update_in(cx, |studio, window, cx| {
        run.current(studio).then(|| {
            window.prompt(
                PromptLevel::Warning,
                message,
                Some(&detail),
                &[
                    PromptButton::cancel(studio.locale.label(["Cancel", "Hủy"])),
                    PromptButton::new(approve),
                ],
                cx,
            )
        })
    }) else {
        return false;
    };
    // A native dialog can outlive the draft. Stop awaiting it on cancellation
    // or expiry so a late response cannot keep a selection or grant alive.
    use std::{future::poll_fn, pin::pin, task::Poll};
    let executor = cx.background_executor();
    let mut answer = pin!(answer);
    let mut timeout = executor.timer(run.deadline.remaining());
    let mut tick = executor.timer(Duration::from_millis(50));
    let accepted = poll_fn(|cx| {
        if !run.live() || std::pin::Pin::new(&mut timeout).poll(cx).is_ready() {
            return Poll::Ready(false);
        }
        if let Poll::Ready(answer) = answer.as_mut().poll(cx) {
            return Poll::Ready(matches!(answer, Ok(1)));
        }
        if std::pin::Pin::new(&mut tick).poll(cx).is_ready() {
            tick = executor.timer(Duration::from_millis(50));
            cx.waker().wake_by_ref();
        }
        Poll::Pending
    })
    .await;
    accepted
        && this
            .update_in(cx, |studio, _, _| run.current(studio))
            .unwrap_or(false)
}

async fn authorize(
    this: &gpui::WeakEntity<Studio>,
    cx: &mut gpui::AsyncWindowContext,
    run: &Run,
    path: &Path,
    locale: Locale,
) -> Option<Approved> {
    let scope = path.to_str()?.to_owned();
    if !scope.to_ascii_lowercase().ends_with(".csv")
        || !this
            .update_in(cx, |studio, _, _| run.current(studio))
            .ok()?
    {
        return None;
    }
    let control = run.control.clone();
    let deadline = run.deadline;
    let held = cx
        .background_spawn(async move { SelectedFile::hold(scope, control, deadline).ok() })
        .await?;
    let scope = held.scope().to_owned();
    let detail = format!("{scope:?}\n{} bytes · {PROFILE} · file.read", held.size());
    let question = locale.label([
        "Read this file into a private test snapshot?",
        "Đọc tệp này vào snapshot thử nghiệm riêng?",
    ]);
    if !ask(
        this,
        cx,
        run,
        question,
        detail,
        locale.label(["Read snapshot", "Đọc snapshot"]),
    )
    .await
    {
        return None;
    }
    let pinned = cx
        .background_spawn(async move { held.capture().ok() })
        .await?;
    let selection = Selection {
        scope,
        revision: Sha256::digest(published()?).into(),
        digest: pinned.resource_digest(),
    };
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let detail = format!(
        "{:?}\n{PROFILE} · csv.read@1 · file.read → rows\nSHA-256 {}\nSnapshot {}",
        selection.scope,
        hex(&selection.revision),
        hex(&selection.digest)
    );
    let question = locale.label([
        "Test this exact CSV revision and snapshot?",
        "Thử đúng phiên bản CSV và snapshot này?",
    ]);
    if !ask(
        this,
        cx,
        run,
        question,
        detail,
        locale.label(["Allow once", "Cho phép một lần"]),
    )
    .await
    {
        return None;
    }
    let grant = ReadGrant::from_authority(selection.key(), pinned).ok()?;
    let question = locale.label(["Display the first two columns?", "Hiển thị hai cột đầu?"]);
    let detail = locale.label([
        "Up to 8 rows. Other columns masked. Copy disabled.",
        "Tối đa 8 dòng. Che các cột khác. Tắt sao chép.",
    ]);
    if !ask(
        this,
        cx,
        run,
        question,
        detail.into(),
        locale.label(["Display", "Hiển thị"]),
    )
    .await
    {
        grant.revoke();
        return None;
    }
    Some(Approved {
        grant: Arc::new(grant),
        display_key: selection.key(),
        mask: [true, true],
    })
}

impl Studio {
    fn toggle_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        if draft.step.take().is_some() {
            self.set_status(
                self.locale
                    .label(["CSV test cleared", "Đã xóa kết quả thử CSV"]),
                false,
            );
            cx.notify();
            return;
        }
        if !eligible(draft) || self.file_busy || self.picker.is_some() || self.property.is_some() {
            return;
        }
        let Some(dir) = self
            .preferences
            .as_ref()
            .map(preferences::Store::read_step_dir)
        else {
            self.set_status(
                self.locale
                    .label(["Local journal unavailable", "Journal cục bộ không khả dụng"]),
                true,
            );
            return;
        };
        let stop = StopSignal::default();
        let control = Arc::new(stop.control());
        draft.csv_preview = None;
        draft.step = Some(Session {
            stop,
            control: control.clone(),
            result: None,
        });
        let locale = self.locale;
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                locale
                    .label(["Select synthetic CSV", "Chọn CSV thử nghiệm"])
                    .into(),
            ),
        });
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = async {
                let paths = selection.await.ok()?.ok()??;
                let [path] = paths.as_slice() else {
                    return None;
                };
                let deadline = Deadline::after(Duration::from_secs(30)).ok()?;
                let run = Run {
                    dir,
                    control: control.clone(),
                    deadline,
                };
                let approved = authorize(&this, cx, &run, path, locale).await?;
                let output = cx
                    .background_spawn(async move { execute(&run, approved) })
                    .await?;
                Some(output)
            }
            .await;
            this.update_in(cx, |studio, window, cx| {
                studio.receive_step(&control, result, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn receive_step(
        &mut self,
        control: &Arc<WaitControl>,
        result: Option<host::QueuedDisplay<Output>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        if !draft
            .step
            .as_ref()
            .is_some_and(|s| Arc::ptr_eq(&s.control, control))
            || result
                .as_ref()
                .is_some_and(|output| !output.belongs_to(control))
        {
            return;
        }
        if let Some(output) = result
            && control.check().is_ok()
            && eligible(draft)
            && let Ok(output) = output.release()
        {
            inspection::project_theme(self.dark, cx);
            let table = Inspection::new(output.sample, self.locale, window, cx);
            draft.step.as_mut().unwrap().result = Some((table, output.rows, output.columns));
            self.set_status(
                self.locale
                    .label(["CSV test complete · Read only", "Đã thử CSV · Chỉ đọc"]),
                false,
            );
        } else {
            draft.step = None;
            self.set_status(
                self.locale.label([
                    "CSV test cancelled or refused · No result",
                    "Đã hủy hoặc từ chối thử CSV · Không có kết quả",
                ]),
                true,
            );
        }
        cx.notify();
    }

    pub(super) fn step_controls(&self, draft: &Draft, theme: Theme, cx: &Context<Self>) -> Div {
        let label = self.locale.label(match draft.step.as_ref() {
            None => ["Test step with CSV…", "Thử bước với CSV…"],
            Some(step) if step.result.is_none() => ["Cancel CSV test", "Hủy thử CSV"],
            Some(_) => ["Clear CSV result", "Xóa kết quả CSV"],
        });
        let action = button(theme, "csv-test-step")
            .track_focus(&self.file_focus[4])
            .key_context("ActivateChoice")
            .px_2()
            .debug_selector(|| "csv-test-step".into())
            .aria_label(label)
            .child(label)
            .on_action(cx.listener(|this, _: &ActivateChoice, w, cx| this.toggle_step(w, cx)))
            .on_click(cx.listener(|this, _, w, cx| this.toggle_step(w, cx)));
        let panel = div().flex().flex_col().gap_2().child(action);
        let Some((table, rows, cols)) = draft.step.as_ref().and_then(|s| s.result.as_ref()) else {
            return panel;
        };
        let (shown, visible) = ((*rows).min(8), (*cols).min(4));
        let summary = match self.locale {
            Locale::En => format!("DataTable · {shown}/{rows} rows · {visible}/{cols} columns"),
            Locale::Vi => format!("DataTable · {shown}/{rows} dòng · {visible}/{cols} cột"),
        };
        panel.child(summary).child(
            div()
                .h(px(240.))
                .w_full()
                .child(table.view(self.comfortable, cx)),
        )
    }
}

#[path = "csv_step_test.rs"]
mod tests;
