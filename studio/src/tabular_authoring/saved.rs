//! Properties reuses the operation's native form, with a node target instead
//! of an insertion slot. No saved column can establish a live definition.
use crate::studio::*;
use lensweft_editor::{Input, workflow::column_identity::authoring_provider::SavedTableTarget};

pub(in crate::studio) const RESELECT: Msg = Msg::Source(
    "The schema changed. Remove unresolved keys or rules and select their columns again.",
    "Lược đồ đã đổi. Xóa khóa hoặc quy tắc thiếu cột rồi chọn lại cột.",
);
pub(in crate::studio) const MISSING: Msg = Msg::Source("Unresolved column", "Cột chưa xác định");
pub(in crate::studio) const STALE: Msg = Msg::Source(
    "The draft, selection or schema changed. Nothing was saved. Close and reopen this form.",
    "Bản nháp, lựa chọn hoặc lược đồ đã đổi. Chưa lưu thay đổi. Hãy đóng và mở lại biểu mẫu.",
);
const DEFINE: Msg = Msg::Source(
    "Define the source columns in Variables → Inputs before editing this step.",
    "Khai báo cột nguồn trong Biến → Đầu vào trước khi sửa bước này.",
);

impl Picker {
    // A saved operation is directed by its exact table binding. Insert keeps
    // using the original Define. Sort has its own, narrower lender.
    pub(in crate::studio) fn table_source<'a>(
        &self,
        draft: &'a Draft,
        original: &'a Id,
    ) -> Option<&'a Id> {
        let Some(target) = &self.saved_table else {
            return Some(original);
        };
        let Node::Action {
            id,
            action: Action::Catalog(node),
        } = draft.selected_node()?
        else {
            return None;
        };
        let Input::Variable(source) = node.bindings().inputs.get("table")? else {
            return None;
        };
        (id == &target.node_id).then_some(source)
    }
}

impl Studio {
    pub(in crate::studio) fn saved_table_properties(
        &self,
        draft: &Draft,
        action: &Action,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let Action::Catalog(node) = action else {
            return None;
        };
        if action.version() != 1
            || !matches!(
                action.id(),
                "data.filter"
                    | "data.validate"
                    | "data.sort"
                    | "data.group"
                    | "data.deduplicate"
                    | "data.join"
            )
        {
            return None;
        }
        let join = action.id() == "data.join";
        let sources = if join {
            &["left", "right"][..]
        } else {
            &["table"][..]
        };
        let pin = DraftPin::current(self)?;
        let selected = draft.selected.clone()?;
        let label = self
            .locale
            .label(Msg::Source("Edit table step", "Sửa bước bảng"));
        let hint = self.locale.label(Msg::Source(
            "Authoring only. No rows will run.",
            "Chỉ soạn thảo. Không chạy dữ liệu.",
        ));
        let mut panel = div().flex().flex_col().min_w_0().gap_2().child(hint);
        let vars = draft.document().variables();
        let names = file_form::name_counts(vars);
        let mut active = self
            .tabular_metadata
            .as_ref()
            .filter(|a| a.pin.matches(self));
        for key in sources {
            let Some(Input::Variable(id)) = node.bindings().inputs.get(*key) else {
                return None;
            };
            let var = vars.iter().find(|v| &v.id == id)?;
            panel = panel.child(file_form::variable_label(var, &names));
            active = active.filter(|a| {
                (action.id() != "data.sort" || &a.table == id)
                    && a.attachment
                        .describe_schema(draft.document(), &self.document_session, id)
                        .is_ok()
            });
        }
        let Some(active) = active else {
            let message = if action.id() == "data.sort"
                && self
                    .tabular_metadata
                    .as_ref()
                    .is_some_and(|a| a.pin.matches(self))
            {
                Msg::Source(
                    "Sort needs this input to be the first table defined in the session. Reopen the saved file and define its columns first.",
                    "Sort cần bảng đầu vào này được khai báo đầu tiên trong phiên. Hãy mở lại tệp đã lưu và khai báo cột của bảng này trước.",
                )
            } else {
                DEFINE
            };
            return Some(panel.child(self.locale.label(message)).into_any_element());
        };
        let receipt = active.lease.clone();
        let bounds = self.edit_all_bounds.clone();
        let open = Rc::new(
            move |s: &mut Studio, w: &mut Window, c: &mut Context<Studio>| {
                if s.blocked(c)
                    || !w.is_window_active()
                    || !s.edit_all_focus.is_rendered(w)
                    || !pin.matches(s)
                    || !s
                        .tabular_metadata
                        .as_ref()
                        .is_some_and(|a| Rc::ptr_eq(&receipt, &a.lease))
                {
                    return;
                }
                let Some(draft) = s.document.editable().filter(|d| {
                    d.selected.as_ref() == Some(&selected) && d.additional_steps.is_empty()
                }) else {
                    return;
                };
                let Some(Node::Action { action, .. }) = draft.selected_node() else {
                    return;
                };
                let action = action.clone();
                let target = SavedTableTarget {
                    workflow: draft.document().id().clone(),
                    revision: pin.revision,
                    node_id: selected.clone(),
                };
                s.open_picker(
                    draft.target_after_selection(),
                    point(px(0.), px(0.)),
                    Some(s.edit_all_focus.clone()),
                    true,
                    w,
                    c,
                );
                let Some(picker) = s.picker.as_mut() else {
                    return;
                };
                picker.saved_table = Some(target);
                let Action::Catalog(node) = &action else {
                    unreachable!()
                };
                match action.id() {
                    "data.join" => {
                        s.reopen_join(node, w, c);
                    }
                    "data.sort" => s.reopen_sort(node, w, c),
                    "data.group" | "data.deduplicate" => s.reopen_grouping(action.id(), node, w, c),
                    _ => s.reopen_predicate(action.id(), node, w, c),
                }
                if s.picker
                    .as_ref()
                    .is_some_and(|p| !p.authorizing_tabular_insert())
                {
                    s.close_picker(w, c);
                    s.set_notice(DEFINE, true);
                }
            },
        );
        let key = open.clone();
        panel = panel.child(
            button(theme, "saved-table-edit")
                .debug_selector(|| "saved-table-edit".into())
                .track_focus(&self.edit_all_focus)
                .key_context("ActivateChoice")
                .relative()
                .child(
                    canvas(
                        move |current, _, _| bounds.set(Some(current.dilate(px(1.)))),
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .aria_label(label)
                .aria_description(hint)
                .px_2()
                .child(label)
                .on_click(cx.listener(move |s, _, w, c| open(s, w, c)))
                .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| key(s, w, c))),
        );
        Some(panel.into_any_element())
    }

    pub(in crate::studio) fn table_selection_current(&self) -> bool {
        self.picker
            .as_ref()
            .and_then(|p| p.saved_table.as_ref())
            .is_none_or(|t| {
                self.document.editable().is_some_and(|d| {
                    d.selected.as_ref() == Some(&t.node_id)
                        && d.additional_steps.is_empty()
                        && d.document().revision() == t.revision
                        && d.document().id() == &t.workflow
                })
            })
    }

    pub(in crate::studio) fn table_published(&mut self) {
        if let (Some(pin), Some(attached)) =
            (DraftPin::current(self), self.tabular_metadata.as_mut())
        {
            attached.pin = pin;
            attached.lease = Rc::new(());
        }
        if self
            .picker
            .as_ref()
            .is_some_and(|p| p.saved_table.is_some())
        {
            self.set_notice(
                Msg::Source(
                    "Table step updated (authoring only)",
                    "Đã sửa bước bảng (chỉ soạn thảo)",
                ),
                false,
            );
        }
    }
}
