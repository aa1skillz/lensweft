//! Properties reuses the operation's native form, with a node target instead
//! of an insertion slot. The names that saved steps hold are offered as known
//! columns. They prove nothing about a file: a run still looks for each one.
use crate::studio::*;
use lensweft_editor::{
    CatalogAction, Input, Scope,
    workflow::column_identity::{
        ColumnRef,
        authoring_provider::{SavedColumn, SavedTableTarget},
        saved::keeps_names,
    },
    workflow::{
        typed_join::{saved_compare, saved_typed_join},
        typed_table::{TypedTableConfig, saved_typed_table},
    },
};
use lensweft_runtime::runtime_v1::{CompareColumnProblem, Failure, Terminal};

pub(in crate::studio) const RESELECT: Msg = Msg::Source(
    "A column of this step was not found, or its name fits more than one. Remove it here and choose again, or correct the columns in Data first.",
    "Không tìm thấy một cột của bước này, hoặc tên của nó khớp nhiều cột. Hãy bỏ cột đó ở đây rồi chọn lại, hoặc sửa danh sách cột trong Dữ liệu trước.",
);
pub(in crate::studio) const MISSING: Msg = Msg::Source("not in this table", "không có trong bảng");
const AMBIGUOUS: Msg = Msg::Source("fits more than one column", "khớp nhiều cột");
const UNNAMED: Msg = Msg::Source("Unknown column", "Cột không rõ tên");
pub(in crate::studio) const FROM_WORKFLOW: Msg = Msg::Source(
    "come from this workflow, not from a file opened now. To update them, choose the file again in the step that reads it, or use Define columns in Data.",
    "lấy từ quy trình này, không phải từ tệp vừa mở. Để cập nhật, hãy chọn lại tệp ở bước đọc tệp, hoặc dùng Định nghĩa cột trong Dữ liệu.",
);
pub(in crate::studio) const STALE: Msg = Msg::Source(
    "The draft, selection or schema changed. Nothing was saved. Close and reopen this form.",
    "Bản nháp, lựa chọn hoặc lược đồ đã đổi. Chưa lưu thay đổi. Hãy đóng và mở lại biểu mẫu.",
);
pub(in crate::studio) const DEFINE: Msg = Msg::Source(
    "Define the source columns in Data before editing this step.",
    "Khai báo cột nguồn trong Dữ liệu trước khi sửa bước này.",
);
const WITHOUT_NAMES: Msg = Msg::Source(
    "This step is saved without its column names. They are too long or there was no room for them. Define the columns again after reopening.",
    "Bước này được lưu mà không có tên cột vì tên quá dài hoặc không đủ chỗ. Sau khi mở lại, hãy khai báo lại cột.",
);
const TABLE_STEPS: [&str; 7] = [
    "data.filter",
    "data.validate",
    "data.sort",
    "data.group",
    "data.deduplicate",
    "data.join",
    "data.map_columns",
];

/// Whether this step of version 2 has a form. The others only show what they do.
pub(in crate::studio) fn has_typed_form(node: &CatalogAction) -> bool {
    let table = saved_typed_table(node);
    matches!(
        table,
        Some(
            TypedTableConfig::Filter(_)
                | TypedTableConfig::Sort(_)
                | TypedTableConfig::Group(_)
                | TypedTableConfig::Columns(_)
        )
    ) || saved_typed_join(node).is_some()
        || saved_compare(node).is_some()
}

/// A saved table step and the names of the inputs that hold its tables.
fn table_sources(action: &Action) -> Option<(&CatalogAction, &'static [&'static str])> {
    let Action::Catalog(node) = action else {
        return None;
    };
    // Version 1 of Map columns takes a mapping, which the general form shows.
    let first = action.version() == 1 && action.id() != "data.map_columns";
    let formed = first || has_typed_form(node);
    (formed && TABLE_STEPS.contains(&action.id())).then(|| {
        let sources: &[&str] = if action.id() == "data.join" {
            &["left", "right"]
        } else {
            &["table"]
        };
        (node.as_ref(), sources)
    })
}

/// How a form names a column of its step. One that is not among the choices is
/// named as it was saved.
pub(in crate::studio) fn column_label(
    columns: &[(ColumnRef, String)],
    ambiguous: &[ColumnRef],
    key: &ColumnRef,
    locale: Locale,
) -> String {
    if let Some((_, label)) = columns.iter().find(|(column, _)| column.same_column(key)) {
        return label.clone();
    }
    lost_label(key.saved_name(), ambiguous.contains(key), locale)
}

/// The same for a column of which only the name is known. The name comes first,
/// because a narrow field shows the start.
pub(in crate::studio) fn lost_label(name: Option<&str>, several: bool, locale: Locale) -> String {
    let reason = locale.label(if several { AMBIGUOUS } else { MISSING });
    let name = name.map_or_else(|| locale.label(UNNAMED).to_owned(), run_results::readable);
    format!("{name}, {reason}")
}

/// Whether each of these columns can still be chosen in this form.
pub(in crate::studio) fn all_offered<'a>(
    columns: &[(ColumnRef, String)],
    keys: impl IntoIterator<Item = &'a ColumnRef>,
) -> bool {
    keys.into_iter()
        .all(|key| columns.iter().any(|(column, _)| column.same_column(key)))
}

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

    /// The tables that a Join at this place can read. The one that is read first
    /// gives the rows, and the closest one is looked through for matches.
    pub(in crate::studio) fn join_tables(
        &self,
        draft: &Draft,
        attached: &tabular_authoring::AttachedTabularMetadata,
        session: &Rc<()>,
    ) -> Vec<Id> {
        let mut tables = self.table_sources(draft, attached, session);
        tables.reverse();
        let chosen = |id: &&Id| Some(*id) == self.table_choice.as_ref();
        if let Some(at) = tables.iter().position(chosen) {
            let chosen = tables.remove(at);
            tables.insert(0, chosen);
        }
        // The closest of the others is the first guess for the matches.
        if tables.len() > 2 {
            let closest = tables.remove(tables.len() - 1);
            tables.insert(1, closest);
        }
        tables.into_iter().cloned().collect()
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

/// The columns that a step names itself, each with the table that it reads, in
/// the order in which the step keeps them.
pub(in crate::studio) fn names_of(step: &CatalogAction) -> Vec<(Id, String)> {
    let of = |side: &str, columns: Vec<&ColumnRef>| {
        let table = match step.bindings().inputs.get(side) {
            Some(Input::Variable(id)) => Some(id.clone()),
            _ => None,
        };
        let names = columns.into_iter().filter_map(ColumnRef::saved_name);
        let names: Vec<_> = names.map(str::to_owned).collect();
        { table.into_iter() }
            .flat_map(move |id| names.clone().into_iter().map(move |n| (id.clone(), n)))
    };
    let both =
        |[left, right]: [Vec<&ColumnRef>; 2]| of("left", left).chain(of("right", right)).collect();
    if let Some(compare) = saved_compare(step) {
        both(compare.references())
    } else if let Some(join) = saved_typed_join(step) {
        both(join.references())
    } else if let Some(table) = saved_typed_table(step) {
        let columns = table.columns().into_iter();
        of("table", columns.map(|(column, _)| column).collect()).collect()
    } else {
        Vec::new()
    }
}

impl Studio {
    /// The tables that the step of this popup can read, with their names. A saved
    /// one cannot read what it writes.
    pub(in crate::studio) fn readable_tables(&self, picker: &Picker) -> Vec<(Id, String)> {
        let (Some(draft), Some(attached)) =
            (self.document.editable(), self.tabular_metadata.as_ref())
        else {
            return Vec::new();
        };
        let session = &self.document_session;
        let mut tables = match &picker.saved_table {
            None => picker.table_sources(draft, attached, session),
            Some(target) => {
                let mut tables = draft
                    .editor()
                    .tables_before(&target.node_id)
                    .unwrap_or_default();
                let inputs = draft.document().variables().iter();
                let inputs = inputs.filter(|one| one.scope == Scope::Input);
                tables.extend(inputs.map(|one| &one.id));
                let known = &attached.attachment;
                tables.retain(|id| known.describe_schema(draft.document(), session, id).is_ok());
                if let Some(Node::Action {
                    action: Action::Catalog(node),
                    ..
                }) = draft.node(&target.node_id)
                {
                    tables.retain(|id| !node.bindings().outputs.values().any(|out| out == *id));
                }
                tables
            }
        };
        let mut seen = std::collections::HashSet::new();
        tables.retain(|id| seen.insert(*id));
        let named = tables.into_iter().filter_map(|id| {
            let name = predicate_picker::source_caption(draft, id)?;
            Some((id.clone(), name))
        });
        named.collect()
    }

    /// The columns of one saved step as the present columns of its table, and
    /// those whose name fits more than one. A column that is not found stays as
    /// it was saved: the form names it and never puts another in its place.
    pub(in crate::studio) fn present_columns(
        &self,
        step: Vec<ColumnRef>,
    ) -> (Vec<ColumnRef>, Vec<ColumnRef>) {
        let Some(attached) = &self.tabular_metadata else {
            return (step, Vec::new());
        };
        let found = attached.attachment.find_saved_columns(&step);
        let mut ambiguous = Vec::new();
        let columns = step
            .into_iter()
            .zip(found)
            .map(|(saved, found)| match found {
                SavedColumn::Found(live) => live,
                SavedColumn::Missing => saved,
                SavedColumn::Ambiguous => {
                    ambiguous.push(saved.clone());
                    saved
                }
            })
            .collect();
        (columns, ambiguous)
    }

    /// Where the offered column names come from, if that is only the workflow.
    pub(in crate::studio) fn recalled_note<'a>(
        &self,
        tables: impl IntoIterator<Item = &'a Id>,
        locale: Locale,
        theme: Theme,
    ) -> Option<Stateful<Div>> {
        self.recalled_note_of(None, tables, locale, theme)
    }

    /// The same, naming the table where another one beside it was read.
    pub(in crate::studio) fn recalled_note_of<'a>(
        &self,
        table: Option<&str>,
        tables: impl IntoIterator<Item = &'a Id>,
        locale: Locale,
        theme: Theme,
    ) -> Option<Stateful<Div>> {
        let tables: Vec<_> = tables.into_iter().collect();
        self.only_recalled(tables.iter().copied()).then(|| {
            let of = match (locale, table) {
                (Locale::En, None) => "These column names".to_owned(),
                (Locale::En, Some(table)) => format!("The column names of {table}"),
                (Locale::Vi, None) => "Các tên cột này".to_owned(),
                (Locale::Vi, Some(table)) => format!("Tên cột của {table}"),
            };
            let text = SharedString::from(format!("{of} {}", locale.label(FROM_WORKFLOW)));
            let note = div()
                .id("columns-from-workflow")
                .debug_selector(|| "columns-from-workflow".into())
                .role(Role::Note)
                .aria_label(text.clone());
            // It is true of most workflows that are opened, so it waits behind a
            // mark. It is news when the last run found other columns.
            if self.recalled_are_old(&tables) {
                return note
                    .debug_selector(|| "columns-out-of-date".into())
                    .w_full()
                    .whitespace_normal()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.warning))
                    .child(text);
            }
            note.flex()
                .flex_none()
                .size(px(16.))
                .tooltip(rail::status_tip(theme, &text))
                .child(Icon::Info.glyph(theme.muted))
        })
    }

    /// The last run read one of these tables without a column that the steps
    /// still look for.
    pub(in crate::studio) fn recalled_are_old(&self, tables: &[&Id]) -> bool {
        let Some((report, _)) = self.last_run() else {
            return false;
        };
        let step = { self.document.editable() }.and_then(|draft| draft.selected_node());
        let (step_id, wanted) = match step {
            Some(Node::Action {
                id,
                action: Action::Catalog(step),
            }) => (id, names_of(step)),
            _ => return false,
        };
        // The run says it itself, also of a column whose name it did not keep.
        if let Some(name) = &report.refused_column {
            let whose = report.first_rows.compare_column_problem();
            let lacks = |table: &Id| match whose {
                Some((of, _, problem)) => {
                    of.id == *table && problem == CompareColumnProblem::Missing
                }
                None => {
                    report.terminal == Terminal::Failed(Failure::MissingColumn)
                        && report.rejected_node.as_ref() == Some(step_id)
                }
            };
            let mut wanted = wanted.iter();
            if wanted.any(|(of, column)| column == name && tables.contains(&of) && lacks(of)) {
                return true;
            }
        }
        tables.iter().any(|table| {
            let Some(there) = results::all_column_names(&report, table) else {
                return false;
            };
            let mut wanted = wanted.iter().filter(|(of, _)| of == *table);
            wanted.any(|(_, name)| !there.contains(&name.as_str()))
        })
    }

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

    /// Whether the table form can open for this step.
    pub(in crate::studio) fn offers_table_edit(&self, action: &Action) -> bool {
        table_sources(action).is_some_and(|(node, sources)| {
            saved_compare(node).is_some()
                || sources.iter().all(|key| {
                    matches!(node.bindings().inputs.get(*key),
                    Some(Input::Variable(table)) if self.table_is_known(table))
                })
        })
    }

    /// The form of the chosen table step. False when it cannot open: the step is
    /// another one, or its tables have no known columns yet.
    pub(in crate::studio) fn edit_saved_table(
        &mut self,
        restore: FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> bool {
        let Some(draft) = self
            .document
            .editable()
            .filter(|draft| draft.additional_steps.is_empty())
        else {
            return false;
        };
        let Some(Node::Action { id, action, .. }) = draft.selected_node() else {
            return false;
        };
        let (id, action) = (id.clone(), action.clone());
        let Some((node, sources)) = table_sources(&action) else {
            return false;
        };
        let compare = saved_compare(node).is_some();
        let tables: Vec<_> = sources
            .iter()
            .filter_map(|key| match node.bindings().inputs.get(*key) {
                Some(Input::Variable(table)) if self.table_is_known(table) => Some(table.clone()),
                _ => None,
            })
            .collect();
        if !compare && tables.len() != sources.len() {
            return false;
        }
        let target = SavedTableTarget {
            workflow: draft.document().id().clone(),
            revision: draft.document().revision(),
            node_id: id.clone(),
        };
        let after = draft.target_after_selection();
        for table in &tables {
            self.recall_columns(table, Some(&id));
        }
        self.open_picker(after, Some(restore), true, w, c);
        let Some(picker) = self.picker.as_mut() else {
            return false;
        };
        picker.saved_table = Some(target);
        match action.id() {
            "data.join" if compare => self.reopen_compare(node, w, c),
            "data.join" => self.reopen_join(node, w, c),
            "data.deduplicate" => self.reopen_grouping(node, w, c),
            _ => self.reopen_predicate(action.id(), node, w, c),
        }
        if { self.picker.as_ref() }.is_some_and(|p| !p.authorizing_tabular_insert()) {
            self.close_picker(w, c);
            self.set_notice(DEFINE, true);
        }
        true
    }

    pub(in crate::studio) fn saved_table_properties(
        &self,
        draft: &Draft,
        action: &Action,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let summary = self
            .compare_summary(draft, action, theme, cx)
            .or_else(|| self.typed_table_summary(draft, action));
        let Some((node, sources)) = table_sources(action) else {
            return summary;
        };
        let pin = DraftPin::current(self)?;
        let selected = draft.selected.clone()?;
        let told = summary.is_some();
        let notice = (keeps_names(node) == Some(false)).then(|| self.without_names(theme));
        // What the step does is told by its rules. One of version 1 names its
        // tables.
        let mut panel = div().flex().flex_col().min_w_0().gap_2().children(summary);
        let vars = draft.document().variables();
        let names = file_form::name_counts(vars);
        let mut tables = Vec::new();
        let compare = saved_compare(node).is_some();
        for key in sources {
            let var = node.bindings().inputs.get(*key).and_then(|input| {
                let Input::Variable(id) = input else {
                    return None;
                };
                vars.iter().find(|var| &var.id == id)
            });
            let Some(var) = var else {
                if compare {
                    continue;
                }
                return None;
            };
            if !told {
                panel = panel.child(file_form::variable_label(var, &names));
            }
            tables.push(var.id.clone());
        }
        if !compare && !tables.iter().all(|table| self.table_is_known(table)) {
            let panel = panel.child(self.locale.label(DEFINE)).children(notice);
            return Some(panel.into_any_element());
        }
        let origin = self.recalled_note(&tables, self.locale, theme);
        let live = |s: &Studio| {
            s.tabular_metadata
                .as_ref()
                .filter(|a| a.pin.matches(s))
                .map(|a| a.lease.clone())
        };
        let receipt = live(self);
        let open = Rc::new(
            move |s: &mut Studio, w: &mut Window, c: &mut Context<Studio>| {
                if s.blocked(c)
                    || !w.is_window_active()
                    || !s.edit_all_focus.is_rendered(w)
                    || !pin.matches(s)
                    || match (&receipt, &live(s)) {
                        (Some(painted), Some(now)) => !Rc::ptr_eq(painted, now),
                        (None, None) => false,
                        _ => true,
                    }
                {
                    return;
                }
                let chosen = s.document.editable().is_some_and(|d| {
                    d.selected.as_ref() == Some(&selected) && d.additional_steps.is_empty()
                });
                if chosen {
                    s.edit_saved_table(s.edit_all_focus.clone(), w, c);
                }
            },
        );
        let edit = self.edit_step_button("saved-table-edit", open, theme, cx);
        // Words go below the button, which must stay in reach in a small window.
        let row = div().flex().flex_wrap().items_center().gap_2();
        panel = panel.child(row.child(edit).children(origin));
        Some(panel.children(notice).into_any_element())
    }

    /// The saved step had no room for the names of its columns.
    pub(in crate::studio) fn names_left_out(&self, theme: Theme) -> Option<Stateful<Div>> {
        let draft = self
            .document
            .editable()
            .filter(|_| self.shows_step_form())?;
        let Some(Node::Action {
            action: Action::Catalog(node),
            ..
        }) = draft.selected_node()
        else {
            return None;
        };
        (keeps_names(node) == Some(false)).then(|| self.without_names(theme))
    }

    fn without_names(&self, theme: Theme) -> Stateful<Div> {
        let words = self.locale.label(WITHOUT_NAMES);
        div()
            .id("saved-table-without-names")
            .debug_selector(|| "saved-table-without-names".into())
            .role(Role::Note)
            .aria_label(words)
            .whitespace_normal()
            .text_color(rgb(theme.muted))
            .child(words)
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
            .is_some_and(|p| p.saved_table.is_some() && p.table_form.is_none())
        {
            self.set_heard(Msg::ActionUpdated);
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
