//! Scoped native Deduplicate configuration. No data or Runtime access.
use super::*;
use crate::catalog::{Group, fold_search};
use lensweft_editor::{
    InsertionSlot, Scalar,
    workflow::{
        column_identity::{
            ColumnRef,
            authoring_provider::{
                GroupingApplyIssue, GroupingConsumerVisit, GroupingFormStage, GroupingFormTargets,
                GroupingSavedStage, GroupingSchemaLease, NativeGroupingOperation as Operation,
                StagedGrouping, StagedSavedGrouping,
            },
        },
        deduplicate_binding::deduplicate_v1_fields,
    },
};

use tabular_authoring::saved::{RESELECT, STALE, all_offered, column_label};
const INCOMPLETE: Msg = Msg::Source(
    "Add a key and choose each result table.",
    "Thêm cột khóa và chọn từng bảng kết quả.",
);
const REFUSED: Msg = Msg::Source(
    "These keys or tables were refused. No change was saved.",
    "Các cột khóa hoặc bảng này bị từ chối. Không lưu thay đổi.",
);

const ID: &str = "data.deduplicate";
const TITLE: Msg = Msg::Source("Deduplicate rows", "Loại hàng trùng");

pub(super) struct Offer {
    pin: DraftPin,
    slot: InsertionSlot,
    lease: Rc<()>,
    source: Id,
    picker: FocusHandle,
    search: FocusHandle,
    query: String,
    family: Option<Group>,
    locale: Locale,
}

impl Offer {
    fn same_paint(&self, other: &Self) -> bool {
        self.slot == other.slot
            && self.source == other.source
            && self.picker == other.picker
            && self.search == other.search
            && self.query == other.query
            && self.family == other.family
            && self.locale == other.locale
            && Rc::ptr_eq(&self.lease, &other.lease)
    }
}

#[derive(Clone, Copy)]
enum Control {
    Column,
    Add,
    Remove,
    Output,
    Duplicates,
}

impl Control {
    fn slot(self) -> usize {
        match self {
            Self::Column => 0,
            Self::Add => 1,
            Self::Remove => 2,
            Self::Output => 3,
            Self::Duplicates => 4,
        }
    }
}

enum Staged {
    Insert { receipt: StagedGrouping, node: Id },
    Saved(StagedSavedGrouping),
}

pub(super) struct GroupingPicker {
    offer: Rc<Offer>,
    visit: GroupingConsumerVisit,
    lease: GroupingSchemaLease,
    token: Rc<()>,
    paint: u64,
    columns: Vec<(ColumnRef, String)>,
    column: usize,
    keys: Vec<ColumnRef>,
    /// Saved keys whose name fits more than one column.
    ambiguous: Vec<ColumnRef>,
    destinations: [Vec<(Id, String)>; 2],
    destination: [Option<usize>; 2],
    source_caption: String,
    staged: Option<Staged>,
    focus: [FocusHandle; 5],
    scroll: ScrollHandle,
}

impl GroupingPicker {
    fn target(&self, which: usize) -> Option<&Id> {
        self.destination[which].map(|choice| &self.destinations[which][choice].0)
    }

    fn rotate_target(&mut self, which: usize) {
        let start = self.destination[which].map_or(0, |index| index + 1);
        self.destination[which] = (start..self.destinations[which].len())
            .find(|&index| Some(&self.destinations[which][index].0) != self.target(1 - which));
    }

    fn enabled(&self, control: Control) -> bool {
        match control {
            Control::Column => self.columns.len() > 1,
            Control::Add => {
                self.keys.len() < 32
                    && !self
                        .keys
                        .iter()
                        .any(|key| key.same_identity(&self.columns[self.column].0))
            }
            Control::Remove => !self.keys.is_empty(),
            Control::Output => !self.destinations[0].is_empty(),
            Control::Duplicates => true,
        }
    }

    /// What the step would hold, to tell whether the form changed.
    pub(super) fn answers(&self) -> Vec<String> {
        let keys = self.keys.iter().map(|key| {
            let column = self.columns.iter().position(|(one, _)| one == key);
            format!("{column:?}")
        });
        let places = format!("{:?}", self.destination);
        keys.chain([places]).collect()
    }

    pub(super) fn focus_controls(&self) -> Vec<FocusHandle> {
        [
            Control::Column,
            Control::Add,
            Control::Remove,
            Control::Output,
            Control::Duplicates,
        ]
        .into_iter()
        .filter(|&control| self.enabled(control))
        .map(|control| self.focus[control.slot()].clone())
        .collect()
    }

    pub(super) fn reveal_focus(&self, w: &Window) {
        if let Some(slot) = self.focus.iter().position(|focus| focus.is_focused(w)) {
            self.scroll.scroll_to_item(slot + 1);
        }
    }

    fn invalidate(&mut self) {
        self.paint = self.paint.wrapping_add(1);
        self.staged = None;
    }
}

fn destinations(draft: &Draft, source: &Id) -> Option<[Vec<(Id, String)>; 2]> {
    let [_, _, _, retained, duplicates] = deduplicate_v1_fields()?;
    let variables = draft.document().variables();
    let names = file_form::name_counts(variables);
    let choices = [retained, duplicates].map(|field| {
        draft
            .document()
            .destinations()
            .filter(|v| &v.id != source && v.validate_reference(field).is_ok())
            .map(|v| (v.id.clone(), file_form::variable_label(v, &names)))
            .collect::<Vec<_>>()
    });
    let mut retained = choices[0].iter();
    retained
        .any(|(id, _)| choices[1].iter().any(|(other, _)| other != id))
        .then_some(choices)
}

fn issue(error: GroupingApplyIssue) -> Msg {
    match error {
        GroupingApplyIssue::Authority(_) | GroupingApplyIssue::TargetChanged => STALE,
        _ => REFUSED,
    }
}

impl Studio {
    fn grouping_surface_available(&self) -> bool {
        !self.file_busy
            && self.settings.is_none()
            && self.palette.is_none()
            && self.property.is_none()
            && self.typed_json_edit.is_none()
            && self.variables.is_none()
            && self.binding_lens.is_none()
            && self.debugger.is_none()
            && self.test_panel.is_none()
            && self.live_presentation.is_none()
            && self.in_memory.is_none()
    }

    fn grouping_offer(&self, picker: &Picker, cx: &App) -> Option<Rc<Offer>> {
        if !picker.searching()
            || picker.action_preview.is_some()
            || picker.family_menu_open
            || picker.is_composing(cx)
            || !self.grouping_surface_available()
            || picker
                .filter
                .group
                .is_some_and(|group| group != Group::Data)
        {
            return None;
        }
        let (id, title) = (ID, TITLE);
        let locale = picker.filter.locale;
        let query = picker.value(cx);
        let query_key = query.trim();
        let folded = fold_search(query_key);
        let matches = if let Some((name, version)) = query_key.split_once('@') {
            version == "1" && id.eq_ignore_ascii_case(name)
        } else {
            picker.saved_table.is_some()
                || !folded.is_empty()
                    && (id.contains(folded.as_str())
                        || fold_search(locale.label(title)).contains(folded.as_str()))
        };
        if !matches {
            return None;
        }
        let draft = self.document.editable()?;
        let attached = self
            .tabular_metadata
            .as_ref()
            .filter(|a| a.pin.matches(self))?;
        // This is an eligible offer only; no descriptive schema becomes a capability.
        let source = picker.table_source(draft, attached, &self.document_session)?;
        let schema = attached
            .attachment
            .describe_schema(draft.document(), &self.document_session, source)
            .ok()?;
        if !schema.columns().iter().any(|column| {
            let spec = column.spec();
            spec.kind == Scalar::Text && spec.available && !spec.nullable
        }) {
            return None;
        }
        destinations(draft, source)?;
        Some(Rc::new(Offer {
            pin: DraftPin::current(self)?,
            slot: picker.target.slot.clone(),
            lease: attached.lease.clone(),
            source: source.clone(),
            picker: picker.cancel.clone(),
            search: picker.phase.focus_handle(cx),
            query: query.to_string(),
            family: picker.filter.group,
            locale,
        }))
    }

    pub(super) fn native_grouping_offer(
        &self,
        picker: &Picker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let offer = {
            let current = self.grouping_offer(picker, cx);
            let mut painted = picker.grouping_offer_epoch.borrow_mut();
            if painted
                .as_ref()
                .zip(current.as_ref())
                .is_none_or(|(old, new)| !old.same_paint(new))
            {
                *painted = current;
            }
            painted.clone()?
        };
        let selector = "picker-deduplicate-authorized";
        let title = offer.locale.label(TITLE);
        let keyboard = offer.clone();
        Some(
            button(theme, (selector, Rc::as_ptr(&offer) as usize))
                .debug_selector(move || selector.into())
                .track_focus(&picker.grouping_offer_focus)
                .key_context("ActivateChoice")
                .aria_label(title)
                .map(|row| picker_list::offer_row(row, ID, title, theme))
                .on_action(
                    cx.listener(move |s, _: &ActivateChoice, w, c| {
                        s.begin_grouping(&keyboard, w, c)
                    }),
                )
                .on_click(cx.listener(move |s, _, w, c| s.begin_grouping(&offer, w, c))),
        )
    }

    fn begin_grouping(&mut self, offer: &Rc<Offer>, w: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &self.picker else { return };
        if !w.is_window_active()
            || !offer.pin.matches(self)
            || !offer.search.is_rendered(w)
            || !picker.grouping_offer_focus.is_rendered(w)
            || picker
                .grouping_offer_epoch
                .borrow()
                .as_ref()
                .is_none_or(|paint| !Rc::ptr_eq(paint, offer))
            || self
                .grouping_offer(picker, cx)
                .is_none_or(|current| !offer.same_paint(&current))
        {
            return;
        }
        self.start_grouping(offer, w, cx);
    }

    pub(super) fn reopen_grouping(
        &mut self,
        node: &lensweft_editor::CatalogAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(offer) = self.grouping_offer(self.picker.as_ref().unwrap(), cx) else {
            return;
        };
        let Some((keys, _)) =
            lensweft_editor::workflow::column_identity::saved::grouping_options(node)
        else {
            return;
        };
        self.start_grouping(&offer, w, cx);
        let (keys, ambiguous) = self.present_columns(keys);
        let picker = self.picker.as_mut().unwrap();
        let Some(state) = picker.grouping.as_mut() else {
            return;
        };
        for (i, output) in ["table", "duplicates"].iter().enumerate() {
            state.destination[i] = state.destinations[i]
                .iter()
                .position(|(id, _)| Some(id) == node.bindings().outputs.get(*output));
        }
        if !all_offered(&state.columns, &keys) {
            picker.error = Some(offer.locale.label(RESELECT));
        }
        state.keys = keys;
        state.ambiguous = ambiguous;
        // The restored keys can disable the control that start_grouping focused.
        w.focus(&state.focus_controls()[0], cx);
    }

    fn start_grouping(&mut self, offer: &Rc<Offer>, w: &mut Window, cx: &mut Context<Self>) {
        let draft = self.document.editable().unwrap();
        let variables = draft.document().variables();
        let Some(table) = variables
            .iter()
            .find(|variable| variable.id == offer.source && variable.ty == Scalar::DataTable)
        else {
            return;
        };
        let source_caption = file_form::variable_label(table, &file_form::name_counts(variables));
        let Some(destinations) = destinations(draft, &offer.source) else {
            return;
        };
        let attached = self.tabular_metadata.as_mut().unwrap();
        let draft = draft.workflow_draft();
        let session = &self.document_session;
        let Ok(visit) = attached.attachment.begin_grouping_visit(
            draft,
            session,
            Operation::Deduplicate,
            &offer.source,
        ) else {
            self.picker.as_mut().unwrap().error = Some(offer.locale.label(STALE));
            cx.notify();
            return;
        };
        let configured = (|| {
            let lease = attached
                .attachment
                .grouping_lease(draft, session, &visit)
                .ok()?;
            let proof = attached
                .attachment
                .grouping_schema(draft, session, &visit, &lease)
                .ok()?;
            let columns = tabular_authoring::text_choices(&proof, offer.locale)?;
            (!columns.is_empty()).then_some((lease, columns))
        })();
        let Some((lease, columns)) = configured else {
            attached.attachment.revoke_grouping_visit(&visit);
            self.picker.as_mut().unwrap().error = Some(offer.locale.label(STALE));
            cx.notify();
            return;
        };
        let state = GroupingPicker {
            offer: offer.clone(),
            visit,
            lease,
            token: Rc::new(()),
            paint: 0,
            columns,
            column: 0,
            keys: Vec::new(),
            ambiguous: Vec::new(),
            destinations,
            destination: [None, None],
            source_caption,
            staged: None,
            focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            scroll: ScrollHandle::new(),
        };
        w.focus(&state.focus_controls()[0], cx);
        let picker = self.picker.as_mut().unwrap();
        picker.grouping_offer_epoch.take();
        picker.error = None;
        picker.grouping = Some(state);
        cx.notify();
    }

    fn grouping_current(
        &self,
        picker: &Picker,
        state: &GroupingPicker,
        w: &Window,
        cx: &App,
    ) -> bool {
        let Some(draft) = self.document.editable() else {
            return false;
        };
        let Some(attached) = &self.tabular_metadata else {
            return false;
        };
        w.is_window_active()
            && self.grouping_surface_available()
            && picker.action_preview.is_none()
            && !picker.family_menu_open
            && picker.cancel == state.offer.picker
            && self.form_is_drawn(picker, w)
            && picker.target.slot == state.offer.slot
            && matches!(picker.phase, Phase::Search(_))
            && picker.phase.focus_handle(cx) == state.offer.search
            && picker.value(cx).as_str() == state.offer.query
            && picker.filter.group == state.offer.family
            && picker.filter.locale == state.offer.locale
            && self.table_selection_current()
            && state.offer.pin.matches(self)
            && attached.pin.matches(self)
            && picker.table_source(draft, attached, &self.document_session)
                == Some(&state.offer.source)
            && Rc::ptr_eq(&attached.lease, &state.offer.lease)
            && attached
                .attachment
                .grouping_schema(
                    draft.workflow_draft(),
                    &self.document_session,
                    &state.visit,
                    &state.lease,
                )
                .is_ok()
    }

    pub(super) fn retire_native_grouping(&mut self, state: &GroupingPicker) {
        if let Some(attached) = &mut self.tabular_metadata
            && Rc::ptr_eq(&attached.lease, &state.offer.lease)
        {
            attached.attachment.revoke_grouping_visit(&state.visit);
        }
    }

    fn adjust_grouping(
        &mut self,
        token: &Rc<()>,
        paint: u64,
        control: Control,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &self.picker else { return };
        let Some(state) = &picker.grouping else {
            return;
        };
        if !Rc::ptr_eq(&state.token, token)
            || state.paint != paint
            || !state.focus[control.slot()].is_rendered(w)
            || !state.enabled(control)
            || !self.grouping_current(picker, state, w, cx)
        {
            return;
        }
        let picker = self.picker.as_mut().unwrap();
        let state = picker.grouping.as_mut().unwrap();
        match control {
            Control::Column => state.column = (state.column + 1) % state.columns.len(),
            Control::Add => state.keys.push(state.columns[state.column].0.clone()),
            Control::Remove => {
                state.keys.pop();
            }
            Control::Output => state.rotate_target(0),
            Control::Duplicates => state.rotate_target(1),
        }
        state.invalidate();
        picker.error = None;
        let focus = if state.enabled(control) {
            &state.focus[control.slot()]
        } else if state.enabled(Control::Column) {
            &state.focus[0]
        } else {
            &state.focus[3]
        };
        w.focus(focus, cx);
        state.reveal_focus(w);
        cx.notify();
    }

    fn stage_native_grouping(&self, state: &GroupingPicker) -> Result<Staged, Msg> {
        let draft = self.document.editable().ok_or(STALE)?;
        let attachment = &self.tabular_metadata.as_ref().ok_or(STALE)?.attachment;
        let node = draft.fresh_authored_id("deduplicate_rows", draft.document().revision());
        if state.keys.is_empty() {
            return Err(INCOMPLETE);
        }
        if !all_offered(&state.columns, &state.keys) {
            return Err(RESELECT);
        }
        let ordered_keys = &state.keys;
        let destination = state.target(0).ok_or(INCOMPLETE)?;
        let targets = GroupingFormTargets::Deduplicate {
            fields: deduplicate_v1_fields().ok_or(REFUSED)?,
            retained: destination,
            duplicates: state.target(1).ok_or(INCOMPLETE)?,
            ordered_keys,
            retain_policy: "keep_first",
        };
        // The Editor borrows fresh proof and produces the exact typed operation's
        // sealed edit. The host never serializes keys or accepts proof from metadata.
        if let Some(target) = self.picker.as_ref().and_then(|p| p.saved_table.as_ref()) {
            return attachment
                .stage_saved_grouping_controls(
                    draft.workflow_draft(),
                    &self.document_session,
                    &state.visit,
                    &state.lease,
                    GroupingSavedStage {
                        target: target.clone(),
                        selection: targets,
                    },
                )
                .map(Staged::Saved)
                .map_err(issue);
        }
        let receipt = attachment
            .stage_grouping_form(
                draft.workflow_draft(),
                &self.document_session,
                &state.visit,
                &state.lease,
                GroupingFormStage {
                    slot: state.offer.slot.clone(),
                    node_id: node.clone(),
                    targets,
                },
            )
            .map_err(issue)?;
        Ok(Staged::Insert { receipt, node })
    }

    fn submit_grouping(
        &mut self,
        token: &Rc<()>,
        paint: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &self.picker else { return };
        let Some(state) = &picker.grouping else {
            return;
        };
        if !Rc::ptr_eq(&state.token, token) || state.paint != paint || !picker.submit.is_rendered(w)
        {
            return;
        }
        let locale = picker.filter.locale;
        let result = if !self.grouping_current(picker, state, w, cx) {
            Err(STALE)
        } else if state.staged.is_some() {
            let target = picker.saved_table.clone();
            let anchor = if target.is_none() {
                self.capture_insert_edit_point(&picker.target, w)
            } else {
                None
            };
            let state = self.picker.as_mut().unwrap().grouping.as_mut().unwrap();
            let staged = state.staged.take().unwrap();
            state.invalidate();
            let draft = self.document.editable_mut().unwrap();
            let attached = self.tabular_metadata.as_mut().unwrap();
            let result = match (target.as_ref(), staged) {
                (None, Staged::Insert { receipt, node }) => attached
                    .attachment
                    .apply_grouping(
                        draft.workflow_draft_mut(),
                        &self.document_session,
                        &state.visit,
                        &state.lease,
                        &state.offer.slot,
                        receipt,
                    )
                    .map(|()| draft.selected = Some(node)),
                (Some(target), Staged::Saved(receipt)) => {
                    attached.attachment.apply_saved_grouping_controls(
                        draft.workflow_draft_mut(),
                        &self.document_session,
                        &state.visit,
                        &state.lease,
                        target,
                        receipt,
                    )
                }
                _ => Err(GroupingApplyIssue::TargetChanged),
            };
            match result {
                Ok(()) => {
                    self.set_heard(crate::model::STEP_ADDED);
                    self.table_published();
                    self.close_picker(w, cx);
                    if let Some(anchor) = anchor {
                        self.finish_insert_edit_point(anchor, w, cx);
                    }
                    return;
                }
                Err(error) => Err(issue(error)),
            }
        } else {
            self.stage_native_grouping(state).map(|staged| {
                let state = self.picker.as_mut().unwrap().grouping.as_mut().unwrap();
                state.invalidate();
                state.staged = Some(staged);
                w.focus(&state.focus[3], cx);
                state.reveal_focus(w);
            })
        };
        self.picker.as_mut().unwrap().error = result.err().map(|message| locale.label(message));
        cx.notify();
    }

    fn grouping_control(
        &self,
        state: &GroupingPicker,
        control: Control,
        selector: &'static str,
        caption: impl Into<String>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let caption = caption.into();
        if !state.enabled(control) {
            return div()
                .id(format!("grouping-inactive-{selector}"))
                .debug_selector(move || selector.into())
                .role(Role::Label)
                .text_color(rgb(theme.muted))
                .child(caption)
                .into_any_element();
        }
        let token = state.token.clone();
        let keyboard = token.clone();
        let paint = state.paint;
        button(
            theme,
            format!("{selector}-{:p}-{paint}", Rc::as_ptr(&token)),
        )
        .debug_selector(move || selector.into())
        .track_focus(&state.focus[control.slot()])
        .key_context("ActivateChoice")
        .aria_label(caption.clone())
        .min_w_0()
        .px_2()
        .child(div().min_w_0().truncate().child(caption))
        .capture_key_down(cx.listener(grouping_held_key))
        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
            s.adjust_grouping(&keyboard, paint, control, w, c)
        }))
        .on_click(cx.listener(move |s, _, w, c| s.adjust_grouping(&token, paint, control, w, c)))
        .into_any_element()
    }

    pub(super) fn native_grouping_fields(
        &self,
        state: &GroupingPicker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = state.offer.locale;
        let label = |en, vi| locale.label(Msg::Source(en, vi));
        let selected_name = |i: usize| {
            state.destination[i].map_or_else(
                || label("Choose table", "Chọn bảng").to_owned(),
                |choice| state.destinations[i][choice].1.clone(),
            )
        };
        let keys = if state.keys.is_empty() {
            label("No keys selected", "Chưa chọn cột khóa").to_owned()
        } else {
            state
                .keys
                .iter()
                .map(|key| column_label(&state.columns, &state.ambiguous, key, locale))
                .collect::<Vec<_>>()
                .join(" → ")
        };
        div()
            .id("native-grouping-form")
            .debug_selector(|| "native-grouping-form".into())
            .track_scroll(&state.scroll)
            .flex()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex_col()
            .gap_2()
            .p_3()
            .child(
                div()
                    .flex_none()
                    .child(format!(
                        "{} · {}",
                        locale.label(TITLE),
                        state.source_caption
                    ))
                    .children(self.recalled_note([&state.offer.source], locale, theme)),
            )
            .child(self.grouping_control(
                state,
                Control::Column,
                "native-grouping-column",
                format!(
                    "{} · {}",
                    label("Key candidate", "Cột khóa"),
                    state.columns[state.column].1
                ),
                theme,
                cx,
            ))
            .child(self.grouping_control(
                state,
                Control::Add,
                "native-grouping-add-key",
                label("Add key", "Thêm cột khóa"),
                theme,
                cx,
            ))
            .child(self.grouping_control(
                state,
                Control::Remove,
                "native-grouping-remove-key",
                label("Remove last key", "Bỏ cột khóa cuối"),
                theme,
                cx,
            ))
            .child(self.grouping_control(
                state,
                Control::Output,
                "native-grouping-result",
                format!(
                    "{} · {}",
                    label("Result table", "Bảng kết quả"),
                    selected_name(0)
                ),
                theme,
                cx,
            ))
            .child(self.grouping_control(
                state,
                Control::Duplicates,
                "native-grouping-duplicates",
                format!(
                    "{} · {}",
                    label("Duplicates table", "Bảng trùng lặp"),
                    selected_name(1)
                ),
                theme,
                cx,
            ))
            .child(
                div()
                    .flex_none()
                    .child(label("Keep first occurrence", "Giữ lần xuất hiện đầu")),
            )
            .child(
                div()
                    .id("native-grouping-ordered-keys")
                    .flex_none()
                    .debug_selector(|| "native-grouping-ordered-keys".into())
                    .role(Role::Label)
                    .aria_label(keys.clone())
                    .whitespace_normal()
                    .child(keys),
            )
            .when(state.staged.is_some(), |form| {
                let staged = label(
                    "Staged. The schema will be checked again.",
                    "Đã duyệt. Lược đồ sẽ được kiểm tra lại.",
                );
                form.child(
                    div()
                        .id("native-grouping-staged")
                        .flex_none()
                        .debug_selector(|| "native-grouping-staged".into())
                        .role(Role::Status)
                        .aria_label(staged)
                        .child(staged),
                )
            })
    }

    pub(super) fn native_grouping_submit(
        &self,
        picker: &Picker,
        state: &GroupingPicker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let token = state.token.clone();
        let keyboard = token.clone();
        let paint = state.paint;
        let label = picker.filter.locale.label(if state.staged.is_some() {
            if picker.saved_table.is_some() {
                Msg::Apply
            } else {
                Msg::AddAction
            }
        } else {
            Msg::Source("Stage configuration", "Duyệt cấu hình")
        });
        button(
            theme,
            format!("native-grouping-submit-{:p}-{paint}", Rc::as_ptr(&token)),
        )
        .debug_selector(|| "native-grouping-submit".into())
        .track_focus(&picker.submit)
        .key_context("ActivateChoice")
        .aria_label(label)
        .child(label)
        .capture_key_down(cx.listener(grouping_held_key))
        .on_action(
            cx.listener(move |s, _: &ActivateChoice, w, c| {
                s.submit_grouping(&keyboard, paint, w, c)
            }),
        )
        .on_click(cx.listener(move |s, _, w, c| s.submit_grouping(&token, paint, w, c)))
    }
}

fn grouping_held_key(
    _: &mut Studio,
    event: &KeyDownEvent,
    w: &mut Window,
    cx: &mut Context<Studio>,
) {
    if event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
        w.prevent_default();
        cx.stop_propagation();
    }
}
