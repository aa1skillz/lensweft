//! One saved, directed field across a pinned selection.
use super::*;
use crate::ui::parts::{Density, Parts};
use lensweft_editor::{
    BrowserLocator, DirectedFieldRole, FieldEdit, MAX_SHARED_FIELD_EDITS, TargetRef,
    workflow::DraftEditError,
};

pub(super) const TITLE: Msg = Msg::Source("Edit across steps", "Chỉnh sửa nhiều bước");
pub(super) const MIXED: Msg = Msg::Source("Mixed values", "Nhiều giá trị khác nhau");
const KEEP: Msg = Msg::Source("Keep each step's value", "Giữ giá trị riêng của từng bước");
const NO_SHARED: Msg = Msg::Source(
    "No editable field is shared by all selected steps.",
    "Không có trường nào có thể chỉnh sửa chung cho các bước đã chọn.",
);

pub(super) fn scroll_body(
    fields: Stateful<Div>,
    scroll: &ScrollHandle,
    theme: Theme,
    cx: &Context<Studio>,
) -> Div {
    let overflow = scroll.max_offset().y >= px(1.);
    let after_layout = scroll.clone();
    let owner = cx.entity().downgrade();
    div()
        .relative()
        .flex()
        .flex_col()
        .min_h_0()
        .child(fields)
        .when(overflow, |body| {
            body.child(
                div()
                    .id("shared-field-scrollbar")
                    .debug_selector(|| "shared-field-scrollbar".into())
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(px(8.))
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                    .child(
                        Parts::new(theme, Density::Compact)
                            .scrollbar("shared-field-thumb".into(), scroll.clone()),
                    ),
            )
        })
        .child(
            // ScrollHandle learns the available height during prepaint.
            canvas(
                move |_, w, _| {
                    if (after_layout.max_offset().y >= px(1.)) != overflow {
                        w.on_next_frame(move |_, app| {
                            let _ = owner.update(app, |_, cx| cx.notify());
                        });
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .size(px(0.)),
        )
}

fn selected(draft: &Draft) -> Vec<(usize, &Node)> {
    fn visit<'a>(
        draft: &Draft,
        nodes: &'a [Node],
        ordinal: &mut usize,
        out: &mut Vec<(usize, &'a Node)>,
    ) {
        for node in nodes {
            *ordinal += 1;
            if draft.step_selected(node.id()) {
                out.push((*ordinal, node));
            }
            for (_, nodes) in node.arms() {
                visit(draft, nodes, ordinal, out);
            }
        }
    }
    let mut out = Vec::new();
    visit(draft, draft.document().body(), &mut 0, &mut out);
    out
}

fn shared_entry(nodes: &[(usize, &Node)]) -> Option<&'static Entry> {
    let (_, Node::Action { action, .. }) = nodes.first()? else {
        return None;
    };
    let entry = binding_entry(action)?;
    // Match the Editor's host and tabular route exclusions before presenting controls.
    if entry.id.starts_with("excel.")
        || entry.id.starts_with("word.")
        || entry.id == "data.sort"
        || matches!(
            (entry.id, entry.version),
            (
                "data.filter" | "data.group" | "data.join" | "data.map_columns" | "data.lookup",
                2
            )
        )
        || (entry.version == 1
            && matches!(
                entry.id,
                "data.filter" | "data.validate" | "data.group" | "data.join" | "data.deduplicate"
            ))
    {
        return None;
    }
    nodes.iter().all(|(_,n)| matches!(n,Node::Action{action:action @ Action::Catalog(_),..} if (action.id(),action.version())==(entry.id,entry.version))).then_some(entry)
}

fn incumbent(node: &Node, field: &Field) -> Change {
    let Node::Action {
        action: Action::Catalog(action),
        ..
    } = node
    else {
        unreachable!()
    };
    let b = action.bindings();
    if field.role == FieldRole::Output {
        Change::Output {
            key: field.key.into(),
            value: b.outputs.get(field.key).cloned(),
        }
    } else {
        Change::Input {
            key: field.key.into(),
            value: b.inputs.get(field.key).cloned(),
        }
    }
}

pub(super) fn mixed_text_inputs<'a>(
    draft: &'a Draft,
    entry: &Entry,
    field: &Field,
) -> Option<Vec<Option<&'a Input>>> {
    let nodes = selected(draft);
    if !(2..=MAX_SHARED_FIELD_EDITS).contains(&nodes.len())
        || !shared_entry(&nodes).is_some_and(|shared| std::ptr::eq(shared, entry))
    {
        return None;
    }
    let inputs: Vec<_> = nodes
        .into_iter()
        .map(|(_, node)| match node {
            Node::Action {
                action: Action::Catalog(action),
                ..
            } => action.bindings().inputs.get(field.key),
            _ => unreachable!(),
        })
        .collect();
    inputs
        .iter()
        .skip(1)
        .any(|input| *input != inputs[0])
        .then_some(inputs)
}

fn is_reference(change: &Change) -> bool {
    matches!(
        change,
        Change::Input {
            value: Some(Input::Variable(_)),
            ..
        }
    )
}

fn display(change: &Change, entry: &Entry, draft: &Draft, locale: Locale) -> String {
    match change {
        Change::Output {
            value: Some(id), ..
        }
        | Change::Input {
            value: Some(Input::Variable(id)),
            ..
        } => {
            let vars = draft.document().variables();
            let name = vars
                .iter()
                .find(|v| &v.id == id)
                .map(|v| variable_label(v, &name_counts(vars)))
                .unwrap_or_else(|| id.as_str().into());
            format!("{{{name}}}")
        }
        Change::Input {
            value: Some(input), ..
        } => match input {
            Input::Text(s) | Input::FilePath(s) | Input::FolderPath(s) => format!("{s:?}"),
            Input::Boolean(b) => b.to_string(),
            Input::Integer(i) => i.to_string(),
            Input::Date(d) => d.to_string(),
            Input::Duration(duration)
                if entry.id == lensweft_editor::workflow::browser::WAIT_ID =>
            {
                format!("{} ms", duration.as_wire())
            }
            Input::TargetRef(target) => target_caption(target, locale),
            _ => locale.label(Msg::BindingUnavailable).to_owned(),
        },
        _ => locale.label(Msg::NotSet).to_owned(),
    }
}

fn target_caption(target: &TargetRef, locale: Locale) -> String {
    let locator = match &target.locator {
        BrowserLocator::TestId(_) => Msg::Source("Test ID", "Test ID"),
        BrowserLocator::Text(_) => Msg::Source("Visible text", "Văn bản hiển thị"),
        BrowserLocator::RoleName { .. } => Msg::Source("Role and name", "Role và tên"),
    };
    let frame = if target.frame.is_some() {
        Msg::Source("Frame set", "Có frame")
    } else {
        Msg::Source("Top-level page", "Trang cấp cao nhất")
    };
    format!("{} · {}", locale.label(locator), locale.label(frame))
}

// Describe which parts differ without echoing page or locator identifiers.
fn target_changes(old: &Change, new: &Change, locale: Locale) -> Option<String> {
    let (
        Change::Input {
            value: Some(Input::TargetRef(old)),
            ..
        },
        Change::Input {
            value: Some(Input::TargetRef(new)),
            ..
        },
    ) = (old, new)
    else {
        return None;
    };
    let parts: Vec<_> = [
        (old.origin != new.origin, Msg::Source("Origin", "Nguồn")),
        (old.tab != new.tab, Msg::Source("Tab", "Tab")),
        (old.frame != new.frame, Msg::Source("Frame", "Frame")),
        (
            old.locator != new.locator,
            Msg::Source("Locator", "Locator"),
        ),
    ]
    .into_iter()
    .filter(|(different, _)| *different)
    .map(|(_, part)| locale.label(part))
    .collect();
    if parts.is_empty() {
        return None;
    }
    let changed = locale.label(Msg::Source("Changed", "Đã đổi"));
    Some(format!("{changed}: {}", parts.join(", ")))
}

pub(super) struct Batch {
    pin: DraftPin,
    ids: Vec<Id>,
    initial: Option<Change>,
    action_focus: FocusHandle,
    conflict: RefCell<Option<(Change, Id, usize)>>,
    mixed: bool,
    mixed_modes: bool,
    _watch: Option<gpui::Subscription>,
}

impl Studio {
    /// The head of Properties while several steps are chosen.
    pub(in crate::studio) fn group_heading(&self, draft: &Draft) -> Stateful<Div> {
        let count = selected(draft).len();
        let heading = match self.locale {
            Locale::En => format!("{count} steps selected"),
            Locale::Vi => format!("Đã chọn {count} bước"),
        };
        div()
            .id("shared-heading")
            .debug_selector(|| "shared-count".into())
            .role(Role::Heading)
            .aria_level(2)
            .aria_label(heading.clone())
            .font_weight(FontWeight::SEMIBOLD)
            .child(heading)
    }

    pub(in crate::studio) fn shared_properties(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let nodes = selected(draft);
        let count = nodes.len();
        let locale = self.locale;
        let panel = div()
            .flex()
            .flex_col()
            .gap_2()
            .px_3()
            .pb_3()
            .child(self.group_commands(theme, cx))
            .children(self.block_section(draft, theme, cx));
        // A block has its own words. Its steps rarely share a field.
        let shares =
            (2..=MAX_SHARED_FIELD_EDITS).contains(&count) && shared_entry(&nodes).is_some();
        if draft.chosen_block().is_some() && !shares {
            return panel;
        }
        let mut panel = panel.child(
            div()
                .id("shared-fields")
                .role(Role::Heading)
                .aria_level(3)
                .pt_2()
                .font_weight(FontWeight::SEMIBOLD)
                .child(locale.label(TITLE)),
        );
        if count < 2 {
            return panel.child(locale.label(NO_SHARED));
        }
        if count > MAX_SHARED_FIELD_EDITS {
            return panel.child(locale.label(Msg::Source(
                "Select up to 256 steps.",
                "Chọn tối đa 256 bước.",
            )));
        }
        let Some(entry) = shared_entry(&nodes) else {
            return panel.child(
                div()
                    .id("shared-none")
                    .debug_selector(|| "shared-none".into())
                    .child(locale.label(NO_SHARED)),
            );
        };
        let mut shown = false;
        for (i, field) in entry.fields().enumerate() {
            if !matches!(field.role, FieldRole::Input | FieldRole::Output)
                || saved_form_fields(entry, FormMode::Single(field)).is_none()
                || i >= self.file_focus.len()
            {
                continue;
            }
            shown = true;
            let first = incumbent(nodes[0].1, field);
            let mixed = nodes
                .iter()
                .skip(1)
                .any(|(_, n)| incumbent(n, field) != first);
            let mixed_modes = mixed
                && nodes
                    .iter()
                    .skip(1)
                    .any(|(_, n)| is_reference(&incumbent(n, field)) != is_reference(&first));
            let caption = if mixed {
                let mut distinct: Vec<Change> = Vec::new();
                for (_, node) in &nodes {
                    let value = incumbent(node, field);
                    if !distinct.contains(&value) {
                        distinct.push(value);
                    }
                }
                let distinct = distinct.len();
                let values = match locale {
                    Locale::En => format!("{distinct} values"),
                    Locale::Vi => format!("{distinct} giá trị"),
                };
                format!("{} · {values}", locale.label(MIXED))
            } else {
                display(&first, entry, draft, locale)
            };
            let pin = DraftPin::for_draft(&self.document_session, draft);
            let ids: Vec<_> = nodes.iter().map(|(_, n)| n.id().clone()).collect();
            let primary = draft.selected.clone();
            let open = move |this: &mut Studio, w: &mut Window, c: &mut Context<Studio>| {
                if this.blocked(c)
                    || !pin.matches(this)
                    || !this.file_focus[i].is_rendered(w)
                    || !this.document.editable().is_some_and(|d| {
                        d.selected == primary
                            && selected(d).iter().map(|(_, n)| n.id()).eq(ids.iter())
                    })
                {
                    return;
                }
                this.edit_fields(
                    entry,
                    FormMode::Single(field),
                    this.file_focus[i].clone(),
                    w,
                    c,
                );
                if let Some(Picker {
                    phase: Phase::Bindings(form),
                    ..
                }) = &mut this.picker
                    && let [row] = form.rows.as_slice()
                    && std::ptr::eq(row.field, field)
                {
                    form.saved_local = None;
                    form.batch = Some(Box::new(Batch {
                        pin: pin.clone(),
                        ids: ids.clone(),
                        mixed,
                        mixed_modes,
                        initial: row.change(locale, c).ok(),
                        action_focus: c.focus_handle().tab_stop(true),
                        conflict: RefCell::default(),
                        _watch: row
                            .input
                            .as_ref()
                            .map(LiteralEditor::entity)
                            .map(|input| c.observe(input, |_, _, cx| cx.notify())),
                    }));
                } else if this.picker.is_some() {
                    this.close_picker(w, c);
                }
            };
            let click = open.clone();
            let name = form_label(entry, field, locale);
            panel = panel.child(
                field_anatomy::row()
                    .child(field_anatomy::property_heading(
                        i,
                        field,
                        name,
                        entry
                            .fields()
                            .filter(|f| f.role == FieldRole::Output)
                            .count()
                            == 1,
                        locale,
                        theme,
                        format!(
                            "shared-field-heading-{:p}-{}-{i}",
                            Rc::as_ptr(&self.document_session),
                            draft.document().revision()
                        )
                        .into(),
                        !self.blocked(cx),
                    ))
                    .child(
                        field_anatomy::property_control(theme, i)
                            .debug_selector(move || format!("shared-field-{i}"))
                            .track_focus(&self.file_focus[i])
                            .anchor_scroll(Some(self.binding_scroll.fields[i].clone()))
                            .key_context("ActivateChoice")
                            .w_full()
                            .min_w_0()
                            .px_2()
                            .aria_label(format!("{name} · {caption}"))
                            .child(div().flex_1().min_w_0().truncate().child(caption))
                            .child(field_anatomy::value_mark(false, theme))
                            .on_action(
                                cx.listener(move |s, _: &ActivateChoice, w, c| open(s, w, c)),
                            )
                            .on_click(cx.listener(move |s, _, w, c| click(s, w, c))),
                    ),
            );
        }
        if !shown {
            panel = panel.child(locale.label(NO_SHARED));
        }
        panel
    }
}

impl BindingForm {
    pub(in crate::studio) fn batch_label(&self, locale: Locale, updated: bool) -> Option<String> {
        let count = self.batch.as_ref()?.ids.len();
        Some(match (locale, updated) {
            (Locale::En, false) => format!("Apply to {count} steps"),
            (Locale::Vi, false) => format!("Áp dụng cho {count} bước"),
            (Locale::En, true) => format!("Updated {count} steps · Ctrl+Z to undo"),
            (Locale::Vi, true) => format!("Đã cập nhật {count} bước · Ctrl+Z để hoàn tác"),
        })
    }
    pub(super) fn indeterminate_mode(&self, locale: Locale, cx: &App) -> bool {
        self.batch.as_ref().is_some_and(|batch| {
            batch.mixed_modes
                && batch.initial.is_some()
                && batch.initial == self.rows[0].change(locale, cx).ok()
        })
    }

    pub(super) fn batch_preview(
        &self,
        studio: &Studio,
        locale: Locale,
        theme: Theme,
        cx: &Context<Studio>,
    ) -> Option<Div> {
        let batch = self.batch.as_ref()?;
        let draft = studio.document.editable()?;
        let row = &self.rows[0];
        let title = locale.label(Msg::Source("Step previews", "Xem trước từng bước"));
        let mut preview = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .p_3()
            .rounded_md()
            .bg(rgb(theme.canvas))
            .child(
                div()
                    .id("shared-preview-heading")
                    .role(Role::Heading)
                    .aria_level(2)
                    .aria_label(title)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            );
        let nodes = selected(draft);
        if !batch.pin.matches(studio)
            || draft.binding_target() != self.edit
            || !nodes.iter().map(|(_, n)| n.id()).eq(batch.ids.iter())
        {
            return Some(preview.child(locale.label(Msg::FormStale)));
        }
        let change = row.change(locale, cx).ok();
        let untouched = batch.mixed && change == batch.initial;
        if batch.mixed {
            preview = preview.child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(locale.label(MIXED)),
            );
        }
        if untouched {
            preview = preview.child(locale.label(KEEP));
        }
        if let Some(action) = batch.action(change.as_ref(), locale) {
            let focus = batch.action_focus.clone();
            let click = focus.clone();
            preview =
                preview.child(
                    button(theme, "shared-resolve")
                        .debug_selector(|| "shared-resolve".into())
                        .relative()
                        .children(self.exact_control_reveal(&batch.action_focus))
                        .key_context("ActivateChoice")
                        .track_focus(&batch.action_focus)
                        .aria_label(action.clone())
                        .child(action)
                        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                            s.resolve_batch(&focus, w, c)
                        }))
                        .on_click(cx.listener(move |s, _, w, c| s.resolve_batch(&click, w, c))),
                );
        }
        let proposed = change.as_ref().filter(|_| !untouched);
        let proposed_caption = proposed.map(|value| display(value, self.entry, draft, locale));
        let step = locale.label(Msg::Source("Step", "Bước"));
        for (i, (ordinal, node)) in nodes.into_iter().enumerate() {
            let incumbent = incumbent(node, row.field);
            let old = display(&incumbent, self.entry, draft, locale);
            let new = proposed_caption.as_ref().unwrap_or(&old);
            let position = format!("{step} {ordinal:02}");
            let mut text = format!(
                "{position} · {} · {old} → {new}",
                draft.localized_title(node, locale)
            );
            if let Some(changed) = proposed.and_then(|new| target_changes(&incumbent, new, locale))
            {
                text.push_str(" · ");
                text.push_str(&changed);
            }
            preview = preview.child(
                div()
                    .id(("shared-preview", i))
                    .debug_selector(move || format!("shared-preview-{i}"))
                    .role(Role::Label)
                    .aria_label(text.clone())
                    .text_size(px(metrics::CAPTION))
                    .map(|line| {
                        if row.field.ty == FieldType::TargetRef {
                            return line.whitespace_normal().child(text);
                        }
                        line.flex()
                            .items_center()
                            .gap_2()
                            .tooltip(super::super::commands::tip(theme, &text))
                            .child(
                                div()
                                    .flex_none()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(position),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(rgb(theme.muted))
                                    .child(old.clone()),
                            )
                            .child(div().flex_none().text_color(rgb(theme.muted)).child("→"))
                            .child(div().flex_1().min_w_0().truncate().child(new.clone()))
                    }),
            );
        }
        Some(preview)
    }
}

impl Batch {
    pub(super) fn apply(
        &self,
        form: &BindingForm,
        draft: &mut Draft,
        session: &Rc<()>,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Result<bool, &'static str> {
        let stale = locale.label(Msg::FormStale);
        let nodes = selected(draft);
        if !self.pin.matches_draft(session, draft)
            || draft.binding_target() != form.edit
            || !nodes.iter().map(|(_, n)| n.id()).eq(self.ids.iter())
            || shared_entry(&nodes).is_none_or(|e| !std::ptr::eq(e, form.entry))
        {
            return Err(stale);
        }
        let change = form.checked_change(0, locale, window, cx);
        if self.mixed && change.as_ref().ok() == self.initial.as_ref() {
            return Err(locale.label(KEEP));
        }
        let change = change?;
        self.conflict.replace(None);
        let role = match form.rows[0].field.role {
            FieldRole::Input => DirectedFieldRole::Input,
            FieldRole::Output => DirectedFieldRole::Output,
            _ => return Err(stale),
        };
        let edits = self
            .ids
            .iter()
            .map(|id| FieldEdit {
                node_id: id.clone(),
                action: form.entry.id.into(),
                version: form.entry.version,
                role,
                change: change.clone(),
            })
            .collect();
        let command = lensweft_editor::Command::EditFields {
            workflow: draft.document().id().clone(),
            revision: self.pin.revision,
            edits,
        };
        if let Err(error) = draft.workflow_draft_mut().dispatch_with_diagnostic(command) {
            form.focus_refused_row(0, window, cx);
            if matches!(
                error,
                DraftEditError::Edit(EditError::InvalidScope | EditError::InvalidBinding)
            ) && let Some((id, ordinal)) = own_destination(draft, form.entry, &change)
            {
                self.conflict.replace(Some((change, id, ordinal)));
                return Err(locale.label(Msg::Source(
                    "A step cannot read its own destination.",
                    "Một bước không thể đọc chính mục dữ liệu đích của nó.",
                )));
            }
            let message = match error {
                DraftEditError::WireTooLarge => Msg::Source(
                    "The updated workflow exceeds the file size limit. Shorten the value.",
                    "Quy trình vượt giới hạn kích thước tệp. Hãy rút ngắn giá trị.",
                ),
                DraftEditError::Edit(EditError::InvalidBinding | EditError::InvalidScope) => {
                    Msg::Source(
                        "This binding is not valid for all selected steps. Check the value and data item scope.",
                        "Liên kết không hợp lệ cho tất cả các bước đã chọn. Kiểm tra giá trị và phạm vi mục dữ liệu.",
                    )
                }
                _ => Msg::Source(
                    "The editor refused the changes. No steps were updated.",
                    "Trình soạn thảo từ chối thay đổi. Không bước nào được cập nhật.",
                ),
            };
            return Err(locale.label(message));
        }
        Ok(draft.document().revision() != self.pin.revision)
    }
}

// Only attribute a failure if the proposed binding directly violates the
// Editor's own-destination rule on exactly one supported prior-Text action.
// Wire limits and general dataflow failures have no per-step attribution.
fn own_destination(draft: &Draft, entry: &Entry, change: &Change) -> Option<(Id, usize)> {
    if !prior_text_picker::action(entry) {
        return None;
    }
    let mut found = None;
    for (ordinal, node) in selected(draft) {
        let Node::Action {
            action: Action::Catalog(a),
            ..
        } = node
        else {
            return None;
        };
        let bindings = a.bindings();
        let conflict = match change {
            Change::Output {
                value: Some(out), ..
            } => bindings
                .inputs
                .values()
                .any(|input| matches!(input,Input::Variable(id) if id==out)),
            Change::Input {
                value: Some(Input::Variable(id)),
                ..
            } => bindings.outputs.values().any(|out| out == id),
            _ => false,
        };
        if conflict && found.replace((node.id().clone(), ordinal)).is_some() {
            return None;
        }
    }
    found
}

impl Batch {
    fn action(&self, change: Option<&Change>, locale: Locale) -> Option<String> {
        let change = change?;
        if self.mixed && Some(change) == self.initial.as_ref() {
            return Some(
                locale
                    .label(Msg::Source(
                        "Use this value for all steps",
                        "Dùng giá trị này cho mọi bước",
                    ))
                    .into(),
            );
        }
        let conflict = self.conflict.borrow();
        let (refused, _, n) = conflict.as_ref()?;
        (refused == change).then(|| match locale {
            Locale::En => format!("Remove step {n:02} from selection"),
            Locale::Vi => format!("Bỏ chọn bước {n:02}"),
        })
    }
}

impl BindingForm {
    pub(super) fn batch_action_focus(&self, cx: &App) -> Option<FocusHandle> {
        let batch = self.batch.as_ref()?;
        let change = self.rows[0].change(Locale::En, cx).ok()?;
        batch.action(Some(&change), Locale::En)?;
        Some(batch.action_focus.clone())
    }
}

impl Studio {
    fn resolve_batch(&mut self, focus: &FocusHandle, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let Phase::Bindings(form) = &mut picker.phase else {
            return;
        };
        if form.composing(cx) || !focus.is_rendered(window) {
            return;
        }
        let Some(batch) = &mut form.batch else { return };
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        if batch.action_focus != *focus
            || !batch.pin.matches_draft(&self.document_session, draft)
            || draft.binding_target() != form.edit
            || !selected(draft)
                .iter()
                .map(|(_, n)| n.id())
                .eq(batch.ids.iter())
        {
            return;
        }
        let Ok(change) = form.rows[0].change(picker.filter.locale, cx) else {
            return;
        };
        if batch.mixed && batch.initial.as_ref() == Some(&change) {
            batch.initial = None;
        } else if let Some((refused, id, _)) = batch.conflict.take()
            && refused == change
        {
            let primary = draft.selected.as_ref() == Some(&id);
            draft.select_steps(&id, true, false);
            batch.ids.retain(|item| item != &id);
            if primary || batch.ids.len() < 2 {
                self.close_picker(window, cx);
                return;
            }
        } else {
            return;
        }
        picker.error = None;
        form.focus_refused_row(0, window, cx);
        cx.notify();
    }
}
