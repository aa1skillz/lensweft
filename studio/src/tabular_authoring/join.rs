//! Saved Join uses the Editor’s ordered dual-source lease. Only explicit
//! confirmation publishes an empty synthetic pair for configuration checks.
use super::*;
use lensweft_editor::{
    CatalogAction, Input,
    workflow::column_identity::{
        ColumnRef,
        authoring_provider::{
            JoinConsumerVisit, JoinDatasetLease, JoinDatasetResultLease, JoinFormSelection,
            JoinInputSide, JoinSavedApply, JoinSavedFormStage, JoinSourceLease,
            NativeSortSchemaAttachment, SavedTableTarget, StagedSavedJoin,
        },
        saved::join_options,
    },
};
use tabular_authoring::saved::{RESELECT, STALE, all_offered, column_label};

const INVALID: Msg = Msg::Source(
    "Choose distinct key pairs and outputs. All projected column names must be unique.",
    "Chọn cặp khóa và bảng đích khác nhau. Tên các cột kết quả phải khác nhau.",
);
const CONFIRM: Msg = Msg::Source("Use two empty sample tables", "Dùng hai bảng mẫu trống");
const STAGE: Msg = Msg::Source("Stage Join", "Duyệt cấu hình nối");
const CONTROLS: [&str; 6] = [
    "join-left",
    "join-right",
    "join-add",
    "join-remove",
    "join-result",
    "join-unmatched",
];

struct Choices {
    dataset: JoinDatasetLease,
    columns: [Vec<(ColumnRef, String)>; 2],
    destinations: [Vec<(Id, String)>; 2],
    column: [usize; 2],
    selected: [usize; 2],
}

pub(super) struct JoinPicker {
    pin: DraftPin,
    issuer: Rc<()>,
    visit: JoinConsumerVisit,
    lease: JoinSourceLease,
    token: Rc<()>,
    sources: [Id; 2],
    labels: [String; 2],
    outputs: [Id; 2],
    pairs: Vec<(ColumnRef, ColumnRef)>,
    /// Saved keys whose name fits more than one column.
    ambiguous: Vec<ColumnRef>,
    choices: Option<Choices>,
    staged: Option<(JoinDatasetResultLease, StagedSavedJoin)>,
    focus: [FocusHandle; 6],
    scroll: ScrollHandle,
}

impl JoinPicker {
    pub(super) fn fields(&self) -> &[FocusHandle] {
        if self.choices.is_some() {
            &self.focus
        } else {
            &[]
        }
    }
    pub(super) fn reveal(&self, w: &Window) {
        if let Some(i) = self.focus.iter().position(|f| f.is_focused(w)) {
            self.scroll.scroll_to_item(i + 1);
        }
    }

    fn confirm(
        &mut self,
        owner: &mut NativeSortSchemaAttachment,
        draft: &Draft,
        session: &Rc<()>,
    ) -> Result<(), Msg> {
        let workflow = draft.workflow_draft();
        let mut input = owner
            .begin_join_input_draft(workflow, session, &self.visit, &self.lease)
            .map_err(|_| STALE)?;
        for side in [JoinInputSide::Left, JoinInputSide::Right] {
            input.confirm_empty(side).map_err(|_| INVALID)?;
        }
        let dataset = owner
            .publish_join_input_draft(workflow, session, &mut self.visit, &self.lease, &input)
            .map_err(|_| STALE)?;
        let form = owner
            .join_form_choices(workflow, session, &self.visit, &self.lease, &dataset)
            .map_err(|_| INVALID)?;
        let columns = form.columns().map(|side| {
            side.iter()
                .enumerate()
                .map(|(index, c)| {
                    (
                        c.column().clone(),
                        format!("{} · {}", index + 1, c.caption()),
                    )
                })
                .collect::<Vec<_>>()
        });
        let vars = draft.document().variables();
        let names = file_form::name_counts(vars);
        let destinations = form.destinations().map(|ids| {
            ids.iter()
                .filter_map(|id| {
                    let var = vars.iter().find(|v| &v.id == id)?;
                    Some((id.clone(), file_form::variable_label(var, &names)))
                })
                .collect::<Vec<_>>()
        });
        let mut selected = [0; 2];
        for side in 0..2 {
            selected[side] = destinations[side]
                .iter()
                .position(|(id, _)| id == &self.outputs[side])
                .ok_or(INVALID)?;
        }
        let offered = self.pairs_offered(&columns);
        self.choices = Some(Choices {
            dataset,
            columns,
            destinations,
            column: [0; 2],
            selected,
        });
        if offered { Ok(()) } else { Err(RESELECT) }
    }

    fn pairs_offered(&self, columns: &[Vec<(ColumnRef, String)>; 2]) -> bool {
        all_offered(&columns[0], self.pairs.iter().map(|(left, _)| left))
            && all_offered(&columns[1], self.pairs.iter().map(|(_, right)| right))
    }

    fn adjust(&mut self, index: usize) -> Result<(), Msg> {
        let choices = self.choices.as_mut().ok_or(STALE)?;
        self.staged = None;
        match index {
            0 | 1 => {
                choices.column[index] = (choices.column[index] + 1) % choices.columns[index].len()
            }
            2 => {
                let [left, right] =
                    std::array::from_fn(|i| choices.columns[i][choices.column[i]].0.clone());
                if self.pairs.len() >= 32
                    || self
                        .pairs
                        .iter()
                        .any(|(a, b)| a.same_identity(&left) || b.same_identity(&right))
                {
                    return Err(INVALID);
                }
                self.pairs.push((left, right));
            }
            3 => {
                self.pairs.pop();
            }
            4 | 5 => {
                let side = index - 4;
                // Cycle both outputs independently so even a fully occupied
                // pair can be swapped. Stage always checks distinctness.
                choices.selected[side] =
                    (choices.selected[side] + 1) % choices.destinations[side].len();
                self.outputs[side] = choices.destinations[side][choices.selected[side]].0.clone();
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    fn submit(
        &mut self,
        owner: &mut NativeSortSchemaAttachment,
        draft: &mut Draft,
        session: &Rc<()>,
        target: &SavedTableTarget,
    ) -> Result<bool, Msg> {
        let Some(choices) = &self.choices else {
            return self.confirm(owner, draft, session).map(|()| false);
        };
        let dataset = &choices.dataset;
        if let Some((publication, staged)) = self.staged.take() {
            owner
                .apply_saved_join(
                    draft.workflow_draft_mut(),
                    session,
                    &self.visit,
                    &self.lease,
                    JoinSavedApply {
                        dataset,
                        publication: &publication,
                        expected_target: target,
                        staged,
                    },
                )
                .map_err(|_| STALE)?;
            return Ok(true);
        }
        if !self.pairs_offered(&choices.columns) {
            return Err(RESELECT);
        }
        let d = draft.workflow_draft();
        let prepared = owner
            .prepare_join_form(
                d,
                session,
                &self.visit,
                &self.lease,
                JoinFormSelection {
                    dataset,
                    ordered_pairs: &self.pairs,
                    destinations: self.outputs.each_ref(),
                },
            )
            .map_err(|_| INVALID)?;
        let publication = owner
            .publish_join_form(d, session, &mut self.visit, &self.lease, dataset, &prepared)
            .map_err(|_| INVALID)?;
        let staged = owner
            .stage_saved_join_form(
                d,
                session,
                &self.visit,
                &self.lease,
                JoinSavedFormStage {
                    target: target.clone(),
                    dataset,
                    prepared: &prepared,
                    publication: &publication,
                },
            )
            .map_err(|_| STALE)?;
        self.staged = Some((publication, staged));
        Ok(false)
    }
}

impl Studio {
    pub(super) fn reopen_join(
        &mut self,
        node: &CatalogAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<()> {
        let variable = |k: &str| match node.bindings().inputs.get(k)? {
            Input::Variable(id) => Some(id),
            _ => None,
        };
        let sources = [variable("left")?, variable("right")?];
        let outputs = [
            node.bindings().outputs.get("table")?.clone(),
            node.bindings().outputs.get("unmatched")?.clone(),
        ];
        let (left, right) = join_options(node)?
            .paired_keys()
            .map(|(l, r)| (l.clone(), r.clone()))
            .unzip();
        let (left, mut ambiguous) = self.present_columns(left);
        let (right, others) = self.present_columns(right);
        ambiguous.extend(others);
        let pairs = left.into_iter().zip(right).collect();
        let pin = DraftPin::current(self)?;
        let draft = self.document.editable()?;
        let vars = draft.document().variables();
        let names = file_form::name_counts(vars);
        let labels = sources.map(|id| {
            file_form::variable_label(vars.iter().find(|v| &v.id == id).unwrap(), &names)
        });
        let owner = self.tabular_metadata.as_mut()?;
        let visit = owner
            .attachment
            .begin_join_visit(draft.workflow_draft(), &self.document_session, sources)
            .ok()?;
        let lease = owner
            .attachment
            .join_source_lease(draft.workflow_draft(), &self.document_session, &visit)
            .ok()?;
        let picker = self.picker.as_mut()?;
        picker.join = Some(JoinPicker {
            pin,
            issuer: owner.lease.clone(),
            visit,
            lease,
            token: Rc::new(()),
            sources: sources.map(Clone::clone),
            labels,
            outputs,
            pairs,
            ambiguous,
            choices: None,
            staged: None,
            focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            scroll: ScrollHandle::new(),
        });
        w.focus(&picker.submit, cx);
        cx.notify();
        Some(())
    }

    fn join_activate(
        &mut self,
        token: &Rc<()>,
        index: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &self.picker else { return };
        let Some(state) = &picker.join else { return };
        let focus = index.map_or(&picker.submit, |i| &state.focus[i]);
        if !Rc::ptr_eq(token, &state.token) || !focus.is_rendered(w) || !w.is_window_active() {
            return;
        }
        let live = state.pin.matches(self)
            && self.table_selection_current()
            && !self.file_busy
            && self.in_memory.is_none()
            && self.settings.is_none()
            && self.palette.is_none()
            && self.variables.is_none()
            && self.property.is_none()
            && self.typed_json_edit.is_none()
            && self.binding_lens.is_none()
            && self.debugger.is_none()
            && self.test_panel.is_none()
            && self.live_presentation.is_none()
            && self.tabular_metadata.as_ref().is_some_and(|owner| {
                Rc::ptr_eq(&owner.lease, &state.issuer)
                    && owner.pin.matches(self)
                    && owner
                        .attachment
                        .join_schemas(
                            self.document.editable().unwrap().workflow_draft(),
                            &self.document_session,
                            &state.visit,
                            &state.lease,
                        )
                        .is_ok()
            });
        let picker = self.picker.as_mut().unwrap();
        let state = picker.join.as_mut().unwrap();
        state.token = Rc::new(());
        let result = if !live {
            Err(STALE)
        } else if let Some(i) = index {
            state.adjust(i).map(|()| false)
        } else {
            state.submit(
                &mut self.tabular_metadata.as_mut().unwrap().attachment,
                self.document.editable_mut().unwrap(),
                &self.document_session,
                picker.saved_table.as_ref().unwrap(),
            )
        };
        if matches!(result, Ok(true)) {
            self.table_published();
            self.close_picker(w, cx);
            return;
        }
        picker.error = result.err().map(|msg| picker.filter.locale.label(msg));
        if state.choices.is_some() {
            w.focus(&state.focus[index.unwrap_or(0)], cx);
            state.reveal(w);
        }
        cx.notify();
    }

    fn join_button(
        &self,
        picker: &Picker,
        state: &JoinPicker,
        index: Option<usize>,
        label: String,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let name = index.map_or("join-submit", |i| CONTROLS[i]);
        let focus = index.map_or(&picker.submit, |i| &state.focus[i]);
        let token = state.token.clone();
        let key = token.clone();
        button(theme, (name, Rc::as_ptr(&token) as usize))
            .debug_selector(move || name.into())
            .track_focus(focus)
            .key_context("ActivateChoice")
            .aria_label(label.clone())
            .px_2()
            .flex_none()
            .child(div().min_w_0().truncate().child(label))
            .capture_key_down(cx.listener(|_, e: &KeyDownEvent, w, c| {
                if e.is_held && matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    w.prevent_default();
                    c.stop_propagation();
                }
            }))
            .on_action(
                cx.listener(move |s, _: &ActivateChoice, w, c| s.join_activate(&key, index, w, c)),
            )
            .on_click(cx.listener(move |s, _, w, c| s.join_activate(&token, index, w, c)))
    }

    pub(super) fn join_submit(
        &self,
        picker: &Picker,
        state: &JoinPicker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let msg = if state.choices.is_none() {
            CONFIRM
        } else if state.staged.is_none() {
            STAGE
        } else {
            Msg::Apply
        };
        self.join_button(
            picker,
            state,
            None,
            picker.filter.locale.label(msg).into(),
            theme,
            cx,
        )
    }

    pub(super) fn join_fields(
        &self,
        picker: &Picker,
        state: &JoinPicker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = picker.filter.locale;
        let label = |en, vi| locale.label(Msg::Source(en, vi));
        let mut body = div()
            .id("join-form")
            .debug_selector(|| "join-form".into())
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&state.scroll)
            .child(
                div()
                    .flex_none()
                    .child(format!(
                        "{} · {} + {}",
                        label("Inner join · one to one", "Nối trong · một đối một"),
                        state.labels[0],
                        state.labels[1]
                    ))
                    .children(self.recalled_note(&state.sources, locale, theme)),
            );
        let Some(c) = &state.choices else {
            return body.child(label("Check the configuration with two empty sample tables. No source rows are read or saved.","Kiểm tra cấu hình bằng hai bảng mẫu trống. Không đọc hay lưu hàng dữ liệu nguồn."));
        };
        let labels = [
            format!(
                "{} · {}",
                label("Left column", "Cột trái"),
                c.columns[0][c.column[0]].1
            ),
            format!(
                "{} · {}",
                label("Right column", "Cột phải"),
                c.columns[1][c.column[1]].1
            ),
            label("Add key pair", "Thêm cặp khóa").to_owned(),
            label("Remove last pair", "Bỏ cặp cuối").to_owned(),
            format!(
                "{} · {}",
                label("Result", "Kết quả"),
                c.destinations[0][c.selected[0]].1
            ),
            format!(
                "{} · {}",
                label("Unmatched", "Không khớp"),
                c.destinations[1][c.selected[1]].1
            ),
        ];
        for (i, text) in labels.into_iter().enumerate() {
            body = body.child(self.join_button(picker, state, Some(i), text, theme, cx));
        }
        for (i, (a, b)) in state.pairs.iter().enumerate() {
            let caption = |side: usize, key: &ColumnRef| {
                column_label(&c.columns[side], &state.ambiguous, key, locale)
            };
            let pair = format!("{}. {} ↔ {}", i + 1, caption(0, a), caption(1, b));
            body = body.child(
                div()
                    .id(("join-pair", i))
                    .role(Role::Label)
                    .aria_label(pair.clone())
                    .flex_none()
                    .child(pair),
            );
        }
        body
    }
}
