//! One native, authoring-only Sort visit on the actually installed Editor
//! issuer. No Catalog enrollment, inferred metadata, results, or execution.
use super::*;
use crate::catalog::{Group, fold_search};
use lensweft_editor::{
    Scalar,
    workflow::{
        column_identity::{
            ColumnRef, SortDirection, SortKey,
            authoring_provider::{
                SortConsumerVisit, SortControlIssue, SortSavedStage, SortSchemaLease,
                StagedSavedSort,
            },
        },
        sort_binding::{
            SortBindingIssue, SortInsertIssue, build_sort_literal, sort_authoring_fields,
            stage_sort_authoring,
        },
    },
};

const TITLE: Msg = Msg::Source("Sort rows", "Sắp xếp hàng");
use tabular_authoring::saved::{RESELECT, STALE, all_offered, column_label};
const INCOMPLETE: Msg = Msg::Source(
    "Add a sort key and choose a distinct result table.",
    "Thêm khóa sắp xếp và chọn bảng kết quả khác với bảng nguồn.",
);
const REFUSED: Msg = Msg::Source(
    "The existing Sort contract refused this configuration. No change was saved.",
    "Cấu hình không đáp ứng điều kiện của Sắp xếp. Không có thay đổi được lưu.",
);
const TOO_LARGE: Msg = Msg::Source(
    "These sort keys do not fit in one step. Remove a key.",
    "Các khóa sắp xếp này không vừa một bước. Hãy bỏ bớt một khóa.",
);
const MAX_KEYS: usize = 32;

struct Offer {
    pin: DraftPin,
    lease: Rc<()>,
    table: Id,
    picker: FocusHandle,
    search: FocusHandle,
    query: String,
    group: Option<Group>,
    locale: Locale,
}

#[derive(Clone, Copy)]
enum Adjust {
    Column,
    Direction,
    AddKey,
    RemoveKey,
    Destination,
}

impl Adjust {
    const ALL: [Self; 5] = [
        Self::Column,
        Self::Direction,
        Self::AddKey,
        Self::RemoveKey,
        Self::Destination,
    ];

    const fn selector(self) -> &'static str {
        match self {
            Self::Column => "sort-picker-column",
            Self::Direction => "sort-picker-direction",
            Self::AddKey => "sort-picker-add-key",
            Self::RemoveKey => "sort-picker-remove-key",
            Self::Destination => "sort-picker-destination",
        }
    }
}

enum Staged {
    Insert(String),
    Saved(StagedSavedSort),
}

pub(super) struct SortPicker {
    pin: DraftPin,
    table: Id,
    app_lease: Rc<()>,
    visit: SortConsumerVisit,
    lease: SortSchemaLease,
    token: Rc<()>,
    paint: u64,
    source_caption: String,
    columns: Vec<(ColumnRef, String)>,
    destinations: Vec<(Id, String)>,
    column: usize,
    direction: SortDirection,
    destination: Option<usize>,
    keys: Vec<SortKey>,
    /// Saved keys whose name fits more than one column.
    ambiguous: Vec<ColumnRef>,
    staged: Option<Staged>,
    focus: [FocusHandle; 5],
    scroll: ScrollHandle,
}

impl SortPicker {
    pub(super) fn submit_label(&self, locale: Locale) -> &'static str {
        locale.label(if self.staged.is_some() {
            Msg::AddAction
        } else {
            Msg::Source("Stage Sort", "Duyệt cấu hình sắp xếp")
        })
    }

    pub(super) fn fields(&self) -> &[FocusHandle] {
        &self.focus
    }

    pub(super) fn reveal_focus(&self, window: &Window) {
        if let Some(index) = self.focus.iter().position(|focus| focus.is_focused(window)) {
            // First child is the read-only source; each following row owns
            // precisely one native focus handle.
            self.scroll.scroll_to_item(index + 1);
        }
    }

    fn chosen_key(&mut self) -> Option<&mut SortKey> {
        let column = &self.columns[self.column].0;
        self.keys
            .iter_mut()
            .find(|key| key.column.same_column(column))
    }

    /// The direction shown is the one of the chosen column.
    fn follow_key(&mut self) {
        if let Some(direction) = self.chosen_key().map(|key| key.direction) {
            self.direction = direction;
        }
    }

    fn enabled(&self, what: Adjust) -> bool {
        match what {
            Adjust::AddKey => {
                self.keys.len() < MAX_KEYS
                    && !self
                        .keys
                        .iter()
                        .any(|key| key.column.same_identity(&self.columns[self.column].0))
            }
            Adjust::RemoveKey => !self.keys.is_empty(),
            _ => true,
        }
    }
}

fn matches_query(locale: Locale, query: &str) -> bool {
    let query = fold_search(query.trim());
    query.is_empty()
        || fold_search(locale.label(TITLE)).contains(query.as_str())
        || "data.sort".contains(query.as_str())
}

fn destinations(draft: &Draft, table: &Id) -> Option<Vec<(Id, String)>> {
    let [_, _, output] = sort_authoring_fields()?;
    let variables = draft.document().variables();
    let names = file_form::name_counts(variables);
    Some(
        variables
            .iter()
            .filter(|variable| &variable.id != table && variable.validate_reference(output).is_ok())
            .map(|variable| {
                (
                    variable.id.clone(),
                    file_form::variable_label(variable, &names),
                )
            })
            .collect(),
    )
}

fn refusal(issue: SortBindingIssue) -> Msg {
    match issue {
        SortBindingIssue::WireTooLarge => TOO_LARGE,
        SortBindingIssue::Provider(_) => STALE,
        _ => REFUSED,
    }
}

fn source_caption(draft: &Draft, table: &Id) -> Option<String> {
    let variables = draft.document().variables();
    let mut found = variables.iter().filter(|variable| &variable.id == table);
    let variable = found.next()?;
    (found.next().is_none() && variable.ty == Scalar::DataTable)
        .then(|| file_form::variable_label(variable, &file_form::name_counts(variables)))
}

impl Studio {
    fn native_sort_offer(&self, picker: &Picker, cx: &App) -> Option<Rc<Offer>> {
        if !picker.searching()
            || picker.action_preview.is_some()
            || picker.family_menu_open
            || picker.is_composing(cx)
            || self.file_busy
            || self.settings.is_some()
            || self.palette.is_some()
            || self.property.is_some()
            || picker
                .filter
                .group
                .is_some_and(|group| group != Group::Data)
            || !matches_query(picker.filter.locale, picker.value(cx))
        {
            return None;
        }
        let draft = self.document.editable()?;
        let attached = self
            .tabular_metadata
            .as_ref()
            .filter(|attached| attached.pin.matches(self))?;
        let source = picker.table_source(draft, attached, &self.document_session)?;
        let schema = attached
            .attachment
            .describe_schema(draft.document(), &self.document_session, source)
            .ok()?;
        if !schema
            .columns()
            .iter()
            .any(|column| column.spec().kind == Scalar::Text && column.spec().available)
            || destinations(draft, source)?.is_empty()
        {
            return None;
        }
        Some(Rc::new(Offer {
            pin: DraftPin::current(self)?,
            lease: attached.lease.clone(),
            table: source.clone(),
            picker: picker.cancel.clone(),
            search: picker.phase.focus_handle(cx),
            query: picker.value(cx).to_owned(),
            group: picker.filter.group,
            locale: picker.filter.locale,
        }))
    }

    pub(super) fn native_sort_offer_button(
        &self,
        picker: &Picker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let offer = self.native_sort_offer(picker, cx)?;
        let keyboard = offer.clone();
        let title = offer.locale.label(TITLE);
        let id = format!(
            "picker-sort-authorized-{:p}-{}-{:?}-{}-{}",
            Rc::as_ptr(&offer.lease),
            offer.pin.revision,
            offer.group,
            offer.locale as u8,
            offer.query,
        );
        Some(
            button(theme, id)
                .debug_selector(|| "picker-sort-authorized".into())
                .track_focus(&picker.sort_offer_focus)
                .key_context("ActivateChoice")
                .aria_label(title)
                .aria_description(offer.locale.label(Msg::Source(
                    "Choose how to sort the columns of this table. Nothing runs while you edit.",
                    "Chọn cách sắp xếp các cột của bảng này. Không chạy gì khi bạn sửa.",
                )))
                .px_2()
                .child(title)
                .on_action(cx.listener(move |studio, _: &ActivateChoice, w, c| {
                    studio.begin_native_sort(&keyboard, w, c);
                }))
                .on_click(cx.listener(move |studio, _, w, c| {
                    studio.begin_native_sort(&offer, w, c);
                })),
        )
    }

    fn begin_native_sort(&mut self, offer: &Offer, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_window_active() || !offer.pin.matches(self) {
            return;
        }
        let Some(picker) = self.picker.as_ref() else {
            return;
        };
        if !picker.sort_offer_focus.is_rendered(window)
            || !offer.search.is_rendered(window)
            || self.native_sort_offer(picker, cx).is_none_or(|current| {
                !Rc::ptr_eq(&offer.lease, &current.lease)
                    || offer.table != current.table
                    || offer.picker != current.picker
                    || offer.search != current.search
                    || offer.query != current.query
                    || offer.group != current.group
                    || offer.locale != current.locale
            })
        {
            return;
        }
        self.start_sort_form(offer, window, cx);
    }

    pub(super) fn reopen_sort(
        &mut self,
        node: &lensweft_editor::CatalogAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(offer) = self.native_sort_offer(self.picker.as_ref().unwrap(), cx) else {
            return;
        };
        let Some(keys) = lensweft_editor::workflow::sort_binding::saved_sort_keys(node) else {
            return;
        };
        self.start_sort_form(&offer, w, cx);
        let (columns, ambiguous) =
            self.present_columns(keys.iter().map(|key| key.column.clone()).collect());
        let keys: Vec<_> = keys
            .iter()
            .zip(columns)
            .map(|(saved, column)| SortKey {
                column,
                direction: saved.direction,
            })
            .collect();
        let picker = self.picker.as_mut().unwrap();
        let Some(state) = picker.sort.as_mut() else {
            return;
        };
        state.destination = state
            .destinations
            .iter()
            .position(|(id, _)| Some(id) == node.bindings().outputs.get("table"));
        if !all_offered(&state.columns, keys.iter().map(|key| &key.column)) {
            picker.error = Some(offer.locale.label(RESELECT));
        }
        // Start at the first key, so that its direction is one press away.
        if let Some(index) = keys.iter().find_map(|key| {
            let same = |(column, _): &(ColumnRef, String)| column.same_column(&key.column);
            state.columns.iter().position(same)
        }) {
            state.column = index;
        }
        state.keys = keys;
        state.ambiguous = ambiguous;
        state.follow_key();
    }

    fn start_sort_form(&mut self, offer: &Offer, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.document.editable().unwrap();
        let table = offer.table.clone();
        let Some(source_caption) = source_caption(draft, &table) else {
            return;
        };
        let Some(destinations) = destinations(draft, &table) else {
            return;
        };
        let pin = DraftPin::for_draft(&self.document_session, draft);
        let attached = self.tabular_metadata.as_mut().unwrap();
        let prepared = (|| {
            let document = draft.document();
            let session = &self.document_session;
            let visit = attached
                .attachment
                .begin_sort_visit(document, session)
                .ok()?;
            let lease = attached
                .attachment
                .sort_lease(document, session, &visit, &table)
                .ok()?;
            let columns = {
                let proof = attached
                    .attachment
                    .authenticated_schema(document, session, &visit, &table, &lease)
                    .ok()?;
                tabular_authoring::text_choices(&proof, offer.locale)?
            };
            (!columns.is_empty() && !destinations.is_empty()).then_some((visit, lease, columns))
        })();
        let Some((visit, lease, columns)) = prepared else {
            self.picker.as_mut().unwrap().error = Some(offer.locale.label(STALE));
            cx.notify();
            return;
        };
        let state = SortPicker {
            pin,
            table,
            app_lease: offer.lease.clone(),
            visit,
            lease,
            token: Rc::new(()),
            paint: 0,
            source_caption,
            columns,
            destinations,
            column: 0,
            direction: SortDirection::Asc,
            destination: None,
            keys: Vec::new(),
            ambiguous: Vec::new(),
            staged: None,
            focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            scroll: ScrollHandle::new(),
        };
        window.focus(&state.focus[0], cx);
        let picker = self.picker.as_mut().unwrap();
        picker.error = None;
        picker.sort = Some(state);
        cx.notify();
    }

    fn native_sort_current(&self, state: &SortPicker, window: &Window, cx: &App) -> bool {
        window.is_window_active()
            && !self.file_busy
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
            && self.picker.as_ref().is_some_and(|picker| {
                !picker.family_menu_open
                    && picker.action_preview.is_none()
                    && !picker.is_composing(cx)
                    && picker.cancel.is_rendered(window)
            })
            && self.table_selection_current()
            && state.pin.matches(self)
            && self.tabular_metadata.as_ref().is_some_and(|attached| {
                attached.pin.matches(self)
                    && Rc::ptr_eq(&attached.lease, &state.app_lease)
                    && self.document.editable().is_some_and(|d| {
                        self.picker.as_ref().and_then(|picker| {
                            picker.table_source(d, attached, &self.document_session)
                        }) == Some(&state.table)
                            && attached
                                .attachment
                                .authenticated_schema(
                                    d.document(),
                                    &self.document_session,
                                    &state.visit,
                                    &state.table,
                                    &state.lease,
                                )
                                .is_ok()
                    })
            })
    }

    pub(super) fn retire_native_sort(&mut self, state: &SortPicker) {
        if let Some(attached) = &mut self.tabular_metadata
            && Rc::ptr_eq(&attached.lease, &state.app_lease)
        {
            attached.attachment.revoke_sort_visit(&state.visit);
        }
    }

    fn adjust_native_sort(
        &mut self,
        what: Adjust,
        token: &Rc<()>,
        paint: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.picker.as_ref().and_then(|picker| picker.sort.as_ref()) else {
            return;
        };
        if !Rc::ptr_eq(&state.token, token)
            || state.paint != paint
            || !state.enabled(what)
            || !state.focus[what as usize].is_rendered(window)
            || !self.native_sort_current(state, window, cx)
        {
            return;
        }
        let picker = self.picker.as_mut().unwrap();
        let state = picker.sort.as_mut().unwrap();
        match what {
            Adjust::Column => {
                state.column = (state.column + 1) % state.columns.len();
                state.follow_key();
            }
            Adjust::Direction => {
                state.direction = match state.direction {
                    SortDirection::Asc => SortDirection::Desc,
                    SortDirection::Desc => SortDirection::Asc,
                };
                let direction = state.direction;
                if let Some(key) = state.chosen_key() {
                    key.direction = direction;
                }
            }
            Adjust::AddKey => state.keys.push(SortKey {
                column: state.columns[state.column].0.clone(),
                direction: state.direction,
            }),
            Adjust::RemoveKey => {
                state.keys.pop();
            }
            Adjust::Destination => {
                state.destination = Some(
                    state
                        .destination
                        .map_or(0, |index| (index + 1) % state.destinations.len()),
                );
            }
        }
        state.paint = state.paint.wrapping_add(1);
        state.staged = None;
        picker.error = None;
        state.reveal_focus(window);
        cx.notify();
    }

    fn stage_native_sort(&self, state: &SortPicker, destination: &Id) -> Result<Staged, Msg> {
        if !all_offered(&state.columns, state.keys.iter().map(|key| &key.column)) {
            return Err(RESELECT);
        }
        let draft = self.document.editable().ok_or(STALE)?;
        let document = draft.document();
        let attachment = &self.tabular_metadata.as_ref().ok_or(STALE)?.attachment;
        let picker = self.picker.as_ref().ok_or(STALE)?;
        if let Some(target) = picker.saved_table.as_ref() {
            return attachment
                .stage_saved_sort_controls(
                    draft.workflow_draft(),
                    &self.document_session,
                    &state.visit,
                    &state.lease,
                    SortSavedStage {
                        target: target.clone(),
                        destination,
                        ordered_keys: &state.keys,
                    },
                )
                .map(Staged::Saved)
                .map_err(|error| match error {
                    SortControlIssue::Insert(SortInsertIssue::Binding(issue)) => refusal(issue),
                    SortControlIssue::Insert(SortInsertIssue::Authority(_))
                    | SortControlIssue::TargetChanged => STALE,
                    SortControlIssue::Insert(SortInsertIssue::Edit(_)) => REFUSED,
                });
        }
        // Only this synchronous borrow crosses Stage. The form holds
        // proposed bytes, the visit and the lease; it never stores proof.
        let proof = attachment
            .authenticated_schema(
                document,
                &self.document_session,
                &state.visit,
                &state.table,
                &state.lease,
            )
            .map_err(|_| STALE)?;
        let literal =
            build_sort_literal(document, &state.table, &proof, &state.keys).map_err(refusal)?;
        stage_sort_authoring(
            sort_authoring_fields().ok_or(REFUSED)?,
            &literal,
            document,
            &state.table,
            destination,
            Some(&proof),
        )
        .map_err(refusal)?;
        Ok(Staged::Insert(literal))
    }

    fn submit_native_sort(
        &mut self,
        token: &Rc<()>,
        paint: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &self.picker else { return };
        let Some(state) = &picker.sort else { return };
        if !Rc::ptr_eq(&state.token, token)
            || state.paint != paint
            || !picker.submit.is_rendered(window)
        {
            return;
        }
        let locale = picker.filter.locale;
        let error = if !self.native_sort_current(state, window, cx) {
            Some(STALE)
        } else if let (Some(index), false) = (state.destination, state.keys.is_empty()) {
            let (destination, _) = &state.destinations[index];
            if matches!(state.staged, Some(Staged::Saved(_))) {
                let picker = self.picker.as_mut().unwrap();
                let state = picker.sort.as_mut().unwrap();
                let Some(Staged::Saved(receipt)) = state.staged.take() else {
                    unreachable!()
                };
                state.paint = state.paint.wrapping_add(1);
                let draft = self.document.editable_mut().unwrap();
                let attached = self.tabular_metadata.as_mut().unwrap();
                if attached
                    .attachment
                    .apply_saved_sort_controls(
                        draft.workflow_draft_mut(),
                        &self.document_session,
                        &state.visit,
                        &state.lease,
                        picker.saved_table.as_ref().unwrap(),
                        receipt,
                    )
                    .is_ok()
                {
                    self.table_published();
                    self.close_picker(window, cx);
                    return;
                }
                Some(STALE)
            } else if let Some(Staged::Insert(literal)) = &state.staged {
                let anchor = self.capture_insert_edit_point(&picker.target, window);
                let target = &picker.target;
                let draft = self.document.editable_mut().unwrap();
                let attached = self.tabular_metadata.as_mut().unwrap();
                // The Editor must freshly borrow and validate the same live
                // lease, directed input/output, ordered key wire and exact slot.
                match draft.insert_native_sort(
                    target,
                    &mut attached.attachment,
                    (&state.table, destination, literal),
                    (&self.document_session, &state.visit, &state.lease),
                ) {
                    Ok(()) => {
                        self.set_notice(
                            Msg::Source(
                                "Sort added (authoring only)",
                                "Đã thêm Sắp xếp (chỉ soạn thảo)",
                            ),
                            false,
                        );
                        self.table_published();
                        self.close_picker(window, cx);
                        if let Some(anchor) = anchor {
                            self.finish_insert_edit_point(anchor, window, cx);
                        }
                        return;
                    }
                    Err(_) => Some(REFUSED),
                }
            } else {
                match self.stage_native_sort(state, destination) {
                    Ok(staged) => {
                        let picker = self.picker.as_mut().unwrap();
                        let state = picker.sort.as_mut().unwrap();
                        state.paint = state.paint.wrapping_add(1);
                        state.staged = Some(staged);
                        window.focus(&state.focus[0], cx);
                        state.reveal_focus(window);
                        None
                    }
                    Err(reason) => Some(reason),
                }
            }
        } else {
            Some(INCOMPLETE)
        };
        self.picker.as_mut().unwrap().error = error.map(|error| locale.label(error));
        cx.notify();
    }

    pub(super) fn native_sort_submit_button(
        &self,
        picker: &Picker,
        state: &SortPicker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let token = state.token.clone();
        let key = token.clone();
        let paint = state.paint;
        let title = if picker.saved_table.is_some() && state.staged.is_some() {
            picker.filter.locale.label(Msg::Apply)
        } else {
            state.submit_label(picker.filter.locale)
        };
        button(
            theme,
            format!("sort-picker-submit-{:p}-{paint}", Rc::as_ptr(&token)),
        )
        .debug_selector(|| "sort-picker-submit".into())
        .key_context("ActivateChoice")
        .track_focus(&picker.submit)
        .aria_label(title)
        .px_2()
        .child(title)
        .capture_key_down(cx.listener(|_, event: &KeyDownEvent, w, c| {
            if event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                w.prevent_default();
                c.stop_propagation();
            }
        }))
        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
            s.submit_native_sort(&key, paint, w, c);
        }))
        .on_click(cx.listener(move |s, _, w, c| {
            s.submit_native_sort(&token, paint, w, c);
        }))
    }

    pub(super) fn native_sort_fields(
        &self,
        state: &SortPicker,
        locale: Locale,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let direction = |direction| {
            locale.label(match direction {
                SortDirection::Asc => Msg::Source("Ascending", "Tăng dần"),
                SortDirection::Desc => Msg::Source("Descending", "Giảm dần"),
            })
        };
        let label = |what| match what {
            Adjust::Column => format!(
                "{}: {}",
                locale.label(Msg::Source("Text column", "Cột văn bản")),
                state.columns[state.column].1
            ),
            Adjust::Direction => direction(state.direction).to_owned(),
            Adjust::AddKey => locale
                .label(Msg::Source("Append sort key", "Thêm khóa sắp xếp"))
                .into(),
            Adjust::RemoveKey => locale
                .label(Msg::Source("Remove last key", "Bỏ khóa cuối"))
                .into(),
            Adjust::Destination => format!(
                "{}: {}",
                locale.label(Msg::Source("Result table", "Bảng kết quả")),
                state.destination.map_or(
                    locale.label(Msg::Source("Choose an existing table", "Chọn bảng hiện có")),
                    |index| state.destinations[index].1.as_str()
                )
            ),
        };
        div()
            .id("sort-picker-form")
            .debug_selector(|| "sort-picker-form".into())
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&state.scroll)
            .gap_1()
            .p_2()
            .child(
                div()
                    .id("sort-picker-source")
                    .role(Role::Label)
                    .child(format!(
                        "{}: {}",
                        locale.label(Msg::Source("Input table", "Bảng đầu vào")),
                        state.source_caption
                    ))
                    .children(self.recalled_note([&state.table], locale, theme)),
            )
            .children(Adjust::ALL.into_iter().map(|what| {
                let focus = state.focus[what as usize].clone();
                let name = what.selector();
                let token = state.token.clone();
                let key = token.clone();
                let paint = state.paint;
                let text = label(what);
                button(theme, format!("{name}-{:p}-{paint}", Rc::as_ptr(&token)))
                    .track_focus(&focus)
                    .debug_selector(move || name.into())
                    .key_context("ActivateChoice")
                    .px_2()
                    .aria_label(text.clone())
                    .when(!state.enabled(what), |control| {
                        control
                            .a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
                    })
                    .when(!state.enabled(what), |element| {
                        element.text_color(rgb(theme.muted))
                    })
                    .child(div().min_w_0().truncate().child(text))
                    .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                        s.adjust_native_sort(what, &key, paint, w, c);
                    }))
                    .on_click(cx.listener(move |s, _, w, c| {
                        s.adjust_native_sort(what, &token, paint, w, c);
                    }))
            }))
            .when_some(state.staged.as_ref(), |form, _| {
                form.child(
                    div()
                        .id("sort-picker-staged")
                        .debug_selector(|| "sort-picker-staged".into())
                        .role(Role::Status)
                        .child(locale.label(Msg::Source(
                            "Staged only. The schema will be checked again.",
                            "Mới duyệt cấu hình. Lược đồ sẽ được kiểm tra lại.",
                        ))),
                )
            })
            .children(state.keys.iter().enumerate().map(|(index, key)| {
                let caption = column_label(&state.columns, &state.ambiguous, &key.column, locale);

                div()
                    .id(("sort-picker-ordered-key", index))
                    .role(Role::Label)
                    .child(format!(
                        "{}. {} · {}",
                        index + 1,
                        caption,
                        direction(key.direction)
                    ))
            }))
    }
}
