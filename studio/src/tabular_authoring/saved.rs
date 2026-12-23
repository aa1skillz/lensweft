//! Properties reuses the operation's native form, with a node target instead
//! of an insertion slot. No saved column can establish a live definition.
use crate::studio::*;
use lensweft_editor::{
    Input, Scope,
    workflow::column_identity::{authoring_provider::SavedTableTarget, saved::keeps_names},
};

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
    "Define the source columns in Variables before editing this step.",
    "Khai báo cột nguồn trong Biến trước khi sửa bước này.",
);
const WITHOUT_NAMES: Msg = Msg::Source(
    "This step is saved without its column names. They are too long or there was no room for them. Define the columns again after reopening.",
    "Bước này được lưu mà không có tên cột vì tên quá dài hoặc không đủ chỗ. Sau khi mở lại, hãy khai báo lại cột.",
);
const TABLE_STEPS: [&str; 6] = [
    "data.filter",
    "data.validate",
    "data.sort",
    "data.group",
    "data.deduplicate",
    "data.join",
];

impl Picker {
    /// The tables with known columns that a step at this gap can read: those
    /// that earlier steps write, the closest first, then the defined Input.
    fn table_sources<'a>(
        &self,
        draft: &'a Draft,
        attached: &tabular_authoring::AttachedTabularMetadata,
        session: &Rc<()>,
    ) -> Vec<&'a Id> {
        let document = draft.document();
        let input = document
            .variables()
            .iter()
            .find(|variable| variable.id == attached.table && variable.scope == Scope::Input)
            .map(|variable| &variable.id);
        let mut sources = draft
            .editor()
            .prior_tables(&self.target.slot)
            .unwrap_or_default();
        sources.extend(input);
        sources.retain(|id| {
            attached
                .attachment
                .describe_schema(document, session, id)
                .is_ok()
        });
        sources
    }

    // A saved operation is directed by its exact table binding. A new one
    // reads the closest table unless the user chose another.
    pub(in crate::studio) fn table_source<'a>(
        &self,
        draft: &'a Draft,
        attached: &tabular_authoring::AttachedTabularMetadata,
        session: &Rc<()>,
    ) -> Option<&'a Id> {
        let Some(target) = &self.saved_table else {
            let sources = self.table_sources(draft, attached, session);
            return sources
                .iter()
                .find(|id| Some(**id) == self.table_choice.as_ref())
                .or(sources.first())
                .copied();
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
    /// Which table the offered steps read. Shown only when there is a choice.
    pub(in crate::studio) fn table_choice_button(
        &self,
        picker: &Picker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let draft = self.document.editable()?;
        let attached = self
            .tabular_metadata
            .as_ref()
            .filter(|attached| attached.pin.matches(self))?;
        if picker.saved_table.is_some() {
            return None;
        }
        let sources = picker.table_sources(draft, attached, &self.document_session);
        if sources.len() < 2 {
            return None;
        }
        let current = picker.table_source(draft, attached, &self.document_session)?;
        let at = sources.iter().position(|id| *id == current)?;
        let next = sources[(at + 1) % sources.len()].clone();
        let variables = draft.document().variables();
        let variable = variables.iter().find(|variable| &variable.id == current)?;
        let locale = picker.filter.locale;
        let label = format!(
            "{} {} · {}/{}",
            locale.label(Msg::Source("Table to read:", "Bảng cần đọc:")),
            file_form::variable_label(variable, &file_form::name_counts(variables)),
            at + 1,
            sources.len()
        );
        let pin = DraftPin::current(self)?;
        let owner = picker.cancel.clone();
        let choose = Rc::new(
            move |s: &mut Studio, w: &mut Window, c: &mut Context<Studio>| {
                if !w.is_window_active() || !pin.matches(s) {
                    return;
                }
                if let Some(picker) = s.picker.as_mut().filter(|picker| {
                    picker.cancel == owner
                        && picker.searching()
                        && picker.table_choice_focus.is_rendered(w)
                }) {
                    picker.table_choice = Some(next.clone());
                    c.notify();
                }
            },
        );
        let key = choose.clone();
        Some(
            button(theme, "picker-table-choice")
                .debug_selector(|| "picker-table-choice".into())
                .track_focus(&picker.table_choice_focus)
                .key_context("ActivateChoice")
                .aria_label(label.clone())
                .aria_description(locale.label(Msg::Source(
                    "Press to read the next table that has defined columns.",
                    "Nhấn để đọc bảng kế tiếp đã khai báo cột.",
                )))
                .min_w_0()
                .px_2()
                .child(div().min_w_0().truncate().child(label))
                .on_click(cx.listener(move |s, _, w, c| choose(s, w, c)))
                .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| key(s, w, c)))
                .into_any_element(),
        )
    }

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
        if action.version() != 1 || !TABLE_STEPS.contains(&action.id()) {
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
        let notice = (keeps_names(node) == Some(false)).then(|| {
            div()
                .id("saved-table-without-names")
                .debug_selector(|| "saved-table-without-names".into())
                .role(Role::Note)
                .whitespace_normal()
                .child(self.locale.label(WITHOUT_NAMES))
        });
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
                a.attachment
                    .describe_schema(draft.document(), &self.document_session, id)
                    .is_ok()
            });
        }
        let Some(active) = active else {
            let panel = panel.child(self.locale.label(DEFINE)).children(notice);
            return Some(panel.into_any_element());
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
        // Below the button, which must stay in reach in a small window.
        Some(panel.children(notice).into_any_element())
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
        self.remember_columns();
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
        // Properties may be closed, so the status line says it as well.
        let unnamed = self.document.editable().is_some_and(|draft| {
            matches!(draft.selected_node(), Some(Node::Action { action: Action::Catalog(node), .. })
                if keeps_names(node) == Some(false))
        });
        if unnamed {
            self.set_notice(WITHOUT_NAMES, false);
        }
    }
}
