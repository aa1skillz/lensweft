//! A Try: put in with one press, set in Properties. It has two empty branches in
//! the flowchart, and how often it tries is one press each, one Undo each.
use super::*;
use crate::ui::parts::{Density, Parts};
use lensweft_editor::{Command, Retry};

const ATTEMPTS: [u8; 5] = [1, 2, 3, 4, 5];
/// The waits to choose from. A file can hold another one, which then has its
/// own place.
const WAITS: [u8; 6] = [0, 1, 5, 10, 30, 60];

pub(super) const TIMES: Msg = Msg::Source("Try up to", "Thử tối đa");
const WAIT: Msg = Msg::Source("Seconds between tries", "Số giây giữa các lần thử");
const THEN: Msg = Msg::Source(
    "If it still fails, the steps under “If it fails” run and the workflow continues. Add a step there, or the error passes unseen.",
    "Nếu vẫn lỗi, các bước ở nhánh “Nếu bị lỗi” sẽ chạy rồi quy trình đi tiếp. Hãy thêm bước ở đó, nếu không lỗi sẽ trôi qua mà không ai biết.",
);
const REPEATS: Msg = Msg::Source(
    "Only steps that read or calculate can be tried again.",
    "Chỉ thử lại được các bước đọc hoặc tính toán.",
);

pub(super) type TryFocus = [FocusHandle; ATTEMPTS.len() + WAITS.len() + 1];

impl Studio {
    /// Try and the three control leaves need no setup before insertion.
    pub(super) fn insert_control(
        &mut self,
        entry: &Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_busy || self.in_memory.is_some() {
            return;
        }
        let Some(picker) = self
            .picker
            .as_ref()
            .filter(|picker| picker.searching() && !picker.is_composing(cx))
        else {
            return;
        };
        let target = picker.target.clone();
        let locale = picker.filter.locale;
        if entry.needs_loop() && !target.in_loop() {
            self.picker.as_mut().unwrap().error = Some(locale.label(crate::catalog::CHOOSE_LOOP));
            cx.notify();
            return;
        }
        let edit_point = self.capture_insert_edit_point(&target, window);
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        let Some(prefix) = entry.id.strip_prefix("control.") else {
            return;
        };
        let node_id = draft.fresh_authored_id(prefix, draft.document().revision());
        let command = match entry.control_leaf() {
            Some(kind) => Command::InsertControl {
                slot: target.slot,
                node_id: node_id.clone(),
                kind,
            },
            None if entry.id == crate::catalog::TRY_ID => Command::InsertTry {
                slot: target.slot,
                node_id: node_id.clone(),
                retry: Retry::ONCE,
            },
            None => return,
        };
        if let Err(error) = draft.workflow_draft_mut().dispatch_with_diagnostic(command) {
            let picker = self.picker.as_mut().expect("the popup is open");
            picker.error = Some(locale.label(crate::model::bounded_authoring_error(error)));
            cx.notify();
            return;
        }
        draft.selected = Some(node_id);
        draft.additional_steps.clear();
        self.set_notice(crate::model::STEP_ADDED, false);
        self.close_picker(window, cx);
        if let Some(anchor) = edit_point {
            self.finish_insert_edit_point(anchor, window, cx);
        }
    }

    fn set_retry(&mut self, pin: &DraftPin, id: &Id, retry: Retry, cx: &mut Context<Self>) {
        if self.blocked(cx) || !pin.matches(self) {
            return;
        }
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        let command = Command::SetTryRetry {
            workflow: draft.document().id().clone(),
            revision: draft.document().revision(),
            node_id: id.clone(),
            retry,
        };
        match draft.workflow_draft_mut().dispatch(command) {
            Ok(_) => self.set_notice(Msg::ActionUpdated, false),
            Err(_) => self.set_notice(Msg::FormStale, true),
        }
        cx.notify();
    }

    pub(super) fn try_properties(
        &self,
        draft: &Draft,
        id: &Id,
        retry: Retry,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let locale = self.locale;
        let compact = Parts::new(theme, Density::Compact);
        let pin = DraftPin::for_draft(&self.document_session, draft);
        let (times, wait) = (retry.attempts(), retry.wait_seconds());
        let choice = |at: usize, name: String, on: bool, to: Option<Retry>| {
            let (pin, id) = (pin.clone(), id.clone());
            let selector = SharedString::from(name.clone());
            compact
                .segment(
                    selector.clone(),
                    name.rsplit('-').next().unwrap_or_default().to_owned(),
                    on,
                )
                .debug_selector(move || selector.into())
                .track_focus(&self.try_focus[at])
                .on_click(cx.listener(move |studio, _, _, cx| {
                    if let Some(to) = to.filter(|_| !on) {
                        studio.set_retry(&pin, &id, to, cx);
                    }
                }))
        };
        let attempts = ATTEMPTS.into_iter().enumerate().map(|(at, count)| {
            // One attempt has nothing to wait for.
            let pause = if count == 1 { 0 } else { wait };
            let to = Retry::new(count, pause);
            choice(at, format!("try-times-{count}"), count == times, to)
        });
        let own = (!WAITS.contains(&wait)).then_some(wait);
        let waits = WAITS
            .into_iter()
            .chain(own)
            .enumerate()
            .map(|(at, seconds)| {
                let to = Retry::new(times, seconds);
                let name = format!("try-wait-{seconds}");
                choice(ATTEMPTS.len() + at, name, seconds == wait, to)
            });
        let note = |id: &'static str, words: Msg| {
            compact
                .note(locale.label(words))
                .id(id)
                .debug_selector(move || id.into())
        };
        let more = times > 1;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .min_w_0()
            .child(
                compact
                    .segments("try-times", locale.label(TIMES))
                    .children(attempts),
            )
            .when(more, |fields| {
                fields
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(locale.label(WAIT)),
                    )
                    .child(
                        compact
                            .segments("try-wait", locale.label(WAIT))
                            .children(waits),
                    )
                    .child(note("try-repeats", REPEATS))
            })
            .child(note("try-then", THEN))
            .into_any_element()
    }
}
