use crate::catalog::Msg;
use gpui::{
    Context, ElementId, Entity, FocusHandle, Focusable, FontWeight, KeyDownEvent, Modifiers,
    MouseButton, Role, ScrollHandle, Subscription, Window, div, prelude::*, px, rgb,
};
use lensweft_editor::{
    EditError, Id, Scalar, Scope, Variable, WORKFLOW_INPUT_TYPES as INPUT_TYPES,
    workflow::DraftEditError,
};
use std::{collections::HashSet, rc::Rc};

#[path = "variables/data.rs"]
mod data;
pub(super) use data::tile as type_tile;

#[path = "variables/schema_columns.rs"]
mod schema_columns;
pub(super) use schema_columns::{DEFINE_COLUMNS, HeaderDialog};
use schema_columns::{SAVED_WITH_STEPS, SchemaColumns};

use super::{
    ActivateChoice, DraftPin, Phase, Picker, Studio,
    binding_lens_query::{Lens, Origin, inspect_declaration},
    button, button_base, run_rows, toggled,
};
use crate::{
    input::TextInput,
    style::{Theme, metrics},
};

const LOCAL_TYPES: [Scalar; 6] = [
    Scalar::Boolean,
    Scalar::Text,
    Scalar::DataTable,
    Scalar::Record,
    Scalar::List,
    Scalar::Json,
];
// Preserve the established four primary Tab stops into the declaration list.
// Additional type choices are browsed with Left/Right/Home/End and Alt+T,
// then explicitly chosen; the Editor's canonical list owns visible Input types.
const PRIMARY_TYPE_STOPS: usize = 4;
const SCOPES: [Scope; 3] = [Scope::Local, Scope::Input, Scope::Output];
const OUTPUT_TABLES: Msg = Msg::Source("Output tables · Alt+O", "Bảng đầu ra · Alt+O");
const DECLARATION_ROW_HEIGHT: f32 = 44.;
const DECLARATION_LIST_BORDER: f32 = 2.;

fn scoped_variables(rows: &[Variable], scope: Scope) -> impl Iterator<Item = &Variable> + Clone {
    rows.iter().filter(move |row| {
        row.scope == scope && (scope != Scope::Output || row.ty == Scalar::DataTable)
    })
}

pub(super) fn type_label(ty: Scalar) -> &'static str {
    match ty {
        Scalar::Boolean => "Boolean",
        Scalar::Integer => "Integer",
        Scalar::Text => "Text",
        Scalar::DataTable => "DataTable",
        Scalar::Record => "Record",
        Scalar::Date => "Date",
        Scalar::Json => "JSON",
        Scalar::List => "List",
        Scalar::FilePath => "FilePath",
        Scalar::FolderPath => "FolderPath",
        Scalar::ExcelSession => "ExcelSession",
        Scalar::WordSession => "WordSession",
        Scalar::BrowserSession => "BrowserSession",
    }
}

fn declaration_heading(name: &str, ty: Scalar, theme: Theme) -> impl IntoElement + use<> {
    div()
        .flex()
        .items_center()
        .min_w_0()
        .gap_1()
        .child(div().flex_1().min_w_0().truncate().child(name.to_owned()))
        .child(run_rows::badge(theme, type_label(ty), theme.muted))
}

pub(super) const TOO_LARGE: Msg = Msg::Source(
    "This edit would exceed the workflow size limit. Remove some content and try again.",
    "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
);

enum NameRefusal {
    Required,
    Rejected(String),
}

impl NameRefusal {
    fn message_for(&self, value: &str) -> Option<Msg> {
        let trimmed = value.trim();
        match self {
            Self::Required if trimmed.is_empty() => Some(Msg::VariableNameRequired),
            Self::Rejected(folded) if *folded == trimmed.to_lowercase() => {
                Some(Msg::VariableNameUnique)
            }
            _ => None,
        }
    }
}

struct DuplicateDeclaration {
    pin: super::DraftPin,
    scope: Scope,
    submitted: String,
    target: Id,
    focus: FocusHandle,
}

// The Editor owns rejection. Recovery only locates an unambiguous
// declaration in the same scope after that refusal. Older wire files
// can contain matching captions in multiple scopes; never guess.
fn unique_duplicate_declaration<'a>(
    rows: &'a [Variable],
    proposed: &str,
    scope: Scope,
) -> Option<(usize, &'a Variable)> {
    let name = proposed.trim();
    if name.is_empty() || name.chars().any(char::is_control) {
        return None;
    }
    let folded = name.to_lowercase();
    let mut position = 0;
    let mut found = None;
    for row in rows {
        if row.name.trim().to_lowercase() == folded {
            if row.scope != scope || found.is_some() {
                return None;
            }
            found = Some((position, row));
        }
        position += usize::from(row.scope == scope);
    }
    found
}

struct AddAndInspect {
    pin: super::DraftPin,
    focus: FocusHandle,
    name: String,
    scope: Scope,
    ty: Scalar,
}

#[derive(Clone)]
struct FindInspectOffer {
    query_focus: FocusHandle,
    button: FocusHandle,
    query_visit: Rc<()>,
    declaration: Id,
    query: String,
    result: usize,
}

impl FindInspectOffer {
    fn same_visit(&self, other: &Self) -> bool {
        self.query_focus == other.query_focus
            && self.button == other.button
            && Rc::ptr_eq(&self.query_visit, &other.query_visit)
            && self.declaration == other.declaration
            && self.query == other.query
            && self.result == other.result
    }
}

struct FindFilterOffer {
    query: String,
    query_focus: FocusHandle,
    query_visit: Rc<()>,
    painted: FocusHandle,
    previous: Option<Scalar>,
    next: Option<Scalar>,
}

struct FindPageOffer {
    query_focus: FocusHandle,
    query_visit: Rc<()>,
    painted: FocusHandle,
    page: usize,
    forward: bool,
}

struct VariableFind {
    pin: super::DraftPin,
    scope: Scope,
    query: Entity<TextInput>,
    _watch: Subscription,
    previous: FocusHandle,
    back: FocusHandle,
    clear: FocusHandle,
    inspect: FocusHandle,
    // A paint identity only, not a new Tab stop. Retired between result visits.
    inspect_row_paint: FocusHandle,
    previous_page: FocusHandle,
    next_page: FocusHandle,
    page: usize,
    inspecting: Option<FindInspectOffer>,
    filter: Option<Scalar>,
    filter_focus: [FocusHandle; VARIABLE_FIND_TYPES.len() + 1],
    filter_selection: [Option<Id>; VARIABLE_FIND_TYPES.len() + 1],
    selected: usize,
    applied_query: String,
    query_visit: Rc<()>,
    scroll: ScrollHandle,
}

impl VariableFind {
    fn page_offer(&self, forward: bool, cx: &gpui::App) -> FindPageOffer {
        FindPageOffer {
            query_focus: self.query.focus_handle(cx),
            query_visit: Rc::clone(&self.query_visit),
            painted: self.page_control(forward).clone(),
            page: self.page,
            forward,
        }
    }

    fn page_control(&self, forward: bool) -> &FocusHandle {
        if forward {
            &self.next_page
        } else {
            &self.previous_page
        }
    }

    fn retire_results(&mut self, cx: &mut Context<Studio>) {
        // Away and back to an identical query, type or page is still a new paint.
        self.query_visit = Rc::new(());
        self.clear = cx.focus_handle();
        self.inspect_row_paint = cx.focus_handle();
        self.previous_page = cx.focus_handle();
        self.next_page = cx.focus_handle();
    }

    fn inspect_offer(
        &self,
        result: usize,
        row: &Variable,
        query: &str,
        cx: &gpui::App,
    ) -> FindInspectOffer {
        FindInspectOffer {
            query_focus: self.query.focus_handle(cx),
            button: self.inspect.clone(),
            query_visit: Rc::clone(&self.query_visit),
            declaration: row.id.clone(),
            query: query.to_owned(),
            result,
        }
    }
}

const VARIABLE_FIND_LIMIT: usize = 64;
const VARIABLE_FIND_QUERY: usize = 96;
const VARIABLE_FIND_TYPES: [Scalar; 9] = [
    Scalar::Text,
    Scalar::Boolean,
    Scalar::FilePath,
    Scalar::DataTable,
    Scalar::Record,
    Scalar::List,
    Scalar::Json,
    Scalar::Date,
    Scalar::Integer,
];

fn variable_find_type_slot(kind: Option<Scalar>) -> usize {
    kind.and_then(|kind| VARIABLE_FIND_TYPES.iter().position(|known| *known == kind))
        .map_or(0, |i| i + 1)
}

fn variable_find_hits<'a>(
    rows: &'a [Variable],
    scope: Scope,
    query: &str,
    filter: Option<Scalar>,
    page: usize,
) -> Vec<(usize, &'a Variable)> {
    let query = query.trim();
    if query.chars().take(VARIABLE_FIND_QUERY + 1).count() > VARIABLE_FIND_QUERY {
        return Vec::new();
    }
    let search = query.to_lowercase();
    rows.iter()
        .filter(|row| row.scope == scope)
        .enumerate()
        .filter(|(_, row)| {
            filter.is_none_or(|kind| row.ty == kind)
                && (search.is_empty()
                    || row.name.to_lowercase().contains(&search)
                    || row.id.as_str().to_lowercase().contains(&search))
        })
        // Filtered document order and scope-relative indices remain stable.
        // Only one page and a lookahead are collected, never the full result set.
        .skip(page.saturating_mul(VARIABLE_FIND_LIMIT))
        .take(VARIABLE_FIND_LIMIT + 1)
        .collect()
}

struct FormatRecordReview {
    picker: Picker,
    pin: DraftPin,
    record: Id,
    caller: FocusHandle,
}

struct PickerColumnsReturn {
    picker: Picker,
    pin: DraftPin,
    sort_source: Option<Id>,
}

pub(super) struct Variables {
    pub(super) overview: Option<super::data_page::Overview>,
    format_record_review: Option<FormatRecordReview>,
    picker_columns_return: Option<PickerColumnsReturn>,
    session: Rc<()>,
    workflow: Id,
    revision: u64,
    restore: FocusHandle,
    find: Option<VariableFind>,
    find_trigger: FocusHandle,
    schema_visit: Rc<()>,
    schema_trigger: FocusHandle,
    schema_columns: Option<SchemaColumns>,
    name: Entity<TextInput>,
    _name_changed: Subscription,
    duplicate_declaration: Option<DuplicateDeclaration>,
    scope: Scope,
    scopes: [FocusHandle; SCOPES.len()],
    ty: Scalar,
    types: [FocusHandle; INPUT_TYPES.len()],
    pub(super) list: FocusHandle,
    selected: usize,
    scope_selection: [Option<Id>; SCOPES.len()],
    scope_types: [Option<Scalar>; SCOPES.len()],
    scroll: ScrollHandle,
    fields_scroll: ScrollHandle,
    cancel: FocusHandle,
    add: FocusHandle,
    add_inspect: FocusHandle,
    name_refusal: Option<NameRefusal>,
    error: Option<&'static str>,
}

impl Variables {
    fn local_validation_error(&self) -> bool {
        self.scope == Scope::Local && self.error.is_some()
    }

    fn fields_may_scroll(&self) -> bool {
        // The Input chips and guidance can wrap in the compact dialog.
        // Constrain their viewport before they consume the declaration list.
        self.scope == Scope::Input || self.error.is_some()
    }

    pub(super) fn legacy_inspected_declaration_index(
        &self,
        session: &Rc<()>,
        draft: &super::Draft,
        declaration: &Variable,
        cx: &gpui::App,
    ) -> Option<usize> {
        let document = draft.document();
        let name = self.name.read(cx);
        if !Rc::ptr_eq(&self.session, session)
            || self.workflow != *document.id()
            || self.revision != document.revision()
            || self.find.is_some()
            || self.schema_columns.is_some()
            || !matches!(self.scope, Scope::Local | Scope::Input)
            || self.scope != declaration.scope
            || name.is_composing()
            || !name.value().is_empty()
        {
            return None;
        }
        let mut declarations = document
            .variables()
            .iter()
            .filter(|row| row.scope == self.scope);
        if declarations.clone().nth(self.selected) != Some(declaration) {
            return None;
        }
        declarations.position(|row| row == declaration)
    }

    pub(super) fn restore_legacy_inspected_declaration(
        &mut self,
        session: &Rc<()>,
        draft: &super::Draft,
        declaration: &Variable,
        restore: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> bool {
        let Some(index) = self.legacy_inspected_declaration_index(session, draft, declaration, cx)
        else {
            return false;
        };
        self.restore = restore;
        self.selected = index;
        self.scroll.scroll_to_item(index);
        window.focus(&self.list, cx);
        true
    }

    fn page_declaration(&self, last: usize, forward: bool) -> Option<usize> {
        let aperture = self.scroll.bounds().size.height;
        let selected = self.selected.min(last);
        let pivot = self.scroll.bounds_for_item(selected)?.top();
        if aperture <= px(0.) {
            return None;
        }
        let mut page = selected;
        loop {
            let next = if forward {
                page.checked_add(1).filter(|&index| index <= last)
            } else {
                page.checked_sub(1)
            };
            let Some(next) = next else { break };
            let Some(bounds) = self.scroll.bounds_for_item(next) else {
                break;
            };
            let traveled = if forward {
                bounds.top() - pivot
            } else {
                pivot - bounds.top()
            };
            if traveled <= px(0.) || (page != selected && traveled > aperture) {
                break;
            }
            page = next;
            // A short dialog can expose less than one full row. Still move
            // one declaration, rather than skipping a row or trapping focus.
            if traveled >= aperture {
                break;
            }
        }
        Some(page)
    }

    fn kinds(&self) -> &'static [Scalar] {
        match self.scope {
            Scope::Local => &LOCAL_TYPES,
            Scope::Input => &INPUT_TYPES,
            Scope::Output => &[],
        }
    }
}

/// Extended choices in either scope sit beyond the same primary Tab ring.
fn list_reverse_type(scope: Scope, selected: Scalar) -> Option<usize> {
    let kinds = if scope == Scope::Input {
        &INPUT_TYPES[..]
    } else {
        &LOCAL_TYPES[..]
    };
    kinds
        .iter()
        .position(|&kind| kind == selected)
        .filter(|&index| index >= PRIMARY_TYPE_STOPS)
}

impl Studio {
    fn new_variable_name(&self, cx: &mut Context<Self>) -> (Entity<TextInput>, Subscription) {
        let theme = self.theme();
        let label = self.locale.label(Msg::VariableName);
        let name = cx.new(|cx| TextInput::single_line(theme, "", label, cx));
        let changed = cx.observe(&name, |this, input, cx| {
            if let Some(form) = this.variables.as_mut().filter(|form| form.name == input) {
                let current = input.read(cx);
                let value = current.value();
                let composing = current.is_composing();
                if form
                    .duplicate_declaration
                    .as_ref()
                    .is_some_and(|receipt| composing || value != receipt.submitted)
                {
                    form.duplicate_declaration = None;
                }
                // A refusal applies only to the same normalized name in
                // this exact draft. Hide it for other candidates and show it
                // again if typing returns to the rejected name. This does not
                // restore the separate Select existing receipt.
                if !composing && let Some(reason) = form.name_refusal.as_ref() {
                    let current_draft = Rc::ptr_eq(&form.session, &this.document_session)
                        && this.document.editable().is_some_and(|draft| {
                            let document = draft.document();
                            document.id() == &form.workflow && document.revision() == form.revision
                        });
                    if current_draft {
                        form.error = reason.message_for(value).map(|msg| this.locale.label(msg));
                    } else {
                        form.name_refusal = None;
                        form.error = None;
                    }
                }
                cx.notify();
            }
        });
        (name, changed)
    }

    pub(super) fn open_variables(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_busy
            || self.variables.is_some()
            || self.settings.is_some()
            || self.form_waits(cx)
            || self.property.is_some()
            || self.palette.is_some()
            || self.library_search.is_composing(cx)
        {
            return;
        }
        self.restore_columns();
        let Some(draft) = self.document.editable() else {
            return;
        };
        let workflow = draft.document().id().clone();
        let revision = draft.document().revision();
        self.close_menu(window, cx);
        self.cancel_resize();
        self.cancel_navigation();
        cx.stop_active_drag(window);
        let (name, name_changed) = self.new_variable_name(cx);
        let restore = window
            .focused(cx)
            .filter(|focus| focus.is_rendered(window))
            .unwrap_or_else(|| self.focus.clone());
        window.focus(&name.focus_handle(cx), cx);
        self.variables = Some(Variables {
            overview: None,
            format_record_review: None,
            picker_columns_return: None,
            session: Rc::clone(&self.document_session),
            workflow,
            revision,
            restore,
            find: None,
            find_trigger: cx.focus_handle().tab_stop(false),
            schema_visit: Rc::new(()),
            schema_trigger: cx.focus_handle().tab_stop(true),
            schema_columns: None,
            name,
            _name_changed: name_changed,
            duplicate_declaration: None,
            scope: Scope::Local,
            scopes: std::array::from_fn(|_| cx.focus_handle()),
            ty: Scalar::Text,
            types: std::array::from_fn(|_| cx.focus_handle()),
            list: cx.focus_handle().tab_stop(true),
            selected: 0,
            scope_selection: std::array::from_fn(|_| None),
            scope_types: [None; SCOPES.len()],
            scroll: ScrollHandle::new(),
            fields_scroll: ScrollHandle::new(),
            cancel: cx.focus_handle(),
            add: cx.focus_handle(),
            add_inspect: cx.focus_handle(),
            name_refusal: None,
            error: None,
        });
        cx.notify();
    }

    pub(super) fn open_format_record_review(
        &mut self,
        caller: FocusHandle,
        record: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.document.editable() else {
            return;
        };
        let Some(index) = draft
            .document()
            .variables()
            .iter()
            .filter(|variable| variable.scope == Scope::Input)
            .position(|variable| variable.id == record)
        else {
            return;
        };
        let pin = DraftPin::for_draft(&self.document_session, draft);
        let Some(picker) = self.picker.take() else {
            return;
        };
        self.open_variables(window, cx);
        let Some(form) = &mut self.variables else {
            self.picker = Some(picker);
            return;
        };
        form.scope = Scope::Input;
        form.ty = Scalar::Record;
        form.selected = index;
        form.scroll.scroll_to_item(index);
        window.focus(&form.list, cx);
        form.format_record_review = Some(FormatRecordReview {
            picker,
            pin,
            record,
            caller,
        });
        cx.notify();
    }

    pub(super) fn open_picker_columns(
        &mut self,
        table: &Id,
        pin: &DraftPin,
        for_sort: bool,
        current_sort_source: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.document.editable().and_then(|draft| {
            scoped_variables(draft.document().variables(), Scope::Output)
                .position(|variable| &variable.id == table)
        }) else {
            return;
        };
        let Some(mut picker) = self.picker.take() else {
            return;
        };
        self.open_variables(window, cx);
        let Some(form) = &mut self.variables else {
            self.picker = Some(picker);
            return;
        };
        // The returning search must issue new controls, even after Cancel.
        picker.columns_offer_epoch.take();
        picker.predicate_offer_epoch.take();
        picker.grouping_offer_epoch.take();
        // Publishing an unsuitable schema should not change the source of an
        // existing Sort offer when that new schema precedes it in the list.
        if let Some(source) = current_sort_source {
            picker.table_choice = Some(source);
        }
        form.scope = Scope::Output;
        form.picker_columns_return = Some(PickerColumnsReturn {
            picker,
            pin: pin.clone(),
            sort_source: for_sort.then(|| table.clone()),
        });
        let trigger = form.schema_trigger.clone();
        self.open_schema_columns(index, table, &trigger, window, cx);
        if self
            .variables
            .as_ref()
            .is_some_and(|form| form.schema_columns.is_none())
        {
            let error = self.variables.as_ref().and_then(|form| form.error);
            self.forget_look();
            self.close_variables(window, cx);
            self.set_status(
                error.unwrap_or_else(|| self.locale.label(Msg::FormStale)),
                true,
            );
        }
    }

    fn has_output_tables(&self) -> bool {
        self.document.editable().is_some_and(|draft| {
            scoped_variables(draft.document().variables(), Scope::Output)
                .next()
                .is_some()
        })
    }

    fn select_variable_scope(&mut self, scope: Scope, window: &mut Window, cx: &mut Context<Self>) {
        if scope == Scope::Output && !self.has_output_tables() {
            return;
        }
        let Some(form) = &mut self.variables else {
            return;
        };
        if form.format_record_review.is_some()
            || form.find.is_some()
            || form.schema_columns.is_some()
            || form.name.read(cx).is_composing()
        {
            return;
        }
        if form.scope != scope {
            let Some(from) = SCOPES.iter().position(|role| *role == form.scope) else {
                return;
            };
            let Some(to) = SCOPES.iter().position(|role| *role == scope) else {
                return;
            };
            // Pin a declaration, not an old list position or scroll offset.
            let document = self.document.editable().map(|draft| draft.document());
            form.selected = if let Some(document) = document.filter(|document| {
                Rc::ptr_eq(&form.session, &self.document_session)
                    && document.id() == &form.workflow
                    && document.revision() == form.revision
            }) {
                let rows = document.variables();
                // The buffers for a shared staged name can have different
                // supported types in Local and Workflow Input.
                form.scope_types[from] = Some(form.ty);
                form.scope_selection[from] = scoped_variables(rows, form.scope)
                    .nth(form.selected)
                    .map(|row| row.id.clone());
                form.scope_selection[to]
                    .as_ref()
                    .and_then(|id| scoped_variables(rows, scope).position(|row| &row.id == id))
                    .unwrap_or(0)
            } else {
                form.scope_selection.fill(None);
                form.scope_types.fill(None);
                0
            };
            form.scope = scope;
            // A first visit to Workflow Input historically defaults a staged
            // Local Boolean to Text. The newly admitted Input Boolean must
            // be explicitly chosen in its own scope, not copied by accident.
            // Once chosen, its scope bookmark restores it normally.
            if scope != Scope::Output {
                form.ty = match form.scope_types[to] {
                    Some(ty) => ty,
                    None if scope == Scope::Input && form.ty == Scalar::Boolean => Scalar::Text,
                    None => form.ty,
                };
                if !form.kinds().contains(&form.ty) {
                    form.ty = Scalar::Text;
                }
            }
            form.name_refusal = None;
            form.error = None;
            form.duplicate_declaration = None;
            form.scroll.set_offset(Default::default());
            form.fields_scroll.set_offset(Default::default());
            if form.fields_may_scroll() {
                form.fields_scroll.scroll_to_item(0);
            }
            // Replace any queued reveal from the previous scope at paint.
            form.scroll.scroll_to_item(form.selected);
        }
        if scope == Scope::Output {
            window.focus(&form.list, cx);
        } else {
            window.focus(&form.name.focus_handle(cx), cx);
        }
        cx.notify();
    }

    pub(super) fn close_variables(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .variables
            .as_ref()
            .is_some_and(|form| form.find.is_some() || form.name.read(cx).is_composing())
        {
            return;
        }
        if let Some(form) = self.variables.take() {
            if let Some(continuation) = form.picker_columns_return {
                if self.picker.is_none() {
                    if continuation.pin.matches(self)
                        && self.predicate_search_available(&continuation.picker, cx)
                    {
                        window.focus(&continuation.picker.phase.focus_handle(cx), cx);
                        self.picker = Some(continuation.picker);
                    } else {
                        window.focus(&self.focus, cx);
                        self.set_notice(Msg::FormStale, true);
                    }
                }
                cx.notify();
                return;
            }
            if let Some(review) = form.format_record_review {
                let current = !self.file_busy
                    && self.picker.is_none()
                    && review.pin.matches(self)
                    && self
                        .document
                        .editable()
                        .and_then(|draft| Self::staged_picker_record(&review.picker, draft))
                        .as_ref()
                        == Some(&review.record);
                if current {
                    window.focus(&review.caller, cx);
                    self.picker = Some(review.picker);
                    let caller = review.caller;
                    cx.on_next_frame(window, move |s, w, c| {
                        if review.pin.matches(s)
                            && caller.is_focused(w)
                            && let Some(Phase::Bindings(form)) = s.picker.as_ref().map(|p| &p.phase)
                        {
                            form.reveal_focus(w, c);
                        }
                    });
                } else {
                    window.focus(&self.focus, cx);
                    self.set_notice(Msg::FormStale, true);
                }
                cx.notify();
                return;
            }
            // The workbench is absent from the dispatch tree while the dialog is visible.
            window.focus(&form.restore, cx);
            // Check the anchor after the workbench has had a frame to render at the current size.
            if form.restore != self.focus {
                cx.on_next_frame(window, move |_, window, cx| {
                    cx.on_next_frame(window, move |this, window, cx| {
                        if form.restore.is_focused(window) && !form.restore.is_rendered(window) {
                            window.focus(&this.focus, cx);
                        }
                    });
                });
            }
            cx.notify();
        }
    }

    fn add_and_inspect_offer(&self, form: &Variables, cx: &gpui::App) -> Option<AddAndInspect> {
        let draft = self.document.editable()?;
        let input = form.name.read(cx);
        if form.find.is_some()
            || !Rc::ptr_eq(&form.session, &self.document_session)
            || &form.workflow != draft.document().id()
            || form.revision != draft.document().revision()
            || !matches!(form.scope, Scope::Local | Scope::Input)
            || !form.kinds().contains(&form.ty)
            || input.is_composing()
            || input.value().trim().is_empty()
            || self.live_duplicate_declaration(form, cx).is_some()
        {
            return None;
        }
        Some(AddAndInspect {
            pin: super::DraftPin::current(self)?,
            focus: form.add_inspect.clone(),
            name: input.value().to_owned(),
            scope: form.scope,
            ty: form.ty,
        })
    }

    fn add_and_inspect_variable(
        &mut self,
        request: &AddAndInspect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx)
            || self.binding_lens.is_some()
            || self.test_panel.is_some()
            || self.live_presentation.is_some()
            || self.debugger.is_some()
            || !request.pin.matches(self)
            || !request.focus.is_rendered(window)
            || !self
                .variables
                .as_ref()
                .and_then(|form| self.add_and_inspect_offer(form, cx))
                .is_some_and(|current| {
                    current.focus == request.focus
                        && current.name == request.name
                        && current.scope == request.scope
                        && current.ty == request.ty
                })
        {
            return;
        }

        self.commit_variable(true, window, cx);
    }

    fn created_variable_id(&self, previous: &HashSet<Id>, cx: &gpui::App) -> Option<Id> {
        let form = self.variables.as_ref()?;
        let draft = self.document.editable()?;
        let document = draft.document();
        let declarations = document.variables();
        // Look up the actual new canonical ID; labels and sequence guesses
        // are not enough to resume the exact declaration.
        if declarations.len().checked_sub(1) != Some(previous.len()) {
            return None;
        }
        let mut added = declarations
            .iter()
            .filter(|declaration| !previous.contains(&declaration.id));
        let declaration = added.next()?;
        if added.next().is_some()
            || declaration.scope != form.scope
            || declaration.ty != form.ty
            || declaration.name != form.name.read(cx).value().trim()
        {
            return None;
        }
        Some(declaration.id.clone())
    }

    fn inspect_created_variable(
        &mut self,
        id: &Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<()> {
        let form = self.variables.as_ref()?;
        let draft = self.document.editable()?;
        let document = draft.document();
        let declarations = document.variables();
        let index = declarations
            .iter()
            .filter(|row| row.scope == form.scope)
            .position(|row| &row.id == id)?;
        let lens = inspect_declaration(draft, id)?;
        let revision = document.revision();
        let (name, name_changed) = self.new_variable_name(cx);
        let form = self.variables.as_mut()?;
        form.revision = revision;
        // Add-and-Inspect continues the form on a different draft revision.
        form.scope_selection.fill(None);
        form.scope_types.fill(None);
        form.name = name;
        form._name_changed = name_changed;
        form.duplicate_declaration = None;
        form.add_inspect = cx.focus_handle();
        form.selected = index;
        form.name_refusal = None;
        form.error = None;
        form.scroll.scroll_to_item(index);
        self.show_binding_lens(lens, window, cx);
        Some(())
    }

    fn add_variable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_variable(false, window, cx);
    }

    fn commit_variable(&mut self, inspect: bool, window: &mut Window, cx: &mut Context<Self>) {
        let track = inspect || self.data_open();
        let Some(form) = &mut self.variables else {
            return;
        };
        let input = form.name.read(cx);
        if form.scope == Scope::Output
            || form.format_record_review.is_some()
            || form.find.is_some()
            || form.schema_columns.is_some()
            || input.is_composing()
        {
            return;
        }
        let name = input.value();
        let workflow_input = form.scope == Scope::Input;
        let previous = self.document.editable().filter(|_| track).map(|draft| {
            draft
                .document()
                .variables()
                .iter()
                .map(|v| v.id.clone())
                .collect()
        });
        let result = self
            .document
            .editable_mut()
            .ok_or(DraftEditError::Edit(EditError::WrongWorkflow))
            .and_then(|draft| {
                draft.declare(
                    form.workflow.clone(),
                    form.revision,
                    name,
                    form.ty,
                    workflow_input,
                )
            });
        let rejected_name = matches!(
            &result,
            Err(DraftEditError::Edit(EditError::InvalidVariableName))
        );
        let locale = self.locale;
        let labels = match result {
            Ok(()) => {
                let notice = if workflow_input {
                    Msg::VariableInputAdded
                } else {
                    Msg::VariableAdded
                };
                self.set_notice(notice, false);
                let added = previous
                    .as_ref()
                    .and_then(|ids| self.created_variable_id(ids, cx));
                if inspect
                    && let Some(id) = &added
                    && self.inspect_created_variable(id, window, cx).is_some()
                {
                    return;
                }
                self.close_variables(window, cx);
                if let Some(id) = added {
                    self.reveal_created_data(&id, window, cx);
                }
                return;
            }
            Err(DraftEditError::WireTooLarge) => TOO_LARGE,
            Err(DraftEditError::Edit(EditError::InvalidVariableName)) if name.trim().is_empty() => {
                Msg::VariableNameRequired
            }
            Err(DraftEditError::Edit(EditError::InvalidVariableName)) => Msg::VariableNameUnique,
            Err(DraftEditError::Edit(
                EditError::WrongWorkflow | EditError::StaleRevision { .. },
            )) if workflow_input => Msg::VariableInputStale,
            Err(DraftEditError::Edit(
                EditError::WrongWorkflow | EditError::StaleRevision { .. },
            )) => Msg::VariableStale,
            Err(DraftEditError::Edit(_)) => Msg::VariableFailed,
        };
        form.duplicate_declaration = rejected_name
            .then(|| {
                let draft = self.document.editable()?;
                let document = draft.document();
                if !Rc::ptr_eq(&form.session, &self.document_session)
                    || document.id() != &form.workflow
                    || document.revision() != form.revision
                {
                    return None;
                }
                let (_, target) =
                    unique_duplicate_declaration(document.variables(), name, form.scope)?;
                Some(DuplicateDeclaration {
                    pin: super::DraftPin::for_draft(&self.document_session, draft),
                    scope: form.scope,
                    submitted: name.to_owned(),
                    target: target.id.clone(),
                    focus: cx.focus_handle(),
                })
            })
            .flatten();
        // Workflow size, stale scope, and other non-name refusals are
        // intentionally not cleared by typing in the name field.
        form.name_refusal = rejected_name.then(|| {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                NameRefusal::Required
            } else {
                NameRefusal::Rejected(trimmed.to_lowercase())
            }
        });
        form.error = Some(locale.label(labels));
        // Every validation alert can add a row above the footer, including
        // an Input name collision with a Local declaration (no recover action).
        form.fields_scroll.scroll_to_item(0);
        window.focus(&form.name.focus_handle(cx), cx);
        cx.notify();
    }

    fn live_duplicate_declaration<'a>(
        &self,
        form: &'a Variables,
        cx: &gpui::App,
    ) -> Option<(usize, &'a DuplicateDeclaration)> {
        let receipt = form.duplicate_declaration.as_ref()?;
        let input = form.name.read(cx);
        if form.scope != receipt.scope
            || input.is_composing()
            || input.value() != receipt.submitted
            || !Rc::ptr_eq(&form.session, &self.document_session)
            || !receipt.pin.matches(self)
        {
            return None;
        }
        let document = self.document.editable()?.document();
        if document.id() != &form.workflow || document.revision() != form.revision {
            return None;
        }
        let (index, target) =
            unique_duplicate_declaration(document.variables(), &receipt.submitted, form.scope)?;
        (target.id == receipt.target).then_some((index, receipt))
    }

    fn select_existing_declaration(
        &mut self,
        painted: &FocusHandle,
        expected: &Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_window_active()
            || self.blocked(cx)
            || self.binding_lens.is_some()
            || self.test_panel.is_some()
            || self.live_presentation.is_some()
            || self.debugger.is_some()
            || !painted.is_rendered(window)
        {
            return;
        }
        let Some((index, _)) = self.variables.as_ref().and_then(|form| {
            (form.find.is_none() && form.schema_columns.is_none()).then_some(())?;
            self.live_duplicate_declaration(form, cx)
                .filter(|(_, receipt)| &receipt.focus == painted && &receipt.target == expected)
        }) else {
            return;
        };
        let Some(form) = self.variables.as_mut() else {
            return;
        };
        // Deliberately preserve the refusal, proposed name, selected type,
        // and dialog. This is not Inspect, Bind, or another Editor call.
        form.selected = index;
        form.scroll.scroll_to_item(index);
        window.focus(&form.list, cx);
        cx.notify();
    }

    fn inspect_variable_row(
        &mut self,
        index: usize,
        clicked: Option<&Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) || self.binding_lens.is_some() || self.test_panel.is_some() {
            return;
        }
        let Some(form) = &mut self.variables else {
            return;
        };
        let input = form.name.read(cx);
        if form.find.is_some() || input.is_composing() {
            return;
        }
        // A successful jump closes Variables. Never discard a name in progress.
        if !input.value().is_empty() {
            form.name_refusal = None;
            form.error = Some(self.locale.label(Msg::VariableLensName));
            window.focus(&form.name.focus_handle(cx), cx);
            cx.notify();
            return;
        }
        let lens = self.document.editable().and_then(|draft| {
            let doc = draft.document();
            if !Rc::ptr_eq(&form.session, &self.document_session)
                || doc.id() != &form.workflow
                || doc.revision() != form.revision
            {
                return None;
            }
            let variable = doc
                .variables()
                .iter()
                .filter(|v| v.scope == form.scope)
                .nth(index)?;
            if clicked.is_some_and(|id| *id != variable.id) {
                return None;
            }
            inspect_declaration(draft, &variable.id)
        });
        let Some(lens) = lens else {
            form.name_refusal = None;
            form.error = Some(self.locale.label(if form.scope == Scope::Input {
                Msg::VariableInputStale
            } else {
                Msg::VariableStale
            }));
            cx.notify();
            return;
        };
        form.selected = index;
        form.scroll.scroll_to_item(index);
        form.name_refusal = None;
        form.error = None;
        self.show_legacy_variables_binding_lens(lens, window, cx);
    }

    fn variables_find_ready(&self, form: &Variables, cx: &gpui::App) -> bool {
        self.binding_lens.is_none() && self.variables_find_visit_current(form, cx)
    }

    fn variables_find_visit_current(&self, form: &Variables, cx: &gpui::App) -> bool {
        !self.blocked(cx)
            && self.test_panel.is_none()
            && self.live_presentation.is_none()
            && self.debugger.is_none()
            && matches!(form.scope, Scope::Local | Scope::Input)
            && Rc::ptr_eq(&form.session, &self.document_session)
            && self.document.editable().is_some_and(|draft| {
                draft.document().id() == &form.workflow
                    && draft.document().revision() == form.revision
            })
    }

    fn open_variables_find(
        &mut self,
        painted: Option<&FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.variables.as_ref().filter(|form| {
            form.find.is_none()
                && window.is_window_active()
                && painted.is_none_or(|from| form.find_trigger == *from && from.is_rendered(window))
                && !form.name.read(cx).is_composing()
                && self.variables_find_ready(form, cx)
        }) else {
            return;
        };
        let Some(pin) = super::DraftPin::current(self) else {
            return;
        };
        let previous = window
            .focused(cx)
            .filter(|focus| focus.is_rendered(window))
            .unwrap_or_else(|| form.name.focus_handle(cx));
        let theme = self.theme();
        let label = self.locale.label(Msg::Source("Name or ID", "Tên hoặc ID"));
        let query = cx.new(|cx| TextInput::single_line(theme, "", label, cx));
        let _watch = cx.observe(&query, |studio, query, cx| {
            let Some(find) = studio
                .variables
                .as_mut()
                .and_then(|form| form.find.as_mut())
            else {
                return;
            };
            if find.query != query {
                return;
            }
            let current = query.read(cx).value();
            if find.applied_query != current {
                find.applied_query = current.to_owned();
                find.retire_results(cx);
                find.page = 0;
                find.filter_selection.fill(None);
                find.selected = 0;
                find.scroll.set_offset(Default::default());
                find.scroll.scroll_to_item(0);
                cx.notify();
            }
        });
        let find = VariableFind {
            pin,
            scope: form.scope,
            query,
            _watch,
            previous,
            back: cx.focus_handle(),
            clear: cx.focus_handle(),
            inspect: cx.focus_handle(),
            inspect_row_paint: cx.focus_handle(),
            previous_page: cx.focus_handle(),
            next_page: cx.focus_handle(),
            page: 0,
            inspecting: None,
            filter: None,
            filter_focus: std::array::from_fn(|_| cx.focus_handle()),
            filter_selection: std::array::from_fn(|_| None),
            selected: 0,
            applied_query: String::new(),
            query_visit: Rc::new(()),
            scroll: ScrollHandle::new(),
        };
        window.focus(&find.query.focus_handle(cx), cx);
        self.variables.as_mut().unwrap().find = Some(find);
        cx.notify();
    }

    fn close_variables_find(
        &mut self,
        expected: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.variables.as_mut() else {
            return;
        };
        if !form.find.as_ref().is_some_and(|find| {
            find.query.focus_handle(cx) == *expected
                && expected.is_rendered(window)
                && !find.query.read(cx).is_composing()
        }) {
            return;
        }
        let find = form.find.take().unwrap();
        window.focus(&find.previous, cx);
        let list = form.list.clone();
        let previous = find.previous;
        // The Variables parent is absent while Find is painted. Recheck
        // after it has rendered, without stealing focus from a newer visit.
        cx.on_next_frame(window, move |_, window, cx| {
            cx.on_next_frame(window, move |studio, window, cx| {
                if studio.binding_lens.is_none()
                    && previous.is_focused(window)
                    && !previous.is_rendered(window)
                    && let Some(form) = studio
                        .variables
                        .as_ref()
                        .filter(|form| form.list == list && form.find.is_none())
                {
                    window.focus(&form.name.focus_handle(cx), cx);
                }
            });
        });
        cx.notify();
    }

    fn select_variables_find_hit(
        &mut self,
        expected: &FocusHandle,
        query_visit: &Rc<()>,
        query: &str,
        id: &Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.variables.as_ref() else {
            return;
        };
        let Some(find) = &form.find else {
            return;
        };
        if !window.is_window_active()
            || !self.variables_find_ready(form, cx)
            || !find.pin.matches(self)
            || find.scope != form.scope
            || find.query.focus_handle(cx) != *expected
            || !expected.is_rendered(window)
            || find.query.read(cx).is_composing()
            || !Rc::ptr_eq(&find.query_visit, query_visit)
            || find.applied_query != query
            || find.query.read(cx).value() != query
        {
            return;
        }
        let draft = self.document.editable().unwrap();
        let Some((index, _)) = variable_find_hits(
            draft.document().variables(),
            form.scope,
            query,
            find.filter,
            find.page,
        )
        .into_iter()
        .take(VARIABLE_FIND_LIMIT)
        .find(|(_, row)| row.id == *id) else {
            return;
        };
        let form = self.variables.as_mut().unwrap();
        form.find = None;
        form.selected = index;
        // C22 stores the elected ID, not the result index or scroll offset.
        if let Some(role) = SCOPES.iter().position(|role| *role == form.scope) {
            form.scope_selection[role] = Some(id.clone());
        }
        form.scroll.scroll_to_item(index);
        window.focus(&form.list, cx);
        cx.notify();
    }

    fn variables_find_filter_types(&self, form: &Variables, cx: &gpui::App) -> Vec<Option<Scalar>> {
        let Some(find) = form.find.as_ref().filter(|find| {
            find.scope == form.scope
                && self.variables_find_ready(form, cx)
                && find.pin.matches(self)
        }) else {
            return Vec::new();
        };
        let Some(draft) = self.document.editable() else {
            return Vec::new();
        };
        let declarations = draft.document().variables();
        std::iter::once(None)
            .chain(
                VARIABLE_FIND_TYPES
                    .into_iter()
                    .filter(|kind| {
                        declarations
                            .iter()
                            .any(|row| row.scope == find.scope && row.ty == *kind)
                    })
                    .map(Some),
            )
            .collect()
    }

    fn set_variables_find_filter(
        &mut self,
        change: &FindFilterOffer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.variables.as_ref() else {
            return;
        };
        let Some(find) = form.find.as_ref() else {
            return;
        };
        let field = find.query.read(cx);
        let wanted = variable_find_type_slot(change.next);
        if !window.is_window_active()
            || !self.variables_find_ready(form, cx)
            || !find.pin.matches(self)
            || find.scope != form.scope
            || find.applied_query != field.value()
            || change.query != field.value()
            || !Rc::ptr_eq(&find.query_visit, &change.query_visit)
            || field.is_composing()
            || change.query_focus != find.query.focus_handle(cx)
            || find.filter != change.previous
            || change.painted != find.filter_focus[wanted]
            || !change.painted.is_rendered(window)
            || !self
                .variables_find_filter_types(form, cx)
                .contains(&change.next)
        {
            return;
        }
        if change.next == find.filter {
            window.focus(&change.painted, cx);
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        let rows = draft.document().variables();
        let old = variable_find_hits(rows, find.scope, field.value(), find.filter, find.page)
            .into_iter()
            .take(VARIABLE_FIND_LIMIT)
            .nth(find.selected)
            .map(|(_, row)| row.id.clone());
        let restore = find.filter_selection[wanted].as_ref().or(old.as_ref());
        let next = restore
            .and_then(|wanted| {
                variable_find_hits(rows, find.scope, field.value(), change.next, 0)
                    .into_iter()
                    .take(VARIABLE_FIND_LIMIT)
                    .position(|(_, row)| &row.id == wanted)
            })
            .unwrap_or(0);
        let find = self.variables.as_mut().unwrap().find.as_mut().unwrap();
        find.filter_selection[variable_find_type_slot(find.filter)] = old;
        find.filter = change.next;
        // Keep the visible stable-ID bookmark on the new filter's first page.
        find.retire_results(cx);
        find.page = 0;
        find.selected = next;
        find.scroll.set_offset(Default::default());
        find.scroll.scroll_to_item(next);
        window.focus(&change.painted, cx);
        cx.notify();
    }

    fn turn_variables_find_page(
        &mut self,
        offer: &FindPageOffer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.variables.as_ref() else {
            return;
        };
        let Some(find) = form.find.as_ref() else {
            return;
        };
        let field = find.query.read(cx);
        if !window.is_window_active()
            || !self.variables_find_ready(form, cx)
            || !find.pin.matches(self)
            || find.scope != form.scope
            || find.inspecting.is_some()
            || find.page != offer.page
            || find.applied_query != field.value()
            || field.is_composing()
            || !Rc::ptr_eq(&find.query_visit, &offer.query_visit)
            || find.query.focus_handle(cx) != offer.query_focus
            || !offer.query_focus.is_rendered(window)
            || find.page_control(offer.forward) != &offer.painted
            || !offer.painted.is_rendered(window)
        {
            return;
        }
        let page = if offer.forward {
            let draft = self.document.editable().unwrap();
            if variable_find_hits(
                draft.document().variables(),
                form.scope,
                field.value(),
                find.filter,
                find.page,
            )
            .len()
                <= VARIABLE_FIND_LIMIT
            {
                return;
            }
            find.page.checked_add(1)
        } else {
            find.page.checked_sub(1)
        };
        let Some(page) = page else { return };
        let find = self.variables.as_mut().unwrap().find.as_mut().unwrap();
        find.page = page;
        find.selected = 0;
        find.retire_results(cx);
        find.scroll.set_offset(Default::default());
        find.scroll.scroll_to_item(0);
        window.focus(&offer.query_focus, cx);
        cx.notify();
    }

    fn variables_find_inspection_ready(
        &self,
        form: &Variables,
        find: &VariableFind,
        cx: &gpui::App,
    ) -> bool {
        self.binding_lens.is_none() && self.variables_find_candidate_is_current(form, find, cx)
    }

    fn variables_find_candidate_is_current(
        &self,
        form: &Variables,
        find: &VariableFind,
        cx: &gpui::App,
    ) -> bool {
        let name = form.name.read(cx);
        let query = find.query.read(cx);
        self.variables_find_visit_current(form, cx)
            && find.pin.matches(self)
            && find.scope == form.scope
            && !name.is_composing()
            && name.value().is_empty()
            && !query.is_composing()
            && find.applied_query == query.value()
    }

    fn variables_find_inspect_offer(
        &self,
        form: &Variables,
        cx: &gpui::App,
    ) -> Option<FindInspectOffer> {
        self.variables_find_inspect_offer_at(form, form.find.as_ref()?.selected, cx)
    }

    fn variables_find_inspect_offer_at(
        &self,
        form: &Variables,
        result: usize,
        cx: &gpui::App,
    ) -> Option<FindInspectOffer> {
        let find = form.find.as_ref()?;
        if !self.variables_find_inspection_ready(form, find, cx) {
            return None;
        }
        self.project_variables_find_inspect_offer(form, find, result, cx)
    }

    fn project_variables_find_inspect_offer(
        &self,
        form: &Variables,
        find: &VariableFind,
        result: usize,
        cx: &gpui::App,
    ) -> Option<FindInspectOffer> {
        let draft = self.document.editable()?;
        let query = find.query.read(cx).value();
        let (_, row) = variable_find_hits(
            draft.document().variables(),
            form.scope,
            query,
            find.filter,
            find.page,
        )
        .into_iter()
        .take(VARIABLE_FIND_LIMIT)
        .nth(result)?;
        Some(find.inspect_offer(result, row, query, cx))
    }

    fn inspect_variables_find_hit(
        &mut self,
        offered: &FindInspectOffer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inspect_variables_find_offer(offered, None, window, cx);
    }

    fn inspect_variables_find_offer(
        &mut self,
        offered: &FindInspectOffer,
        row_paint: Option<&FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_window_active()
            || !offered.query_focus.is_rendered(window)
            || !self.variables.as_ref().is_some_and(|form| {
                form.find.as_ref().is_some_and(|find| {
                    find.inspecting.is_none()
                        && match row_paint {
                            Some(painted) => &find.inspect_row_paint == painted,
                            None => {
                                find.selected == offered.result
                                    && offered.button.is_rendered(window)
                            }
                        }
                }) && self
                    .variables_find_inspect_offer_at(form, offered.result, cx)
                    .is_some_and(|current| current.same_visit(offered))
            })
        {
            return;
        }
        let Some(lens) = self
            .document
            .editable()
            .and_then(|draft| inspect_declaration(draft, &offered.declaration))
        else {
            return;
        };
        let find = self.variables.as_mut().unwrap().find.as_mut().unwrap();
        if row_paint.is_some() {
            // Only the Find cursor moves; ordinary declaration selection is separate.
            find.selected = offered.result;
            find.scroll.scroll_to_item(offered.result);
        }
        find.inspect_row_paint = cx.focus_handle();
        find.inspecting = Some(offered.clone());
        self.show_binding_lens(lens, window, cx);
    }

    pub(super) fn variables_find_uses_is_open(&self, lens: &Lens) -> bool {
        matches!(&lens.origin, Origin::Variables)
            && self
                .variables
                .as_ref()
                .and_then(|form| form.find.as_ref())
                .and_then(|find| find.inspecting.as_ref())
                .is_some_and(|offered| offered.declaration == lens.variable.id)
    }

    pub(super) fn variables_find_uses_are_current(&self, lens: &Lens, cx: &gpui::App) -> bool {
        self.variables_find_uses_is_open(lens)
            && self.variables.as_ref().is_some_and(|form| {
                form.find.as_ref().is_some_and(|find| {
                    self.variables_find_candidate_is_current(form, find, cx)
                        && find.inspecting.as_ref().is_some_and(|parked| {
                            self.project_variables_find_inspect_offer(form, find, find.selected, cx)
                                .is_some_and(|current| current.same_visit(parked))
                        })
                })
            })
    }

    // Called only after taking the current Lens out of Studio. The Find
    // entity is the existing C23 visit, not a reconstructed search.
    pub(super) fn close_variables_find_uses(
        &mut self,
        lens: &Lens,
        current_lens: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.variables_find_uses_is_open(lens) {
            return false;
        }
        let restore = current_lens && self.variables_find_uses_are_current(lens, cx);
        let form = self.variables.as_mut().unwrap();
        let focus = if restore {
            let find = form.find.as_mut().unwrap();
            find.inspecting = None;
            find.query.focus_handle(cx)
        } else {
            // A changed query/draft/session cannot resume the old receipt.
            form.find = None;
            form.name.focus_handle(cx)
        };
        window.focus(&focus, cx);
        cx.notify();
        true
    }

    fn switch_variables_find_scope(
        &mut self,
        scope: Scope,
        visit: &Rc<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.variables.as_ref() else {
            return;
        };
        let Some(find) = form.find.as_ref() else {
            return;
        };
        let focus = find.query.focus_handle(cx);
        let query = find.query.read(cx);
        if !matches!(scope, Scope::Local | Scope::Input)
            || scope == form.scope
            || form.scope != find.scope
            || !Rc::ptr_eq(visit, &find.query_visit)
            || !focus.is_rendered(window)
            || !window.is_window_active()
            || !self.variables_find_ready(form, cx)
            || !find.pin.matches(self)
            || find.inspecting.is_some()
            || find.applied_query != query.value()
            || query.is_composing()
            || form.name.read(cx).is_composing()
        {
            return;
        }
        let rows = self.document.editable().unwrap().document().variables();
        let filter = find
            .filter
            .filter(|kind| rows.iter().any(|v| v.scope == scope && v.ty == *kind));
        // Reuse the canonical Variables scope change for declaration
        // identity and staged type; the query entity stays alive.
        let mut find = self.variables.as_mut().unwrap().find.take().unwrap();
        self.select_variable_scope(scope, window, cx);
        let form = self.variables.as_mut().unwrap();
        find.scope = form.scope;
        find.retire_results(cx);
        find.filter = filter;
        find.filter_selection.fill(None);
        find.page = 0;
        find.selected = 0;
        find.scroll.set_offset(Default::default());
        find.scroll.scroll_to_item(0);
        form.find = Some(find);
        window.focus(&focus, cx);
        cx.notify();
    }

    // A recovery offer is only a hint for this exact query; switching still
    // uses the canonical guarded scope transition and does not select a row.
    fn variables_find_matching_scope(
        &self,
        scope: Scope,
        query: &str,
        filter: Option<Scalar>,
    ) -> Option<Scope> {
        let other = match scope {
            Scope::Local => Scope::Input,
            Scope::Input => Scope::Local,
            _ => return None,
        };
        if query.trim().is_empty() || self.variables_find_can_widen(scope, query) {
            return None;
        }
        let draft = self.document.editable()?;
        let rows = draft.document().variables();
        let filter = filter.filter(|kind| rows.iter().any(|v| v.scope == other && v.ty == *kind));
        (!variable_find_hits(rows, other, query, filter, 0).is_empty()).then_some(other)
    }

    fn recover_variables_find_scope(
        &mut self,
        painted: &FocusHandle,
        visit: &Rc<()>,
        query: &str,
        scope: Scope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.variables.as_ref() else {
            return;
        };
        let Some(find) = form.find.as_ref() else {
            return;
        };
        if find.clear != *painted
            || !painted.is_rendered(window)
            || find.applied_query != query
            || self.variables_find_matching_scope(form.scope, query, find.filter) != Some(scope)
        {
            return;
        }
        self.switch_variables_find_scope(scope, visit, window, cx);
    }

    fn variables_find_can_widen(&self, scope: Scope, query: &str) -> bool {
        self.document.editable().is_some_and(|draft| {
            !variable_find_hits(draft.document().variables(), scope, query, None, 0).is_empty()
        })
    }

    fn widen_empty_variables_find(
        &mut self,
        painted: &FocusHandle,
        visit: &Rc<()>,
        query: &str,
        previous: Scalar,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = &self.variables else { return };
        let Some(find) = &form.find else { return };
        if !window.is_window_active()
            || !self.variables_find_ready(form, cx)
            || !find.pin.matches(self)
            || find.scope != form.scope
            || find.inspecting.is_some()
            || !Rc::ptr_eq(&find.query_visit, visit)
            || find.clear != *painted
            || !painted.is_rendered(window)
            || find.applied_query != query
            || find.filter != Some(previous)
            || !self.variables_find_can_widen(form.scope, query)
        {
            return;
        }
        let draft = self.document.editable().unwrap();
        if !variable_find_hits(
            draft.document().variables(),
            form.scope,
            query,
            find.filter,
            find.page,
        )
        .is_empty()
        {
            return;
        }
        let focus = find.query.focus_handle(cx);
        let change = FindFilterOffer {
            query: query.to_owned(),
            query_focus: focus.clone(),
            query_visit: Rc::clone(visit),
            painted: find.filter_focus[0].clone(),
            previous: Some(previous),
            next: None,
        };
        self.set_variables_find_filter(&change, window, cx);
        if self
            .variables
            .as_ref()
            .and_then(|form| form.find.as_ref())
            .is_some_and(|find| find.filter.is_none())
        {
            window.focus(&focus, cx);
        }
    }

    fn clear_empty_variables_find(
        &mut self,
        painted: &FocusHandle,
        visit: &Rc<()>,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.variables.as_ref() else {
            return;
        };
        let Some(find) = form.find.as_ref() else {
            return;
        };
        if !window.is_window_active()
            || query.trim().is_empty()
            || !self.variables_find_ready(form, cx)
            || !find.pin.matches(self)
            || find.scope != form.scope
            || find.inspecting.is_some()
            || !Rc::ptr_eq(&find.query_visit, visit)
            || find.clear != *painted
            || !painted.is_rendered(window)
            || find.applied_query != query
        {
            return;
        }
        let draft = self.document.editable().unwrap();
        if !variable_find_hits(
            draft.document().variables(),
            form.scope,
            query,
            find.filter,
            find.page,
        )
        .is_empty()
        {
            return;
        }
        let entity = find.query.clone();
        if entity.update(cx, |input, cx| input.clear_if_current(query, window, cx)) {
            window.focus(&entity.focus_handle(cx), cx);
        }
    }

    fn variable_find_keys(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = &self.variables else { return };
        let Some(find) = &form.find else { return };
        let field = find.query.read(cx);
        if field.is_composing() || !window.is_window_active() {
            return;
        }
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let focus = find.query.focus_handle(cx);
        let inspect = self
            .variables_find_inspect_offer(form, cx)
            .filter(|offered| offered.button.is_rendered(window));
        let filter_focus = &find.filter_focus[variable_find_type_slot(find.filter)];
        if mods == Modifiers::alt() && matches!(key, "l" | "i") {
            if !event.is_held {
                let scope = if key == "i" {
                    Scope::Input
                } else {
                    Scope::Local
                };
                let visit = Rc::clone(&find.query_visit);
                self.switch_variables_find_scope(scope, &visit, window, cx);
            }
        } else if mods == Modifiers::default()
            && matches!(key, "left" | "right" | "enter" | "space")
            && filter_focus.is_rendered(window)
            && filter_focus.is_focused(window)
        {
            // One roving stop for typed filters; these keys never choose
            // an authored declaration from the result list.
            if matches!(key, "left" | "right") && !event.is_held {
                let choices = self.variables_find_filter_types(form, cx);
                if let Some(i) = choices.iter().position(|choice| *choice == find.filter) {
                    let step = if key == "left" { choices.len() - 1 } else { 1 };
                    let next = choices[(i + step) % choices.len()];
                    let change = FindFilterOffer {
                        query: field.value().to_owned(),
                        query_focus: focus.clone(),
                        query_visit: Rc::clone(&find.query_visit),
                        painted: find.filter_focus[variable_find_type_slot(next)].clone(),
                        previous: find.filter,
                        next,
                    };
                    self.set_variables_find_filter(&change, window, cx);
                }
            }
        } else if key == "tab" && (mods == Modifiers::default() || mods == Modifiers::shift()) {
            let mut stops = vec![&focus];
            if filter_focus.is_rendered(window) {
                stops.push(filter_focus);
            }
            if inspect.is_some() {
                stops.push(&find.inspect);
            }
            stops.extend(
                [&find.previous_page, &find.next_page]
                    .into_iter()
                    .filter(|control| control.is_rendered(window)),
            );
            if find.clear.is_rendered(window) {
                stops.push(&find.clear);
            }
            stops.push(&find.back);
            let from = stops
                .iter()
                .position(|handle| handle.is_focused(window))
                .unwrap_or(0);
            let step = if mods.shift { stops.len() - 1 } else { 1 };
            window.focus(stops[(from + step) % stops.len()], cx);
        } else if key == "enter"
            && !event.is_held
            && ((mods == Modifiers::alt()
                && (focus.is_focused(window)
                    || (filter_focus.is_rendered(window) && filter_focus.is_focused(window))))
                || (mods == Modifiers::default() && find.inspect.is_focused(window)))
        {
            if let Some(offered) = inspect.as_ref() {
                self.inspect_variables_find_hit(offered, window, cx);
            }
        } else if mods == Modifiers::alt()
            && matches!(key, "pageup" | "pagedown")
            && focus.is_focused(window)
        {
            // Reuse the same painted Previous/Next offer as the footer. Never
            // paginate a stale query or an unavailable page from the input.
            let offer = find.page_offer(key == "pagedown", cx);
            if offer.painted.is_rendered(window) && !event.is_held {
                self.turn_variables_find_page(&offer, window, cx);
            }
        } else if mods == Modifiers::default()
            && key == "enter"
            && !event.is_held
            && (find.previous_page.is_focused(window) || find.next_page.is_focused(window))
        {
            let offer = find.page_offer(find.next_page.is_focused(window), cx);
            self.turn_variables_find_page(&offer, window, cx);
        } else if mods == Modifiers::default()
            && !event.is_held
            && (key == "escape" || (key == "enter" && find.back.is_focused(window)))
        {
            self.close_variables_find(&focus, window, cx);
        } else if mods == Modifiers::default()
            && matches!(key, "up" | "down" | "enter")
            && self.variables_find_ready(form, cx)
            && find.pin.matches(self)
            && find.scope == form.scope
            && find.applied_query == field.value()
            && focus.is_rendered(window)
            && focus.is_focused(window)
        {
            let query = field.value();
            let draft = self.document.editable().unwrap();
            let items = variable_find_hits(
                draft.document().variables(),
                form.scope,
                query,
                find.filter,
                find.page,
            );
            let Some(last) = items.len().min(VARIABLE_FIND_LIMIT).checked_sub(1) else {
                return;
            };
            if key == "enter" {
                if !event.is_held {
                    let id = items[find.selected.min(last)].1.id.clone();
                    let query = query.to_owned();
                    let query_visit = Rc::clone(&find.query_visit);
                    self.select_variables_find_hit(&focus, &query_visit, &query, &id, window, cx);
                }
            } else {
                let next = if key == "up" {
                    find.selected.saturating_sub(1)
                } else {
                    (find.selected + 1).min(last)
                };
                let find = self.variables.as_mut().unwrap().find.as_mut().unwrap();
                find.selected = next;
                find.scroll.scroll_to_item(next);
                cx.notify();
            }
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn variables_find_view(
        &self,
        form: &Variables,
        find: &VariableFind,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = self.locale;
        let title = locale.label(if form.scope == Scope::Input {
            Msg::Source("Find workflow inputs", "Tìm đầu vào quy trình")
        } else {
            Msg::Source("Find Local data items", "Tìm mục dữ liệu cục bộ")
        });
        let field = find.query.read(cx);
        let search = field.value();
        let hits = self
            .document
            .editable()
            .filter(|_| {
                self.variables_find_ready(form, cx)
                    && find.pin.matches(self)
                    && find.scope == form.scope
                    && find.applied_query == search
                    && !field.is_composing()
            })
            .map(|draft| {
                variable_find_hits(
                    draft.document().variables(),
                    form.scope,
                    search,
                    find.filter,
                    find.page,
                )
            })
            .unwrap_or_default();
        let empty = hits.is_empty();
        let can_clear = empty
            && !search.trim().is_empty()
            && self.variables_find_ready(form, cx)
            && find.pin.matches(self)
            && find.scope == form.scope
            && find.applied_query == search
            && !field.is_composing();
        let widen = find
            .filter
            .filter(|_| can_clear && self.variables_find_can_widen(form.scope, search));
        let matching_scope = (can_clear && widen.is_none())
            .then(|| self.variables_find_matching_scope(form.scope, search, find.filter))
            .flatten();
        let more = hits.len() > VARIABLE_FIND_LIMIT;
        let page = find.page;
        let count = hits.len().min(VARIABLE_FIND_LIMIT);
        let focus = find.query.focus_handle(cx);
        let inspect = self.variables_find_inspect_offer(form, cx);
        let can_inspect_result = self.variables_find_inspection_ready(form, find, cx);
        let blocked = count > 0 && !form.name.read(cx).value().is_empty();
        let rows = hits
            .into_iter()
            .take(VARIABLE_FIND_LIMIT)
            .enumerate()
            .map(|(i, (_, row))| {
                let id = row.id.clone();
                let query = search.to_owned();
                let focus = focus.clone();
                let query_visit = Rc::clone(&find.query_visit);
                let inspect_paint = find.inspect_row_paint.clone();
                let inspect_id = ElementId::from((
                    ElementId::from(&inspect_paint),
                    format!("variables-find-inspect-result-{}", id.as_str()),
                ));
                let text = format!("{} · {}", row.name, type_label(row.ty));
                let inspect = can_inspect_result.then(|| find.inspect_offer(i, row, search, cx));
                let label = locale.label(Msg::Source("Inspect uses", "Xem nơi dùng"));
                let inspect_label = format!("{label}: {} · {}", row.name, id.as_str());
                div()
                    .h(px(44.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .pr_1()
                    .when(i == find.selected, |row| row.bg(rgb(theme.selection)))
                    .child(
                        div()
                            .id(format!("variables-find-hit-{}", id.as_str()))
                            .debug_selector(move || format!("variables-find-row-{i}"))
                            .role(Role::ListBoxOption)
                            .aria_label(format!("{text} · {}", id.as_str()))
                            .aria_position_in_set(i)
                            .aria_selected(i == find.selected)
                            .when(i == find.selected, |row| row.aria_active_descendant())
                            .h_full()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .px_2()
                            .cursor_pointer()
                            .hover(move |row| row.bg(rgb(theme.hover)))
                            .child(declaration_heading(&row.name, row.ty, theme))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(metrics::CAPTION))
                                    .child(id.as_str().to_owned()),
                            )
                            .on_click(cx.listener(move |studio, _, window, cx| {
                                studio.select_variables_find_hit(
                                    &focus,
                                    &query_visit,
                                    &query,
                                    &id,
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .when_some(inspect, |row, offer| {
                        row.child(
                            button(theme, inspect_id)
                                .debug_selector(move || format!("variables-find-inspect-row-{i}"))
                                .aria_label(inspect_label)
                                .flex_none()
                                .px_2()
                                .text_size(px(metrics::CAPTION))
                                .child(label)
                                .on_click(cx.listener(move |studio, _, window, cx| {
                                    studio.inspect_variables_find_offer(
                                        &offer,
                                        Some(&inspect_paint),
                                        window,
                                        cx,
                                    );
                                })),
                        )
                    })
            });
        let types = self.variables_find_filter_types(form, cx);
        let chips = (!types.is_empty()).then(|| {
            div()
                .id("variables-find-types")
                .role(Role::Group)
                .aria_label(locale.label(Msg::VariableType))
                .flex()
                .flex_none()
                .flex_wrap()
                .gap_1()
                .children(types.into_iter().map(|kind| {
                    let label = kind
                        .map(type_label)
                        .unwrap_or_else(|| locale.label(Msg::Source("All types", "Mọi kiểu")));
                    let id = kind.map(type_label).unwrap_or("all").to_ascii_lowercase();
                    let active = find.filter == kind;
                    let focus_for_chip = &find.filter_focus[variable_find_type_slot(kind)];
                    let change = FindFilterOffer {
                        query: search.to_owned(),
                        query_focus: focus.clone(),
                        query_visit: Rc::clone(&find.query_visit),
                        painted: focus_for_chip.clone(),
                        previous: find.filter,
                        next: kind,
                    };
                    button(theme, format!("variables-find-type-{id}"))
                        .debug_selector(move || format!("variables-find-type-{id}"))
                        .track_focus(focus_for_chip)
                        .tab_stop(active)
                        .aria_label(label)
                        .aria_toggled(toggled(active))
                        .when(active, |chip| chip.bg(rgb(theme.selection)))
                        .h(px(28.))
                        .min_w(px(44.))
                        .px_1()
                        .child(label)
                        .on_click(cx.listener(move |studio, _, window, cx| {
                            studio.set_variables_find_filter(&change, window, cx);
                        }))
                }))
        });
        let back = locale.label(Msg::Source("Back", "Quay lại"));
        let dialog = div()
            .id("variables-find-dialog")
            .debug_selector(|| "variables-find-dialog".into())
            .role(Role::Dialog)
            .aria_label(title)
            .on_key_down(cx.listener(Self::variable_find_keys))
            .w(px(440.))
            .max_w_full()
            .max_h_full()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .bg(rgb(theme.workspace))
            .border_1()
            .border_color(rgb(theme.control_outline))
            .rounded(px(metrics::DIALOG_RADIUS))
            .shadow_lg()
            .child(
                div()
                    .text_size(px(metrics::HEADING))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                div().flex().flex_none().gap_1().children(
                    [
                        (
                            Scope::Local,
                            "variables-find-scope-local",
                            Msg::VariableScopeLocal,
                            "Alt+L",
                        ),
                        (
                            Scope::Input,
                            "variables-find-scope-input",
                            Msg::VariableScopeInput,
                            "Alt+I",
                        ),
                    ]
                    .into_iter()
                    .map(|(scope, id, label, shortcut)| {
                        let label = locale.label(label);
                        let visit = Rc::clone(&find.query_visit);
                        let active = scope == find.scope;
                        button(theme, id)
                            .debug_selector(move || id.into())
                            .tab_stop(false)
                            .aria_label(label)
                            .aria_keyshortcuts(shortcut)
                            .aria_toggled(toggled(active))
                            .when(active, |item| {
                                item.bg(rgb(theme.selection)).cursor_default()
                            })
                            .h(px(28.))
                            .flex_auto()
                            .min_w_0()
                            .justify_center()
                            .px_1()
                            .child(div().min_w_0().truncate().child(label))
                            .when(!active, |item| {
                                item.on_click(cx.listener(move |s, _, window, cx| {
                                    s.switch_variables_find_scope(scope, &visit, window, cx);
                                }))
                            })
                    }),
                ),
            )
            .child(find.query.clone())
            .children(chips)
            .child(
                div()
                    .id("variables-find-results")
                    .role(Role::ListBox)
                    .aria_label(title)
                    .aria_size_of_set(count)
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .max_h(px(180.))
                    .overflow_y_scroll()
                    .track_scroll(&find.scroll)
                    .children(rows)
                    .when(empty, |list| {
                        list.child(
                            div()
                                .debug_selector(|| "variables-find-empty".into())
                                .p_2()
                                .child(locale.label(Msg::Source(
                                    "No matching data item",
                                    "Không có mục dữ liệu phù hợp",
                                ))),
                        )
                    }),
            )
            .when(can_clear, |dialog| {
                let (title, selector) = if widen.is_some() {
                    (
                        locale.label(Msg::Source("Show all types", "Hiện mọi kiểu")),
                        "variables-find-show-all-types",
                    )
                } else if let Some(scope) = matching_scope {
                    if scope == Scope::Input {
                        (
                            locale.label(Msg::Source(
                                "Search workflow inputs",
                                "Tìm trong đầu vào quy trình",
                            )),
                            "variables-find-search-workflow-inputs",
                        )
                    } else {
                        (
                            locale.label(Msg::Source(
                                "Search local data items",
                                "Tìm trong mục dữ liệu cục bộ",
                            )),
                            "variables-find-search-local",
                        )
                    }
                } else {
                    (
                        locale.label(Msg::Source("Clear search", "Xóa tìm kiếm")),
                        "variables-find-clear-search",
                    )
                };
                let painted = find.clear.clone();
                let visit = Rc::clone(&find.query_visit);
                let query = search.to_owned();
                let activate = move |s: &mut Studio, w: &mut Window, c: &mut Context<Studio>| {
                    if let Some(previous) = widen {
                        s.widen_empty_variables_find(&painted, &visit, &query, previous, w, c);
                    } else if let Some(scope) = matching_scope {
                        s.recover_variables_find_scope(&painted, &visit, &query, scope, w, c);
                    } else {
                        s.clear_empty_variables_find(&painted, &visit, &query, w, c);
                    }
                };
                let key_activate = activate.clone();
                dialog.child(
                    button(theme, &find.clear)
                        .debug_selector(move || selector.into())
                        .track_focus(&find.clear)
                        .key_context("ActivateChoice")
                        .aria_label(title)
                        .h(px(28.))
                        .px_2()
                        .child(title)
                        .on_action(
                            cx.listener(move |s, _: &ActivateChoice, w, c| key_activate(s, w, c)),
                        )
                        .on_click(cx.listener(move |s, _, w, c| activate(s, w, c))),
                )
            })
            .when((page > 0 && !empty) || more, |dialog| {
                let label = format!(
                    "{} {}",
                    locale.label(Msg::Source("Page", "Trang")),
                    page + 1
                );
                let controls = [
                    (
                        page > 0,
                        false,
                        "variables-find-previous-page",
                        locale.label(Msg::Source("Previous", "Trước")),
                    ),
                    (
                        more,
                        true,
                        "variables-find-next-page",
                        locale.label(Msg::Source("Next", "Sau")),
                    ),
                ];
                dialog.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .id("variables-find-page")
                                .debug_selector(|| "variables-find-page".into())
                                .role(Role::Status)
                                .aria_label(label.clone())
                                .flex_1()
                                .min_w_0()
                                .text_size(px(metrics::CAPTION))
                                .truncate()
                                .child(label),
                        )
                        .children(controls.into_iter().filter(|(shown, ..)| *shown).map(
                            |(_, forward, id, label)| {
                                let offer = find.page_offer(forward, cx);
                                let painted = ElementId::from((
                                    ElementId::from(&offer.painted),
                                    id.to_owned(),
                                ));
                                button(theme, painted)
                                    .debug_selector(move || id.into())
                                    .track_focus(&offer.painted)
                                    .aria_label(label)
                                    .aria_keyshortcuts(if forward {
                                        "Alt+PageDown"
                                    } else {
                                        "Alt+PageUp"
                                    })
                                    .h(px(28.))
                                    .px_2()
                                    .child(label)
                                    .on_click(cx.listener(move |studio, _, window, cx| {
                                        studio.turn_variables_find_page(&offer, window, cx);
                                    }))
                            },
                        )),
                )
            })
            .when(blocked, |dialog| {
                let reason = locale.label(Msg::VariableLensName);
                dialog.child(
                    div()
                        .id("variables-find-inspect-blocked")
                        .debug_selector(|| "variables-find-inspect-blocked".into())
                        .role(Role::Status)
                        .aria_label(reason)
                        .flex_none()
                        .text_size(px(metrics::CAPTION))
                        .child(reason),
                )
            })
            .child(
                crate::ui::dialog::footer()
                    .when_some(inspect, |footer, offered| {
                        let label = locale.label(Msg::Source(
                            "Inspect uses · Alt+Enter",
                            "Xem nơi dùng · Alt+Enter",
                        ));
                        footer.child(
                            button(theme, "variables-find-inspect")
                                .debug_selector(|| "variables-find-inspect".into())
                                .track_focus(&find.inspect)
                                .aria_label(label)
                                .px_2()
                                .child(label)
                                .on_click(cx.listener(move |studio, _, window, cx| {
                                    studio.inspect_variables_find_hit(&offered, window, cx);
                                })),
                        )
                    })
                    .child(
                        button(theme, "variables-find-back")
                            .track_focus(&find.back)
                            .aria_label(back)
                            .px_2()
                            .child(back)
                            .on_click(cx.listener(move |studio, _, window, cx| {
                                studio.close_variables_find(&focus, window, cx);
                            })),
                    ),
            );
        variables_backdrop(dialog, self.variables_over_workbench(), theme)
    }

    pub(super) fn define_columns_visit(&self) -> Option<Rc<()>> {
        let form = self.variables.as_ref()?;
        let doc = self.document.editable()?.document();
        (form.find.is_none()
            && Rc::ptr_eq(&form.session, &self.document_session)
            && doc.id() == &form.workflow
            && doc.revision() == form.revision
            && form
                .picker_columns_return
                .as_ref()
                .is_none_or(|continuation| continuation.pin.matches(self)))
        .then(|| Rc::clone(&form.schema_visit))
    }

    fn variable_schema_target(&self, form: &Variables, index: usize) -> Option<&Id> {
        self.define_columns_visit()?;
        let document = self.document.editable()?.document();
        scoped_variables(document.variables(), form.scope)
            .nth(index)
            .filter(|variable| variable.ty == Scalar::DataTable)
            .map(|variable| &variable.id)
            .filter(|id| lensweft_editor::workflow::column_identity::definable_table(document, id))
    }

    fn select_output_table(
        &mut self,
        index: usize,
        table: &Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.define_columns_visit().is_some()
            && self.document.editable().is_some_and(|draft| {
                scoped_variables(draft.document().variables(), Scope::Output)
                    .nth(index)
                    .is_some_and(|row| &row.id == table)
            });
        if current
            && let Some(form) = self.variables.as_mut()
            && form.scope == Scope::Output
            && form.schema_columns.is_none()
        {
            form.selected = index;
            form.error = None;
            form.scroll.scroll_to_item(index);
            window.focus(&form.list, cx);
            cx.notify();
        }
    }

    fn variable_keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.variables else { return };
        if form.find.is_some() || form.schema_columns.is_some() || form.name.read(cx).is_composing()
        {
            return;
        }
        let key = &event.keystroke;
        if form.format_record_review.is_some() {
            if key.key == "escape" && key.modifiers == Modifiers::default() {
                self.close_variables(window, cx);
            } else if key.key == "tab" && !key.modifiers.control && !key.modifiers.alt {
                let focus = if form.list.is_focused(window) {
                    &form.cancel
                } else {
                    &form.list
                };
                window.focus(focus, cx);
            } else if matches!(key.key.as_str(), "enter" | "space")
                && form.cancel.is_focused(window)
                && !event.is_held
            {
                self.close_variables(window, cx);
            }
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if key.key == "f"
            && key.modifiers
                == (Modifiers {
                    control: true,
                    ..Modifiers::default()
                })
        {
            if !event.is_held {
                self.open_variables_find(None, window, cx);
            }
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        let name = form.name.focus_handle(cx);
        let kinds = form.kinds();
        let focused_type = form.types[..kinds.len()]
            .iter()
            .position(|handle| handle.is_focused(window));
        // Preserve the established Tab route into the declaration list. The
        // type groups expose additional choices with Left/Right.
        let output_tables = form.scope == Scope::Output;
        let mut controls = Vec::new();
        if !output_tables {
            controls.push(&name);
            controls.extend(&form.types[..PRIMARY_TYPE_STOPS]);
        }
        controls.push(&form.list);
        if self.variable_schema_target(form, form.selected).is_some()
            && form.schema_trigger.is_rendered(window)
        {
            controls.push(&form.schema_trigger);
        }
        controls.push(&form.cancel);
        let inspect = self
            .add_and_inspect_offer(form, cx)
            .filter(|offer| offer.focus.is_rendered(window));
        if inspect.is_some() {
            controls.push(&form.add_inspect);
        }
        if !output_tables {
            controls.push(&form.add);
        }
        controls.extend(form.scopes.iter().filter(|focus| focus.is_rendered(window)));
        let duplicate = self
            .live_duplicate_declaration(form, cx)
            .filter(|(_, receipt)| receipt.focus.is_rendered(window))
            .map(|(_, receipt)| &receipt.focus);
        controls.extend(duplicate);
        let fields_may_scroll = duplicate.is_some() || form.fields_may_scroll();
        let type_destination = match (key.key.as_str(), key.modifiers) {
            ("t", modifiers) if modifiers == Modifiers::alt() && !event.is_held => {
                kinds.iter().position(|kind| *kind == form.ty)
            }
            ("left" | "right" | "home" | "end", modifiers) if modifiers == Modifiers::default() => {
                focused_type.map(|index| match key.key.as_str() {
                    "left" => index.saturating_sub(1),
                    "right" => (index + 1).min(kinds.len() - 1),
                    "home" => 0,
                    _ => kinds.len() - 1,
                })
            }
            _ => None,
        };
        if let Some(focus) = type_destination
            .map(|index| &form.types[index])
            .filter(|focus| window.is_window_active() && focus.is_rendered(window))
        {
            if fields_may_scroll {
                form.fields_scroll.scroll_to_item(1);
            }
            // This changes only focus. The incumbent Enter/Space route
            // still owns the explicit choice and the staged declaration.
            window.focus(focus, cx);
            cx.notify();
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        let index = controls
            .iter()
            .position(|handle| handle.is_focused(window))
            .unwrap_or(0);
        match (key.key.as_str(), key.modifiers) {
            ("i", modifiers) if modifiers == Modifiers::alt() => {
                self.select_variable_scope(Scope::Input, window, cx)
            }
            ("l", modifiers) if modifiers == Modifiers::alt() => {
                self.select_variable_scope(Scope::Local, window, cx)
            }
            ("o", modifiers) if modifiers == Modifiers::alt() => {
                self.select_variable_scope(Scope::Output, window, cx)
            }
            ("tab", modifiers)
                if modifiers == Modifiers::default() || modifiers == Modifiers::shift() =>
            {
                let step = if modifiers.shift {
                    controls.len() - 1
                } else {
                    1
                };
                let selected_extension = if !output_tables
                    && modifiers.shift
                    && form.list.is_rendered(window)
                    && form.list.is_focused(window)
                {
                    list_reverse_type(form.scope, form.ty)
                        .map(|index| &form.types[index])
                        .filter(|focus| focus.is_rendered(window))
                } else {
                    None
                };
                let target = if let Some(focus) = selected_extension {
                    focus
                } else if focused_type.is_some_and(|i| i >= PRIMARY_TYPE_STOPS) {
                    if modifiers.shift {
                        &form.types[PRIMARY_TYPE_STOPS - 1]
                    } else {
                        &form.list
                    }
                } else {
                    controls[(index + step) % controls.len()]
                };
                if target == &form.list {
                    form.scroll.scroll_to_item(form.selected);
                } else if fields_may_scroll {
                    if target == &name {
                        form.fields_scroll.scroll_to_item(0);
                    } else if form.types[..kinds.len()].contains(target) {
                        form.fields_scroll.scroll_to_item(1);
                    }
                }
                window.focus(target, cx);
            }
            ("escape", modifiers) if modifiers == Modifiers::default() => {
                self.close_variables(window, cx)
            }
            ("enter" | "space", modifiers)
                if form.add_inspect.is_focused(window) && modifiers == Modifiers::default() =>
            {
                if !event.is_held
                    && let Some(request) = inspect.as_ref()
                {
                    self.add_and_inspect_variable(request, window, cx);
                }
            }
            ("enter", modifiers)
                if name.is_focused(window) && modifiers == Modifiers::default() =>
            {
                self.add_variable(window, cx)
            }
            ("enter" | "space", modifiers) if modifiers == Modifiers::default() => {
                match focused_type {
                    Some(i) => {
                        self.variables.as_mut().unwrap().ty = kinds[i];
                        cx.notify();
                    }
                    _ if form.scopes[0].is_focused(window) => {
                        self.select_variable_scope(Scope::Local, window, cx)
                    }
                    _ if form.scopes[1].is_focused(window) => {
                        self.select_variable_scope(Scope::Input, window, cx)
                    }
                    _ if form.scopes[2].is_focused(window) => {
                        self.select_variable_scope(Scope::Output, window, cx)
                    }
                    _ if !output_tables && form.list.is_focused(window) && !event.is_held => {
                        if self.document.editable().is_some_and(|draft| {
                            draft
                                .document()
                                .variables()
                                .iter()
                                .any(|v| v.scope == form.scope)
                        }) {
                            self.inspect_variable_row(form.selected, None, window, cx);
                        }
                    }
                    _ if !event.is_held
                        && (form.schema_trigger.is_focused(window)
                            || (output_tables && form.list.is_focused(window))) =>
                    {
                        let index = form.selected;
                        if let Some(table) = self.variable_schema_target(form, index).cloned() {
                            let painted = form.schema_trigger.clone();
                            self.open_schema_columns(index, &table, &painted, window, cx);
                        }
                    }
                    _ if form.cancel.is_focused(window) => self.close_variables(window, cx),
                    _ if form.add.is_focused(window) => self.add_variable(window, cx),
                    _ => return,
                }
            }
            ("up" | "down" | "pageup" | "pagedown" | "home" | "end", modifiers)
                if form.list.is_focused(window) && modifiers == Modifiers::default() =>
            {
                let Some(draft) = self.document.editable() else {
                    return;
                };
                let count = scoped_variables(draft.document().variables(), form.scope).count();
                let Some(last) = count.checked_sub(1) else {
                    return;
                };
                let next = match key.key.as_str() {
                    "up" => form.selected.saturating_sub(1),
                    "down" => (form.selected + 1).min(last),
                    "pageup" | "pagedown" => {
                        let Some(page) =
                            form.page_declaration(last, key.key.as_str() == "pagedown")
                        else {
                            return;
                        };
                        page
                    }
                    "home" => 0,
                    _ => last,
                };
                form.scroll.scroll_to_item(next);
                self.variables.as_mut().unwrap().selected = next;
                cx.notify();
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    /// The dialog keeps the workbench in sight, as Settings and Search do,
    /// unless it was opened from a view that covers the workbench itself.
    pub(super) fn variables_over_workbench(&self) -> bool {
        // A retained Results grid behind Data would also be exposed to
        // accessibility, including cells masked in the Data grid.
        self.variables
            .as_ref()
            .is_some_and(|form| form.overview.is_none())
            && self.binding_lens.is_none()
            && self.live_presentation.is_none()
            && self.test_panel.is_none()
            && self.debugger.is_none()
    }

    pub(super) fn variables_view(
        &self,
        form: &Variables,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        if let Some(page) = &form.overview {
            let shell = self.measure_shell(window, cx.text_scale_factor());
            return div()
                .bg(rgb(theme.ground))
                .text_color(rgb(theme.ink))
                .font(crate::style::interface_font())
                .text_size(px(metrics::BODY))
                .line_height(px(18.))
                .size_full()
                .flex()
                .flex_col()
                .child(self.shell_bar(&shell, theme, cx))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(self.overview_view(page, theme, cx)),
                )
                .into_any_element();
        }
        if let Some(schema) = &form.schema_columns {
            return self
                .schema_columns_view(schema, theme, cx)
                .into_any_element();
        }
        if let Some(find) = &form.find {
            return self
                .variables_find_view(form, find, theme, cx)
                .into_any_element();
        }
        let locale = self.locale;
        let parked = form.format_record_review.as_ref();
        let viewport = super::window_frame::dialog_size(window);
        let wide = parked.is_none() && viewport.width >= px(940.) && viewport.height >= px(682.);
        let parts = crate::parts::Parts::new(theme, crate::parts::Density::Comfortable);
        let workflow_input = form.scope == Scope::Input;
        let output_tables = form.scope == Scope::Output;
        let show_output_tables = output_tables || self.has_output_tables();
        let authoring = parked.is_none() && !output_tables;
        let title = locale.label(if workflow_input {
            Msg::VariableInputTitle
        } else {
            Msg::VariablesTitle
        });
        let empty = locale.label(match form.scope {
            Scope::Local => Msg::VariablesEmpty,
            Scope::Input => Msg::VariableInputEmpty,
            Scope::Output => Msg::Source("No output tables", "Chưa có bảng đầu ra"),
        });
        let name = locale.label(Msg::VariableName);
        let ty = locale.label(Msg::VariableType);
        let existing = locale.label(Msg::VariablesCurrent);
        let cancel = locale.label(if parked.is_some() {
            Msg::Source("Back to configuration", "Quay lại cấu hình")
        } else {
            Msg::Source("Close", "Đóng")
        });
        let add = locale.label(if workflow_input {
            Msg::VariableInputAdd
        } else {
            Msg::VariableAdd
        });
        let inspect = parked
            .is_none()
            .then(|| self.add_and_inspect_offer(form, cx))
            .flatten();
        let declarations = self
            .document
            .editable()
            .into_iter()
            .flat_map(|draft| scoped_variables(draft.document().variables(), form.scope))
            .filter(|_| parked.is_none_or(|review| review.pin.matches(self)));
        let current = declarations.clone().nth(form.selected);
        let count = declarations.clone().count();
        let is_empty = count == 0;
        let duplicate = self
            .live_duplicate_declaration(form, cx)
            .map(|(_, receipt)| (receipt.focus.clone(), receipt.target.clone()));
        let recover_duplicate = duplicate.is_some();
        let local_validation_error = form.local_validation_error();
        let fields_may_scroll = recover_duplicate || form.fields_may_scroll();
        let keep_declaration_row =
            recover_duplicate || (workflow_input && !is_empty && parked.is_none());
        let validation_alert = |error: &'static str| {
            div()
                .id("variable-error")
                .role(Role::Alert)
                .aria_label(error)
                .flex_none()
                .text_size(px(metrics::CAPTION))
                .line_height(px(16.))
                .text_color(rgb(theme.danger))
                .child(error)
        };
        let input_hint = locale.label(Msg::VariableInputHint);
        let rows = declarations.enumerate().map(|(i, variable)| {
            let id = variable.id.clone();
            let title = format!("{} · {}", variable.name, type_label(variable.ty));
            let selected = form.selected == i;
            let schema_table = (parked.is_none() && variable.ty == Scalar::DataTable)
                .then(|| self.variable_schema_target(form, i).cloned())
                .flatten();
            div()
                .id(format!("local-variable-{}", id.as_str()))
                .debug_selector(move || format!("variable-lens-{i}"))
                .role(Role::ListBoxOption)
                .aria_label(if parked.is_some() || output_tables {
                    format!("{title} · {}", id.as_str())
                } else {
                    format!(
                        "{title} · {} · {}",
                        id.as_str(),
                        locale.label(super::binding_lens::WHERE_USED)
                    )
                })
                .aria_position_in_set(i)
                .aria_selected(selected)
                .when(selected, |row| {
                    row.aria_active_descendant().when_else(
                        wide,
                        |r| r.bg(rgb(theme.workspace)).shadow_sm(),
                        |r| r.bg(rgb(theme.selection)),
                    )
                })
                .when(!selected, |row| {
                    row.hover(move |style| style.bg(rgb(theme.hover)))
                })
                .when(parked.is_none(), |row| row.cursor_pointer())
                .flex()
                .items_center()
                .flex_none()
                .gap_2()
                .px_2()
                .h(px(DECLARATION_ROW_HEIGHT))
                .when_else(
                    wide,
                    |row| {
                        let tile = data::tile(variable.ty);
                        row.rounded(px(metrics::CONTROL_RADIUS))
                            .gap(px(11.))
                            .child(parts.tile(tile.icon, tile.family))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(variable.name.clone()),
                                    )
                                    .child(parts.caption(format!(
                                        "{}  ·  {}",
                                        type_label(variable.ty),
                                        id.as_str()
                                    ))),
                            )
                            .when(!output_tables && schema_table.is_none(), |row| {
                                row.child(crate::style::Icon::Collapsed.glyph(theme.muted))
                            })
                    },
                    |row| {
                        row.border_b_1()
                            .border_color(rgb(theme.border))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .child(declaration_heading(&variable.name, variable.ty, theme))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_color(rgb(theme.muted))
                                            .text_size(px(metrics::CAPTION))
                                            .child(id.as_str().to_owned()),
                                    ),
                            )
                            .when(authoring, |row| {
                                row.child(
                                    div()
                                        .flex_none()
                                        .text_color(rgb(theme.ink))
                                        .child(locale.label(super::binding_lens::WHERE_USED)),
                                )
                            })
                    },
                )
                .when_some(schema_table, |row, table| {
                    let define = locale.label(DEFINE_COLUMNS);
                    let review = locale.label(Msg::Source("Review columns", "Xem cột"));
                    let live_count = selected
                        .then(|| self.live_input_schema_column_count(&table))
                        .flatten();
                    let caption = live_count
                        .map_or_else(|| define.to_owned(), |count| format!("{review} · {count}"));
                    let control = format!("define-columns-{}", table.as_str());
                    let painted = form.schema_trigger.clone();
                    row.child(
                        button(theme, control.clone())
                            .debug_selector(move || control.clone())
                            .when(output_tables, |button| {
                                button.border_color(rgb(theme.control_outline))
                            })
                            .when(selected, |button| button.track_focus(&form.schema_trigger))
                            .aria_label(format!("{caption} · {}", variable.name))
                            .when(live_count.is_some(), |button| {
                                button.aria_description(locale.label(SAVED_WITH_STEPS))
                            })
                            .text_size(px(metrics::CAPTION))
                            .px_2()
                            .child(
                                div()
                                    .when(live_count.is_some(), |status| {
                                        status.debug_selector(|| {
                                            "variables-schema-defined-count".into()
                                        })
                                    })
                                    .child(caption),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.open_schema_columns(i, &table, &painted, window, cx);
                            })),
                    )
                })
                .when(parked.is_none(), |row| {
                    row.on_click(cx.listener(move |this, _, window, cx| {
                        if output_tables {
                            this.select_output_table(i, &id, window, cx);
                        } else {
                            this.inspect_variable_row(i, Some(&id), window, cx);
                        }
                    }))
                })
        });
        let scopes = SCOPES
            .into_iter()
            .enumerate()
            .filter(|(_, scope)| *scope != Scope::Output || show_output_tables)
            .map(|(i, scope)| {
                let (id, label, shortcut) = match scope {
                    Scope::Local => ("variable-local", Msg::VariableScopeLocal, "Alt+L"),
                    Scope::Input => ("variable-input", Msg::VariableScopeInput, "Alt+I"),
                    Scope::Output => ("variable-output", OUTPUT_TABLES, "Alt+O"),
                };
                let label = locale.label(label);
                let caption = label.split(" · ").next().unwrap_or(label);
                button(theme, id)
                    .aria_keyshortcuts(shortcut)
                    .tooltip(super::commands::tip(theme, label))
                    .debug_selector(move || id.into())
                    .track_focus(&form.scopes[i])
                    .aria_label(label)
                    .aria_toggled(toggled(form.scope == scope))
                    .when(form.scope == scope, |item| {
                        item.when_else(
                            wide,
                            |d| d.bg(rgb(theme.workspace)).shadow_sm(),
                            |d| d.bg(rgb(theme.selection)).border_color(rgb(theme.accent)),
                        )
                    })
                    // The standard button is flex-none. Let both labels share the
                    // available width even in a compact Vietnamese dialog.
                    .flex_auto()
                    .min_w_0()
                    .justify_center()
                    .text_size(px(metrics::CAPTION))
                    .px_1()
                    .child(div().min_w_0().truncate().child(caption))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_variable_scope(scope, window, cx)
                    }))
            });
        let types = form.kinds().iter().copied().enumerate().map(|(i, kind)| {
            button(theme, ("variable-type", i))
                .debug_selector(move || format!("variable-type-{i}"))
                .track_focus(&form.types[i])
                .when(i >= PRIMARY_TYPE_STOPS, |item| item.tab_stop(false))
                .aria_label(type_label(kind))
                .when(!workflow_input && kind == Scalar::Record, |item| {
                    item.aria_description(locale.label(Msg::Source(
                        "Press Right arrow for List.",
                        "Nhấn phím Phải để đến kiểu List.",
                    )))
                })
                .when(workflow_input && kind == Scalar::Record, |item| {
                    item.aria_description(locale.label(Msg::Source(
                        "Press Right arrow for Boolean.",
                        "Nhấn phím Phải để đến kiểu Boolean.",
                    )))
                })
                .when(workflow_input && kind == Scalar::Boolean, |item| {
                    item.aria_description(locale.label(Msg::Source(
                        "Press Right arrow for signed Integer.",
                        "Nhấn phím Phải để đến kiểu số nguyên có dấu.",
                    )))
                })
                .when(workflow_input && kind == Scalar::Integer, |item| {
                    item.aria_description(locale.label(Msg::Source(
                        "A whole number given when the workflow runs. Text is not converted.",
                        "Số nguyên được nhập khi chạy quy trình. Không tự đổi từ văn bản.",
                    )))
                })
                .when(kind == Scalar::List, |item| {
                    item.aria_description(locale.label(Msg::Source(
                        "Press Right arrow for JSON.",
                        "Nhấn phím Phải để đến kiểu JSON.",
                    )))
                })
                .aria_toggled(toggled(form.ty == kind))
                .when(form.ty == kind, |item| {
                    item.bg(rgb(theme.selection))
                        .border_color(rgb(theme.accent))
                })
                .px_2()
                .child(type_label(kind))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(form) = &mut this.variables
                        && !form.name.read(cx).is_composing()
                        && form.kinds().get(i) == Some(&kind)
                    {
                        form.ty = kind;
                        window.focus(&form.types[i], cx);
                        cx.notify();
                    }
                }))
        });
        let type_choices = div().flex().flex_wrap().gap_1().children(types);
        let type_section = div()
            .id("variable-types")
            .role(Role::Group)
            .aria_label(ty)
            .aria_keyshortcuts("Alt+T ArrowLeft ArrowRight Home End")
            .aria_description(locale.label(Msg::Source(
                "Alt+T focuses the selected type. Left and Right browse; Home and End go to the first or last type. Press Enter or Space to choose.",
                "Alt+T chuyển tiêu điểm đến kiểu đã chọn. Trái và Phải để duyệt; Home và End đến kiểu đầu hoặc cuối. Nhấn Enter hoặc Dấu cách để chọn.",
            )))
            .flex_none()
            .child(
                div().flex().justify_between().gap_1().child(ty).child(
                    div()
                        .debug_selector(|| "variable-type-navigation".into())
                        .min_w_0()
                        .truncate()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(locale.label(Msg::Source(
                            "Alt+T · ← / → Browse",
                            "Alt+T · ← / → Duyệt kiểu",
                        ))),
                ),
            )
            .child(type_choices);

        let list = div()
            .id("local-variable-list")
            .debug_selector(|| "local-variable-list".into())
            .role(Role::ListBox)
            .aria_size_of_set(count)
            .aria_label(existing)
            .flex()
            .flex_col()
            .track_focus(&form.list)
            .focus_visible(move |style| theme.focus_ring(style))
            .min_h_0()
            // A scope restore must reveal the selected painted row.
            // scroll_to_item aligns a row taller than its aperture to
            // the top, which cannot reveal its center in a tiny list.
            .when(keep_declaration_row, |list| {
                list.min_h(px(DECLARATION_ROW_HEIGHT + DECLARATION_LIST_BORDER))
            })
            .when_else(
                wide,
                |list| list.flex_1().gap_1().p_1(),
                |list| list.max_h(px(120.)),
            )
            .overflow_y_scroll()
            .track_scroll(&form.scroll)
            .when(!wide, |list| {
                list.bg(rgb(theme.canvas))
                    .border_1()
                    .border_color(rgb(theme.border))
            })
            .rounded(px(metrics::CONTROL_RADIUS))
            .children(rows)
            .when(is_empty, |list| {
                list.child(div().p_2().text_color(rgb(theme.muted)).child(empty))
            });
        let footer = crate::ui::dialog::footer()
            .child(
                crate::ui::dialog::secondary(theme, button(theme, "cancel-variable"))
                    .debug_selector(|| "cancel-variable".into())
                    .track_focus(&form.cancel)
                    .aria_label(cancel)
                    .px_3()
                    .child(cancel)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_variables(window, cx);
                    })),
            )
            .when_some(inspect, |footer, request| {
                let label = locale.label(Msg::Source("Add and view uses", "Thêm và xem nơi dùng"));
                let caption = locale.label(Msg::Source("Add + view", "Thêm + xem"));
                footer.child(
                    button(theme, &form.add_inspect)
                        .debug_selector(|| "add-and-inspect-variable".into())
                        .track_focus(&form.add_inspect)
                        .aria_label(label)
                        .tooltip(super::commands::tip(theme, label))
                        .min_w_0()
                        .px_2()
                        .child(div().min_w_0().truncate().child(caption))
                        .on_click(cx.listener(move |this, _, w, c| {
                            this.add_and_inspect_variable(&request, w, c);
                        })),
                )
            })
            .when(authoring, |footer| {
                footer.child(
                    crate::ui::dialog::primary(theme, button_base(theme, "add-variable"))
                        .debug_selector(|| "add-variable".into())
                        .track_focus(&form.add)
                        .aria_label(add)
                        .child(add)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_variable(window, cx);
                        })),
                )
            })
            .when_some(duplicate, |footer, (focus, target)| {
                let label = locale.label(Msg::Source("Select existing", "Chọn mục dữ liệu có sẵn"));
                footer.child(
                    button(theme, &focus)
                        .debug_selector(|| "variable-select-existing".into())
                        .track_focus(&focus)
                        .aria_label(label)
                        .px_2()
                        .child(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select_existing_declaration(&focus, &target, window, cx);
                        })),
                )
            });
        let fields = div()
            .id("variable-form-fields")
            .flex()
            .flex_col()
            .gap(px(if wide {
                metrics::SPACE_14
            } else {
                metrics::SPACE_4
            }))
            // Keep the footer visible when the type choices and a
            // validation alert don't fit. Also leave room for declaration recovery.
            .when(fields_may_scroll, |fields| {
                fields
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&form.fields_scroll)
            })
            .when(!fields_may_scroll, |fields| fields.flex_none())
            .when_else(
                wide,
                |d| {
                    d.child(parts.field_group("variable-name-group", name, form.name.clone(), None))
                },
                |d| d.child(div().flex_none().child(name).child(form.name.clone())),
            )
            .child(type_section)
            .when_some(
                form.error.filter(|_| !local_validation_error),
                |dialog, error| dialog.child(validation_alert(error)),
            )
            .when(!wide || workflow_input, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(px(metrics::CAPTION))
                        .line_height(px(16.))
                        .child(if workflow_input { input_hint } else { existing }),
                )
            });
        if wide {
            let data = locale.label(Msg::Source("Data", "Dữ liệu"));
            let find = locale.label(Msg::Source("Find data", "Tìm dữ liệu"));
            let aside = div()
                .size_full()
                .flex()
                .flex_col()
                .gap_3()
                .child(parts.heading(data).px_1())
                .when(self.variables_find_ready(form, cx), |d| {
                    let trigger = form.find_trigger.clone();
                    d.child(
                        parts
                            .button(
                                "variables-find-trigger",
                                crate::parts::Button::Secondary,
                                find,
                                Some(crate::style::Icon::Lookup),
                            )
                            .debug_selector(|| "variables-find-trigger".into())
                            .bg(rgb(theme.workspace))
                            .justify_start()
                            .track_focus(&form.find_trigger)
                            .tab_stop(false)
                            .aria_keyshortcuts("Ctrl+F")
                            .child(div().flex_1())
                            .child(parts.caption("Ctrl F"))
                            .on_click(cx.listener(move |s, _, w, c| {
                                s.open_variables_find(Some(&trigger), w, c)
                            })),
                    )
                })
                .child(parts.segments("scopes", title).children(scopes))
                .child(list);
            let detail = div()
                .size_full()
                .flex()
                .flex_col()
                .gap(px(metrics::SPACE_14))
                .when_some(current, |d, variable| {
                    d.child(self.declaration_summary(form, variable, parts))
                })
                .child(div().flex_1().min_h_0())
                .when(authoring, |d| {
                    d.child(parts.divider())
                        .child(parts.section("new-declaration", add))
                        .when_some(form.error.filter(|_| local_validation_error), |d, error| {
                            d.child(validation_alert(error))
                        })
                        .child(fields)
                })
                .when_some(form.error.filter(|_| output_tables), |d, error| {
                    d.child(validation_alert(error))
                })
                .child(footer);
            let dialog = parts
                .split_dialog("local-variables", data, aside, detail)
                .debug_selector(|| "local-variables".into())
                .w(px(1080.).min(viewport.width - px(48.)))
                .h(px(700.).min(viewport.height - px(32.)))
                .on_key_down(cx.listener(Self::variable_keys));
            return variables_backdrop(dialog, self.variables_over_workbench(), theme)
                .into_any_element();
        }
        let dialog =
            div()
                .id("local-variables")
                .debug_selector(|| "local-variables".into())
                .role(Role::Dialog)
                .aria_label(title)
                .when(recover_duplicate && workflow_input, |dialog| {
                    dialog.aria_description(input_hint)
                })
                .flex()
                .flex_col()
                .gap_1()
                .w(px(440.))
                .max_w_full()
                .max_h_full()
                .p_2()
                .bg(rgb(theme.workspace))
                .border_1()
                .border_color(rgb(theme.control_outline))
                .rounded(px(metrics::DIALOG_RADIUS))
                .shadow_lg()
                .on_key_down(cx.listener(Self::variable_keys))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .flex_none()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(metrics::HEADING))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .when(
                            parked.is_none() && self.variables_find_ready(form, cx),
                            |heading| {
                                let label = locale.label(Msg::Source("Find", "Tìm"));
                                let trigger = form.find_trigger.clone();
                                heading.child(
                                    button(theme, "variables-find-trigger")
                                        .debug_selector(|| "variables-find-trigger".into())
                                        // Ctrl+F is the keyboard entry. Keep the established
                                        // authoring Tab cycle and explicit Add routes intact.
                                        .track_focus(&form.find_trigger)
                                        .tab_stop(false)
                                        .aria_keyshortcuts("Ctrl+F")
                                        .h(px(24.))
                                        .aria_label(label)
                                        .px_2()
                                        .child(label)
                                        .on_click(cx.listener(move |studio, _, window, cx| {
                                            studio.open_variables_find(Some(&trigger), window, cx);
                                        })),
                                )
                            },
                        ),
                )
                .when(parked.is_none(), |dialog| {
                    dialog.child(div().flex().flex_none().gap_1().children(scopes))
                })
                .when(parked.is_some(), |dialog| {
                    dialog
                        .debug_selector(|| "format-record-variables-review".into())
                        .child(div().text_size(px(metrics::CAPTION)).child(locale.label(
                            Msg::Source(
                                "Review this data item. No value is read or changed.",
                                "Xem mục dữ liệu này. Không đọc hoặc thay đổi giá trị.",
                            ),
                        )))
                })
                // Keep Local validation and actions together; only the fields
                // absorb compact height pressure.
                .when_some(
                    form.error
                        .filter(|_| local_validation_error || output_tables),
                    |dialog, error| dialog.child(validation_alert(error)),
                )
                .when(authoring, |dialog| dialog.child(fields))
                .child(list)
                .child(footer);
        variables_backdrop(dialog, self.variables_over_workbench(), theme).into_any_element()
    }
}

fn variables_backdrop(dialog: impl IntoElement, over: bool, theme: Theme) -> impl IntoElement {
    div()
        .size_full()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .p_1()
        .when(!over, |backdrop| backdrop.bg(rgb(theme.canvas)))
        .text_color(rgb(theme.ink))
        .font(crate::style::interface_font())
        .text_size(px(metrics::BODY))
        .line_height(px(18.))
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .child(dialog)
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "variables/output_columns_test.rs"]
mod output_columns_test;

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use gpui::{TestAppContext, size};
    use lensweft_editor::{Action, Input, Node};

    use super::*;
    use crate::catalog::Locale;

    #[cfg(debug_assertions)]
    fn press_duplicate_recovery(cx: &mut gpui::VisualTestContext) {
        // simulate_keystrokes only dispatches KeyDown. GPUI's mounted button
        // activates on the matching KeyUp without changing focus in between.
        let keystroke = gpui::Keystroke::parse("enter").unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn duplicate_input_refusal_reveals_only_the_exact_input_without_editing(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        let settle = |test: &mut gpui::VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1000.), px(700.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let mut wire: serde_json::Value =
                serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
            let rows = wire["variables"].as_array_mut().unwrap();
            rows.extend((0..5).map(|i| {
                serde_json::json!({
                    "id": format!("input_filler_{i}"), "name": format!("Input filler {i}"),
                    "scope": "input", "type": "Text"
                })
            }));
            rows.extend([
                serde_json::json!({"id":"input_archive","name":"Input archive","scope":"input","type":"FilePath"}),
                serde_json::json!({"id":"foreign_local","name":"Foreign local","scope":"local","type":"Text"}),
            ]);
            let OpenedWorkflow::Editable(doc) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("SETUP: editable exact typed fixture");
            };
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    super::super::Document::Editable(Box::new(super::super::Draft::new(doc))),
                    "fixture",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let state = |s: &Studio, _: &gpui::App| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.is_dirty(),
                    draft.selected.clone(),
                )
            };
            let before = studio.read_with(test, state);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter alt-i");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().expect("SETUP: Variables open");
                assert!(form.name.focus_handle(app).is_focused(w));
                assert_eq!(form.scope, Scope::Input);
            });

            let propose = |test: &mut gpui::VisualTestContext, name| {
                test.simulate_keystrokes("ctrl-a");
                test.simulate_input(name);
                test.simulate_keystrokes("enter");
                settle(test);
            };
            for invalid in ["Result", "Foreign local"] {
                propose(test, invalid);
                assert!(test.debug_bounds("variable-select-existing").is_none());
                studio.read_with(test, |s, app| {
                    let form = s.variables.as_ref().unwrap();
                    assert!(form.error.is_some() && s.binding_lens.is_none());
                    assert_eq!(state(s, app), before);
                });
            }

            let name = "  INPUT ARCHIVE  ";
            propose(test, name);
            let selection = test
                .debug_bounds("variable-select-existing")
                .expect("same-scope Input refusal offers the existing declaration");
            assert!(test.debug_bounds("add-and-inspect-variable").is_none());
            let dialog = test.debug_bounds("local-variables").unwrap();
            assert!(
                dialog.contains(&selection.origin) && dialog.contains(&selection.bottom_right())
            );
            if locale == Locale::En {
                test.simulate_keystrokes("shift-tab");
                test.update(|w, app| {
                    let form = studio.read(app).variables.as_ref().unwrap();
                    assert!(
                        form.duplicate_declaration
                            .as_ref()
                            .expect("the live Input recovery owns a focus handle")
                            .focus
                            .is_focused(w)
                    );
                });
                press_duplicate_recovery(test);
            } else {
                test.simulate_click(selection.center(), Modifiers::default());
            }
            settle(test);
            let aperture = test.debug_bounds("local-variable-list").unwrap();
            let row = test.debug_bounds("variable-lens-6").unwrap();
            let geometry = test.update(|w, app| {
                let form = studio.read(app).variables.as_ref().unwrap();
                (
                    w.viewport_size(),
                    form.selected,
                    form.list.is_focused(w),
                    form.scroll.offset(),
                    form.scroll.max_offset(),
                )
            });
            eprintln!(
                "Input recovery viewport/selected/focus/offset/max = {geometry:?}; aperture = {aperture:?}; row = {row:?}"
            );
            assert!(aperture.contains(&row.center()));
            assert!(aperture.size.height >= px(DECLARATION_ROW_HEIGHT));
            let dialog = test.debug_bounds("local-variables").unwrap();
            let window = gpui::Bounds::new(gpui::point(px(0.), px(0.)), viewport);
            for label in [
                "variable-select-existing",
                "cancel-variable",
                "add-variable",
            ] {
                let button = test.debug_bounds(label).unwrap();
                assert!(dialog.contains(&button.origin) && dialog.contains(&button.bottom_right()));
                assert!(window.contains(&button.origin) && window.contains(&button.bottom_right()));
            }
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert!(form.list.is_focused(w) && s.binding_lens.is_none());
                assert_eq!((form.scope, form.ty), (Scope::Input, Scalar::Text));
                assert_eq!(form.name.read(app).value(), name);
                let draft = s.document.editable().unwrap();
                let exact = draft
                    .document()
                    .variables()
                    .iter()
                    .filter(|v| v.scope == Scope::Input)
                    .nth(form.selected)
                    .unwrap();
                assert_eq!(
                    (exact.id.as_str(), exact.ty),
                    ("input_archive", Scalar::FilePath)
                );
                assert_eq!(state(s, app), before);
            });
            // Editing the name revokes the exact painted offer, even
            // when the person later types the same name without submitting.
            test.simulate_keystrokes("alt-i ctrl-a");
            test.simulate_input("temporary typed text");
            settle(test);
            assert!(test.debug_bounds("variable-select-existing").is_none());
            test.simulate_keystrokes("ctrl-a");
            test.simulate_input(name);
            settle(test);
            assert!(test.debug_bounds("variable-select-existing").is_none());
            assert_eq!(studio.read_with(test, state), before);
            test.simulate_keystrokes("escape");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                assert!(s.variables.is_none() && s.search_trigger.is_focused(w));
                assert_eq!(state(s, app), before);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn add_and_inspect_commits_once_and_returns_to_the_exact_typed_declaration(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        for (locale, viewport, scope, kind, type_selector) in [
            (
                Locale::En,
                size(px(1100.), px(780.)),
                Scope::Local,
                Scalar::Record,
                "variable-type-3",
            ),
            (
                Locale::Vi,
                size(px(352.), px(320.)),
                Scope::Input,
                Scalar::DataTable,
                "variable-type-2",
            ),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                w.focus(&s.search_trigger, app);
            });
            let before = studio.read_with(test, |s, _| {
                let draft = s.document.editable().unwrap();
                (
                    draft.document().body().to_vec(),
                    draft.document().variables().to_vec(),
                    draft.editor().undo_depth(),
                    draft.is_dirty(),
                    draft.workflow_bytes(),
                )
            });
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            if scope == Scope::Input {
                test.simulate_keystrokes("alt-i");
            }
            settle(test);
            assert!(test.debug_bounds("add-and-inspect-variable").is_none());
            let type_button = test.debug_bounds(type_selector).unwrap();
            test.simulate_click(type_button.center(), Modifiers::default());
            settle(test);
            // Bring the name back to focus from the selected type, without
            // relying on a particular data type's tab position.
            studio.update_in(test, |s, w, app| {
                let form = s.variables.as_ref().unwrap();
                assert_eq!(form.ty, kind);
                w.focus(&form.name.focus_handle(app), app);
            });
            test.simulate_input("result");
            settle(test);
            let duplicate = test
                .debug_bounds("add-and-inspect-variable")
                .expect("optional authoring action");
            test.simulate_click(duplicate.center(), Modifiers::default());
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert!(s.binding_lens.is_none() && form.error.is_some());
                assert!(form.name.focus_handle(app).is_focused(w));
                assert_eq!(s.document.editable().unwrap().workflow_bytes(), before.4);
            });
            test.simulate_keystrokes("ctrl-a");
            test.simulate_input("Typed report");
            settle(test);
            let marker = test.debug_bounds("add-and-inspect-variable").unwrap();
            if scope == Scope::Input {
                let dialog = test.debug_bounds("local-variables").unwrap();
                assert!(
                    marker.left() >= dialog.left()
                        && marker.right() <= dialog.right()
                        && marker.top() >= dialog.top()
                        && marker.bottom() <= dialog.bottom()
                );
                test.simulate_click(marker.center(), Modifiers::default());
            } else {
                // Reverse Tab goes through scope choices and ordinary Add.
                // The fourth stop is the actual Add + view button.
                test.simulate_keystrokes("shift-tab shift-tab shift-tab shift-tab");
                test.update(|w, app| {
                    let form = studio.read(app).variables.as_ref().unwrap();
                    assert!(form.add_inspect.is_focused(w) && form.add_inspect.is_rendered(w));
                });
                test.simulate_keystrokes("enter");
            }
            settle(test);
            let created = test.update(|w, app| {
                let s = studio.read(app);
                let draft = s.document.editable().unwrap();
                let form = s.variables.as_ref().unwrap();
                let found = draft
                    .document()
                    .variables()
                    .iter()
                    .find(|declaration| !before.1.iter().any(|old| old.id == declaration.id))
                    .unwrap();
                assert_eq!(
                    (found.name.as_str(), found.scope, found.ty),
                    ("Typed report", scope, kind)
                );
                assert_eq!(draft.document().variables().len(), before.1.len() + 1);
                assert_eq!(draft.document().body(), before.0);
                assert_eq!(draft.editor().undo_depth(), before.2 + 1);
                assert!(s.binding_lens.is_some() && form.name.read(app).value().is_empty());
                assert_eq!(form.revision, draft.document().revision());
                assert_eq!(
                    draft
                        .document()
                        .variables()
                        .iter()
                        .filter(|declaration| declaration.scope == scope)
                        .position(|declaration| declaration.id == found.id),
                    Some(form.selected)
                );
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Dialog"
                        && node["aria"]["label"]
                            .as_str()
                            .is_some_and(|name| name.contains("Typed report"))
                }));
                found.id.clone()
            });
            assert!(test.debug_bounds("binding-lens-empty").is_some());
            test.simulate_keystrokes("escape");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                let d = s.document.editable().unwrap();
                assert!(s.binding_lens.is_none() && form.list.is_focused(w));
                let selected = d
                    .document()
                    .variables()
                    .iter()
                    .filter(|declaration| declaration.scope == scope)
                    .nth(form.selected)
                    .unwrap();
                assert_eq!(selected.id, created);
                assert_eq!(d.editor().undo_depth(), before.2 + 1);
            });
            test.simulate_keystrokes("escape");
            settle(test);
            test.update(|w, app| assert!(studio.read(app).search_trigger.is_focused(w)));
            test.simulate_keystrokes("ctrl-z");
            settle(test);
            studio.read_with(test, |s, _| {
                let d = s.document.editable().unwrap();
                assert!(s.binding_lens.is_none() && s.variables.is_none());
                assert_eq!(d.document().body(), before.0);
                assert_eq!(d.document().variables(), before.1);
                assert_eq!(d.editor().undo_depth(), before.2);
                assert_eq!(d.is_dirty(), before.3);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn variables_page_uses_real_list_aperture_before_opening_exact_declaration(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_accessibility_activation();
        let mut wire: Value = serde_json::from_slice(
            &studio.read_with(test, |s, _| s.document.editable().unwrap().workflow_bytes()),
        )
        .unwrap();
        wire["variables"] = json!(
            (0..14)
                .map(|i| json!({
                    "id":format!("page_decl_{i}"), "name":format!("Declaration {i}"),
                    "scope":"local", "type":"Text"
                }))
                .collect::<Vec<_>>()
        );
        let bytes = serde_json::to_vec(&wire).unwrap();
        let state = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (d.workflow_bytes(), d.editor().history_state(), d.is_dirty())
        };
        let settle = |test: &mut gpui::VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, c| {
                    w.simulate_next_frame(c);
                    w.refresh();
                    w.draw(c).clear(c);
                });
            }
        };
        for (locale, width, height, expected) in [
            (Locale::En, 1320., 820., 10),
            (Locale::En, 800., 600., 2),
            (Locale::Vi, 352., 320., 1),
        ] {
            let OpenedWorkflow::Editable(workflow) = decode(&bytes).unwrap() else {
                panic!("SETUP: typed declarations");
            };
            test.simulate_resize(size(px(width), px(height)));
            studio.update_in(test, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(
                    super::super::Document::Editable(Box::new(super::super::Draft::new(workflow))),
                    "fixture",
                    w,
                    c,
                );
                s.open_variables(w, c);
            });
            settle(test);
            let before = studio.read_with(test, |s, _| state(s));
            for _ in 0..12 {
                if test.update(|w, c| {
                    studio
                        .read(c)
                        .variables
                        .as_ref()
                        .unwrap()
                        .list
                        .is_focused(w)
                }) {
                    break;
                }
                test.simulate_keystrokes("tab");
            }
            test.update(|w, c| {
                let s = studio.read(c);
                let form = s.variables.as_ref().unwrap();
                let aperture = form.scroll.bounds().size.height;
                let first = form.scroll.bounds_for_item(0).unwrap();
                let second = form.scroll.bounds_for_item(1).unwrap();
                let stride = second.top() - first.top();
                assert!(form.list.is_focused(w));
                assert!(aperture > px(0.) && stride > px(0.));
                println!("VARIABLES_APERTURE {width}x{height} {aperture:?} stride={stride:?}");
                assert_eq!(
                    ((f32::from(aperture) / f32::from(stride)) as usize).max(1),
                    expected
                );
            });
            test.simulate_keystrokes("pagedown");
            settle(test);
            studio.read_with(test, |s, _| {
                assert_eq!(s.variables.as_ref().unwrap().selected, expected);
                assert!(s.binding_lens.is_none());
                assert_eq!(state(s), before);
            });
            test.simulate_keystrokes("enter");
            settle(test);
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(s.binding_lens.is_some());
                let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let needle = format!("Declaration {expected}");
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Dialog"
                        && node["aria"]["label"]
                            .as_str()
                            .is_some_and(|l| l.contains(&needle))
                }));
                assert_eq!(state(s), before);
            });
            test.simulate_keystrokes("escape");
            settle(test);
            test.update(|w, c| {
                let s = studio.read(c);
                let form = s.variables.as_ref().unwrap();
                assert!(form.list.is_focused(w) && s.binding_lens.is_none());
                assert_eq!(form.selected, expected);
            });
            test.simulate_keystrokes("pageup");
            settle(test);
            test.update(|w, c| {
                let s = studio.read(c);
                let form = s.variables.as_ref().unwrap();
                assert!(form.list.is_focused(w) && s.binding_lens.is_none());
                assert_eq!(form.selected, 0);
                assert_eq!(state(s), before);
            });
            test.simulate_keystrokes("escape");
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn variables_scope_comparison_returns_to_each_exact_declaration(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1000.), px(700.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let mut wire: serde_json::Value =
                serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
            let vars = wire["variables"].as_array_mut().unwrap();
            for scope in ["local", "input"] {
                vars.extend((0..8).map(|i| {
                    serde_json::json!({
                        "id": format!("return_{scope}_{i}"), "name": format!("{scope} {i}"),
                        "scope": scope, "type": "Text"
                    })
                }));
            }
            let OpenedWorkflow::Editable(doc) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("SETUP: editable synthetic declaration lists");
            };
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    super::super::Document::Editable(Box::new(super::super::Draft::new(doc))),
                    "fixture",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
            });
            let state = |s: &Studio, _: &gpui::App| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.is_dirty(),
                    draft.selected.clone(),
                    draft.editor().undo_depth(),
                )
            };
            let before = studio.read_with(test, state);
            let selected = |test: &mut gpui::VisualTestContext, scope: Scope| {
                studio.read_with(test, |s, app| {
                    let form = s.variables.as_ref().expect("SETUP: Variables open");
                    assert_eq!(form.scope, scope);
                    assert_eq!(state(s, app), before);
                    s.document
                        .editable()
                        .unwrap()
                        .document()
                        .variables()
                        .iter()
                        .filter(|row| row.scope == scope)
                        .nth(form.selected)
                        .unwrap()
                        .id
                        .clone()
                })
            };
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter tab tab tab tab tab end");
            settle(test);
            assert_eq!(selected(test, Scope::Local).as_str(), "return_local_7");

            test.simulate_keystrokes("alt-i");
            settle(test);
            assert_eq!(selected(test, Scope::Input).as_str(), "src");
            test.simulate_keystrokes("tab tab tab tab tab end up");
            settle(test);
            assert_eq!(selected(test, Scope::Input).as_str(), "return_input_6");

            if locale == Locale::En {
                test.simulate_keystrokes("alt-l");
            } else {
                let local = test.debug_bounds("variable-local").unwrap();
                test.simulate_click(local.center(), Modifiers::default());
            }
            settle(test);
            assert_eq!(
                selected(test, Scope::Local).as_str(),
                "return_local_7",
                "scope comparison must not throw away the chosen Local"
            );
            let list = test.debug_bounds("local-variable-list").unwrap();
            let row = test.debug_bounds("variable-lens-8").unwrap();
            assert!(list.contains(&row.center()));
            test.update(|w, app| {
                let form = studio.read(app).variables.as_ref().unwrap();
                assert!(form.name.focus_handle(app).is_focused(w));
            });
            test.simulate_keystrokes("tab tab tab tab tab enter");
            settle(test);
            assert!(test.debug_bounds("binding-lens-empty").is_some());
            test.simulate_keystrokes("escape");
            settle(test);
            assert_eq!(selected(test, Scope::Local).as_str(), "return_local_7");
            test.update(|w, app| {
                let form = studio.read(app).variables.as_ref().unwrap();
                assert!(form.list.is_focused(w));
            });

            test.simulate_keystrokes("alt-i");
            settle(test);
            assert_eq!(selected(test, Scope::Input).as_str(), "return_input_6");
            let list = test.debug_bounds("local-variable-list").unwrap();
            let row = test.debug_bounds("variable-lens-7").unwrap();
            let language = if locale == Locale::En { "EN" } else { "VI" };
            assert!(
                list.size.height >= px(DECLARATION_ROW_HEIGHT),
                "Workflow Input declaration list must retain a full row after scope restore: {language}, viewport {viewport:?}, list {list:?}"
            );
            assert!(
                list.contains(&row.center()),
                "the exact restored Input must be visible: {language}, viewport {viewport:?}, list {list:?}, row {row:?}"
            );

            // C21's live refusal describes a different exact Input. A
            // scope bookmark must not retain or replay its painted action.
            let duplicate = "  INPUT 7  ";
            test.simulate_input(duplicate);
            test.simulate_keystrokes("enter");
            settle(test);
            assert!(test.debug_bounds("variable-select-existing").is_some());
            assert_eq!(selected(test, Scope::Input).as_str(), "return_input_6");
            test.simulate_keystrokes("alt-l");
            settle(test);
            assert!(test.debug_bounds("variable-select-existing").is_none());
            assert_eq!(selected(test, Scope::Local).as_str(), "return_local_7");
            test.simulate_keystrokes("alt-i");
            settle(test);
            assert!(test.debug_bounds("variable-select-existing").is_none());
            assert_eq!(selected(test, Scope::Input).as_str(), "return_input_6");
            test.update(|w, app| {
                let form = studio.read(app).variables.as_ref().unwrap();
                assert!(form.name.focus_handle(app).is_focused(w));
                assert_eq!(form.name.read(app).value(), duplicate);
                assert_eq!(form.ty, Scalar::Text);
            });
            test.simulate_keystrokes("escape");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                assert!(s.variables.is_none() && s.search_trigger.is_focused(w));
                assert_eq!(state(s, app), before);
            });

            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            settle(test);
            assert_eq!(selected(test, Scope::Local).as_str(), "local");
            test.simulate_keystrokes("alt-i");
            settle(test);
            assert_eq!(selected(test, Scope::Input).as_str(), "src");
            assert!(test.debug_bounds("variable-select-existing").is_none());
            test.simulate_keystrokes("escape");
            settle(test);
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn variable_scope_comparison_keeps_each_staged_type_until_explicit_add_and_undo(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let settle = |cx: &mut gpui::VisualTestContext| {
            for _ in 0..3 {
                cx.run_until_parked();
                cx.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("required mounted control {selector}"));
            let dialog = cx.debug_bounds("local-variables").unwrap();
            assert!(dialog.contains(&bounds.center()));
            cx.simulate_click(bounds.center(), Modifiers::default());
            settle(cx);
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(760.))),
            (Locale::Vi, size(px(352.), px(520.))),
        ] {
            let OpenedWorkflow::Editable(decoded) =
                decode(include_bytes!("../samples/typed-provenance.lwflow")).unwrap()
            else {
                panic!("valid synthetic scoped declarations");
            };
            let (studio, cx) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            cx.simulate_resize(viewport);
            cx.simulate_accessibility_activation();
            studio.update_in(cx, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    crate::model::Document::Editable(Box::new(crate::model::Draft::new(decoded))),
                    "fixture",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let snapshot = |s: &Studio, _: &gpui::App| {
                let d = s.document.editable().unwrap();
                (d.workflow_bytes(), d.editor().history_state(), d.is_dirty())
            };
            let before = studio.read_with(cx, snapshot);
            let original = studio.read_with(cx, |s, _| {
                s.document
                    .editable()
                    .unwrap()
                    .document()
                    .variables()
                    .to_vec()
            });
            let name = "scope memory list";
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.variables");
            cx.simulate_keystrokes("enter");
            cx.simulate_input(name);
            settle(cx);
            if locale == Locale::Vi {
                click(cx, "variable-type-4");
            } else {
                cx.simulate_keystrokes("tab tab tab tab right enter");
                settle(cx);
            }
            let staged = |cx: &mut gpui::VisualTestContext| {
                studio.read_with(cx, |s, app| {
                    let form = s.variables.as_ref().unwrap();
                    assert_eq!(form.name.read(app).value(), name);
                    assert_eq!(snapshot(s, app), before);
                    (form.scope, form.ty)
                })
            };
            assert_eq!(staged(cx), (Scope::Local, Scalar::List));
            let to_input = |cx: &mut gpui::VisualTestContext| {
                if locale == Locale::Vi {
                    click(cx, "variable-input");
                } else {
                    cx.simulate_keystrokes("alt-i");
                    settle(cx);
                }
            };
            let to_local = |cx: &mut gpui::VisualTestContext| {
                if locale == Locale::Vi {
                    click(cx, "variable-local");
                } else {
                    cx.simulate_keystrokes("alt-l");
                    settle(cx);
                }
            };
            to_input(cx);
            assert_eq!(staged(cx), (Scope::Input, Scalar::Text));
            if locale == Locale::Vi {
                click(cx, "variable-type-1");
            } else {
                cx.simulate_keystrokes("tab tab enter");
                settle(cx);
            }
            assert_eq!(staged(cx), (Scope::Input, Scalar::FilePath));
            to_local(cx);
            assert_eq!(
                staged(cx),
                (Scope::Local, Scalar::List),
                "scope comparison must restore the Local staged List type, not silently use Text"
            );
            to_input(cx);
            assert_eq!(staged(cx), (Scope::Input, Scalar::FilePath));
            to_local(cx);
            assert_eq!(staged(cx), (Scope::Local, Scalar::List));
            cx.update(|w, app| {
                let form = studio.read(app).variables.as_ref().unwrap();
                assert!(form.name.focus_handle(app).is_focused(w));
            });
            cx.simulate_keystrokes("enter");
            settle(cx);
            studio.read_with(cx, |s, _| {
                assert!(s.variables.is_none());
                let d = s.document.editable().unwrap();
                let declarations = d.document().variables();
                let added = declarations
                    .iter()
                    .find(|variable| variable.name == name)
                    .unwrap();
                assert_eq!((added.scope, added.ty), (Scope::Local, Scalar::List));
                assert_eq!(declarations.len(), original.len() + 1);
                assert_eq!(d.editor().undo_depth(), 1);
            });
            cx.simulate_keystrokes("ctrl-z");
            settle(cx);
            studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                assert_eq!(d.document().variables(), original.as_slice());
                assert_eq!(d.editor().undo_depth(), 0);
            });
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.variables");
            cx.simulate_keystrokes("enter");
            settle(cx);
            studio.read_with(cx, |s, app| {
                let form = s.variables.as_ref().unwrap();
                assert_eq!((form.scope, form.ty), (Scope::Local, Scalar::Text));
                assert!(form.name.read(app).value().is_empty());
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn variables_find_filters_declared_types_and_keeps_the_exact_inspection(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            test.run_until_parked();
            test.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1000.), px(700.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let mut wire: serde_json::Value =
                serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
            wire["variables"].as_array_mut().unwrap().extend([
                serde_json::json!({"id":"keep_record","name":"Result","scope":"local","type":"Record"}),
                serde_json::json!({"id":"outside_record","name":"Result","scope":"input","type":"Record"}),
            ]);
            let OpenedWorkflow::Editable(doc) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("SETUP: editable typed fixture");
            };
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    super::super::Document::Editable(Box::new(super::super::Draft::new(doc))),
                    "fixture",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let state = |s: &Studio, _: &gpui::App| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.is_dirty(),
                )
            };
            let before = studio.read_with(test, state);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            settle(test);
            test.simulate_keystrokes("ctrl-f");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let find = s.variables.as_ref().unwrap().find.as_ref().unwrap();
                assert!(w.is_window_active() && find.query.focus_handle(app).is_focused(w));
            });
            test.simulate_input("Result");
            settle(test);
            assert!(test.debug_bounds("variables-find-row-1").is_some());
            assert!(test.debug_bounds("variables-find-row-2").is_none());
            let record = test
                .debug_bounds("variables-find-type-record")
                .expect("real declared Record type filter is discoverable");
            let dialog = test.debug_bounds("variables-find-dialog").unwrap();
            assert!(dialog.contains(&record.origin) && dialog.contains(&record.bottom_right()));
            if locale == Locale::En {
                // All types → Text → Record within the same roving group.
                test.simulate_keystrokes("tab right right");
            } else {
                test.simulate_click(record.center(), Modifiers::default());
            }
            settle(test);
            assert!(test.debug_bounds("variables-find-row-0").is_some());
            assert!(test.debug_bounds("variables-find-row-1").is_none());
            test.update(|w, app| {
                let s = studio.read(app);
                assert_eq!(state(s, app), before);
                let tree = w.debug_a11y_tree_json().unwrap();
                // The workbench behind the dialog lists its outputs too.
                assert!(tree.contains("variables-find-hit-keep_record"));
                assert!(!tree.contains("variables-find-hit-outside_record"));
            });
            test.simulate_keystrokes("alt-enter");
            settle(test);
            assert!(test.debug_bounds("binding-lens-empty").is_some());
            test.simulate_keystrokes("escape");
            settle(test);
            assert!(test.debug_bounds("variables-find-row-0").is_some());
            assert!(test.debug_bounds("variables-find-row-1").is_none());
            test.simulate_keystrokes("enter");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                assert_eq!(state(s, app), before);
                let form = s.variables.as_ref().unwrap();
                assert!(form.list.is_focused(w));
                let row = s
                    .document
                    .editable()
                    .unwrap()
                    .document()
                    .variables()
                    .iter()
                    .filter(|row| row.scope == Scope::Local)
                    .nth(form.selected)
                    .unwrap();
                assert_eq!((row.id.as_str(), row.ty), ("keep_record", Scalar::Record));
            });
            test.simulate_keystrokes("ctrl-f");
            settle(test);
            test.simulate_input("Result");
            test.simulate_keystrokes("down");
            settle(test);
            let text = test.debug_bounds("variables-find-type-text").unwrap();
            test.simulate_click(text.center(), Modifiers::default());
            settle(test);
            assert!(test.debug_bounds("variables-find-row-1").is_none());
            let all = test.debug_bounds("variables-find-type-all").unwrap();
            test.simulate_click(all.center(), Modifiers::default());
            settle(test);
            assert!(test.debug_bounds("variables-find-row-1").is_some());
            // Clear restores the exact former All-types result, not the first
            // row from the temporary type filter.
            test.simulate_keystrokes("shift-tab enter");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert!(form.list.is_focused(w) && form.find.is_none());
                let row = s
                    .document
                    .editable()
                    .unwrap()
                    .document()
                    .variables()
                    .iter()
                    .filter(|row| row.scope == Scope::Local)
                    .nth(form.selected)
                    .unwrap();
                assert_eq!(row.id.as_str(), "keep_record");
                assert_eq!(state(s, app), before);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn variables_find_pointer_inspects_a_distinct_authored_result_without_selecting_it(
        cx: &mut TestAppContext,
    ) {
        use gpui::EntityInputHandler;
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            test.run_until_parked();
            test.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1000.), px(700.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let mut wire: serde_json::Value =
                serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
            wire["variables"].as_array_mut().unwrap().insert(
                2,
                serde_json::json!({"id":"local_probe","name":"Local probe","scope":"local","type":"Text"}),
            );
            let OpenedWorkflow::Editable(doc) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("SETUP: editable exact typed fixture");
            };
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    super::super::Document::Editable(Box::new(super::super::Draft::new(doc))),
                    "fixture",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let saved = |s: &Studio, _: &gpui::App| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.is_dirty(),
                )
            };
            let before = studio.read_with(test, saved);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            settle(test);
            test.simulate_keystrokes("ctrl-f");
            settle(test);
            test.simulate_input("local");
            settle(test);
            test.update(|_, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert_eq!(form.find.as_ref().unwrap().selected, 0);
            });
            let browse = test.debug_bounds("variables-find-row-1").unwrap();
            let inspect = test
                .debug_bounds("variables-find-inspect-row-1")
                .expect("Find offers a dedicated Inspect uses for this exact result");
            let finder = test.debug_bounds("variables-find-dialog").unwrap();
            assert!(finder.contains(&browse.center()));
            assert!(finder.contains(&inspect.origin) && finder.contains(&inspect.bottom_right()));
            assert!(!browse.contains(&inspect.center()));
            let (query_entity, caret) = test.update(|w, app| {
                let query = studio
                    .read(app)
                    .variables
                    .as_ref()
                    .unwrap()
                    .find
                    .as_ref()
                    .unwrap()
                    .query
                    .clone();
                let caret = query.update(app, |field, cx| {
                    field.selected_text_range(false, w, cx).unwrap().range
                });
                (query, caret)
            });
            test.simulate_click(inspect.center(), Modifiers::default());
            settle(test);
            assert!(test.debug_bounds("binding-use-0").is_some());
            assert!(test.debug_bounds("variables-find-dialog").is_none());
            test.simulate_keystrokes("escape");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                let find = form.find.as_ref().unwrap();
                assert_eq!(find.query.read(app).value(), "local");
                assert_eq!(find.selected, 1);
                assert!(find.query.focus_handle(app).is_focused(w));
                assert!(s.binding_lens.is_none());
                assert_eq!(saved(s, app), before);
            });
            test.update(|w, app| {
                let query = studio
                    .read(app)
                    .variables
                    .as_ref()
                    .unwrap()
                    .find
                    .as_ref()
                    .unwrap()
                    .query
                    .clone();
                assert!(query == query_entity);
                let restored = query.update(app, |field, cx| {
                    field.selected_text_range(false, w, cx).unwrap().range
                });
                assert_eq!(restored, caret);
            });
            // The original main-row selection action still closes Find.
            let choose = test.debug_bounds("variables-find-row-0").unwrap();
            test.simulate_click(choose.center(), Modifiers::default());
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                let draft = s.document.editable().unwrap();
                let chosen = draft
                    .document()
                    .variables()
                    .iter()
                    .filter(|row| row.scope == Scope::Local)
                    .nth(form.selected)
                    .unwrap();
                assert_eq!(chosen.id.as_str(), "local_probe");
                assert!(form.find.is_none() && form.list.is_focused(w));
                assert!(s.binding_lens.is_none());
                assert_eq!(saved(s, app), before);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn selected_workflow_input_reports_live_session_columns_and_exact_review(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::json;
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let wire = serde_json::to_vec(&json!({
            "schema_version":1,"workflow_id":"exact_input_schema_review","name":"Tables",
            "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},"body":[],
            "variables":[
                {"id":"first_table","name":"Rows","type":"DataTable","scope":"input"},
                {"id":"second_table","name":"Other rows","type":"DataTable","scope":"input"},
                {"id":"local_table","name":"Rows","type":"DataTable","scope":"local"}
            ]
        }))
        .unwrap();
        let table = Id::new("first_table").unwrap();
        let settle = |cx: &mut gpui::VisualTestContext| {
            for _ in 0..3 {
                cx.run_until_parked();
                cx.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("required mounted control {selector}"));
            cx.simulate_click(bounds.center(), Modifiers::default());
            settle(cx);
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(760.))),
            (Locale::Vi, size(px(352.), px(520.))),
        ] {
            let OpenedWorkflow::Editable(decoded) = decode(&wire).unwrap() else {
                panic!("valid synthetic Workflow Input DataTables");
            };
            let (studio, cx) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            cx.simulate_resize(viewport);
            cx.simulate_accessibility_activation();
            studio.update_in(cx, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    crate::model::Document::Editable(Box::new(crate::model::Draft::new(decoded))),
                    "fixture",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let snapshot = |s: &Studio, _: &gpui::App| {
                let d = s.document.editable().unwrap();
                (d.workflow_bytes(), d.editor().history_state(), d.is_dirty())
            };
            let before = studio.read_with(cx, snapshot);
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.variables");
            cx.simulate_keystrokes("enter");
            cx.simulate_keystrokes("alt-i");
            settle(cx);
            assert!(cx.debug_bounds("variables-schema-defined-count").is_none());
            click(cx, "define-columns-first_table");
            for caption in ["Given name", "Team"] {
                click(cx, "schema-add");
                cx.simulate_input(caption);
                settle(cx);
            }
            click(cx, "schema-apply");
            let summary = cx
                .debug_bounds("variables-schema-defined-count")
                .expect("a selected Input DataTable exposes its actual session column count");
            let row = cx.debug_bounds("variable-lens-0").unwrap();
            assert!(row.contains(&summary.center()));
            let list = cx.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert!(form.schema_trigger.is_focused(w));
                assert_eq!(s.begin_define_columns(&table).unwrap().columns.len(), 2);
                assert_eq!(snapshot(s, app), before);
                form.list.clone()
            });
            cx.simulate_keystrokes("alt-l");
            settle(cx);
            assert!(cx.debug_bounds("variables-schema-defined-count").is_none());
            assert!(cx.debug_bounds("define-columns-local_table").is_none());
            cx.simulate_keystrokes("alt-i tab tab tab tab tab end");
            settle(cx);
            assert!(cx.debug_bounds("variables-schema-defined-count").is_none());
            cx.update(|w, app| {
                let form = studio.read(app).variables.as_ref().unwrap();
                assert!(form.list == list && form.list.is_focused(w) && form.selected == 1);
            });
            cx.simulate_keystrokes("home");
            settle(cx);
            assert!(cx.debug_bounds("variables-schema-defined-count").is_some());
            click(cx, "define-columns-first_table");
            assert!(cx.debug_bounds("schema-column-0").is_some());
            assert!(cx.debug_bounds("schema-column-1").is_some());
            click(cx, "schema-undo");
            assert!(cx.debug_bounds("variables-schema-defined-count").is_none());
            assert!(cx.debug_bounds("define-columns-first_table").is_some());
            cx.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert!(form.list == list && form.schema_trigger.is_focused(w));
                assert!(s.begin_define_columns(&table).unwrap().columns.is_empty());
                assert_eq!(snapshot(s, app), before);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn variables_find_switches_scope_with_exact_ids_and_current_query(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            test.run_until_parked();
            test.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1000.), px(700.))),
            (Locale::Vi, size(px(352.), px(490.))),
        ] {
            let OpenedWorkflow::Editable(doc) =
                decode(include_bytes!("../samples/typed-provenance.lwflow")).unwrap()
            else {
                panic!("valid authored variable fixture");
            };
            let (studio, test) =
                cx.add_window_view(|window, cx| Studio::with_preferences(window, cx, Err(())));
            test.simulate_resize(viewport);
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    super::super::Document::Editable(Box::new(super::super::Draft::new(doc))),
                    "fixture",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let snapshot = |s: &Studio, _: &gpui::App| {
                let d = s.document.editable().unwrap();
                (d.workflow_bytes(), d.editor().history_state(), d.is_dirty())
            };
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            settle(test);
            test.simulate_input("Preserve staged local name");
            test.simulate_keystrokes("tab tab tab tab right enter ctrl-f");
            settle(test);
            test.simulate_input("Result");
            settle(test);
            let filter = test.debug_bounds("variables-find-type-text").unwrap();
            test.simulate_click(filter.center(), Modifiers::default());
            settle(test);
            let (query, origin) = studio.read_with(test, |s, _| {
                let find = s.variables.as_ref().unwrap().find.as_ref().unwrap();
                (find.query.clone(), Rc::clone(&find.query_visit))
            });
            let assert_result = |test: &mut gpui::VisualTestContext, scope, id| {
                test.update(|w, app| {
                    let s = studio.read(app);
                    let form = s.variables.as_ref().unwrap();
                    let find = form.find.as_ref().unwrap();
                    assert_eq!((form.scope, find.scope), (scope, scope));
                    assert_eq!(find.filter, Some(Scalar::Text));
                    assert_eq!(find.query, query);
                    assert_eq!(query.read(app).value(), "Result");
                    assert!(query.focus_handle(app).is_focused(w));
                    let vars = s.document.editable().unwrap().document().variables();
                    let hits = variable_find_hits(vars, scope, "Result", find.filter, find.page);
                    assert_eq!(hits.len(), 1);
                    assert_eq!(hits[0].1.id.as_str(), id);
                    assert_eq!(snapshot(s, app), before);
                });
            };
            if locale == Locale::En {
                test.simulate_keystrokes("alt-i");
            } else {
                let dialog = test.debug_bounds("variables-find-dialog").unwrap();
                let button = test.debug_bounds("variables-find-scope-input").unwrap();
                assert!(dialog.contains(&button.center()));
                test.simulate_click(button.center(), Modifiers::default());
            }
            settle(test);
            assert_result(test, Scope::Input, "src");
            test.simulate_keystrokes("alt-l");
            settle(test);
            studio.update_in(test, |s, w, app| {
                s.switch_variables_find_scope(Scope::Input, &origin, w, app);
            });
            assert_result(test, Scope::Local, "local");
            test.simulate_keystrokes("escape");
            settle(test);
            studio.read_with(test, |s, app| {
                let form = s.variables.as_ref().unwrap();
                assert!(form.find.is_none());
                assert_eq!(form.ty, Scalar::List);
                assert_eq!(form.name.read(app).value(), "Preserve staged local name");
                assert_eq!(snapshot(s, app), before);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn empty_variables_find_clears_only_its_current_query(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            test.run_until_parked();
            test.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1000.), px(700.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let OpenedWorkflow::Editable(doc) =
                decode(include_bytes!("../samples/typed-provenance.lwflow")).unwrap()
            else {
                panic!("valid authored variable fixture");
            };
            let (studio, test) =
                cx.add_window_view(|window, cx| Studio::with_preferences(window, cx, Err(())));
            test.simulate_resize(viewport);
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    super::super::Document::Editable(Box::new(super::super::Draft::new(doc))),
                    "fixture",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let snapshot = |s: &Studio, _: &gpui::App| {
                let d = s.document.editable().unwrap();
                (d.workflow_bytes(), d.editor().history_state(), d.is_dirty())
            };
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            settle(test);
            test.simulate_input("Preserve staged local name");
            test.simulate_keystrokes("ctrl-f");
            settle(test);
            test.simulate_input("missing");
            settle(test);
            let (old, visit, query_entity) = studio.read_with(test, |s, _| {
                let find = s.variables.as_ref().unwrap().find.as_ref().unwrap();
                (
                    find.clear.clone(),
                    Rc::clone(&find.query_visit),
                    find.query.clone(),
                )
            });
            assert!(test.debug_bounds("variables-find-clear-search").is_some());
            test.simulate_input("2");
            settle(test);
            studio.update_in(test, |s, w, app| {
                s.clear_empty_variables_find(&old, &visit, "missing", w, app);
                assert_eq!(query_entity.read(app).value(), "missing2");
            });
            test.simulate_keystrokes("backspace");
            settle(test);
            studio.update_in(test, |s, w, app| {
                assert_eq!(query_entity.read(app).value(), "missing");
                s.clear_empty_variables_find(&old, &visit, "missing", w, app);
                assert_eq!(query_entity.read(app).value(), "missing");
            });
            let button = test.debug_bounds("variables-find-clear-search").unwrap();
            assert!(
                test.debug_bounds("variables-find-dialog")
                    .unwrap()
                    .contains(&button.center())
            );
            if locale == Locale::En {
                test.simulate_keystrokes("shift-tab shift-tab enter");
            } else {
                test.simulate_click(button.center(), Modifiers::default());
            }
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                let find = form.find.as_ref().unwrap();
                assert_eq!(form.name.read(app).value(), "Preserve staged local name");
                assert_eq!(form.scope, Scope::Local);
                assert_eq!(find.query, query_entity);
                assert!(query_entity.read(app).value().is_empty());
                assert!(query_entity.focus_handle(app).is_focused(w));
                assert_eq!(snapshot(s, app), before);
            });
            assert!(test.debug_bounds("variables-find-row-0").is_some());
            assert!(test.debug_bounds("variables-find-clear-search").is_none());
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn empty_variables_find_offers_matching_workflow_input_without_resetting_query(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            test.run_until_parked();
            test.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1000.), px(700.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let mut fixture: serde_json::Value =
                serde_json::from_slice(include_bytes!("../samples/typed-provenance.lwflow"))
                    .unwrap();
            fixture["variables"][0]["name"] = serde_json::json!("Workflow payload");
            let OpenedWorkflow::Editable(doc) =
                decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
            else {
                panic!("valid authored variable fixture");
            };
            let (studio, test) =
                cx.add_window_view(|window, cx| Studio::with_preferences(window, cx, Err(())));
            test.simulate_resize(viewport);
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    super::super::Document::Editable(Box::new(super::super::Draft::new(doc))),
                    "fixture",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let snapshot = |s: &Studio, _: &gpui::App| {
                let d = s.document.editable().unwrap();
                (d.workflow_bytes(), d.editor().history_state(), d.is_dirty())
            };
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            settle(test);
            test.simulate_input("Preserve staged local name");
            test.simulate_keystrokes("ctrl-f");
            settle(test);
            test.simulate_input("Workflow payload");
            settle(test);
            let field = studio.read_with(test, |s, _| {
                s.variables
                    .as_ref()
                    .unwrap()
                    .find
                    .as_ref()
                    .unwrap()
                    .query
                    .clone()
            });
            let offer = test
                .debug_bounds("variables-find-search-workflow-inputs")
                .expect("MATCHING_SCOPE_RECOVERY_NOT_OFFERED");
            assert!(
                test.debug_bounds("variables-find-dialog")
                    .unwrap()
                    .contains(&offer.center())
            );
            if locale == Locale::En {
                test.simulate_keystrokes("shift-tab shift-tab enter");
            } else {
                test.simulate_click(offer.center(), Modifiers::default());
            }
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                let find = form.find.as_ref().unwrap();
                assert_eq!(form.scope, Scope::Input);
                assert_eq!(find.query, field);
                assert_eq!(field.read(app).value(), "Workflow payload");
                assert!(field.focus_handle(app).is_focused(w));
                assert_eq!(form.name.read(app).value(), "Preserve staged local name");
                assert_eq!(snapshot(s, app), before);
            });
            assert!(test.debug_bounds("variables-find-row-0").is_some());
            assert!(
                test.debug_bounds("variables-find-search-workflow-inputs")
                    .is_none()
            );
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn empty_typed_variables_find_widens_types_without_clearing_query(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            test.run_until_parked();
            test.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1000.), px(700.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let mut wire: serde_json::Value =
                serde_json::from_slice(include_bytes!("../samples/typed-provenance.lwflow"))
                    .unwrap();
            wire["variables"]
                .as_array_mut()
                .unwrap()
                .push(serde_json::json!({
                    "id":"count_local", "name":"Count", "type":"Boolean", "scope":"local"
                }));
            let OpenedWorkflow::Editable(doc) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("valid authored variable fixture");
            };
            let (studio, test) =
                cx.add_window_view(|window, cx| Studio::with_preferences(window, cx, Err(())));
            test.simulate_resize(viewport);
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    super::super::Document::Editable(Box::new(super::super::Draft::new(doc))),
                    "fixture",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let snapshot = |s: &Studio, _: &gpui::App| {
                let d = s.document.editable().unwrap();
                (d.workflow_bytes(), d.editor().history_state(), d.is_dirty())
            };
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            settle(test);
            test.simulate_input("Preserve staged local name");
            test.simulate_keystrokes("ctrl-f");
            settle(test);
            test.simulate_input("Count");
            settle(test);
            let query_entity = studio.read_with(test, |s, _| {
                s.variables
                    .as_ref()
                    .unwrap()
                    .find
                    .as_ref()
                    .unwrap()
                    .query
                    .clone()
            });
            let text_filter = test.debug_bounds("variables-find-type-text").unwrap();
            test.simulate_click(text_filter.center(), Modifiers::default());
            settle(test);
            assert!(test.debug_bounds("variables-find-empty").is_some());
            let recovery = test
                .debug_bounds("variables-find-show-all-types")
                .expect("TYPED_FIND_EMPTY_WIDEN_OFFER_MISSING");
            assert!(
                test.debug_bounds("variables-find-dialog")
                    .unwrap()
                    .contains(&recovery.center())
            );
            if locale == Locale::En {
                test.simulate_keystrokes("tab enter");
            } else {
                test.simulate_click(recovery.center(), Modifiers::default());
            }
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                let find = form.find.as_ref().unwrap();
                assert_eq!(form.name.read(app).value(), "Preserve staged local name");
                assert_eq!(form.scope, Scope::Local);
                assert_eq!(find.query, query_entity);
                assert_eq!(find.filter, None);
                assert_eq!(query_entity.read(app).value(), "Count");
                assert!(query_entity.focus_handle(app).is_focused(w));
                assert_eq!(snapshot(s, app), before);
            });
            assert!(test.debug_bounds("variables-find-row-0").is_some());
            assert!(test.debug_bounds("variables-find-show-all-types").is_none());
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn variables_find_pages_from_its_focused_query_without_moving_the_caret(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let mut wire: serde_json::Value =
            serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
        drop(wire["variables"].as_array_mut().unwrap().splice(
            0..0,
            (0..64).map(|i| {
                serde_json::json!({
                    "id": format!("local_probe_{i:02}"),
                    "name": format!("Probe {i:02}"),
                    "scope": "local",
                    "type": "Text"
                })
            }),
        ));
        let OpenedWorkflow::Editable(doc) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("valid authored variable fixture");
        };
        let (studio, test) = cx.add_window_view(Studio::new);
        test.simulate_resize(size(px(352.), px(320.)));
        studio.update_in(test, |s, w, app| {
            s.locale = Locale::Vi;
            s.apply_theme(true, app);
            s.replace_document(
                super::super::Document::Editable(Box::new(super::super::Draft::new(doc))),
                "fixture",
                w,
                app,
            );
            w.focus(&s.search_trigger, app);
            w.activate_window();
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            test.run_until_parked();
            test.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        };
        let snapshot = |s: &Studio, _: &gpui::App| {
            let d = s.document.editable().unwrap();
            (d.workflow_bytes(), d.editor().history_state(), d.is_dirty())
        };
        let before = studio.read_with(test, snapshot);
        test.simulate_keystrokes("ctrl-k");
        test.simulate_input("view.variables");
        test.simulate_keystrokes("enter ctrl-f");
        test.simulate_input("local");
        test.simulate_keystrokes("home");
        settle(test);
        for (key, page, result) in [
            ("alt-pagedown", 1, "local"),
            ("alt-pageup", 0, "local_probe_00"),
        ] {
            test.simulate_keystrokes(key);
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                let find = form.find.as_ref().unwrap();
                assert_eq!(find.page, page);
                assert_eq!(find.query.read(app).value(), "local");
                assert!(find.query.focus_handle(app).is_focused(w));
                let d = s.document.editable().unwrap();
                assert_eq!(
                    variable_find_hits(
                        d.document().variables(),
                        form.scope,
                        "local",
                        find.filter,
                        page,
                    )
                    .first()
                    .unwrap()
                    .1
                    .id
                    .as_str(),
                    result
                );
                assert_eq!(snapshot(s, app), before);
            });
        }
        // A real typed glyph at the preserved caret must precede the query,
        // independently of the automatic focus() call in page navigation.
        test.simulate_input("x");
        settle(test);
        assert_eq!(
            studio.read_with(test, |s, app| {
                s.variables
                    .as_ref()
                    .unwrap()
                    .find
                    .as_ref()
                    .unwrap()
                    .query
                    .read(app)
                    .value()
                    .to_owned()
            }),
            "xlocal"
        );
        assert_eq!(studio.read_with(test, snapshot), before);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn variables_find_pages_exact_late_authored_result_and_returns_without_editing(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            test.run_until_parked();
            test.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1000.), px(700.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let mut wire: serde_json::Value =
                serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
            drop(wire["variables"].as_array_mut().unwrap().splice(
                0..0,
                (0..64).map(|i| {
                    serde_json::json!({
                        "id":format!("local_probe_{i:02}"),
                        "name":format!("Probe {i:02}"),
                        "scope":"local",
                        "type":"Text"
                    })
                }),
            ));
            let OpenedWorkflow::Editable(doc) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("SETUP: editable exact typed fixture");
            };
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    super::super::Document::Editable(Box::new(super::super::Draft::new(doc))),
                    "fixture",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let saved = |s: &Studio, _: &gpui::App| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.is_dirty(),
                )
            };
            let before = studio.read_with(test, saved);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            settle(test);
            test.simulate_keystrokes("ctrl-f");
            settle(test);
            test.simulate_input("local");
            settle(test);
            let next = test
                .debug_bounds("variables-find-next-page")
                .expect("Find offers a next page for exact declarations beyond 64");
            let dialog = test.debug_bounds("variables-find-dialog").unwrap();
            assert!(dialog.contains(&next.center()));
            assert!(test.debug_bounds("variables-find-previous-page").is_none());

            // Capture a real action painted on the first page. It must not
            // retarget to a different declaration at the same second-page index.
            let (stale, paint) = studio.read_with(test, |s, app| {
                let form = s.variables.as_ref().unwrap();
                let offer = s.variables_find_inspect_offer_at(form, 0, app).unwrap();
                let paint = form.find.as_ref().unwrap().inspect_row_paint.clone();
                (offer, paint)
            });
            if locale == Locale::En {
                // The typed-filter chip precedes Inspect uses and Next.
                test.simulate_keystrokes("tab tab tab enter");
            } else {
                test.simulate_click(next.center(), Modifiers::default());
            }
            settle(test);
            assert!(test.debug_bounds("variables-find-previous-page").is_some());
            assert!(test.debug_bounds("variables-find-next-page").is_none());
            assert!(test.debug_bounds("variables-find-row-1").is_none());
            studio.update_in(test, |s, w, app| {
                s.inspect_variables_find_offer(&stale, Some(&paint), w, app);
                assert!(s.binding_lens.is_none());
            });
            let first = test.debug_bounds("variables-find-inspect-row-0").unwrap();
            assert!(
                test.debug_bounds("variables-find-dialog")
                    .unwrap()
                    .contains(&first.center())
            );
            test.simulate_click(first.center(), Modifiers::default());
            settle(test);
            assert!(test.debug_bounds("binding-use-0").is_some());
            assert!(test.debug_bounds("variables-find-dialog").is_none());
            test.simulate_keystrokes("escape");
            settle(test);
            let previous = test.debug_bounds("variables-find-previous-page").unwrap();
            assert!(test.debug_bounds("variables-find-next-page").is_none());
            test.update(|w, app| {
                let s = studio.read(app);
                let find = s.variables.as_ref().unwrap().find.as_ref().unwrap();
                assert_eq!(find.query.read(app).value(), "local");
                assert_eq!(find.selected, 0);
                assert!(find.query.focus_handle(app).is_focused(w));
                assert_eq!(saved(s, app), before);
            });
            test.simulate_click(previous.center(), Modifiers::default());
            settle(test);
            studio.update_in(test, |s, w, app| {
                // Returning to the identical page must not revive its old row.
                s.inspect_variables_find_offer(&stale, Some(&paint), w, app);
                assert!(s.binding_lens.is_none());
            });
            let next = test.debug_bounds("variables-find-next-page").unwrap();
            test.simulate_click(next.center(), Modifiers::default());
            settle(test);
            assert!(test.debug_bounds("variables-find-previous-page").is_some());
            let text = test.debug_bounds("variables-find-type-text").unwrap();
            test.simulate_click(text.center(), Modifiers::default());
            settle(test);
            // Typing scope is retained, but a changed filter starts at page one.
            assert!(test.debug_bounds("variables-find-previous-page").is_none());
            let next = test.debug_bounds("variables-find-next-page").unwrap();
            studio.read_with(test, |s, _| {
                assert_eq!(
                    s.variables.as_ref().unwrap().find.as_ref().unwrap().filter,
                    Some(Scalar::Text)
                );
            });
            test.simulate_click(next.center(), Modifiers::default());
            settle(test);
            assert!(test.debug_bounds("variables-find-previous-page").is_some());
            // A new query starts at its own first page, not an empty old page.
            test.simulate_keystrokes("ctrl-a");
            test.simulate_input("local_probe_00");
            settle(test);
            assert!(test.debug_bounds("variables-find-previous-page").is_none());
            assert!(test.debug_bounds("variables-find-next-page").is_none());
            test.simulate_keystrokes("enter");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert!(form.find.is_none() && form.list.is_focused(w));
                let found = s
                    .document
                    .editable()
                    .unwrap()
                    .document()
                    .variables()
                    .iter()
                    .filter(|row| row.scope == Scope::Local)
                    .nth(form.selected)
                    .unwrap();
                assert_eq!(found.id.as_str(), "local_probe_00");
                assert_eq!(saved(s, app), before);
            });
        }
    }

    #[gpui::test]
    fn data_lens_does_not_discard_an_unfinished_name(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        studio.update_in(cx, |s, w, c| s.open_variables(w, c));
        cx.simulate_keystrokes("q a tab tab tab tab tab");
        cx.update(|w, c| {
            let form = studio.read(c).variables.as_ref().unwrap();
            assert!(form.list.is_focused(w));
        });
        cx.simulate_keystrokes("enter");
        cx.update(|w, c| {
            let s = studio.read(c);
            let form = s.variables.as_ref().unwrap();
            assert_eq!(form.name.read(c).value(), "qa");
            assert_eq!(form.error, Some(s.locale.label(Msg::VariableLensName)));
            assert!(form.name.focus_handle(c).is_focused(w));
            assert!(s.binding_lens.is_none());
            assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn retired_variables_record_cannot_jump_until_fresh_exact_lookup_inspection(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::json;
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let raw = serde_json::to_vec(&json!({
            "schema_version":1,"workflow_id":"exact_record_inspection","name":"Typed lookup",
            "revision":11,"resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[
                {"id":"table","name":"Table","type":"DataTable","scope":"input"},
                {"id":"key","name":"Same","type":"Record","scope":"input"},
                {"id":"key_alt","name":"Same","type":"Record","scope":"input"},
                {"id":"result","name":"Same","type":"Record","scope":"local"}
            ],
            "body":[{
                "id":"lookup","kind":"action","action":"data.lookup","version":1,
                "inputs":{"table":{"kind":"variable","id":"table"},"key":{"kind":"variable","id":"key"}},
                "outputs":{"record":"result"}
            }]
        }))
        .unwrap();
        let state = |s: &Studio, _: &gpui::App| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.document().revision(),
                d.editor().history_state(),
                d.is_dirty(),
            )
        };
        let settle = |cx: &mut gpui::VisualTestContext| {
            for _ in 0..3 {
                cx.run_until_parked();
                cx.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(760.))),
            (Locale::Vi, size(px(352.), px(520.))),
        ] {
            let (studio, cx) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            cx.simulate_resize(viewport);
            cx.simulate_accessibility_activation();
            let replace = |cx: &mut gpui::VisualTestContext| {
                let OpenedWorkflow::Editable(doc) = decode(&raw).unwrap() else {
                    panic!("ordinary synthetic Lookup record declarations");
                };
                studio.update_in(cx, |s, w, app| {
                    s.locale = locale;
                    s.apply_theme(locale == Locale::Vi, app);
                    s.replace_document(
                        crate::model::Document::Editable(Box::new(crate::model::Draft::new(doc))),
                        "fixture",
                        w,
                        app,
                    );
                    w.activate_window();
                });
                settle(cx);
            };
            replace(cx);
            let before = studio.read_with(cx, state);
            let open = |cx: &mut gpui::VisualTestContext| {
                cx.simulate_keystrokes("ctrl-k");
                cx.simulate_input("view.variables");
                cx.simulate_keystrokes("enter");
                cx.simulate_keystrokes("alt-i tab tab tab tab tab down");
                settle(cx);
                cx.update(|w, app| {
                    let form = studio.read(app).variables.as_ref().unwrap();
                    assert_eq!((form.scope, form.selected), (Scope::Input, 1));
                    assert!(form.list.is_rendered(w) && form.list.is_focused(w));
                    (Rc::clone(&form.session), form.list.clone())
                })
            };
            let (old, old_list) = open(cx);
            // Synthetic replacement before activation, with the same exact
            // wire/revision and an already mounted Variables form retained.
            replace(cx);
            studio.update_in(cx, |s, w, app| {
                assert!(!Rc::ptr_eq(&old, &s.document_session));
                assert_eq!(state(s, app), before);
                let form = s.variables.as_ref().unwrap();
                assert!(form.list == old_list && form.list.is_rendered(w));
                w.focus(&form.list, app);
            });
            settle(cx);
            let activate = |cx: &mut gpui::VisualTestContext| {
                if locale == Locale::Vi {
                    let row = cx.debug_bounds("variable-lens-1").unwrap();
                    let list = cx.debug_bounds("local-variable-list").unwrap();
                    assert!(list.contains(&row.center()));
                    cx.simulate_click(row.center(), Modifiers::default());
                } else {
                    cx.simulate_keystrokes("enter");
                }
                settle(cx);
            };
            activate(cx);
            cx.update(|w, app| {
                let s = studio.read(app);
                assert!(
                    s.binding_lens.is_none(),
                    "a retired Variables session cannot inspect an equal-wire replacement Record"
                );
                let form = s.variables.as_ref().unwrap();
                assert_eq!(form.error, Some(locale.label(Msg::VariableInputStale)));
                assert!(form.list == old_list && form.list.is_focused(w));
                assert_eq!(state(s, app), before);
            });
            cx.simulate_keystrokes("escape");
            settle(cx);
            assert!(studio.read_with(cx, |s, _| s.variables.is_none()));
            let (fresh, fresh_list) = open(cx);
            assert!(!Rc::ptr_eq(&fresh, &old));
            activate(cx);
            assert!(cx.debug_bounds("binding-use-structured-0").is_some());
            assert!(cx.debug_bounds("binding-lens-value-withheld").is_some());
            cx.update(|w, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Dialog"
                        && node["aria"]["label"]
                            .as_str()
                            .is_some_and(|label| label.ends_with("Record · Same · key"))
                }));
            });
            cx.simulate_keystrokes("enter");
            settle(cx);
            cx.update(|w, app| {
                let s = studio.read(app);
                assert!(s.binding_lens.is_none() && s.variables.is_none());
                assert!(s.at_field(1, w, app));
                assert_eq!(
                    s.document
                        .editable()
                        .unwrap()
                        .selected
                        .as_ref()
                        .unwrap()
                        .as_str(),
                    "lookup"
                );
                assert_eq!(state(s, app), before);
            });
            let back_is_focused = |cx: &mut gpui::VisualTestContext| {
                cx.update(|w, _| {
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    tree["gpui_focus"].as_str().is_some_and(|focused| {
                        tree["nodes"][focused]["aria"]["label"]
                            == locale.label(Msg::Source("Back to Data", "Quay lại Dữ liệu"))
                    })
                })
            };
            for _ in 0..14 {
                if back_is_focused(cx) {
                    break;
                }
                // It stands above the fields.
                cx.simulate_keystrokes("shift-tab");
                settle(cx);
            }
            assert!(back_is_focused(cx));
            if locale == Locale::Vi {
                let back = cx.debug_bounds("binding-lens-return-declaration").unwrap();
                cx.simulate_click(back.center(), Modifiers::default());
            } else {
                cx.simulate_keystrokes("enter");
            }
            settle(cx);
            cx.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert!(form.list == fresh_list && form.list.is_focused(w));
                assert_eq!((form.scope, form.selected), (Scope::Input, 1));
                assert_eq!(state(s, app), before);
            });
        }
    }

    #[gpui::test]
    fn workflow_inputs_report_exact_record_and_datatable_wire_capacity_and_retry(
        cx: &mut TestAppContext,
    ) {
        use crate::model::{Document, Draft};
        use lensweft_editor::workflow::{
            DraftEditError, MAX_WORKFLOW_BYTES, OpenedWorkflow, decode,
        };
        use lensweft_editor::{Command, Variable};
        use serde_json::{Value, json};

        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let make_editable = |bytes: &[u8]| {
            let OpenedWorkflow::Editable(workflow) = decode(bytes).unwrap() else {
                panic!("synthetic capacity fixture must use the actual editable codec");
            };
            workflow
        };
        for (locale, ty, tag, viewport) in [
            (
                Locale::En,
                Scalar::Record,
                "Record",
                size(px(960.), px(640.)),
            ),
            (
                Locale::Vi,
                Scalar::DataTable,
                "DataTable",
                size(px(352.), px(320.)),
            ),
        ] {
            cx.simulate_resize(viewport);
            cx.simulate_accessibility_activation();
            let initial = json!({
                "schema_version":1, "workflow_id":"input_capacity", "name":"Input capacity",
                "revision":7, "resources":[], "subflows":[], "body":[],
                "layout":{"positions":{},"groups":[{"id":"padding","name":"p","members":[]}]},
                "variables":[{"id":"taken","name":"Taken","type":"Text","scope":"local"}]
            });
            let mut seed: Value = serde_json::from_slice(
                &make_editable(&serde_json::to_vec(&initial).unwrap())
                    .to_bytes()
                    .unwrap(),
            )
            .unwrap();
            seed["layout"]["groups"][0]["name"] = json!("");
            let retry = "Retry";
            let overflow = "This longer name is valid but crosses the encoder limit";
            let mut projected = seed.clone();
            projected["revision"] = json!(8);
            projected["variables"].as_array_mut().unwrap().push(json!({
                "id":"input_7", "name":retry, "type":tag, "scope":"input"
            }));
            let framing = serde_json::to_vec(&projected).unwrap().len();
            seed["layout"]["groups"][0]["name"] = json!("p".repeat(MAX_WORKFLOW_BYTES - framing));
            let seed = serde_json::to_vec(&seed).unwrap();

            // The same real Editor used by Studio refuses a valid long name
            // before publishing it, and accepts the shorter name at the exact
            // encoder limit. This checks the cause independently of the UI.
            let mut probe = make_editable(&seed);
            let wire = probe.to_bytes().unwrap();
            let command = |name: &str| Command::DeclareWorkflowInput {
                workflow: Id::new("input_capacity").unwrap(),
                revision: 7,
                variable: Variable {
                    id: Id::new("input_7").unwrap(),
                    name: name.into(),
                    ty,
                    scope: Scope::Input,
                },
            };
            assert_eq!(
                probe.dispatch_with_diagnostic(command(overflow)),
                Err(DraftEditError::WireTooLarge)
            );
            assert_eq!(probe.to_bytes().unwrap(), wire);
            probe.dispatch_with_diagnostic(command(retry)).unwrap();
            let retry_wire = probe.to_bytes().unwrap();
            assert_eq!(retry_wire.len(), MAX_WORKFLOW_BYTES);
            assert_eq!(make_editable(&retry_wire).to_bytes().unwrap(), retry_wire);

            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                w.activate_window();
                s.replace_document(
                    Document::Editable(Box::new(Draft::new(make_editable(&seed)))),
                    "Input capacity",
                    w,
                    c,
                );
                s.open_variables(w, c);
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("alt-i");
            studio.update_in(cx, |s, w, c| {
                let form = s.variables.as_ref().unwrap();
                assert_eq!(form.scope, Scope::Input);
                let index = form.kinds().iter().position(|kind| *kind == ty).unwrap();
                w.focus(&form.types[index], c);
            });
            cx.simulate_keystrokes("space");
            let (name_entity, history, undo_depth) = studio.update_in(cx, |s, w, c| {
                let form = s.variables.as_ref().unwrap();
                assert_eq!((form.scope, form.ty), (Scope::Input, ty));
                let name = form.name.clone();
                w.focus(&name.focus_handle(c), c);
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.workflow_bytes(), wire);
                (
                    name,
                    draft.editor().history_state(),
                    draft.editor().undo_depth(),
                )
            });

            // An unrelated existing name error retains the same exact message.
            cx.simulate_input("Taken");
            cx.simulate_keystrokes("enter");
            cx.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert_eq!(form.error, Some(locale.label(Msg::VariableNameUnique)));
                assert!(name_entity.focus_handle(app).is_focused(w));
            });
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(overflow);
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            cx.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert_eq!((form.scope, form.ty, form.revision), (Scope::Input, ty, 7));
                assert_eq!(form.name.entity_id(), name_entity.entity_id());
                assert_eq!(form.name.read(app).value(), overflow);
                assert!(name_entity.focus_handle(app).is_focused(w));
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.workflow_bytes(), wire);
                assert_eq!(draft.editor().history_state(), history);
                assert_eq!(draft.editor().undo_depth(), undo_depth);
                let expected = match locale {
                    Locale::En => "This edit would exceed the workflow size limit. Remove some content and try again.",
                    Locale::Vi => "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
                };
                assert_eq!(form.error, Some(expected));
            });

            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(retry);
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            studio.read_with(cx, |s, _| {
                assert!(s.variables.is_none());
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.workflow_bytes(), retry_wire);
                assert_eq!(draft.editor().undo_depth(), undo_depth + 1);
                let variable = draft.document().variables().last().unwrap();
                assert_eq!(
                    (
                        variable.id.as_str(),
                        variable.name.as_str(),
                        variable.scope,
                        variable.ty
                    ),
                    ("input_7", retry, Scope::Input, ty)
                );
            });
            cx.simulate_keystrokes("ctrl-z");
            cx.run_until_parked();
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.editor().history_state(), history);
                assert_eq!(draft.editor().undo_depth(), undo_depth);
                let mut restored: Value = serde_json::from_slice(&wire).unwrap();
                restored["revision"] = json!(9);
                assert_eq!(
                    serde_json::from_slice::<Value>(&draft.workflow_bytes()).unwrap(),
                    restored
                );
            });
        }
    }

    #[gpui::test]
    fn workflow_inputs_are_typed_declarations_and_separate_edits(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(352.), px(320.)));
        studio.update_in(cx, |s, w, c| {
            s.locale = Locale::Vi;
            w.focus(&s.search_trigger, c);
        });
        let open = "ctrl-k v a r i a b l e s enter";
        let before = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        // Preserve the measured legacy Text row and the separately staged
        // Boolean row while proving that Workflow Input has its own bookmark.
        for (select_local, type_index, local_type) in [
            ("q a tab tab", 1, Scalar::Text),
            ("q a tab", 0, Scalar::Boolean),
        ] {
            cx.simulate_keystrokes(open);
            cx.simulate_keystrokes(select_local);
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!(form.kinds().get(type_index), Some(&local_type));
                assert!(
                    form.types[type_index].is_rendered(w) && form.types[type_index].is_focused(w)
                );
            });
            cx.simulate_keystrokes("space");
            studio.read_with(cx, |s, _| {
                let form = s.variables.as_ref().unwrap();
                assert_eq!((form.scope, form.ty), (Scope::Local, local_type));
            });
            cx.simulate_keystrokes("alt-i");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!((form.scope, form.ty), (Scope::Input, Scalar::Text));
                assert_eq!(
                    form.kinds(),
                    &[
                        Scalar::Text,
                        Scalar::FilePath,
                        Scalar::DataTable,
                        Scalar::Record,
                        Scalar::Boolean,
                        Scalar::Integer,
                        Scalar::Date,
                    ]
                );
                assert_eq!(form.name.read(c).value(), "qa");
                assert!(form.name.focus_handle(c).is_focused(w));
            });
            cx.simulate_keystrokes("tab tab space alt-l");
            studio.read_with(cx, |s, _| {
                let form = s.variables.as_ref().unwrap();
                // Returning to Local restores its own explicitly staged type;
                // the Workflow Input default is independent of this bookmark.
                assert_eq!((form.scope, form.ty), (Scope::Local, local_type));
            });
            cx.simulate_keystrokes("alt-i escape");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.variables.is_none() && s.search_trigger.is_focused(w));
                assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
            });
        }

        // Reach Input without a mnemonic, reject a duplicate across scopes,
        // then create Text with Enter and FilePath using the Add control.
        cx.simulate_keystrokes(open);
        cx.simulate_keystrokes("shift-tab space r e s u l t enter");
        cx.update(|w, c| {
            let s = studio.read(c);
            let form = s.variables.as_ref().unwrap();
            assert_eq!(form.scope, Scope::Input);
            assert!(form.error.is_some() && form.name.focus_handle(c).is_focused(w));
            assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
        });
        #[cfg(debug_assertions)]
        {
            let dialog = cx.debug_bounds("local-variables").unwrap();
            for id in ["variable-local", "variable-input", "add-variable"] {
                let control = cx.debug_bounds(id).unwrap();
                assert!(
                    control.left() >= dialog.left() && control.right() <= dialog.right(),
                    "{id}: {control:?} exceeds dialog width {dialog:?}"
                );
                assert!(
                    control.bottom() <= dialog.bottom(),
                    "{id}: {control:?} exceeds dialog height {dialog:?}"
                );
            }
        }
        cx.simulate_keystrokes("ctrl-a t e x t enter");
        cx.simulate_keystrokes(open);
        cx.simulate_keystrokes("alt-i p a t h tab tab");
        cx.update(|w, c| {
            let form = studio.read(c).variables.as_ref().unwrap();
            assert_eq!(form.kinds().get(1), Some(&Scalar::FilePath));
            assert!(form.types[1].is_focused(w));
        });
        // Add and Inspect now precedes plain Add in the keyboard order.
        cx.simulate_keystrokes("space tab tab tab tab tab");
        cx.update(|w, c| {
            let form = studio.read(c).variables.as_ref().unwrap();
            assert!(form.add_inspect.is_rendered(w) && form.add_inspect.is_focused(w));
        });
        cx.simulate_keystrokes("tab");
        cx.update(|w, c| {
            let form = studio.read(c).variables.as_ref().unwrap();
            assert_eq!(form.ty, Scalar::FilePath);
            assert!(form.add.is_focused(w));
        });
        cx.simulate_keystrokes("enter");
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.editor().undo_depth(), 2);
            let inputs: Vec<_> = d
                .document()
                .variables()
                .iter()
                .filter(|v| v.scope == Scope::Input)
                .map(|v| (v.name.as_str(), v.ty))
                .collect();
            assert_eq!(inputs, [("text", Scalar::Text), ("path", Scalar::FilePath)]);
        });
        cx.simulate_keystrokes("ctrl-z ctrl-z");
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.editor().undo_depth(), 0);
            assert!(!draft.is_dirty());
        });
    }

    #[gpui::test]
    fn keyboard_add_recovers_a_duplicate_and_returns_to_search(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(352.), px(320.)));
        studio.update_in(cx, |s, w, c| w.focus(&s.search_trigger, c));
        cx.simulate_keystrokes(
            "ctrl-k v a r i a b l e s enter r e s u l t shift-tab shift-tab shift-tab enter",
        );
        cx.update(|w, c| {
            let s = studio.read(c);
            let form = s.variables.as_ref().unwrap();
            assert!(form.error.is_some() && form.name.focus_handle(c).is_focused(w));
            assert_eq!(form.name.read(c).value(), "result");
            assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
        });
        cx.simulate_keystrokes("ctrl-a q a shift-tab shift-tab shift-tab");
        cx.update(|w, c| {
            let form = studio.read(c).variables.as_ref().unwrap();
            assert!(w.last_input_was_keyboard() && form.add.is_focused(w));
            assert_eq!(form.name.read(c).value(), "qa");
        });
        cx.simulate_keystrokes("enter");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.variables.is_none() && s.search_trigger.is_focused(w));
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.editor().undo_depth(), 1);
            assert_eq!(draft.document().variables().last().unwrap().name, "qa");
        });
    }

    fn activate_variable_keyboard_window(cx: &mut gpui::VisualTestContext) {
        // TestApp can dispatch synthetic keys to inactive windows, while
        // type browsing accepts them only in the active rendered window.
        cx.update(|w, _| w.activate_window());
        cx.run_until_parked();
        cx.update(|w, _| assert!(w.is_window_active()));
    }

    fn activate_plain_local_add(
        studio: &gpui::Entity<Studio>,
        cx: &mut gpui::VisualTestContext,
        ty: Scalar,
    ) {
        let restore = cx.update(|w, app| {
            let s = studio.read(app);
            let form = s.variables.as_ref().unwrap();
            assert_eq!((form.scope, form.ty), (Scope::Local, ty));
            assert!(
                form.add_inspect.is_rendered(w) && form.add_inspect.is_focused(w),
                "the legacy terminal stop is now the separate Add + view button"
            );
            assert!(!form.add.is_focused(w));
            assert!(s.binding_lens.is_none());
            assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
            form.restore.clone()
        });
        cx.simulate_keystrokes("tab");
        cx.update(|w, app| {
            let form = studio.read(app).variables.as_ref().unwrap();
            assert!(
                form.add.is_rendered(w) && form.add.is_focused(w),
                "ordinary Add, not Add + view, must be the explicit keyboard activation"
            );
        });
        cx.simulate_keystrokes("enter");
        cx.update(|w, app| {
            let s = studio.read(app);
            assert!(s.variables.is_none() && s.binding_lens.is_none());
            assert!(restore.is_focused(w));
        });
    }

    #[gpui::test]
    fn local_declarations_shift_tab_restores_list_or_json_and_keeps_existing_transaction(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport, ty, index) in [
            (Locale::En, size(px(960.), px(640.)), Scalar::List, 4),
            (Locale::Vi, size(px(352.), px(320.)), Scalar::Json, 5),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(viewport);
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                w.focus(&s.search_trigger, c);
                c.notify();
            });
            activate_variable_keyboard_window(cx);
            let before = studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.document().body().to_vec(),
                    d.document().variables().to_vec(),
                )
            });
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.variables");
            cx.simulate_keystrokes("enter");
            cx.simulate_input("output_value");
            cx.simulate_keystrokes("tab tab tab tab tab shift-tab");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!(form.ty, Scalar::Text);
                assert!(form.types[3].is_focused(w), "legacy reverse route");
            });
            cx.simulate_keystrokes(if index == 4 {
                "right space tab shift-tab"
            } else {
                "right right space tab shift-tab"
            });
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!((form.scope, form.ty), (Scope::Local, ty));
                assert!(form.types[index].is_rendered(w) && form.types[index].is_focused(w));
                assert_eq!(form.name.read(c).value(), "output_value");
            });
            if ty == Scalar::List {
                cx.simulate_keystrokes("escape");
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let d = s.document.editable().unwrap();
                    assert!(s.variables.is_none() && s.search_trigger.is_focused(w));
                    assert_eq!(d.workflow_bytes(), before.0);
                    assert_eq!(d.editor().undo_depth(), 0);
                });
            } else {
                cx.simulate_keystrokes("tab tab tab");
                activate_plain_local_add(&studio, cx, ty);
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let d = s.document.editable().unwrap();
                    assert!(s.variables.is_none() && s.search_trigger.is_focused(w));
                    assert_eq!(d.document().body(), before.1);
                    assert_eq!(d.document().variables().len(), before.2.len() + 1);
                    let declared = d.document().variables().last().unwrap();
                    assert_eq!((declared.scope, declared.ty), (Scope::Local, ty));
                    assert_eq!(declared.name, "output_value");
                    assert_eq!(d.editor().undo_depth(), 1);
                });
                cx.simulate_keystrokes("ctrl-z");
                studio.read_with(cx, |s, _| {
                    let d = s.document.editable().unwrap();
                    assert_eq!(d.document().body(), before.1);
                    assert_eq!(d.document().variables(), before.2);
                    assert_eq!(d.editor().undo_depth(), 0);
                });
            }
        }
    }

    #[gpui::test]
    fn local_json_uses_the_existing_compact_declaration_transaction(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for locale in [Locale::En, Locale::Vi] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(352.), px(320.)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                w.focus(&s.search_trigger, c);
            });
            activate_variable_keyboard_window(cx);
            let (variables, body) = studio.read_with(cx, |s, _| {
                let doc = s.document.editable().unwrap().document();
                (doc.variables().to_vec(), doc.body().to_vec())
            });
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.variables");
            cx.simulate_keystrokes("enter");
            cx.simulate_keystrokes("alt-i");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!(form.kinds(), &INPUT_TYPES);
                assert!(form.types[5].is_rendered(w));
                assert_eq!(form.kinds()[5], Scalar::Integer);
            });
            cx.simulate_keystrokes("alt-l");
            cx.simulate_keystrokes("j s o n tab tab tab tab right right");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert!(form.types[5].is_rendered(w) && form.types[5].is_focused(w));
                assert_eq!(form.ty, Scalar::Text);
            });
            #[cfg(debug_assertions)]
            {
                let dialog = cx.debug_bounds("local-variables").unwrap();
                for selector in ["variable-type-4", "variable-type-5", "add-variable"] {
                    let bounds = cx.debug_bounds(selector).unwrap();
                    assert!(bounds.right() > bounds.left() && bounds.bottom() > bounds.top());
                    assert!(
                        dialog.contains(&bounds.origin) && dialog.contains(&bounds.bottom_right())
                    );
                }
            }
            cx.simulate_keystrokes("space shift-tab");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert!(form.types[3].is_focused(w));
                assert_eq!(form.ty, Scalar::Json);
            });
            cx.simulate_keystrokes("right right tab");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert!(form.list.is_focused(w));
                assert_eq!(form.ty, Scalar::Json);
            });
            cx.simulate_keystrokes("tab tab");
            activate_plain_local_add(&studio, cx, Scalar::Json);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.variables.is_none() && s.search_trigger.is_focused(w));
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.editor().undo_depth(), 1);
                assert_eq!(draft.document().body(), body);
                let declared = draft.document().variables();
                assert_eq!(&declared[..variables.len()], &variables);
                assert_eq!(declared.len(), variables.len() + 1);
                let variable = declared.last().unwrap();
                assert_eq!((variable.scope, variable.ty), (Scope::Local, Scalar::Json));
                assert_eq!(variable.name, "json");
                let OpenedWorkflow::Editable(copy) = decode(&draft.workflow_bytes()).unwrap()
                else {
                    panic!("expected an editable workflow with Local JSON");
                };
                assert_eq!(copy.editor().document().variables(), declared);
            });
            cx.simulate_keystrokes("ctrl-z");
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.document().variables(), variables);
                assert_eq!(draft.document().body(), body);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
        }
    }

    #[gpui::test]
    fn local_list_is_discoverable_at_compact_size_and_cancels_in_both_locales(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for locale in [Locale::En, Locale::Vi] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(352.), px(320.)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                w.focus(&s.search_trigger, c);
            });
            activate_variable_keyboard_window(cx);
            let original =
                studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
            cx.simulate_keystrokes("ctrl-k v a r i a b l e s enter");
            #[cfg(debug_assertions)]
            {
                let dialog = cx.debug_bounds("local-variables").unwrap();
                for selector in [
                    "variable-type-navigation",
                    "variable-type-4",
                    "cancel-variable",
                    "add-variable",
                ] {
                    let row = cx.debug_bounds(selector).unwrap();
                    assert!(
                        dialog.contains(&row.origin) && dialog.contains(&row.bottom_right()),
                        "{selector} clipped: {row:?} versus {dialog:?}"
                    );
                    assert!(row.right() > row.left() && row.bottom() > row.top());
                }
            }
            cx.simulate_keystrokes("p a r t s tab tab tab tab right");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!(form.kinds(), &LOCAL_TYPES);
                assert_eq!(form.ty, Scalar::Text);
                assert!(form.types[4].is_rendered(w) && form.types[4].is_focused(w));
            });
            cx.simulate_keystrokes("space left right");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!(form.ty, Scalar::List);
                assert!(form.types[4].is_focused(w));
            });
            cx.simulate_keystrokes("alt-i");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!((form.scope, form.ty), (Scope::Input, Scalar::Text));
                assert_eq!(form.kinds(), &INPUT_TYPES);
                assert!(form.name.focus_handle(c).is_focused(w));
                assert!(form.types[4].is_rendered(w));
                assert_eq!(form.kinds()[4], Scalar::Boolean);
                assert_eq!(form.name.read(c).value(), "parts");
            });
            cx.simulate_keystrokes("alt-l");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!((form.scope, form.ty), (Scope::Local, Scalar::List));
                assert!(form.types[4].is_rendered(w) && form.name.focus_handle(c).is_focused(w));
            });
            cx.simulate_keystrokes("tab tab tab tab right enter tab tab");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!(form.ty, Scalar::List);
                assert!(form.cancel.is_rendered(w) && form.cancel.is_focused(w));
            });
            cx.simulate_keystrokes("enter");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.variables.is_none() && s.search_trigger.is_focused(w));
                let d = s.document.editable().unwrap();
                assert_eq!(d.workflow_bytes(), original);
                assert_eq!(d.editor().undo_depth(), 0);
                assert!(!d.is_dirty());
            });
        }
    }

    fn add_with_existing_local_output(
        studio: &gpui::Entity<Studio>,
        cx: &mut gpui::VisualTestContext,
        action: &str,
        destination: Option<&Id>,
    ) {
        let (back, cancel, add, before) = cx.update(|w, c| {
            let s = studio.read(c);
            let picker = s.picker.as_ref().expect("live Insert configuration");
            let Phase::Bindings(form) = &picker.phase else {
                panic!("{action}: expected the live binding form");
            };
            assert!(!form.editing());
            // The way back to a new value comes after the list of those there.
            let output = form.controls(c).into_iter().rev().nth(1);
            let output = output.expect("existing Output control");
            assert!(output.is_rendered(w) && output.is_focused(w));
            let d = s.document.editable().unwrap();
            (
                s.configuration_back_focus(w, c)
                    .expect("rendered Back on the same live Picker visit"),
                picker.cancel.clone(),
                picker.submit.clone(),
                (d.workflow_bytes(), d.editor().undo_depth()),
            )
        });
        if let Some(destination) = destination {
            cx.simulate_keystrokes("tab space enter");
            cx.update(|_, app| {
                let Phase::Bindings(form) = &studio.read(app).picker.as_ref().unwrap().phase else {
                    panic!("{action}: expected the live binding form");
                };
                assert!(form.values_there().contains(destination));
                assert!(form.list_open(), "{action}: the list of existing values");
            });
            cx.simulate_keystrokes("q enter");
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(300));
            cx.run_until_parked();
        }
        cx.simulate_keystrokes("tab");
        // The way back stands in the head, before the first field.
        for (key, expected, label) in [
            ("tab", &cancel, "Cancel"),
            ("tab", &add, "Add"),
            ("tab", &back, "Back"),
            ("shift-tab", &add, "Add"),
        ] {
            cx.simulate_keystrokes(key);
            cx.update(|w, c| {
                let s = studio.read(c);
                let picker = s.picker.as_ref().expect("same live Insert configuration");
                assert!(picker.cancel == cancel && picker.submit == add);
                assert!(
                    expected.is_rendered(w) && expected.is_focused(w),
                    "{action}: keyboard must reach the rendered {label}"
                );
                let d = s.document.editable().unwrap();
                assert_eq!((d.workflow_bytes(), d.editor().undo_depth()), before);
            });
        }
        cx.simulate_keystrokes("enter");
    }

    #[gpui::test]
    fn declared_local_list_is_the_exact_existing_split_output_and_round_trips(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(800.), px(600.)));
        activate_variable_keyboard_window(cx);
        let (before_body, before_variables) = studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            (
                d.document().body().to_vec(),
                d.document().variables().to_vec(),
            )
        });
        cx.simulate_keystrokes(
            "ctrl-k v a r i a b l e s enter p a r t s tab tab tab tab right enter tab tab tab",
        );
        activate_plain_local_add(&studio, cx, Scalar::List);
        let list = studio.read_with(cx, |s, _| {
            assert!(s.variables.is_none());
            let d = s.document.editable().unwrap();
            assert_eq!(d.editor().undo_depth(), 1);
            assert_eq!(d.document().body(), before_body);
            let declaration = d.document().variables().last().unwrap();
            assert_eq!(
                (declaration.scope, declaration.ty),
                (Scope::Local, Scalar::List)
            );
            assert_eq!(declaration.name, "parts");
            declaration.id.clone()
        });

        cx.simulate_keystrokes("a");
        cx.simulate_input("text.split");
        studio.read_with(cx, |s, app| {
            assert_eq!(
                s.picker
                    .as_ref()
                    .and_then(|p| p.available(app))
                    .map(|entry| (entry.id, entry.version)),
                Some(("text.split", 1))
            );
        });
        cx.simulate_keystrokes("enter");
        cx.simulate_input("Đơn/007//");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("/");
        // The result starts as a value of its own. This is the way to the List
        // that is there already.
        cx.simulate_keystrokes("tab tab space");
        cx.run_until_parked();
        // This is the first existing List choice, not the create-local option.
        add_with_existing_local_output(&studio, cx, "text.split", None);
        let (saved, wire) = studio.read_with(cx, |s, _| {
            assert!(s.no_open_form());
            let d = s.document.editable().unwrap();
            assert_eq!(d.editor().undo_depth(), 2);
            assert_eq!(d.document().variables().len(), before_variables.len() + 1);
            let Some(Node::Action {
                action: step @ Action::Catalog(action),
                ..
            }) = d.selected_node()
            else {
                panic!("expected the inserted Split")
            };
            assert_eq!((step.id(), step.version()), ("text.split", 1));
            assert_eq!(
                action.bindings().inputs["text"],
                Input::Text("Đơn/007//".into())
            );
            assert_eq!(
                action.bindings().inputs["delimiter"],
                Input::Text("/".into())
            );
            assert_eq!(action.bindings().outputs["parts"], list);
            (d.document().clone(), d.workflow_bytes())
        });
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("local-list.lwflow");
        cx.simulate_keystrokes("ctrl-shift-s");
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| Some(path.clone()));
        cx.run_until_parked();
        assert_eq!(std::fs::read(&path).unwrap(), wire);
        studio.read_with(cx, |s, _| {
            assert!(!s.document.editable().unwrap().is_dirty())
        });

        cx.simulate_keystrokes("ctrl-z");
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.editor().undo_depth(), 1);
            assert_eq!(d.document().body(), before_body);
            assert!(d.document().variables().iter().any(|v| v.id == list));
        });
        cx.simulate_keystrokes("ctrl-z");
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.editor().undo_depth(), 0);
            assert_eq!(d.document().variables(), before_variables);
        });

        cx.simulate_keystrokes("ctrl-o");
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        cx.run_until_parked();
        assert!(
            cx.has_pending_prompt(),
            "Undo after saving leaves a dirty draft"
        );
        cx.simulate_prompt_answer("Don't save");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.document(), &saved);
            assert_eq!(d.workflow_bytes(), wire);
            assert_eq!(d.editor().undo_depth(), 0);
            assert!(!d.is_dirty());
        });
        assert_eq!(std::fs::read(path).unwrap(), wire);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn compact_local_error_keeps_real_add_and_cancel_reachable(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(352.), px(320.)));
        studio.update_in(cx, |s, w, app| {
            s.locale = Locale::Vi;
            s.apply_theme(true, app);
            w.focus(&s.search_trigger, app);
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            test.run_until_parked();
            test.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        };
        let click_footer = |test: &mut gpui::VisualTestContext, id: &'static str| {
            settle(test);
            let dialog = test.debug_bounds("local-variables").unwrap();
            let button = test.debug_bounds(id).unwrap();
            assert!(
                button.left() >= dialog.left()
                    && button.top() >= dialog.top()
                    && button.right() <= dialog.right()
                    && button.bottom() <= dialog.bottom(),
                "{id}: {button:?} must fit in compact Local Variables {dialog:?}"
            );
            test.simulate_click(button.center(), Modifiers::default());
            settle(test);
        };
        let open = |test: &mut gpui::VisualTestContext| {
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            settle(test);
        };
        let snapshot = |s: &Studio, _: &gpui::App| {
            let d = s.document.editable().unwrap();
            (d.workflow_bytes(), d.editor().undo_depth(), d.is_dirty())
        };
        let before = studio.read_with(cx, snapshot);
        let revision = studio.read_with(cx, |s, _| {
            s.document.editable().unwrap().document().revision()
        });
        open(cx);
        cx.simulate_input("result");
        cx.simulate_keystrokes("enter");
        assert_eq!(
            studio.read_with(cx, |s, _| s.variables.as_ref().unwrap().error),
            Some("Dùng tên duy nhất và không chứa ký tự điều khiển.")
        );
        click_footer(cx, "add-variable");
        assert_eq!(studio.read_with(cx, snapshot), before);
        click_footer(cx, "cancel-variable");
        cx.update(|w, app| {
            let s = studio.read(app);
            assert!(s.variables.is_none() && s.search_trigger.is_focused(w));
            assert_eq!(snapshot(s, app), before);
        });

        open(cx);
        cx.simulate_input("compact test local");
        click_footer(cx, "add-variable");
        cx.update(|w, app| {
            let s = studio.read(app);
            let d = s.document.editable().unwrap();
            assert!(s.variables.is_none() && s.search_trigger.is_focused(w));
            assert_eq!(d.editor().undo_depth(), before.1 + 1);
            assert_eq!(d.document().revision(), revision + 1);
            assert!(d.document().variables().iter().any(|v| {
                v.scope == Scope::Local && v.ty == Scalar::Text && &*v.name == "compact test local"
            }));
        });
        cx.simulate_keystrokes("ctrl-z");
        let undone_revision = studio.read_with(cx, |s, _| {
            s.document.editable().unwrap().document().revision()
        });
        // Editor Undo publishes a new revision. Require every other wire
        // byte, including ordering and formatting, to return to the baseline.
        assert_eq!(undone_revision, revision + 2);
        let (mut expected_wire, undo_depth, dirty) = before;
        let field = b"\n  \"revision\": ";
        let mut matches = expected_wire
            .windows(field.len())
            .enumerate()
            .filter_map(|(i, window)| (window == field).then_some(i + field.len()));
        let start = matches.next().expect("canonical top-level wire revision");
        assert_eq!(matches.next(), None);
        let old_revision = revision.to_string();
        let end = start + old_revision.len();
        assert_eq!(&expected_wire[start..end], old_revision.as_bytes());
        assert_eq!(&expected_wire[end..end + 2], b",\n");
        drop(expected_wire.splice(start..end, undone_revision.to_string().bytes()));
        assert_eq!(
            studio.read_with(cx, snapshot),
            (expected_wire, undo_depth, dirty)
        );
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn the_dialog_keeps_an_inert_workbench_behind_it(cx: &mut TestAppContext) {
        cx.update(|cx| {
            super::super::bind_keys(cx);
            crate::input::bind_keys(cx);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(1320.), px(820.)));
        cx.run_until_parked();
        let node = "designer-scroll";
        let behind = cx.debug_bounds(node).unwrap();
        let state = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.selected.clone(),
                draft.view == super::super::View::Flowchart,
            )
        };
        let before = studio.read_with(cx, |s, _| state(s));
        studio.update_in(cx, |s, w, c| s.open_variables(w, c));
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds(node), Some(behind));
        let dialog = cx.debug_bounds("local-variables").unwrap();
        assert_eq!(dialog.left(), px(120.));
        assert_eq!(dialog.right(), px(1200.));
        assert_eq!(dialog.size.height, px(700.));
        // Neither the pointer nor a workbench shortcut goes through.
        let search = studio.read_with(cx, |s, c| s.library_search.focus_handle(c));
        for at in [
            behind.center(),
            gpui::point(px(60.), px(180.)),
            gpui::point(px(1260.), px(180.)),
            gpui::point(px(400.), px(130.)),
        ] {
            cx.simulate_click(at, Modifiers::default());
        }
        cx.simulate_keystrokes("alt-2 ctrl-z ctrl-k f5");
        cx.run_until_parked();
        // Panning and zooming listen on the window, so they need their own refusal.
        let (canvas, pose) = cx.update(|_, c| {
            let s = studio.read(c);
            (s.scroll.bounds(), (s.camera, s.scroll.offset()))
        });
        for at in [
            canvas.center(),
            canvas.origin + gpui::point(px(12.), px(12.)),
        ] {
            let to = at + gpui::point(px(30.), px(20.));
            cx.simulate_mouse_down(at, gpui::MouseButton::Middle, Modifiers::default());
            cx.simulate_mouse_move(to, gpui::MouseButton::Middle, Modifiers::default());
            cx.simulate_mouse_up(to, gpui::MouseButton::Middle, Modifiers::default());
            cx.simulate_event(gpui::ScrollEvent {
                position: at,
                modifiers: Modifiers::control(),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(80.))),
                ..Default::default()
            });
            cx.run_until_parked();
        }
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!((s.camera, s.scroll.offset()) == pose, "the camera moved");
            // A click may move focus inside the dialog, never out of it.
            assert!(w.focused(c).is_some() && !s.focus.is_focused(w));
        });
        cx.simulate_keystrokes("ctrl-z delete ctrl-d alt-down");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert_eq!(state(s), before);
            assert!(s.variables.is_some() && s.palette.is_none() && s.test_panel.is_none());
            assert!(!search.is_focused(w));
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(studio.read_with(cx, |s, _| s.variables.is_none()));
        assert_eq!(cx.debug_bounds(node), Some(behind));
    }

    #[gpui::test]
    fn local_variables_keyboard_output_and_undo(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::ui::init_studio_kit(cx);
            super::super::bind_keys(cx);
            crate::input::bind_keys(cx);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(352.), px(320.)));
        studio.update_in(cx, |studio, window, cx| {
            studio.locale = Locale::Vi;
            window.focus(&studio.search_trigger, cx);
        });
        cx.simulate_keystrokes("ctrl-k v a r i a b l e s enter");
        cx.simulate_keystrokes("enter");
        studio.read_with(cx, |studio, _| {
            assert_eq!(
                studio.variables.as_ref().unwrap().error,
                Some("Nhập tên mục dữ liệu.")
            );
            assert!(!studio.document.editable().unwrap().is_dirty());
        });
        cx.simulate_keystrokes("r e s u l t enter");
        studio.read_with(cx, |studio, _| {
            assert_eq!(
                studio.variables.as_ref().unwrap().error,
                Some("Dùng tên duy nhất và không chứa ký tự điều khiển.")
            );
            assert_eq!(studio.document.editable().unwrap().editor().undo_depth(), 0);
        });
        #[cfg(debug_assertions)]
        {
            let dialog = cx.debug_bounds("local-variables").unwrap();
            assert!(dialog.left() >= px(0.) && dialog.right() <= px(352.));
            assert!(dialog.top() >= px(0.) && dialog.bottom() <= px(320.));
            for id in ["cancel-variable", "add-variable"] {
                let button = cx.debug_bounds(id).unwrap();
                assert!(button.left() >= dialog.left() && button.right() <= dialog.right());
                assert!(button.bottom() <= dialog.bottom());
            }
        }
        // The exact duplicate's recovery control now precedes the two
        // scope controls on the reverse route to ordinary Add.
        cx.simulate_keystrokes("shift-tab");
        cx.update(|w, c| {
            let s = studio.read(c);
            let form = s.variables.as_ref().unwrap();
            let (_, receipt) = s.live_duplicate_declaration(form, c).unwrap();
            assert_eq!(receipt.target.as_str(), "file_result");
            assert!(receipt.focus.is_rendered(w) && receipt.focus.is_focused(w));
            assert!(!form.add_inspect.is_rendered(w));
        });
        for index in [1, 0] {
            cx.simulate_keystrokes("shift-tab");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert!(form.scopes[index].is_rendered(w) && form.scopes[index].is_focused(w));
            });
        }
        cx.simulate_keystrokes("shift-tab");
        cx.update(|w, c| {
            let form = studio.read(c).variables.as_ref().unwrap();
            assert!(form.add.is_rendered(w) && form.add.is_focused(w));
        });
        cx.simulate_keystrokes("tab escape");
        cx.update(|window, cx| {
            let studio = studio.read(cx);
            assert!(studio.variables.is_none() && studio.search_trigger.is_focused(window));
            assert!(!studio.document.editable().unwrap().is_dirty());
            let workspace_focus = studio.focus.clone();
            window.focus(&workspace_focus, cx);
        });
        cx.simulate_resize(size(px(640.), px(430.)));

        for (type_keys, ty, search_keys, field_keys, action, output) in [
            (
                Some("tab space"),
                Scalar::Boolean,
                "a e x i s t s",
                "x tab tab",
                "file.exists",
                "exists",
            ),
            (
                None,
                Scalar::Text,
                "a r e a d",
                "x tab tab tab",
                "file.read_text",
                "text",
            ),
            (
                Some("tab tab tab space"),
                Scalar::DataTable,
                "a c s v",
                "",
                "csv.read",
                "table",
            ),
        ] {
            studio.update_in(cx, |studio, window, cx| studio.open_variables(window, cx));
            cx.simulate_keystrokes("q a");
            if let Some(keys) = type_keys {
                cx.simulate_keystrokes(keys);
                let remaining = if ty == Scalar::Boolean {
                    "tab tab tab tab tab"
                } else {
                    "tab tab tab"
                };
                cx.simulate_keystrokes(remaining);
                // The old counts passed Cancel and landed on Add + view.
                // Verify each distinct action before invoking ordinary Add.
                cx.update(|w, c| {
                    let form = studio.read(c).variables.as_ref().unwrap();
                    assert_eq!((form.scope, form.ty), (Scope::Local, ty));
                    assert!(
                        form.cancel.is_rendered(w) && form.cancel.is_focused(w),
                        "{ty:?} keyboard route must reach painted Cancel before either Add"
                    );
                });
                cx.simulate_keystrokes("tab");
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let form = s.variables.as_ref().unwrap();
                    assert!(form.add_inspect.is_rendered(w) && form.add_inspect.is_focused(w));
                    assert!(s.binding_lens.is_none());
                    assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
                });
                cx.simulate_keystrokes("tab");
            }
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!(form.ty, ty);
                assert!(if type_keys.is_some() {
                    form.add.is_rendered(w) && form.add.is_focused(w)
                } else {
                    form.name.focus_handle(c).is_focused(w)
                });
            });
            cx.simulate_keystrokes("enter");
            let id = studio.read_with(cx, |studio, _| {
                assert!(studio.variables.is_none());
                let draft = studio.document.editable().unwrap();
                assert_eq!(draft.editor().undo_depth(), 1);
                let variable = draft.document().variables().last().unwrap();
                assert_eq!(
                    (&*variable.name, variable.scope, variable.ty),
                    ("qa", Scope::Local, ty)
                );
                variable.id.clone()
            });

            cx.simulate_keystrokes(search_keys);
            studio.read_with(cx, |s, app| {
                let entry = s.picker.as_ref().and_then(|p| p.available(app)).unwrap();
                assert_eq!((entry.id, entry.version), (action, 1));
            });
            cx.simulate_keystrokes("enter");
            // The first matching variable comes from the sample. Select the new one by ID.
            if action == "csv.read" {
                use crate::studio::table_form::{Open, presses};
                cx.simulate_input(presses::SOME_FILE);
                cx.update(|w, _| w.activate_window());
                presses::choose(&studio, cx, Open::Result(0), 1);
                let add = studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().submit.clone());
                cx.update(|w, c| w.focus(&add, c));
                cx.run_until_parked();
                cx.simulate_keystrokes("enter");
            } else {
                cx.simulate_keystrokes(field_keys);
                activate_variable_keyboard_window(cx);
                add_with_existing_local_output(&studio, cx, action, Some(&id));
            }
            studio.read_with(cx, |studio, _| {
                assert!(
                    studio.no_open_form(),
                    "{action} {:?}",
                    studio.picker.as_ref().map(|p| p.error)
                );
                let draft = studio.document.editable().unwrap();
                assert_eq!(draft.editor().undo_depth(), 2);
                let Some(Node::Action {
                    action: step @ Action::Catalog(catalog),
                    ..
                }) = draft.selected_node()
                else {
                    panic!("expected the inserted file action");
                };
                assert_eq!((step.id(), step.version()), (action, 1));
                assert_eq!(catalog.bindings().outputs[output], id);

                // Round-trip the binding without changing the active draft's save point.
                use lensweft_editor::workflow::{OpenedWorkflow, decode};
                let OpenedWorkflow::Editable(mut copy) = decode(&draft.workflow_bytes()).unwrap()
                else {
                    panic!("expected an editable local binding");
                };
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("local.lwflow");
                copy.save_as(&path).unwrap();
                let reopened = crate::model::Document::open(path).unwrap();
                assert_eq!(reopened.editable().unwrap().document(), draft.document());
            });
            cx.simulate_keystrokes("ctrl-z");
            studio.read_with(cx, |studio, _| {
                let draft = studio.document.editable().unwrap();
                assert_eq!(draft.editor().undo_depth(), 1);
                assert!(
                    draft
                        .document()
                        .variables()
                        .iter()
                        .any(|variable| variable.id == id)
                );
            });
            cx.simulate_keystrokes("ctrl-z");
            studio.read_with(cx, |studio, _| {
                let draft = studio.document.editable().unwrap();
                assert_eq!(draft.editor().undo_depth(), 0);
                assert!(!draft.is_dirty());
                assert!(
                    !draft
                        .document()
                        .variables()
                        .iter()
                        .any(|variable| variable.id == id)
                );
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn variables_find_selects_exact_metadata_without_discarding_authoring(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            test.run_until_parked();
            test.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1000.), px(700.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let OpenedWorkflow::Editable(doc) =
                decode(include_bytes!("../samples/typed-provenance.lwflow")).unwrap()
            else {
                panic!("SETUP: authorable typed fixture");
            };
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    super::super::Document::Editable(Box::new(super::super::Draft::new(doc))),
                    "fixture",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let state = |s: &Studio, _: &gpui::App| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.is_dirty(),
                )
            };
            let before = studio.read_with(test, state);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            settle(test);
            test.simulate_input("unfinished declaration");
            test.simulate_keystrokes("ctrl-f");
            settle(test);
            assert!(
                test.debug_bounds("variables-find-dialog").is_some(),
                "Variables must offer its own metadata Find"
            );
            test.simulate_input("src");
            settle(test);
            assert!(
                test.debug_bounds("variables-find-empty").is_some(),
                "an Input-only ID must not appear in the current Local scope"
            );
            test.simulate_keystrokes("ctrl-a");
            test.simulate_input("LOCAL");
            settle(test);
            let row = test.debug_bounds("variables-find-row-0").unwrap();
            let view = test.debug_bounds("variables-find-dialog").unwrap();
            assert!(view.contains(&row.center()));
            if locale == Locale::En {
                test.simulate_keystrokes("enter");
            } else {
                test.simulate_click(row.center(), Modifiers::default());
            }
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert!(form.list.is_focused(w) && s.binding_lens.is_none());
                assert_eq!(form.name.read(app).value(), "unfinished declaration");
                let found = s
                    .document
                    .editable()
                    .unwrap()
                    .document()
                    .variables()
                    .iter()
                    .filter(|row| row.scope == Scope::Local)
                    .nth(form.selected)
                    .unwrap();
                assert_eq!(found.id.as_str(), "local");
                assert_eq!(state(s, app), before);
            });
            assert!(test.debug_bounds("variables-find-dialog").is_none());

            test.simulate_keystrokes("ctrl-f");
            settle(test);
            test.simulate_input("Result");
            test.simulate_keystrokes("escape");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert!(form.list.is_focused(w) && s.binding_lens.is_none());
                assert_eq!(form.name.read(app).value(), "unfinished declaration");
                assert_eq!(state(s, app), before);
            });
            assert!(test.debug_bounds("variables-find-dialog").is_none());
            test.simulate_keystrokes("escape");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                assert!(s.variables.is_none() && s.search_trigger.is_focused(w));
                assert_eq!(state(s, app), before);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn variables_find_refuses_retired_queries_without_losing_recovery_or_scope_bookmarks(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        let mut wire: serde_json::Value =
            serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
        wire["variables"].as_array_mut().unwrap().extend([
            serde_json::json!({"id":"find_other_local","name":"Other local","scope":"local","type":"Text"}),
            serde_json::json!({"id":"find_other_input","name":"Other input","scope":"input","type":"Text"}),
        ]);
        let OpenedWorkflow::Editable(doc) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("SETUP: editable exact typed fixture");
        };
        let (studio, test) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
        test.simulate_resize(size(px(352.), px(320.)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, app| {
            s.locale = Locale::Vi;
            s.apply_theme(true, app);
            s.replace_document(
                super::super::Document::Editable(Box::new(super::super::Draft::new(doc))),
                "fixture",
                w,
                app,
            );
            w.focus(&s.search_trigger, app);
            w.activate_window();
        });
        let state = |s: &Studio, _: &gpui::App| {
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.is_dirty(),
                draft.selected.clone(),
                draft.editor().undo_depth(),
            )
        };
        let before = studio.read_with(test, state);
        let selected = |s: &Studio, role| {
            let form = s.variables.as_ref().unwrap();
            assert_eq!(form.scope, role);
            s.document
                .editable()
                .unwrap()
                .document()
                .variables()
                .iter()
                .filter(|row| row.scope == role)
                .nth(form.selected)
                .unwrap()
                .id
                .clone()
        };
        test.simulate_keystrokes("ctrl-k");
        test.simulate_input("view.variables");
        test.simulate_keystrokes("enter tab tab tab tab tab end alt-i");
        settle(test);
        assert_eq!(
            studio
                .read_with(test, |s, _| selected(s, Scope::Input))
                .as_str(),
            "src"
        );
        let unfinished = "  OTHER INPUT  ";
        test.simulate_input(unfinished);
        test.simulate_keystrokes("enter");
        settle(test);
        assert!(test.debug_bounds("variable-select-existing").is_some());
        let trigger = test.debug_bounds("variables-find-trigger").unwrap();
        test.simulate_click(trigger.center(), Modifiers::default());
        settle(test);
        assert!(test.debug_bounds("variables-find-dialog").is_some());

        test.simulate_input("find_other_input");
        settle(test);
        let (from, retired) = studio.read_with(test, |s, app| {
            let find = s.variables.as_ref().unwrap().find.as_ref().unwrap();
            (find.query.focus_handle(app), Rc::clone(&find.query_visit))
        });
        test.simulate_keystrokes("ctrl-a");
        test.simulate_input("find_other_local");
        settle(test);
        assert!(test.debug_bounds("variables-find-empty").is_some());
        test.simulate_keystrokes("ctrl-a");
        test.simulate_input("find_other_input");
        settle(test);
        let target = Id::new("find_other_input").unwrap();
        studio.update_in(test, |s, w, app| {
            s.select_variables_find_hit(&from, &retired, "find_other_input", &target, w, app);
            assert!(s.variables.as_ref().unwrap().find.is_some());
            assert_eq!(selected(s, Scope::Input).as_str(), "src");
            assert_eq!(state(s, app), before);
        });
        test.simulate_keystrokes("escape");
        settle(test);
        assert!(test.debug_bounds("variable-select-existing").is_some());
        studio.read_with(test, |s, app| {
            let form = s.variables.as_ref().unwrap();
            assert!(form.find.is_none() && s.binding_lens.is_none());
            assert_eq!(form.name.read(app).value(), unfinished);
            assert_eq!(state(s, app), before);
        });

        test.simulate_keystrokes("alt-l");
        settle(test);
        assert_eq!(
            studio
                .read_with(test, |s, _| selected(s, Scope::Local))
                .as_str(),
            "find_other_local"
        );
        test.simulate_keystrokes("alt-i ctrl-f");
        settle(test);
        test.simulate_input("find_other_input");
        settle(test);
        studio.update_in(test, |s, w, app| {
            let current = Rc::clone(
                &s.variables
                    .as_ref()
                    .unwrap()
                    .find
                    .as_ref()
                    .unwrap()
                    .query_visit,
            );
            s.select_variables_find_hit(&from, &current, "find_other_input", &target, w, app);
            assert!(s.variables.as_ref().unwrap().find.is_some());
            assert_eq!(selected(s, Scope::Input).as_str(), "src");
        });
        test.simulate_keystrokes("enter");
        settle(test);
        test.update(|w, app| {
            let s = studio.read(app);
            let form = s.variables.as_ref().unwrap();
            assert!(form.find.is_none() && form.list.is_focused(w) && s.binding_lens.is_none());
            assert_eq!(selected(s, Scope::Input), target);
            assert_eq!(form.name.read(app).value(), unfinished);
            assert_eq!(state(s, app), before);
        });
        test.simulate_keystrokes("alt-l alt-i");
        settle(test);
        assert_eq!(
            studio.read_with(test, |s, _| selected(s, Scope::Input)),
            target
        );
        assert!(test.debug_bounds("variable-select-existing").is_none());
        assert_eq!(studio.read_with(test, state), before);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn variables_find_reviews_structured_uses_in_kit_without_opening_steps(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let fixture = br#"{
            "schema_version":1,"workflow_id":"find_kit_uses","name":"Authored Record",
            "revision":11,"resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[
                {"id":"table","name":"Lookup source","type":"DataTable","scope":"input"},
                {"id":"key","name":"Lookup key","type":"Record","scope":"input"},
                {"id":"decoy","name":"Other Record","type":"Record","scope":"local"},
                {"id":"picked","name":"Picked Record","type":"Record","scope":"local"}
            ],
            "body":[
                {"id":"first","kind":"action","action":"data.lookup","version":1,
                 "inputs":{"table":{"kind":"variable","id":"table"},"key":{"kind":"variable","id":"key"}},
                 "outputs":{"record":"picked"}},
                {"id":"second","kind":"action","action":"data.lookup","version":1,
                 "inputs":{"table":{"kind":"variable","id":"table"},"key":{"kind":"variable","id":"key"}},
                 "outputs":{"record":"picked"}}
            ]
        }"#;
        let settle = |test: &mut gpui::VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let OpenedWorkflow::Editable(decoded) = decode(fixture).unwrap() else {
                panic!("valid synthetic Lookup declarations");
            };
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    super::super::Document::Editable(Box::new(super::super::Draft::new(decoded))),
                    "fixture",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
                app.write_to_clipboard(gpui::ClipboardItem::new_string("unchanged".into()));
            });
            let snapshot = |s: &Studio, _: &gpui::App| {
                let draft = s.document.editable().unwrap();
                let form = s.variables.as_ref().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.selected.clone(),
                    draft.editor().history_state(),
                    draft.is_dirty(),
                    form.selected,
                    form.scope_selection.clone(),
                )
            };
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            settle(test);
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-f");
            test.simulate_input("picked");
            settle(test);
            let (search, original_query_visit) = studio.read_with(test, |s, app| {
                let find = s.variables.as_ref().unwrap().find.as_ref().unwrap();
                assert_eq!(find.query.read(app).value(), "picked");
                (find.query.focus_handle(app), Rc::clone(&find.query_visit))
            });
            test.simulate_keystrokes("alt-enter");
            settle(test);
            let opener = test
                .debug_bounds("binding-lens-open-table")
                .expect("VARIABLES_FIND_PASSIVE_KIT_TABLE_MISSING");
            let dialog = test.debug_bounds("binding-lens-dialog").unwrap();
            assert!(dialog.contains(&opener.center()) && opener.bottom() <= dialog.bottom());
            if locale == Locale::En {
                test.simulate_keystrokes("tab enter");
            } else {
                test.simulate_click(opener.center(), Modifiers::default());
            }
            settle(test);
            test.simulate_keystrokes("end enter ctrl-c");
            settle(test);
            assert!(test.debug_bounds("binding-use-table-dialog").is_some());
            assert!(
                test.debug_bounds("inspection-authored-use-detail")
                    .is_some()
            );
            assert!(test.debug_bounds("binding-use-table-reveal").is_none());
            assert!(test.debug_bounds("binding-use-table-open-step").is_none());
            test.update(|w, app| {
                let s = studio.read(app);
                let accessibility: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(
                    accessibility["nodes"]
                        .as_object()
                        .unwrap()
                        .values()
                        .any(|node| node["aria"]["label"]
                            .as_str()
                            .is_some_and(|label| label.contains(" #2 ·")))
                );
                assert_eq!(snapshot(s, app), before);
                assert_eq!(
                    app.read_from_clipboard().unwrap().text().unwrap(),
                    "unchanged"
                );
            });
            test.simulate_keystrokes("escape");
            settle(test);
            assert!(test.debug_bounds("binding-use-table-dialog").is_none());
            assert!(test.debug_bounds("binding-lens-dialog").is_some());
            assert!(test.debug_bounds("variables-find-dialog").is_none());
            test.simulate_keystrokes("escape");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                let find = form.find.as_ref().unwrap();
                assert!(s.binding_lens.is_none() && search.is_focused(w));
                assert_eq!(find.query.focus_handle(app), search);
                assert_eq!(find.query.read(app).value(), "picked");
                assert!(Rc::ptr_eq(&find.query_visit, &original_query_visit));
                assert_eq!(find.selected, 0);
                assert_eq!(snapshot(s, app), before);
            });

            // Retiring the parked result receipt while the table is visible
            // must retire its rows before it can be reopened or navigated.
            test.simulate_keystrokes("alt-enter");
            settle(test);
            test.simulate_keystrokes("tab enter end");
            settle(test);
            assert!(
                test.debug_bounds("inspection-authored-use-detail")
                    .is_some()
            );
            studio.update_in(test, |s, _, app| {
                let find = s.variables.as_mut().unwrap().find.as_mut().unwrap();
                find.query_visit = Rc::new(());
                app.notify();
            });
            settle(test);
            assert!(
                test.debug_bounds("inspection-authored-use-detail")
                    .is_none()
            );
            assert!(
                test.debug_bounds("binding-use-table-source-toggle")
                    .is_none()
            );
            test.simulate_keystrokes("escape escape");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert!(s.binding_lens.is_none() && form.find.is_none());
                assert!(form.name.focus_handle(app).is_focused(w));
                assert_eq!(snapshot(s, app), before);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn variables_find_passively_reviews_exact_authored_uses_and_preserves_the_visit(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1000.), px(700.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let mut wire: serde_json::Value =
                serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
            wire["variables"].as_array_mut().unwrap().insert(
                2,
                serde_json::json!({"id":"local_probe","name":"Local probe","scope":"local","type":"Text"}),
            );
            let OpenedWorkflow::Editable(doc) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("SETUP: editable exact typed fixture");
            };
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    super::super::Document::Editable(Box::new(super::super::Draft::new(doc))),
                    "fixture",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let saved = |s: &Studio, _: &gpui::App| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.is_dirty(),
                    draft.selected.clone(),
                    draft.editor().undo_depth(),
                    s.variables
                        .as_ref()
                        .map(|form| (form.selected, form.scope_selection.clone())),
                )
            };
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            settle(test);
            let before = studio.read_with(test, saved);
            test.simulate_input("unfinished");
            test.simulate_keystrokes("ctrl-f");
            settle(test);
            test.simulate_input("local");
            settle(test);
            assert!(
                test.debug_bounds("variables-find-inspect-blocked")
                    .is_some(),
                "Find must explain why the unfinished name prevents inspection"
            );
            assert!(test.debug_bounds("variables-find-inspect").is_none());
            test.simulate_keystrokes("alt-enter");
            settle(test);
            test.update(|_, app| {
                let s = studio.read(app);
                assert!(s.binding_lens.is_none());
                assert_eq!(
                    s.variables.as_ref().unwrap().name.read(app).value(),
                    "unfinished"
                );
                assert_eq!(saved(s, app), before);
            });
            test.simulate_keystrokes("escape");
            settle(test);
            test.simulate_keystrokes("ctrl-a backspace");
            settle(test);
            test.simulate_keystrokes("ctrl-f");
            settle(test);
            test.simulate_input("local");
            settle(test);
            let retired = studio.read_with(test, |s, app| {
                s.variables_find_inspect_offer(s.variables.as_ref().unwrap(), app)
                    .unwrap()
            });
            test.simulate_keystrokes("ctrl-a");
            test.simulate_input("local_probe");
            settle(test);
            test.simulate_keystrokes("ctrl-a");
            test.simulate_input("local");
            settle(test);
            studio.update_in(test, |s, w, app| {
                s.inspect_variables_find_hit(&retired, w, app);
                assert!(s.binding_lens.is_none());
            });
            test.simulate_keystrokes("down");
            settle(test);
            let inspect = test.debug_bounds("variables-find-inspect").unwrap();
            let finder = test.debug_bounds("variables-find-dialog").unwrap();
            assert!(finder.contains(&inspect.origin) && finder.contains(&inspect.bottom_right()));
            if locale == Locale::En {
                test.simulate_keystrokes("alt-enter");
            } else {
                test.simulate_click(inspect.center(), Modifiers::default());
            }
            settle(test);
            // The first search hit is the unused decoy; only the selected
            // exact Local is used by the authored Trim in this fixture.
            let authored = test.debug_bounds("binding-use-0").unwrap();
            assert!(test.debug_bounds("variables-find-dialog").is_none());
            studio.read_with(test, |s, app| assert_eq!(saved(s, app), before));
            test.simulate_keystrokes("enter");
            test.simulate_click(authored.center(), Modifiers::default());
            settle(test);
            assert!(
                test.debug_bounds("binding-use-0").is_some(),
                "passive Uses must not activate a Properties jump"
            );
            studio.read_with(test, |s, app| assert_eq!(saved(s, app), before));
            test.simulate_keystrokes("escape");
            settle(test);
            let find_state = |test: &mut gpui::VisualTestContext| {
                test.update(|w, app| {
                    let s = studio.read(app);
                    let f = s.variables.as_ref().unwrap().find.as_ref().unwrap();
                    assert!(s.binding_lens.is_none() && f.query.focus_handle(app).is_focused(w));
                    assert_eq!(f.query.read(app).value(), "local");
                    assert_eq!(f.selected, 1);
                    assert_eq!(saved(s, app), before);
                });
                assert!(test.debug_bounds("variables-find-row-1").is_some());
            };
            find_state(test);
            test.simulate_keystrokes("alt-enter");
            settle(test);
            let close = test.debug_bounds("binding-lens-close").unwrap();
            test.simulate_click(close.center(), Modifiers::default());
            settle(test);
            find_state(test);
            test.simulate_keystrokes("escape");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let f = s.variables.as_ref().unwrap();
                assert!(f.find.is_none() && f.name.focus_handle(app).is_focused(w));
                assert_eq!(saved(s, app), before);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn duplicate_local_declaration_recovers_exact_typed_row_without_changing_draft(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        let mut wire: serde_json::Value =
            serde_json::from_str(include_str!("../samples/typed-provenance.lwflow")).unwrap();
        let rows = wire["variables"].as_array_mut().unwrap();
        rows.extend((0..5).map(|i| {
            serde_json::json!({
                "id": format!("local_filler_{i}"),
                "name": format!("Local filler {i}"),
                "scope": "local",
                "type": "Text",
            })
        }));
        rows.extend([
            serde_json::json!({"id":"local_archive","name":"Local archive","scope":"local","type":"Record"}),
            serde_json::json!({"id":"input_foreign","name":"Foreign input","scope":"input","type":"FilePath"}),
        ]);
        let wire = serde_json::to_vec(&wire).unwrap();
        let typed = "  LOCAL ARCHIVE  ";

        for (locale, viewport) in [
            (Locale::En, size(px(1000.), px(700.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let OpenedWorkflow::Editable(doc) = decode(&wire).unwrap() else {
                panic!("SETUP: editable declarations");
            };
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    super::super::Document::Editable(Box::new(super::super::Draft::new(doc))),
                    "fixture",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let snapshot = |s: &Studio, _: &gpui::App| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.editor().undo_depth(),
                    draft.selected.clone(),
                    draft.is_dirty(),
                )
            };
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            settle(test);

            // Stage Boolean, but the refused name belongs to a Record;
            // recovering the declaration must not retype the staged choice.
            let choose = test.debug_bounds("variable-type-0").unwrap().center();
            test.simulate_click(choose, Modifiers::default());
            settle(test);
            let propose = |test: &mut gpui::VisualTestContext, name| {
                test.simulate_keystrokes("alt-l ctrl-a");
                test.simulate_input(name);
                test.simulate_keystrokes("enter");
                settle(test);
            };
            for refused in ["Result", "Foreign input"] {
                propose(test, refused);
                assert!(test.debug_bounds("variable-select-existing").is_none());
                assert_eq!(studio.read_with(test, snapshot), before);
            }
            propose(test, typed);
            let recover = test
                .debug_bounds("variable-select-existing")
                .expect("R3_LOCAL_DUPLICATE_RECOVERY_MISSING");
            let dialog = test.debug_bounds("local-variables").unwrap();
            let window = gpui::Bounds::new(gpui::point(px(0.), px(0.)), viewport);
            assert!(dialog.contains(&recover.origin) && dialog.contains(&recover.bottom_right()));
            assert!(window.contains(&recover.origin) && window.contains(&recover.bottom_right()));
            assert!(studio.read_with(test, |s, _| s.variables.as_ref().unwrap().error.is_some()));

            if locale == Locale::En {
                test.simulate_keystrokes("shift-tab");
                press_duplicate_recovery(test);
            } else {
                test.simulate_click(recover.center(), Modifiers::default());
            }
            settle(test);
            let aperture = test.debug_bounds("local-variable-list").unwrap();
            assert!(aperture.contains(&test.debug_bounds("variable-lens-6").unwrap().center()));
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert!(form.list.is_focused(w) && s.binding_lens.is_none());
                assert_eq!((form.scope, form.ty), (Scope::Local, Scalar::Boolean));
                assert_eq!(form.name.read(app).value(), typed);
                assert!(form.error.is_some());
                let declaration = s
                    .document
                    .editable()
                    .unwrap()
                    .document()
                    .variables()
                    .iter()
                    .filter(|row| row.scope == Scope::Local)
                    .nth(form.selected)
                    .unwrap();
                assert_eq!(
                    (declaration.id.as_str(), declaration.ty),
                    ("local_archive", Scalar::Record)
                );
                assert_eq!(snapshot(s, app), before);
            });
            test.simulate_keystrokes("alt-l ctrl-a");
            test.simulate_input("Replacement declaration");
            settle(test);
            assert!(test.debug_bounds("variable-select-existing").is_none());
            test.simulate_keystrokes("enter");
            settle(test);
            studio.read_with(test, |s, _| {
                assert!(s.variables.is_none());
                let draft = s.document.editable().unwrap();
                let added = draft.document().variables().last().unwrap();
                assert_eq!(
                    (&*added.name, added.scope, added.ty),
                    ("Replacement declaration", Scope::Local, Scalar::Boolean)
                );
                assert_eq!(draft.editor().undo_depth(), before.2 + 1);
            });
            test.simulate_keystrokes("ctrl-z");
            settle(test);
            studio.read_with(test, |s, _| {
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.editor().history_state(), before.1);
                assert_eq!(draft.editor().undo_depth(), before.2);
                assert!(
                    !draft
                        .document()
                        .variables()
                        .iter()
                        .any(|row| row.name == "Replacement declaration")
                );
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn workflow_input_browses_typed_choices_before_explicit_declaration(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        for (locale, viewport, authored_name) in [
            (Locale::En, size(px(1040.), px(680.)), "Source table"),
            (Locale::Vi, size(px(352.), px(320.)), "Bảng dữ liệu nguồn"),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let snapshot = |s: &Studio, _: &gpui::App| {
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.editor().undo_depth(),
                )
            };
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            settle(test);
            test.simulate_keystrokes("alt-i");
            settle(test);
            test.simulate_input(authored_name);
            test.simulate_keystrokes("tab");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert_eq!((form.scope, form.ty), (Scope::Input, Scalar::Text));
                assert!(form.types[0].is_focused(w), "SETUP: Tab reaches Input Text");
            });
            test.simulate_keystrokes("right");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert!(
                    form.types[1].is_focused(w),
                    "R3_INPUT_TYPE_ARROW_BROWSE_MISSING"
                );
                assert_eq!(form.ty, Scalar::Text, "browsing does not choose FilePath");
                assert_eq!(form.name.read(app).value(), authored_name);
                assert_eq!(snapshot(s, app), before);
            });
            let hint = test.debug_bounds("variable-type-navigation").unwrap();
            assert!(
                test.debug_bounds("local-variables")
                    .unwrap()
                    .contains(&hint.center())
            );

            for (key, index) in [("end", 6), ("left", 5), ("home", 0), ("right right", 2)] {
                test.simulate_keystrokes(key);
                settle(test);
                test.update(|w, app| {
                    let s = studio.read(app);
                    let form = s.variables.as_ref().unwrap();
                    assert!(form.types[index].is_focused(w));
                    assert_eq!(form.ty, Scalar::Text);
                    assert_eq!(snapshot(s, app), before);
                });
            }
            test.simulate_keystrokes("space alt-i alt-t");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert!(
                    form.types[2].is_focused(w),
                    "Alt+T goes to the staged DataTable"
                );
                assert_eq!((form.scope, form.ty), (Scope::Input, Scalar::DataTable));
                assert_eq!(form.name.read(app).value(), authored_name);
                assert_eq!(snapshot(s, app), before);
            });
            test.simulate_keystrokes("alt-i enter");
            settle(test);
            studio.read_with(test, |s, _| {
                assert!(s.variables.is_none());
                let draft = s.document.editable().unwrap();
                let added = draft.document().variables().last().unwrap();
                assert_eq!(
                    (&*added.name, added.scope, added.ty),
                    (authored_name, Scope::Input, Scalar::DataTable)
                );
                assert_eq!(draft.editor().undo_depth(), before.2 + 1);
            });
            test.simulate_keystrokes("ctrl-z");
            settle(test);
            studio.read_with(test, |s, _| {
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.editor().history_state(), before.1);
                assert_eq!(draft.editor().undo_depth(), before.2);
                assert!(
                    !draft
                        .document()
                        .variables()
                        .iter()
                        .any(|v| v.name == authored_name)
                );
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn variables_retires_superseded_name_alert_without_an_implicit_edit(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        for (locale, viewport, scope, correction) in [
            (
                Locale::En,
                size(px(1080.), px(700.)),
                Scope::Input,
                "New source",
            ),
            (
                Locale::Vi,
                size(px(352.), px(320.)),
                Scope::Local,
                "Giá trị mới",
            ),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let snapshot = |s: &Studio, _: &gpui::App| {
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.editor().undo_depth(),
                )
            };
            let before = studio.read_with(test, snapshot);
            let state = |test: &mut gpui::VisualTestContext, expected: Option<Msg>, name: &str| {
                test.update(|w, app| {
                    let s = studio.read(app);
                    let form = s.variables.as_ref().unwrap();
                    assert!(form.name.focus_handle(app).is_focused(w));
                    assert_eq!(form.scope, scope);
                    assert_eq!(form.name.read(app).value(), name);
                    let expected = expected.map(|msg| locale.label(msg));
                    assert_eq!(
                        form.error, expected,
                        "R3_VARIABLE_NAME_ALERT_STALE_AFTER_EDIT"
                    );
                    let ax: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    let labels: Vec<_> = ax["nodes"]
                        .as_object()
                        .unwrap()
                        .values()
                        .filter(|node| node["aria"]["role"] == "Alert")
                        .filter_map(|node| node["aria"]["label"].as_str())
                        .collect();
                    match expected {
                        Some(label) => assert!(labels.contains(&label)),
                        None => {
                            assert!(!labels.contains(&locale.label(Msg::VariableNameRequired)));
                            assert!(!labels.contains(&locale.label(Msg::VariableNameUnique)));
                        }
                    }
                    assert_eq!(snapshot(s, app), before);
                });
            };

            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            settle(test);
            if scope == Scope::Input {
                test.simulate_keystrokes("alt-i");
                settle(test);
            }
            test.simulate_keystrokes("enter");
            settle(test);
            state(test, Some(Msg::VariableNameRequired), "");
            test.simulate_input("  ");
            test.simulate_keystrokes("home end");
            settle(test);
            state(test, Some(Msg::VariableNameRequired), "  ");

            test.simulate_keystrokes("ctrl-a");
            test.simulate_input("Result");
            settle(test);
            state(test, None, "Result");
            test.simulate_keystrokes("enter");
            settle(test);
            state(test, Some(Msg::VariableNameUnique), "Result");
            test.simulate_keystrokes("ctrl-a");
            test.simulate_input("  RESULT  ");
            settle(test);
            state(test, Some(Msg::VariableNameUnique), "  RESULT  ");

            test.simulate_keystrokes("ctrl-a");
            test.simulate_input(correction);
            settle(test);
            state(test, None, correction);
            test.simulate_keystrokes("enter");
            settle(test);
            studio.read_with(test, |s, _| {
                assert!(s.variables.is_none());
                let d = s.document.editable().unwrap();
                let declaration = d.document().variables().last().unwrap();
                assert_eq!((&*declaration.name, declaration.scope), (correction, scope));
                assert_eq!(d.editor().undo_depth(), before.2 + 1);
            });
            test.simulate_keystrokes("ctrl-z");
            settle(test);
            studio.read_with(test, |s, _| {
                let d = s.document.editable().unwrap();
                assert_eq!(d.editor().history_state(), before.1);
                assert_eq!(d.editor().undo_depth(), before.2);
                assert!(
                    !d.document()
                        .variables()
                        .iter()
                        .any(|v| v.name == correction)
                );
            });
        }
    }

    #[gpui::test]
    fn native_input_boolean_integer_declarations_roundtrip_and_keep_local_refusal(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1024.), px(720.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let settle = |test: &mut gpui::VisualTestContext| {
                for _ in 0..3 {
                    test.run_until_parked();
                    test.update(|w, app| {
                        w.simulate_next_frame(app);
                        w.refresh();
                        w.draw(app).clear(app);
                    });
                }
            };
            let before = studio.read_with(test, |s, _| {
                let draft = s.document.editable().unwrap();
                (
                    draft.document().variables().to_vec(),
                    draft.document().body().to_vec(),
                    draft.editor().history_state(),
                    draft.editor().undo_depth(),
                )
            });
            for (ty, name, browse) in [
                (Scalar::Boolean, "flag_v35", "tab end left left"),
                (Scalar::Integer, "count_v35", "tab end left"),
                (Scalar::Date, "civil_date", "tab end"),
            ] {
                studio.update_in(test, |s, w, app| s.open_variables(w, app));
                test.simulate_keystrokes("alt-i");
                settle(test);
                test.simulate_input(name);
                test.simulate_keystrokes(browse);
                settle(test);
                test.update(|w, app| {
                    let s = studio.read(app);
                    let form = s.variables.as_ref().unwrap();
                    let index = form.kinds().iter().position(|kind| *kind == ty).unwrap();
                    assert!(form.types[index].is_rendered(w) && form.types[index].is_focused(w));
                    assert_eq!(form.ty, Scalar::Text, "browsing must not implicitly choose");
                    assert_eq!(form.name.read(app).value(), name);
                    assert_eq!(form.kinds(), &INPUT_TYPES);
                });
                test.simulate_keystrokes("space tab shift-tab");
                settle(test);
                test.update(|w, app| {
                    let form = studio.read(app).variables.as_ref().unwrap();
                    let index = form.kinds().iter().position(|kind| *kind == ty).unwrap();
                    assert!(
                        form.types[index].is_focused(w),
                        "reverse Tab restores staged type"
                    );
                    assert_eq!(form.ty, ty);
                });
                test.simulate_keystrokes("alt-l");
                settle(test);
                studio.read_with(test, |s, _| {
                    let form = s.variables.as_ref().unwrap();
                    assert_eq!(form.kinds(), &LOCAL_TYPES);
                    assert!(
                        !form.kinds().contains(&Scalar::Integer),
                        "this exact lower only authorizes Integer Workflow Inputs"
                    );
                    if ty == Scalar::Integer {
                        assert_ne!(form.ty, Scalar::Integer);
                    }
                });
                test.simulate_keystrokes("alt-i alt-t");
                settle(test);
                test.update(|w, app| {
                    let form = studio.read(app).variables.as_ref().unwrap();
                    let index = form.kinds().iter().position(|kind| *kind == ty).unwrap();
                    assert_eq!(form.ty, ty);
                    assert!(form.types[index].is_focused(w));
                    assert_eq!(form.name.read(app).value(), name);
                });
                test.simulate_keystrokes("alt-i enter");
                settle(test);
                studio.read_with(test, |s, _| {
                    assert!(s.variables.is_none());
                    let draft = s.document.editable().unwrap();
                    let created = draft.document().variables().last().unwrap();
                    assert_eq!(
                        (&*created.name, created.scope, created.ty),
                        (name, Scope::Input, ty)
                    );
                    assert_eq!(draft.document().body(), before.1);
                });
            }
            studio.read_with(test, |s, _| {
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.editor().undo_depth(), before.3 + 3);
                let OpenedWorkflow::Editable(cold) = decode(&draft.workflow_bytes()).unwrap()
                else {
                    panic!(
                        "canonical scalar Input declarations must remain editable on cold decode"
                    );
                };
                assert_eq!(
                    cold.editor().document().variables(),
                    draft.document().variables()
                );
                assert_eq!(cold.editor().document().body(), before.1);
            });
            studio.update_in(test, |s, w, app| s.open_variables(w, app));
            test.simulate_keystrokes("alt-i ctrl-f");
            settle(test);
            let integer = test.debug_bounds("variables-find-type-integer").unwrap();
            test.simulate_click(integer.center(), gpui::Modifiers::default());
            settle(test);
            studio.read_with(test, |s, _| {
                let find = s.variables.as_ref().unwrap().find.as_ref().unwrap();
                assert_eq!(find.scope, Scope::Input);
                assert_eq!(find.filter, Some(Scalar::Integer));
            });
            assert!(test.debug_bounds("variables-find-row-0").is_some());
            assert!(test.debug_bounds("variables-find-row-1").is_none());
            test.simulate_keystrokes("escape escape ctrl-z ctrl-z ctrl-z");
            settle(test);
            studio.read_with(test, |s, _| {
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.document().variables(), before.0);
                assert_eq!(draft.document().body(), before.1);
                assert_eq!(draft.editor().history_state(), before.2);
                assert_eq!(draft.editor().undo_depth(), before.3);
            });
        }
    }
}
