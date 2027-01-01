//! On-demand navigation only. The modal owns no mutable editor state, and
//! activation rechecks the current draft rather than trusting a rendered row.
use super::binding_lens_query::{
    BranchArm, BranchLocation, FieldOccurrenceBookmark, Lens, Origin, PairedField, inspect,
    inspect_declaration, inspect_in_origin_branch, inspect_lens_page, inspect_paired_field,
    inspectable_variable, paired_field,
};
#[path = "binding_lens_finder.rs"]
mod finder;
use super::variables::Variables;
use super::*;
use crate::inspection::{Inspection, Value};
use finder::{ParkedFind, UseFinder};
use gpui::{
    Element, GlobalElementId, InspectorElementId, LayoutId, Modifiers, ScrollAnchor, Subscription,
    accesskit::Node as AccessibleNode,
};
use lensweft_catalog::Role as FieldRole;
use lensweft_editor::{Scalar, Scope, Variable};
use std::cell::RefCell;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};

const AUTHORED_TABLE_LIMIT: usize = 8;

fn loop_label(lens: &Lens, locale: Locale) -> Option<String> {
    if lens.loops == 0 {
        return None;
    }
    // Editor restricts ForEach.items to List/DataTable and loop_locals() to Text.
    // The declaration view already lists each read of the collection as a step.
    let caption = match lens.variable.ty {
        Scalar::Text => {
            return Some(
                locale
                    .label(Msg::Source(
                        "Each item of a loop, inside that loop only",
                        "Từng phần tử của vòng lặp, chỉ dùng bên trong vòng lặp đó",
                    ))
                    .to_owned(),
            );
        }
        _ if matches!(lens.origin, Origin::Variables) => return None,
        Scalar::List => Msg::Source("Loops over this list", "Số vòng lặp qua danh sách này"),
        Scalar::DataTable => Msg::Source("Loops over this table", "Số vòng lặp qua bảng này"),
        _ => return None,
    };
    Some(format!("{}: {}", locale.label(caption), lens.loops))
}

struct UseTableRow {
    id: u64,
    ordinal: i64,
    action: &'static str,
    role: &'static str,
    field: &'static str,
}

fn authored_use_table_rows(lens: &Lens, locale: Locale, first: usize) -> Option<Vec<UseTableRow>> {
    if !matches!(
        lens.variable.ty,
        Scalar::DataTable | Scalar::List | Scalar::Record
    ) || first >= lens.uses.len()
    {
        return None;
    }
    let vi = locale == Locale::Vi;
    let mut seen = HashSet::new();
    lens.uses
        .iter()
        .skip(first)
        .take(AUTHORED_TABLE_LIMIT)
        .map(|usage| {
            let field = usage.entry.fields().nth(usage.field_index)?;
            let (canonical_role, role) = match (&field.role, vi) {
                (FieldRole::Input, false) => (0u8, "Source"),
                (FieldRole::Input, true) => (0u8, "Nguồn"),
                (FieldRole::Output, false) => (1u8, "Target"),
                (FieldRole::Output, true) => (1u8, "Đích"),
                _ => return None,
            };
            let mut stable = DefaultHasher::new();
            (
                usage.node.as_str(),
                usage.entry.id,
                usage.entry.version,
                canonical_role,
                field.key,
            )
                .hash(&mut stable);
            let id = stable.finish();
            // Never let a duplicate tuple or hash collision alias a painted row.
            if !seen.insert(id) {
                return None;
            }
            Some(UseTableRow {
                id,
                ordinal: i64::try_from(usage.ordinal).ok()?,
                action: locale.label(usage.entry.title),
                role,
                field: locale.label(crate::catalog::binding_label(usage.entry.id, field)?),
            })
        })
        .collect()
}

fn authored_use_table_selection(
    lens: &Lens,
    id: u64,
    locale: Locale,
    first: usize,
) -> Option<(usize, UseTableRow)> {
    authored_use_table_rows(lens, locale, first)?
        .into_iter()
        .enumerate()
        .find(|(_, row)| row.id == id)
        .map(|(offset, row)| (first + offset, row))
}

struct DeclarationDetails {
    uses: FocusHandle,
    origin: FocusHandle,
}

#[derive(Clone, Copy)]
enum UseTableNavigation {
    Reveal,
    RevealSource,
    OpenStep,
    OpenSourceStep,
}

// A remembered table selection is meaningful only while the surrounding
// use-list cursor is parked at the same position in this exact Lens visit.
struct UseTableBookmark {
    list_index: usize,
    first: usize,
    selected_id: u64,
}

struct UseTablePanel {
    table: Inspection,
    _watch_selection: Subscription,
    back: FocusHandle,
    source_toggle: FocusHandle,
    source_reveal: FocusHandle,
    source_open_step: FocusHandle,
    reveal: FocusHandle,
    open_step: FocusHandle,
    previous_segment: FocusHandle,
    next_segment: FocusHandle,
    show_source: bool,
    first: usize,
    shown: usize,
}

impl UseTablePanel {
    fn adjacent_segment(&self, next: bool, available: usize) -> Option<(usize, &FocusHandle)> {
        if self.show_source {
            return None;
        }
        if next {
            let first = self.first + AUTHORED_TABLE_LIMIT;
            (first < available).then_some((first, &self.next_segment))
        } else {
            Some((
                self.first.checked_sub(AUTHORED_TABLE_LIMIT)?,
                &self.previous_segment,
            ))
        }
    }
}

fn authored_use_headers(locale: Locale) -> [&'static str; 4] {
    if locale == Locale::Vi {
        ["Bước", "Hành động", "Vai trò", "Trường"]
    } else {
        ["Step", "Action", "Role", "Field"]
    }
}

fn authored_use_inspection(
    rows: &[UseTableRow],
    locale: Locale,
    w: &mut Window,
    cx: &mut App,
) -> Option<Inspection> {
    let headers = authored_use_headers(locale);
    let cells: Vec<_> = rows
        .iter()
        .map(|row| {
            [
                Value::Integer(row.ordinal),
                Value::Text(row.action),
                Value::Text(row.role),
                Value::Text(row.field),
            ]
        })
        .collect();
    let bounded: Vec<_> = rows
        .iter()
        .zip(&cells)
        .map(|(row, values)| (row.id, values.as_slice()))
        .collect();
    Inspection::for_authored_uses(&headers, &bounded, locale, w, cx)
}

// Type hints decorate existing, validated authoring references; they must
// never create a row or read a value. List is only a declared output here.
fn structured_hint(field: &lensweft_catalog::Field) -> Option<&'static str> {
    use lensweft_catalog::FieldType;
    match (&field.role, &field.ty) {
        (FieldRole::Input | FieldRole::Output, FieldType::DataTable) => Some("DataTable"),
        (FieldRole::Input | FieldRole::Output, FieldType::Record) => Some("Record"),
        (FieldRole::Output, FieldType::List) => Some("List"),
        _ => None,
    }
}

fn branch_location_label(locale: Locale, location: BranchLocation) -> String {
    let arm = |arm| {
        locale.label(match arm {
            BranchArm::Body => Msg::Source("Loop body", "Thân vòng lặp"),
            BranchArm::Then => Msg::Source("Yes", "Thì"),
            BranchArm::Else => Msg::Source("No", "Nếu không"),
            BranchArm::Try => crate::model::TRY_ARM,
            BranchArm::Catch => crate::model::CATCH_ARM,
        })
    };
    let nearest = arm(location.nearest);
    if let Some(enclosing) = location.enclosing {
        let depth = locale.label(Msg::Source("level", "cấp"));
        format!(
            "{} › {nearest} · {depth} {}",
            arm(enclosing),
            location.depth
        )
    } else if location.nearest == BranchArm::Body {
        nearest.to_owned()
    } else {
        let branch = locale.label(Msg::Source("Branch", "Nhánh"));
        format!("{branch} · {nearest}")
    }
}

#[derive(Clone, Default)]
struct FieldScopeOccurrences {
    current: Option<FieldOccurrenceBookmark>,
    counterpart: Option<FieldOccurrenceBookmark>,
}

#[derive(Clone)]
struct FieldVisit {
    expanded: bool,
    // This scope's current occurrence is Panel::selected. Pair navigation
    // also parks the counterpart and the two occurrences from its other scope.
    counterpart: Option<FieldOccurrenceBookmark>,
    other_scope: FieldScopeOccurrences,
    // Only an explicitly chosen widened Find occurrence can lend its own
    // previous branch row to an otherwise standalone scope transition.
    find_origin_branch: Option<FieldOccurrenceBookmark>,
}

impl FieldVisit {
    fn on_scope_change(&self, lens: &Lens, selected: usize, paired: bool) -> Self {
        Self {
            expanded: self.expanded,
            find_origin_branch: None,
            counterpart: paired
                .then(|| self.other_scope.counterpart.clone())
                .flatten(),
            other_scope: if paired {
                FieldScopeOccurrences {
                    // A cold first row is the default, not a user-selected
                    // occurrence to carry into a fresh scope.
                    current: (lens.page() != 0 || selected != 0)
                        .then(|| lens.bookmark_field_use(selected))
                        .flatten(),
                    counterpart: self.counterpart.clone(),
                }
            } else {
                FieldScopeOccurrences::default()
            },
        }
    }
}

fn resume_field_occurrence(
    draft: &Draft,
    lens: Lens,
    remembered: Option<&FieldOccurrenceBookmark>,
) -> Option<(Lens, usize)> {
    match remembered {
        Some(bookmark) => bookmark.restore(draft, &lens),
        None => Some((lens, 0)),
    }
}

#[derive(Clone, Copy)]
enum LensRow {
    Field(usize),
    Step(usize),
}

pub(super) struct Panel {
    lens: Lens,
    legacy_variable_list: bool,
    field_visit: Option<FieldVisit>,
    pin: DraftPin,
    declaration: String,
    // Only field handles can activate Properties. A read-only step can take
    // keyboard focus without changing the field index used by the table.
    rows: Vec<FocusHandle>,
    selected: usize,
    order: Vec<LensRow>,
    step_rows: Vec<FocusHandle>,
    selected_step: Option<usize>,
    close: FocusHandle,
    context_focus: FocusHandle,
    presentation_button: FocusHandle,
    declaration_button: FocusHandle,
    declaration_details: Option<DeclarationDetails>,
    _context_keys: Option<Subscription>,
    _context_focus_guard: Option<Subscription>,
    table_button: FocusHandle,
    find_button: FocusHandle,
    finder: Option<UseFinder>,
    parked_find: Option<ParkedFind>,
    resume_find: FocusHandle,
    branch_button: FocusHandle,
    previous_page: FocusHandle,
    next_page: FocusHandle,
    pair_button: FocusHandle,
    table: Option<UseTablePanel>,
    // Only a bounded bookmark survives Back; the table and its data are rebuilt.
    last_table_use: Option<UseTableBookmark>,
    scroll: ScrollHandle,
}

impl Panel {
    fn has_usage_pages(&self) -> bool {
        (matches!(&self.lens.origin, Origin::Field { .. }) || self.legacy_variable_list)
            && self.lens.pages() > 1
    }

    fn page_control(&self, next: bool) -> Option<&FocusHandle> {
        if !self.has_usage_pages() || self.table.is_some() {
            return None;
        }
        self.lens.adjacent_page(next)?;
        Some(if next {
            &self.next_page
        } else {
            &self.previous_page
        })
    }

    fn selected_row(&self) -> Option<&FocusHandle> {
        self.selected_step
            .and_then(|i| self.step_rows.get(i))
            .or_else(|| self.rows.get(self.selected))
    }

    fn row_focus(&self, row: LensRow) -> &FocusHandle {
        match row {
            LensRow::Field(i) => &self.rows[i],
            LensRow::Step(i) => &self.step_rows[i],
        }
    }

    fn reveal_selected(&self) {
        if let Some(selected) = self.selected_row()
            && let Some(index) = self
                .order
                .iter()
                .position(|&row| self.row_focus(row) == selected)
        {
            self.scroll.scroll_to_item(index);
        }
    }

    fn has_paging_focus(&self, w: &Window) -> bool {
        (self.selected_row().is_none() && self.close.is_focused(w) && self.close.is_rendered(w))
            || self
                .rows
                .iter()
                .chain(&self.step_rows)
                .chain([&self.previous_page, &self.next_page])
                .any(|handle| handle.is_focused(w) && handle.is_rendered(w))
    }
}

#[derive(Clone)]
struct OriginFieldReturn {
    pin: Rc<DraftPin>,
    node: Id,
    entry: &'static Entry,
    index: usize,
    declaration: Id,
}

impl OriginFieldReturn {
    fn matches(&self, studio: &Studio) -> bool {
        self.pin.matches(studio)
            && studio.document.editable().is_some_and(|draft| {
                matches!(
                    draft.selected_node(),
                    Some(Node::Action { id, action })
                        if id == &self.node
                            && crate::catalog::binding_entry(action)
                                .is_some_and(|entry| std::ptr::eq(entry, self.entry))
                ) && inspectable_variable(draft, self.index)
                    .is_some_and(|variable| variable.id == self.declaration)
            })
    }
}

// A field-to-field inspection detour. Retain only the bounded authored lens,
// its original selection and presentation, never the old painted controls.
struct UseReturn {
    target: OriginFieldReturn,
    lens: Lens,
    visit: FieldVisit,
    row: usize,
    focus: FocusHandle,
    paint: Rc<()>,
}

// One temporary legacy list return. The field role/key are fixed by the
// exact canonical Entry pointer and index, never by a localized caption.
struct DeclarationReturn {
    pin: DraftPin,
    form: Variables,
    declaration: Variable,
    node: Id,
    entry: &'static Entry,
    index: usize,
    focus: FocusHandle,
    anchor: ScrollAnchor,
    paint: Rc<()>,
}

impl DeclarationReturn {
    fn matches(&self, studio: &Studio, draft: &Draft, cx: &App) -> bool {
        self.pin.matches_draft(&studio.document_session, draft)
            && matches!(draft.selected_node(), Some(Node::Action { id, action })
                if *id == self.node && crate::catalog::binding_entry(action)
                    .is_some_and(|entry| std::ptr::eq(entry, self.entry)))
            && inspectable_variable(draft, self.index) == Some(&self.declaration)
            && self
                .form
                .legacy_inspected_declaration_index(
                    &studio.document_session,
                    draft,
                    &self.declaration,
                    cx,
                )
                .is_some()
    }
}

/// Fields of one step that Properties can point the keyboard at.
/// More than any action has.
pub(super) const FIELDS: usize = 12;

// Properties content is nested under a single scroll child, so the field and
// its separate inspection control need their own anchors on narrow drawers.
pub(super) struct Anchors {
    pub(super) scroll: ScrollHandle,
    pub(super) fields: [ScrollAnchor; FIELDS],
    declaration_return: RefCell<Option<DeclarationReturn>>,
    use_return: RefCell<Option<UseReturn>>,
}

impl Anchors {
    pub(super) fn new() -> Self {
        let scroll = ScrollHandle::new();
        Self {
            fields: std::array::from_fn(|_| ScrollAnchor::for_handle(scroll.clone())),
            declaration_return: RefCell::new(None),
            use_return: RefCell::new(None),
            scroll,
        }
    }

    /// The buttons that go back to where somebody came from, as they show.
    pub(super) fn ways_back(&self) -> Vec<FocusHandle> {
        let used = self.use_return.borrow();
        let made = self.declaration_return.borrow();
        let used = used.as_ref().map(|offer| offer.focus.clone());
        let made = made.as_ref().map(|offer| offer.focus.clone());
        used.into_iter().chain(made).collect()
    }
}

pub(super) const WHERE_USED: Msg = Msg::Source("Where used", "Nơi sử dụng");

/// The fields of the selected step that hold a variable.
pub(super) fn fields_with_uses(draft: &Draft) -> impl Iterator<Item = usize> + use<'_> {
    (0..FIELDS).filter(|field| inspectable_variable(draft, *field).is_some())
}

impl Studio {
    pub(super) fn reveal_binding(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(offer) = self.binding_scroll.declaration_return.borrow().as_ref()
            && offer.focus.is_focused(window)
            && offer.focus.is_rendered(window)
        {
            offer.anchor.scroll_to(window, cx);
            cx.on_next_frame(window, |_, _, cx| cx.notify());
            return;
        }
        for (handle, anchor) in self.file_focus.iter().zip(&self.binding_scroll.fields) {
            if handle.is_focused(window) {
                anchor.scroll_to(window, cx);
                cx.on_next_frame(window, |_, _, cx| cx.notify());
                break;
            }
        }
    }

    /// Where the variable in a field of the selected step is used.
    pub(super) fn show_where_used(&mut self, field: usize, w: &mut Window, c: &mut Context<Self>) {
        if self.blocked(c)
            || self.binding_lens.is_some()
            || self.variables.is_some()
            || self.test_panel.is_some()
        {
            return;
        }
        let draft = self.document.editable();
        let lens = draft.and_then(|draft| inspect(draft, field));
        if let Some(lens) = lens.filter(|lens| !lens.uses.is_empty()) {
            self.open_data_of(&lens.variable.id, w, c);
        }
    }

    /// The view that the list of variables opens, here for a field.
    #[cfg(test)]
    pub(super) fn show_field_lens(&mut self, field: usize, w: &mut Window, c: &mut Context<Self>) {
        let draft = self.document.editable();
        let lens = draft.and_then(|draft| inspect(draft, field)).unwrap();
        self.show_binding_lens(lens, w, c);
    }

    pub(super) fn prune_authored_use_return(&mut self) {
        let stale = self
            .binding_scroll
            .use_return
            .borrow()
            .as_ref()
            .map(|offer| offer.target.clone());
        if stale.is_some_and(|target| !target.matches(self)) {
            *self.binding_scroll.use_return.get_mut() = None;
        }
    }

    pub(super) fn use_return_button(
        &self,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let mut slot = self.binding_scroll.use_return.borrow_mut();
        if slot
            .as_ref()
            .is_some_and(|offer| !offer.target.matches(self))
        {
            *slot = None;
        }
        let offer = slot.as_mut()?;
        let paint = Rc::new(());
        offer.paint = paint.clone();
        let focus = offer.focus.clone();
        let action = move |this: &mut Studio, w: &mut Window, c: &mut Context<Self>| {
            this.resume_authored_use(&focus, &paint, w, c);
        };
        let keyboard = action.clone();
        let label = self.locale.label(Msg::Source(
            "Return to inspected use",
            "Quay lại nơi sử dụng đang xem",
        ));
        Some(
            button(theme, &offer.focus)
                .debug_selector(|| "binding-lens-return-use".into())
                .track_focus(&offer.focus)
                .key_context("ActivateChoice")
                .aria_label(label)
                .px_2()
                .min_w_0()
                .child(div().min_w_0().truncate().child(label))
                .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| keyboard(this, w, c)))
                .on_click(cx.listener(move |this, _, w, c| action(this, w, c))),
        )
    }

    fn resume_authored_use(
        &mut self,
        focus: &FocusHandle,
        paint: &Rc<()>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.blocked(c)
            || self.variables.is_some()
            || self.binding_lens.is_some()
            || self.debugger.is_some()
            || self.test_panel.is_some()
            || self.live_presentation.is_some()
            || !w.is_window_active()
            || !self.show_panel(super::Panel::Properties, w)
            || !focus.is_rendered(w)
        {
            return;
        }
        let offer = {
            let mut slot = self.binding_scroll.use_return.borrow_mut();
            if !slot
                .as_ref()
                .is_some_and(|offer| offer.target.matches(self))
            {
                *slot = None;
                return;
            }
            slot.take_if(|offer| offer.focus == *focus && Rc::ptr_eq(&offer.paint, paint))
        };
        let Some(offer) = offer else { return };
        let Origin::Field { node, .. } = &offer.lens.origin else {
            return;
        };
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        let previous = draft.selected.replace(node.clone());
        let lens = inspect_lens_page(draft, &offer.lens, offer.lens.page()).filter(|fresh| {
            fresh
                .uses
                .get(offer.row)
                .zip(offer.lens.uses.get(offer.row))
                .is_some_and(|(now, prior)| {
                    now.node == prior.node
                        && now.ordinal == prior.ordinal
                        && std::ptr::eq(now.entry, prior.entry)
                        && now.field_index == prior.field_index
                })
        });
        let Some(lens) = lens else {
            draft.selected = previous;
            return;
        };
        self.show_binding_lens_at(lens, offer.row, Some(offer.visit), w, c);
    }

    pub(super) fn declaration_return_button(
        &self,
        draft: &Draft,
        entry: &'static Entry,
        // A place for it at each field, or one for the whole form.
        index: Option<usize>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let mut slot = self.binding_scroll.declaration_return.borrow_mut();
        if slot
            .as_ref()
            .is_some_and(|offer| !offer.matches(self, draft, cx))
        {
            *slot = None;
        }
        let offer = slot
            .as_mut()
            .filter(|offer| index.is_none_or(|index| offer.index == index))
            .filter(|offer| std::ptr::eq(offer.entry, entry))?;
        let paint = Rc::new(());
        offer.paint = Rc::clone(&paint);
        let focus = offer.focus.clone();
        let click_focus = focus.clone();
        let click_paint = Rc::clone(&paint);
        let back = self
            .locale
            .label(Msg::Source("Back to Data", "Quay lại Dữ liệu"));
        Some(
            button(theme, &offer.focus)
                .debug_selector(|| "binding-lens-return-declaration".into())
                .track_focus(&offer.focus)
                .anchor_scroll(Some(offer.anchor.clone()))
                .key_context("ActivateChoice")
                .aria_label(back)
                .px_2()
                .min_w_0()
                .child(div().min_w_0().truncate().child(back))
                .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| {
                    this.return_to_inspected_declaration(&focus, &paint, w, c);
                }))
                .on_click(cx.listener(move |this, _, w, c| {
                    this.return_to_inspected_declaration(&click_focus, &click_paint, w, c);
                })),
        )
    }

    fn return_to_inspected_declaration(
        &mut self,
        painted: &FocusHandle,
        paint: &Rc<()>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.blocked(c)
            || self.variables.is_some()
            || self.binding_lens.is_some()
            || self.debugger.is_some()
            || self.test_panel.is_some()
            || self.live_presentation.is_some()
            || !w.is_window_active()
            || !self.show_panel(super::Panel::Properties, w)
            || !painted.is_rendered(w)
        {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        let offer = {
            let mut slot = self.binding_scroll.declaration_return.borrow_mut();
            if !slot
                .as_ref()
                .is_some_and(|offer| offer.matches(self, draft, c))
            {
                *slot = None;
                return;
            }
            slot.take_if(|offer| offer.focus == *painted && Rc::ptr_eq(&offer.paint, paint))
        };
        let Some(mut offer) = offer else { return };
        let Some(restore) = self.file_focus.get(offer.index) else {
            return;
        };
        if !offer.form.restore_legacy_inspected_declaration(
            &self.document_session,
            draft,
            &offer.declaration,
            restore.clone(),
            w,
            c,
        ) {
            return;
        }
        self.cancel_resize();
        self.cancel_navigation();
        c.stop_active_drag(w);
        self.variables = Some(offer.form);
        c.notify();
    }

    fn binding_lens_current(&self, panel: &Panel) -> bool {
        panel.pin.matches(self)
            && self
                .document
                .editable()
                .is_some_and(|draft| panel.lens.is_current(draft))
    }

    pub(super) fn show_binding_lens(&mut self, lens: Lens, w: &mut Window, c: &mut Context<Self>) {
        self.show_binding_lens_at(lens, 0, None, w, c);
    }

    pub(super) fn show_legacy_variables_binding_lens(
        &mut self,
        lens: Lens,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        debug_assert!(self.binding_lens.is_none());
        self.show_binding_lens(lens, w, c);
        if let Some(panel) = self.binding_lens.as_mut() {
            panel.legacy_variable_list = true;
        }
    }

    fn show_binding_lens_at(
        &mut self,
        lens: Lens,
        selected: usize,
        visit: Option<FieldVisit>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(draft) = self.document.editable() else {
            return;
        };
        let Some(pin) = DraftPin::current(self).filter(|_| lens.is_current(draft)) else {
            return;
        };
        let names = file_form::name_counts(draft.document().variables());
        let declaration = file_form::variable_label(&lens.variable, &names);
        self.cancel_resize();
        self.cancel_navigation();
        c.stop_active_drag(w);
        let rows: Vec<_> = lens.uses.iter().map(|_| c.focus_handle()).collect();
        let close = c.focus_handle();
        let selected = selected.min(rows.len().saturating_sub(1));
        let step_rows: Vec<_> = match &lens.origin {
            Origin::Variables => lens.steps.iter().map(|_| c.focus_handle()).collect(),
            Origin::Field { .. } => Vec::new(),
        };
        // Paint, keyboard movement and reveal share one bounded order. Keep
        // fields before any additional read-only use at the same ordinal.
        let mut order: Vec<_> = (0..rows.len()).map(LensRow::Field).collect();
        if !step_rows.is_empty() {
            order.extend((0..step_rows.len()).map(LensRow::Step));
            order.sort_by_key(|row| match *row {
                LensRow::Field(i) => lens.uses[i].ordinal,
                LensRow::Step(i) => lens.steps[i].ordinal,
            });
        }
        let selected_step = (rows.is_empty() && !step_rows.is_empty()).then_some(0);
        let focus = rows
            .get(selected)
            .or_else(|| step_rows.first())
            .unwrap_or(&close)
            .clone();
        // Field zero may follow dozens of read-only steps on this page.
        let reveal = selected > 0 || !step_rows.is_empty();
        w.focus(&focus, c);
        let field_visit = match &lens.origin {
            Origin::Field { .. } => Some(visit.unwrap_or(FieldVisit {
                expanded: false,
                find_origin_branch: None,
                counterpart: None,
                other_scope: FieldScopeOccurrences::default(),
            })),
            Origin::Variables => None,
        };
        let context_keys = matches!(&lens.origin, Origin::Field { .. }).then(|| {
            let owner = w.window_handle();
            let view = c.weak_entity();
            c.intercept_keystrokes(move |_, w, app| {
                if w.window_handle() != owner {
                    return;
                }
                let _ = view.update(app, |this, app| {
                    let Some(panel) = this.binding_lens.as_ref() else {
                        return;
                    };
                    if this.binding_lens_is_contextual(panel, w)
                        && !panel.context_focus.contains_focused(w, app)
                    {
                        // AccessKit or other programmatic focus can request a
                        // retired background handle. Never dispatch its command.
                        w.focus(
                            panel
                                .declaration_details
                                .as_ref()
                                .map(|details| &details.uses)
                                .or_else(|| panel.rows.get(panel.selected))
                                .unwrap_or(&panel.close),
                            app,
                        );
                        app.stop_propagation();
                    }
                });
            })
        });
        let context_focus_guard = matches!(&lens.origin, Origin::Field { .. }).then(|| {
            c.on_focus_in(&self.focus, w, |this, w, app| {
                if let Some(panel) = this.binding_lens.as_ref()
                    && this.binding_lens_is_contextual(panel, w)
                {
                    w.focus(
                        panel
                            .declaration_details
                            .as_ref()
                            .map(|details| &details.uses)
                            .or_else(|| panel.rows.get(panel.selected))
                            .unwrap_or(&panel.close),
                        app,
                    );
                }
            })
        });
        self.binding_lens = Some(Panel {
            lens,
            legacy_variable_list: false,
            field_visit,
            pin,
            declaration,
            rows,
            selected,
            order,
            step_rows,
            selected_step,
            close,
            context_focus: c.focus_handle(),
            presentation_button: c.focus_handle().tab_stop(true),
            declaration_button: c.focus_handle().tab_stop(true),
            declaration_details: None,
            _context_keys: context_keys,
            _context_focus_guard: context_focus_guard,
            table_button: c.focus_handle(),
            find_button: c.focus_handle(),
            finder: None,
            parked_find: None,
            resume_find: c.focus_handle().tab_stop(true),
            branch_button: c.focus_handle(),
            previous_page: c.focus_handle(),
            next_page: c.focus_handle(),
            pair_button: c.focus_handle(),
            table: None,
            last_table_use: None,
            scroll: ScrollHandle::new(),
        });
        if reveal {
            Self::reveal_lens_row_after_paint(selected, focus, w, c);
        }
        c.notify();
    }

    fn reveal_lens_row_after_paint(
        selected: usize,
        focus: FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        // The restored row's geometry is available only after paint.
        c.on_next_frame(w, move |this, w, c| {
            if let Some(panel) = this.binding_lens.as_ref()
                && panel.table.is_none()
                && panel.finder.is_none()
                && panel.selected == selected
                && panel.selected_row() == Some(&focus)
                && focus.is_focused(w)
                && this.binding_lens_current(panel)
            {
                panel.reveal_selected();
                c.notify();
            }
        });
    }

    fn close_binding_lens(&mut self, row: Option<usize>, w: &mut Window, c: &mut Context<Self>) {
        if self
            .binding_lens
            .as_ref()
            .is_some_and(|panel| panel.table.is_some() || panel.finder.is_some())
        {
            return;
        }
        if row.is_some()
            && self
                .binding_lens
                .as_ref()
                .is_some_and(|panel| self.variables_find_uses_is_open(&panel.lens))
        {
            return;
        }
        let Some(panel) = self.binding_lens.take() else {
            return;
        };
        let mut focus = self.focus.clone();
        let current = self.binding_lens_current(&panel);
        if self.close_variables_find_uses(&panel.lens, current, w, c) {
            return;
        }
        let mut chosen_origin = None;
        let chosen_pin = (current && row.is_some())
            .then(|| DraftPin::current(self))
            .flatten();
        let return_pin = (current
            && panel.legacy_variable_list
            && matches!(&panel.lens.origin, Origin::Variables)
            && row.is_some()
            && self.variables.is_some())
        .then(|| DraftPin::current(self))
        .flatten();
        if current && let Some(draft) = self.document.editable_mut() {
            if panel.field_visit.is_some() {
                // The menu that asked is gone. Its button stays.
                focus = self.properties_menu.clone();
            }
            if let Some(i) = row
                && let Some(current) = (match &panel.lens.origin {
                    Origin::Field { .. } => {
                        inspect_lens_page(draft, &panel.lens, panel.lens.page())
                    }
                    Origin::Variables if panel.legacy_variable_list => {
                        inspect_lens_page(draft, &panel.lens, panel.lens.page())
                    }
                    Origin::Variables => inspect_declaration(draft, &panel.lens.variable.id),
                })
                && let (Some(before), Some(now)) = (panel.lens.uses.get(i), current.uses.get(i))
                && now.node == before.node
                && now.ordinal == before.ordinal
                && now.entry.id == before.entry.id
                && now.entry.version == before.entry.version
                && now.field_index == before.field_index
                && let Some(pin) = chosen_pin
                && self.file_focus.get(now.field_index).is_some()
            {
                draft.selected = Some(now.node.clone());
                chosen_origin = Some(OriginFieldReturn {
                    pin: Rc::new(pin),
                    node: now.node.clone(),
                    entry: now.entry,
                    index: now.field_index,
                    declaration: panel.lens.variable.id.clone(),
                });
                let parked = self.variables.take();
                let slot = self.binding_scroll.declaration_return.get_mut();
                *slot = None;
                if let (Some(pin), Some(form)) = (return_pin, parked)
                    && std::ptr::eq(now.entry, before.entry)
                    && form
                        .legacy_inspected_declaration_index(
                            &self.document_session,
                            draft,
                            &panel.lens.variable,
                            c,
                        )
                        .is_some()
                {
                    *slot = Some(DeclarationReturn {
                        pin,
                        form,
                        declaration: panel.lens.variable.clone(),
                        node: now.node.clone(),
                        entry: now.entry,
                        index: now.field_index,
                        focus: c.focus_handle().tab_stop(true),
                        anchor: ScrollAnchor::for_handle(self.binding_scroll.scroll.clone()),
                        paint: Rc::new(()),
                    });
                }
            }
        }
        // Do not focus a reused Properties handle until the exact chosen
        // draft and its canonical field have rendered again.
        if let Some(source) = chosen_origin {
            *self.binding_scroll.use_return.get_mut() = if let (Some(row), Some(visit)) =
                (row, panel.field_visit)
                && matches!(&panel.lens.origin, Origin::Field { .. })
            {
                Some(UseReturn {
                    target: source.clone(),
                    lens: panel.lens,
                    visit,
                    row,
                    focus: c.focus_handle().tab_stop(true),
                    paint: Rc::new(()),
                })
            } else {
                None
            };
            self.begin_origin_field_return(source, w, c);
            return;
        }
        // Escape, Close or a stale target must not dismiss the parent dialog.
        if let Some(form) = &self.variables {
            w.focus(&form.list, c);
            c.notify();
            return;
        }
        if focus != self.focus && !self.show_panel(super::Panel::Properties, w) {
            // A resize while inspecting may have collapsed the original dock.
            self.workbench.drawer = Some(Side::Right);
        }
        w.focus(&focus, c);
        // The workbench is absent from the dispatch tree until the next frame.
        c.on_next_frame(w, move |this, w, c| {
            this.reveal_binding(w, c);
            c.on_next_frame(w, move |this, w, c| {
                if focus.is_focused(w) && !focus.is_rendered(w) {
                    w.focus(&this.focus, c);
                }
            });
        });
        c.notify();
    }

    fn begin_origin_field_return(
        &mut self,
        source: OriginFieldReturn,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        // Never move focus to the reused Properties handle until the original
        // typed field is live again. A replacement document can paint the same
        // handle before the old overlay's deferred frame has finished.
        let fallback = self.focus.clone();
        w.focus(&fallback, c);
        c.notify();
        if !source.matches(self) {
            return;
        }
        let Some(focus) = self.file_focus.get(source.index).cloned() else {
            return;
        };
        if !self.show_panel(super::Panel::Properties, w) {
            self.workbench.drawer = Some(Side::Right);
        }
        c.on_next_frame(w, move |this, w, c| {
            this.finish_lens_origin_return(source, fallback, focus, true, w, c);
        });
    }

    fn finish_lens_origin_return(
        &mut self,
        source: OriginFieldReturn,
        fallback: FocusHandle,
        focus: FocusHandle,
        retry: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !fallback.is_focused(w)
            || !source.matches(self)
            || self.blocked(c)
            || self.variables.is_some()
            || self.debugger.is_some()
            || self.test_panel.is_some()
            || self.live_presentation.is_some()
            || self.binding_lens.is_some()
        {
            return;
        }
        if focus.is_rendered(w) {
            w.focus(&focus, c);
            self.reveal_binding(w, c);
            c.notify();
        } else if retry {
            c.on_next_frame(w, move |this, w, c| {
                this.finish_lens_origin_return(source, fallback, focus, false, w, c);
            });
        }
    }

    fn binding_lens_table_ready(&self, panel: &Panel, cx: &App) -> bool {
        crate::ui::studio_kit_ready(cx)
            // Passive Find can compare the same metadata, but only while the
            // exact parked query, declaration and revision still match.
            && (!self.variables_find_uses_is_open(&panel.lens)
                || self.variables_find_uses_are_current(&panel.lens, cx))
            // The bounded table projects the same authored rows as the
            // current Lens, including its explicit origin-branch filter.
            && self.binding_lens_current(panel)
            && matches!(
                panel.lens.variable.ty,
                Scalar::DataTable | Scalar::List | Scalar::Record
            )
            && !panel.lens.uses.is_empty()
    }

    fn open_binding_use_table(
        &mut self,
        painted: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.binding_lens.as_ref().filter(|panel| {
            panel.table.is_none()
                && panel.table_button == *painted
                && painted.is_rendered(w)
                && self.binding_lens_table_ready(panel, cx)
        }) else {
            return;
        };
        let remembered = panel
            .last_table_use
            .as_ref()
            .filter(|bookmark| bookmark.list_index == panel.selected);
        let first = remembered.map_or(
            (panel.selected / AUTHORED_TABLE_LIMIT) * AUTHORED_TABLE_LIMIT,
            |bookmark| bookmark.first,
        );
        let Some(rows) = authored_use_table_rows(&panel.lens, self.locale, first) else {
            return;
        };
        let preferred = remembered
            .and_then(|bookmark| {
                rows.iter()
                    .find(|row| row.id == bookmark.selected_id)
                    .map(|row| row.id)
            })
            .or_else(|| {
                // A cold first use retains the table's original neutral
                // starting selection; user navigation always has an anchor.
                (panel.selected > 0)
                    .then(|| {
                        rows.get(panel.selected.checked_sub(first)?)
                            .map(|row| row.id)
                    })
                    .flatten()
            });
        let Some(table) = authored_use_inspection(&rows, self.locale, w, cx) else {
            return;
        };
        if let Some(id) = preferred {
            table.restore_selected_id(id, cx);
        }
        table.focus(w, cx);
        let watch_selection = table.watch(cx);
        self.binding_lens.as_mut().unwrap().table = Some(UseTablePanel {
            table,
            _watch_selection: watch_selection,
            back: cx.focus_handle().tab_stop(true),
            source_toggle: cx.focus_handle().tab_stop(true),
            source_reveal: cx.focus_handle().tab_stop(true),
            source_open_step: cx.focus_handle().tab_stop(true),
            reveal: cx.focus_handle().tab_stop(true),
            open_step: cx.focus_handle().tab_stop(true),
            previous_segment: cx.focus_handle().tab_stop(true),
            next_segment: cx.focus_handle().tab_stop(true),
            show_source: false,
            first,
            shown: rows.len(),
        });
        cx.notify();
    }

    fn turn_binding_use_table_segment(
        &mut self,
        painted: &FocusHandle,
        next: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.binding_lens.as_ref().filter(|panel| {
            w.is_window_active()
                && painted.is_rendered(w)
                && self.binding_lens_table_ready(panel, cx)
        }) else {
            return;
        };
        let Some(first) = panel
            .table
            .as_ref()
            .and_then(|table| table.adjacent_segment(next, panel.lens.uses.len()))
            .filter(|(_, focus)| *focus == painted)
            .map(|(first, _)| first)
        else {
            return;
        };
        let Some(rows) = authored_use_table_rows(&panel.lens, self.locale, first) else {
            return;
        };
        let Some(selected) = (if next { rows.first() } else { rows.last() }) else {
            return;
        };
        let Some(inspection) = authored_use_inspection(&rows, self.locale, w, cx) else {
            return;
        };
        inspection.restore_selected_id(selected.id, cx);
        inspection.focus(w, cx);
        let watch = inspection.watch(cx);
        let table = self.binding_lens.as_mut().unwrap().table.as_mut().unwrap();
        table.table = inspection;
        table._watch_selection = watch;
        table.first = first;
        table.shown = rows.len();
        // An old press must not navigate again even if its segment/row later
        // reappears. The bounded table and its row actions get fresh controls.
        table.previous_segment = cx.focus_handle().tab_stop(true);
        table.next_segment = cx.focus_handle().tab_stop(true);
        table.reveal = cx.focus_handle().tab_stop(true);
        table.open_step = cx.focus_handle().tab_stop(true);
        cx.notify();
    }

    fn toggle_binding_use_source(
        &mut self,
        painted: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.binding_lens.as_ref() else {
            return;
        };
        let Some(table) = &panel.table else { return };
        if table.source_toggle != *painted
            || !painted.is_rendered(w)
            || !self.binding_lens_table_ready(panel, cx)
        {
            return;
        }
        let table = self.binding_lens.as_mut().unwrap().table.as_mut().unwrap();
        table.show_source = !table.show_source;
        // Retire painted Source actions when leaving or reopening the source card.
        table.source_reveal = cx.focus_handle().tab_stop(true);
        table.source_open_step = cx.focus_handle().tab_stop(true);
        if table.show_source {
            w.focus(painted, cx);
        } else {
            // The existing Kit table owns the exact selected use and its
            // scroll state. Restore its keyboard surface, not the toolbar.
            table.table.focus(w, cx);
        }
        cx.notify();
    }

    fn close_binding_use_table(
        &mut self,
        painted: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.binding_lens.as_ref().filter(|panel| {
            panel
                .table
                .as_ref()
                .is_some_and(|table| table.back == *painted)
                && painted.is_rendered(w)
        }) else {
            return;
        };
        let back_to_offer = self.binding_lens_table_ready(panel, cx);
        let last_table_use = if back_to_offer {
            panel.table.as_ref().and_then(|table| {
                Some(UseTableBookmark {
                    list_index: panel.selected,
                    first: table.first,
                    selected_id: table.table.selected_id(cx)?,
                })
            })
        } else {
            None
        };
        let panel = self.binding_lens.as_mut().unwrap();
        panel.last_table_use = last_table_use;
        panel.table = None;
        w.focus(
            if back_to_offer {
                &panel.table_button
            } else {
                &panel.close
            },
            cx,
        );
        cx.notify();
    }

    fn navigate_table_use(
        &mut self,
        from: &FocusHandle,
        painted_id: u64,
        navigation: UseTableNavigation,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((panel, table)) = self
            .binding_lens
            .as_ref()
            .and_then(|panel| panel.table.as_ref().map(|table| (panel, table)))
        else {
            return;
        };
        let offered = match navigation {
            UseTableNavigation::Reveal if !table.show_source => &table.reveal,
            UseTableNavigation::RevealSource if table.show_source => &table.source_reveal,
            UseTableNavigation::OpenStep if !table.show_source && panel.field_visit.is_some() => {
                &table.open_step
            }
            UseTableNavigation::OpenSourceStep
                if table.show_source && panel.field_visit.is_some() =>
            {
                &table.source_open_step
            }
            _ => return,
        };
        if self.variables_find_uses_is_open(&panel.lens)
            || offered != from
            || !from.is_rendered(w)
            || !w.is_window_active()
            || !self.binding_lens_table_ready(panel, cx)
            || table.table.selected_id(cx) != Some(painted_id)
        {
            return;
        }
        // Reproject the current authored rows. A duplicate stable ID or any
        // unsupported field refuses the transition rather than guessing by caption.
        let first = table.first;
        let Some((index, _)) =
            authored_use_table_selection(&panel.lens, painted_id, self.locale, first)
                .filter(|(index, _)| panel.rows.get(*index).is_some())
        else {
            return;
        };
        let panel = self.binding_lens.as_mut().unwrap();
        panel.last_table_use = Some(UseTableBookmark {
            list_index: index,
            first,
            selected_id: painted_id,
        });
        panel.table = None;
        panel.selected = index;
        panel.selected_step = None;
        if matches!(
            navigation,
            UseTableNavigation::OpenStep | UseTableNavigation::OpenSourceStep
        ) {
            // The canonical Lens transition re-resolves the same directed field
            // and sets up the exact Properties return receipt.
            self.close_binding_lens(Some(index), w, cx);
            return;
        }
        let focus = panel.rows[index].clone();
        w.focus(&focus, cx);
        Self::reveal_lens_row_after_paint(index, focus, w, cx);
        cx.notify();
    }

    fn binding_use_table_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.binding_lens.as_ref() else {
            return;
        };
        let Some(table) = &panel.table else { return };
        let plain = event.keystroke.modifiers == Modifiers::default();
        let back = table.back.clone();
        match event.keystroke.key.as_str() {
            "escape" if plain => {
                // A repeat is never a new dismissal, even after the table remounts.
                if !event.is_held {
                    if table.show_source
                        && table.source_toggle.is_rendered(w)
                        && self.binding_lens_table_ready(panel, cx)
                    {
                        let source = table.source_toggle.clone();
                        self.toggle_binding_use_source(&source, w, cx);
                    } else {
                        // A retired Source cannot remount stale authored rows.
                        self.close_binding_use_table(&back, w, cx);
                    }
                }
            }
            "tab" if plain || event.keystroke.modifiers == Modifiers::shift() => {
                if !self.binding_lens_table_ready(panel, cx) {
                    w.focus(&back, cx);
                } else {
                    let row = table.table.focus_handle(cx);
                    let mut stops = Vec::with_capacity(6);
                    if !table.show_source {
                        stops.push(&row);
                    }
                    stops.push(&table.source_toggle);
                    if table.show_source && table.source_reveal.is_rendered(w) {
                        stops.push(&table.source_reveal);
                    }
                    if table.show_source && table.source_open_step.is_rendered(w) {
                        stops.push(&table.source_open_step);
                    }
                    if !table.show_source
                        && table.table.selected_id(cx).is_some()
                        && table.reveal.is_rendered(w)
                    {
                        stops.push(&table.reveal);
                    }
                    if !table.show_source
                        && table.table.selected_id(cx).is_some()
                        && panel.field_visit.is_some()
                        && table.open_step.is_rendered(w)
                    {
                        stops.push(&table.open_step);
                    }
                    stops.push(&back);
                    stops.extend([false, true].into_iter().filter_map(|next| {
                        let (_, focus) = table.adjacent_segment(next, panel.lens.uses.len())?;
                        focus.is_rendered(w).then_some(focus)
                    }));
                    let step = if plain { 1 } else { stops.len() - 1 };
                    let next = stops
                        .iter()
                        .position(|handle| handle.is_focused(w))
                        .map_or(0, |index| (index + step) % stops.len());
                    w.focus(stops[next], cx);
                }
                cx.notify();
            }
            _ => return,
        }
        w.prevent_default();
        cx.stop_propagation();
    }

    fn selected_table_use_properties_button(
        &self,
        painted: &FocusHandle,
        id: u64,
        from_source: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let label = self.locale.label(Msg::Source(
            "Open selected use in Properties",
            "Mở nơi sử dụng đã chọn trong Thuộc tính",
        ));
        let (selector, navigation) = if from_source {
            (
                "binding-use-table-source-open-step",
                UseTableNavigation::OpenSourceStep,
            )
        } else {
            ("binding-use-table-open-step", UseTableNavigation::OpenStep)
        };
        let key = painted.clone();
        let click = painted.clone();
        button(theme, painted)
            .debug_selector(move || selector.into())
            .track_focus(painted)
            .key_context("ActivateChoice")
            .aria_label(label)
            .px_2()
            .child(self.locale.label(Msg::Source("Open step", "Mở bước")))
            .on_action(cx.listener(move |this, _: &ActivateChoice, w, cx| {
                this.navigate_table_use(&key, id, navigation, w, cx);
            }))
            .on_click(cx.listener(move |this, _, w, cx| {
                this.navigate_table_use(&click, id, navigation, w, cx);
            }))
    }

    fn binding_use_table_segment_button(
        &self,
        painted: &FocusHandle,
        next: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let (selector, label, glyph) = if next {
            (
                "binding-use-table-next-segment",
                Msg::Source("Next uses", "Nơi dùng tiếp theo"),
                "›",
            )
        } else {
            (
                "binding-use-table-previous-segment",
                Msg::Source("Previous uses", "Nơi dùng trước"),
                "‹",
            )
        };
        let label = self.locale.label(label);
        let key = painted.clone();
        let click = painted.clone();
        button(theme, painted)
            .debug_selector(move || selector.into())
            .track_focus(painted)
            .key_context("ActivateChoice")
            .aria_label(label)
            .tooltip(commands::tip(theme, label))
            .px_2()
            .child(glyph)
            .on_action(cx.listener(move |s, _: &ActivateChoice, w, cx| {
                s.turn_binding_use_table_segment(&key, next, w, cx);
            }))
            .on_click(cx.listener(move |s, _, w, cx| {
                s.turn_binding_use_table_segment(&click, next, w, cx);
            }))
    }

    fn binding_use_table_view(
        &self,
        panel: &Panel,
        table: &UseTablePanel,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let title = self
            .locale
            .label(Msg::Source("Where the value is used", "Nơi dùng giá trị"));
        let back = self.locale.label(Msg::Back);
        let usable = self.binding_lens_table_ready(panel, cx);
        let may_navigate = usable && !self.variables_find_uses_is_open(&panel.lens);
        let source_selected = (usable && table.show_source)
            .then(|| table.table.selected_id(cx))
            .flatten()
            .and_then(|id| authored_use_table_selection(&panel.lens, id, self.locale, table.first));
        let source_reveal = source_selected
            .as_ref()
            .filter(|_| may_navigate)
            .map(|(_, row)| row.id);
        let pointer_origin = table.back.clone();
        let key_back = table.back.clone();
        let pointer_source = table.source_toggle.clone();
        let key_source = table.source_toggle.clone();
        let view_label = if table.show_source {
            self.locale.label(Msg::Source("Rows", "Hàng"))
        } else {
            self.locale.label(Msg::Source("Source", "Nguồn"))
        };
        div()
            .id("binding-use-table-dialog")
            .debug_selector(|| "binding-use-table-dialog".into())
            .key_context(crate::ui::studio_kit_local_table_escape_context())
            .role(Role::Dialog)
            .aria_label(title)
            .flex()
            .flex_col()
            .gap_2()
            .w(px(740.))
            .max_w_full()
            .max_h_full()
            .p_3()
            .bg(rgb(theme.workspace))
            .border_1()
            .border_color(rgb(theme.control_outline))
            .rounded(px(metrics::DIALOG_RADIUS))
            .shadow_lg()
            .on_key_down(cx.listener(Self::binding_use_table_key))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .when(usable, |dialog| {
                let mut subtitle = format!(
                    "{} · {}/{}",
                    self.locale.label(Msg::Source(
                        "Uses in this workflow, read only",
                        "Nơi dùng trong quy trình, chỉ xem"
                    )),
                    table.shown,
                    panel.lens.field_total,
                );
                if panel.lens.page() > 0
                    || table.first > 0
                    || table
                        .adjacent_segment(true, panel.lens.uses.len())
                        .is_some()
                {
                    let start = panel.lens.fields_before_page + table.first + 1;
                    let end = start + table.shown.saturating_sub(1);
                    let label = self
                        .locale
                        .label(Msg::Source("Scope rows", "Hàng trong phạm vi"));
                    subtitle.push_str(&format!(" · {label} {start}–{end}"));
                }
                if panel.lens.branch_only() {
                    subtitle.push_str(" · ");
                    subtitle.push_str(
                        self.locale
                            .label(Msg::Source("Current branch", "Nhánh hiện tại")),
                    );
                }
                dialog
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id("binding-use-table-count")
                                    .role(Role::Status)
                                    .aria_label(subtitle.clone())
                                    .flex_1()
                                    .min_w_0()
                                    .child(subtitle),
                            )
                            .children([false, true].into_iter().filter_map(|next| {
                                let (_, focus) =
                                    table.adjacent_segment(next, panel.lens.uses.len())?;
                                Some(self.binding_use_table_segment_button(focus, next, theme, cx))
                            })),
                    )
                    .when(!table.show_source, |dialog| {
                        dialog.child(
                            div()
                                .min_h_0()
                                .flex_1()
                                .h(px(244.))
                                .child(table.table.view(false, cx)),
                        )
                    })
                    .when(table.show_source, |dialog| {
                        let variable = &panel.lens.variable;
                        let label = self.locale.label(Msg::Source("Data item details", "Chi tiết mục dữ liệu"));
                        let scope = self.locale.label(match variable.scope {
                            Scope::Local => Msg::Source("Local", "Cục bộ"),
                            Scope::Input => Msg::Source("Workflow input", "Đầu vào quy trình"),
                            Scope::Output => Msg::Source("Workflow output", "Đầu ra quy trình"),
                        });
                        let kind = match variable.ty {
                            Scalar::DataTable => "DataTable",
                            Scalar::Record => "Record",
                            Scalar::List => "List",
                            _ => unreachable!("only structured declarations offer this table"),
                        };
                        let summary = format!(
                            "{label}: {} · {} · {scope} · {kind}",
                            panel.declaration,
                            variable.id.as_str(),
                        );
                        let columns = format!(
                            "{}: {}",
                            self.locale
                                .label(Msg::Source("Projection columns", "Các cột hiển thị")),
                            authored_use_headers(self.locale).join(" · "),
                        );
                        dialog.child(
                            div()
                                .id("binding-use-table-source")
                                .debug_selector(|| "binding-use-table-source".into())
                                .role(Role::Status)
                                .aria_label(summary.clone())
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .gap_2()
                                .child(
                                    div()
                                        .truncate()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(summary),
                                )
                                .child(div().min_w_0().child(columns))
                                .when_some(source_selected, |card, (index, row)| {
                                    let usage = &panel.lens.uses[index];
                                    let label = self.locale.label(Msg::Source(
                                        "Selected use",
                                        "Nơi dùng đã chọn",
                                    ));
                                    let location = usage.branch.map_or_else(
                                        || self.locale.label(Msg::DraftMain).to_owned(),
                                        |branch| branch_location_label(self.locale, branch),
                                    );
                                    let metadata = format!(
                                        "{label} {} · {} · {}: {} · {} · {location}",
                                        row.ordinal,
                                        row.action,
                                        row.role,
                                        row.field,
                                        usage.node.as_str()
                                    );
                                    card.child(
                                        div()
                                            .id("binding-use-table-source-selected")
                                            .debug_selector(|| {
                                                "binding-use-table-source-selected".into()
                                            })
                                            .role(Role::Group)
                                            .aria_label(metadata.clone())
                                            .child(metadata),
                                    )
                                })
                                .child(self.locale.label(Msg::Source(
                                    "Shows how the workflow is set up, not values from a run.",
                                    "Cho biết quy trình được thiết lập ra sao, không phải giá trị khi chạy.",
                                ))),
                        )
                    })
            })
            .when(!usable, |dialog| {
                dialog.child(
                    div()
                        .id("binding-use-table-stale")
                        .track_focus(&table.table.focus_handle(cx))
                        .child(self.locale.label(Msg::Dv21ProvenanceUnavailable)),
                )
            })
            .child(
                crate::ui::dialog::footer()
                    .when(usable, |footer| {
                        footer.child(
                            button(theme, &table.source_toggle)
                                .debug_selector(|| "binding-use-table-source-toggle".into())
                                .track_focus(&table.source_toggle)
                                .key_context("ActivateChoice")
                                .aria_label(view_label)
                                .px_2()
                                .child(view_label)
                                .on_action(cx.listener(move |this, _: &ActivateChoice, w, cx| {
                                    this.toggle_binding_use_source(&key_source, w, cx);
                                }))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.toggle_binding_use_source(&pointer_source, w, cx);
                                })),
                        )
                    })
                    .when_some(source_reveal, |footer, id| {
                        let label = self.locale.label(Msg::Source(
                            "Reveal selected use",
                            "Hiện nơi sử dụng đã chọn",
                        ));
                        let key = table.source_reveal.clone();
                        let click = key.clone();
                        footer.child(
                            button(theme, &table.source_reveal)
                                .debug_selector(|| "binding-use-table-source-reveal".into())
                                .track_focus(&table.source_reveal)
                                .key_context("ActivateChoice")
                                .aria_label(label)
                                .px_2()
                                .child(self.locale.label(Msg::Source("Reveal", "Hiện nơi dùng")))
                                .on_action(cx.listener(move |this, _: &ActivateChoice, w, cx| {
                                    this.navigate_table_use(
                                        &key,
                                        id,
                                        UseTableNavigation::RevealSource,
                                        w,
                                        cx,
                                    );
                                }))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.navigate_table_use(
                                        &click,
                                        id,
                                        UseTableNavigation::RevealSource,
                                        w,
                                        cx,
                                    );
                                })),
                        )
                    })
                    .when_some(
                        source_reveal.filter(|_| panel.field_visit.is_some()),
                        |footer, id| {
                            footer.child(self.selected_table_use_properties_button(
                                &table.source_open_step,
                                id,
                                true,
                                theme,
                                cx,
                            ))
                        },
                    )
                    .when_some(
                        (may_navigate && !table.show_source)
                            .then(|| table.table.selected_id(cx))
                            .flatten(),
                        |footer, id| {
                            let label = self.locale.label(Msg::Source(
                                "Reveal in use list",
                                "Hiện trong danh sách nơi dùng",
                            ));
                            let caption = self.locale.label(Msg::Source("Reveal", "Hiện nơi dùng"));
                            let key = table.reveal.clone();
                            let click = table.reveal.clone();
                            footer
                                .child(
                                    button(theme, &table.reveal)
                                        .debug_selector(|| "binding-use-table-reveal".into())
                                        .track_focus(&table.reveal)
                                        .key_context("ActivateChoice")
                                        .aria_label(label)
                                        .px_2()
                                        .child(caption)
                                        .on_action(cx.listener(
                                            move |this, _: &ActivateChoice, w, cx| {
                                                this.navigate_table_use(
                                                    &key,
                                                    id,
                                                    UseTableNavigation::Reveal,
                                                    w,
                                                    cx,
                                                );
                                            },
                                        ))
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.navigate_table_use(
                                                &click,
                                                id,
                                                UseTableNavigation::Reveal,
                                                w,
                                                cx,
                                            );
                                        })),
                                )
                                .when(panel.field_visit.is_some(), |footer| {
                                    footer.child(self.selected_table_use_properties_button(
                                        &table.open_step,
                                        id,
                                        false,
                                        theme,
                                        cx,
                                    ))
                                })
                        },
                    )
                    .child(
                        button(theme, &table.back)
                            .debug_selector(|| "binding-use-table-back".into())
                            .track_focus(&table.back)
                            .key_context("ActivateChoice")
                            .px_2()
                            .aria_label(back)
                            .child(back)
                            .on_action(cx.listener(move |this, _: &ActivateChoice, w, cx| {
                                this.close_binding_use_table(&key_back, w, cx);
                            }))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.close_binding_use_table(&pointer_origin, w, cx);
                            })),
                    ),
            )
    }

    fn switch_binding_lens_branch(
        &mut self,
        painted: &FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !self.binding_lens.as_ref().is_some_and(|panel| {
            panel.branch_button == *painted
                && painted.is_rendered(w)
                && panel.table.is_none()
                && panel.lens.can_limit_to_branch()
                && self.binding_lens_current(panel)
        }) {
            return;
        }
        self.change_lens_branch(w, c);
    }

    fn change_lens_branch(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(panel) = self.binding_lens.as_ref() else {
            return;
        };
        let Some(draft) = self.document.editable() else {
            return;
        };
        let Some(visit) = &panel.field_visit else {
            return;
        };
        let Some(next) = inspect_in_origin_branch(draft, &panel.lens, !panel.lens.branch_only())
        else {
            return;
        };
        // Prefer the exact occurrence from which this Find explicitly
        // widened. Ordinary standalone scope changes remain cold; paired
        // fields retain their existing independent scope memory.
        let paired = self.paired_field_for_panel(panel).is_some();
        let remembered = if next.branch_only() {
            visit.find_origin_branch.as_ref()
        } else {
            None
        }
        .or_else(|| {
            paired
                .then_some(visit.other_scope.current.as_ref())
                .flatten()
        });
        let recalled = remembered.is_some();
        let Some((next, selected)) = resume_field_occurrence(draft, next, remembered) else {
            return;
        };
        let visit = visit.on_scope_change(&panel.lens, panel.selected, paired);
        self.show_binding_lens_at(next, selected, Some(visit), w, c);
        // A scope never visited for this field retains the existing focus
        // contract. An exact recalled row owns focus and its existing reveal.
        if !recalled && let Some(panel) = &self.binding_lens {
            w.focus(&panel.branch_button, c);
        }
    }

    fn paired_field_for_panel(&self, panel: &Panel) -> Option<PairedField> {
        if panel.table.is_some() || !self.binding_lens_current(panel) {
            return None;
        }
        paired_field(self.document.editable()?, &panel.lens)
    }

    fn inspect_binding_lens_pair(
        &mut self,
        painted: &FocusHandle,
        offered: &PairedField,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(panel) = self.binding_lens.as_ref().filter(|panel| {
            panel.pair_button == *painted
                && painted.is_rendered(w)
                && self.paired_field_for_panel(panel).as_ref() == Some(offered)
        }) else {
            return;
        };
        let Some(draft) = self.document.editable() else {
            return;
        };
        let Some(next) = inspect_paired_field(draft, &panel.lens, offered) else {
            return;
        };
        let Some(visit) = &panel.field_visit else {
            return;
        };
        let Some(leaving) = panel.lens.bookmark_field_use(panel.selected) else {
            return;
        };
        let Some((next, selected)) =
            resume_field_occurrence(draft, next, visit.counterpart.as_ref())
        else {
            return;
        };
        let visit = FieldVisit {
            expanded: visit.expanded,
            find_origin_branch: None,
            counterpart: Some(leaving),
            other_scope: FieldScopeOccurrences {
                current: visit.other_scope.counterpart.clone(),
                counterpart: visit.other_scope.current.clone(),
            },
        };
        self.show_binding_lens_at(next, selected, Some(visit), w, c);
    }

    fn turn_binding_lens_page(
        &mut self,
        painted: &FocusHandle,
        next: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(panel) = self.binding_lens.as_ref().filter(|panel| {
            panel.page_control(next) == Some(painted)
                && painted.is_rendered(w)
                && self.binding_lens_current(panel)
        }) else {
            return;
        };
        let Some(page) = panel.lens.adjacent_page(next) else {
            return;
        };
        let Some(lens) = self.document.editable().and_then(|draft| {
            if panel.legacy_variable_list {
                self.variables
                    .as_ref()?
                    .legacy_inspected_declaration_index(
                        &self.document_session,
                        draft,
                        &panel.lens.variable,
                        c,
                    )?;
            }
            inspect_lens_page(draft, &panel.lens, page)
        }) else {
            return;
        };
        // Keep the real Variables visit while refreshing row paint. Finder
        // reviews are not legacy declaration visits and never gain a pager.
        let legacy = panel.legacy_variable_list;
        let visit = panel.field_visit.clone();
        self.show_binding_lens_at(lens, 0, visit, w, c);
        if legacy && let Some(panel) = &mut self.binding_lens {
            panel.legacy_variable_list = true;
        }
    }

    fn activate_binding_lens_row(
        &mut self,
        index: usize,
        painted: &FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.binding_lens.as_ref().is_some_and(|panel| {
            panel.table.is_none()
                && panel.rows.get(index) == Some(painted)
                && painted.is_rendered(w)
                && self.binding_lens_current(panel)
                && (!panel.legacy_variable_list
                    || !panel.has_usage_pages()
                    || self.document.editable().is_some_and(|draft| {
                        self.variables.as_ref().is_some_and(|form| {
                            form.legacy_inspected_declaration_index(
                                &self.document_session,
                                draft,
                                &panel.lens.variable,
                                c,
                            )
                            .is_some()
                        })
                    }))
        }) {
            self.close_binding_lens(Some(index), w, c);
        }
    }

    fn binding_lens_key(&mut self, event: &KeyDownEvent, w: &mut Window, c: &mut Context<Self>) {
        if self
            .binding_lens
            .as_ref()
            .is_some_and(|panel| panel.table.is_some() || panel.finder.is_some())
        {
            return;
        }
        let current = self
            .binding_lens
            .as_ref()
            .is_some_and(|panel| self.binding_lens_current(panel));
        let offer = self.binding_lens.as_ref().is_some_and(|panel| {
            self.binding_lens_table_ready(panel, c) && panel.table_button.is_rendered(w)
        });
        let paired = self.binding_lens.as_ref().and_then(|panel| {
            panel
                .pair_button
                .is_rendered(w)
                .then(|| self.paired_field_for_panel(panel))
                .flatten()
        });
        let passive_find = self
            .binding_lens
            .as_ref()
            .is_some_and(|panel| self.variables_find_uses_is_open(&panel.lens));
        let presentation_offer = self.binding_lens.as_ref().is_some_and(|panel| {
            self.binding_lens_dock_available(panel, w) && panel.presentation_button.is_rendered(w)
        });
        let Some(panel) = &mut self.binding_lens else {
            return;
        };
        let branch_offer =
            current && panel.lens.can_limit_to_branch() && panel.branch_button.is_rendered(w);
        let page_offer = |next| {
            current
                && panel
                    .page_control(next)
                    .is_some_and(|handle| handle.is_rendered(w))
        };
        let resume_offer =
            current && panel.parked_find.is_some() && panel.resume_find.is_rendered(w);
        let declaration_offer =
            current && panel.field_visit.is_some() && panel.declaration_button.is_rendered(w);
        let find_offer = current
            && matches!(&panel.lens.origin, Origin::Field { .. })
            && panel.lens.total > 0
            && panel.find_button.is_rendered(w);
        let previous_offer = page_offer(false);
        let next_offer = page_offer(true);
        let key = &event.keystroke;
        let default = key.modifiers == Modifiers::default();
        match key.key.as_str() {
            "f" if key.modifiers == Modifiers::control()
                && !event.is_held
                && current
                && matches!(&panel.lens.origin, Origin::Field { .. })
                && panel.lens.total > 0 =>
            {
                self.begin_lens_find(None, w, c);
            }
            "escape" if default && !event.is_held => self.close_binding_lens(None, w, c),
            "tab"
                if (offer
                    || branch_offer
                    || previous_offer
                    || next_offer
                    || paired.is_some()
                    || resume_offer
                    || declaration_offer
                    || presentation_offer
                    || find_offer)
                    && (default || key.modifiers == Modifiers::shift()) =>
            {
                let first = panel.selected_row().unwrap_or(&panel.close);
                let stops: Vec<_> = [
                    Some(first),
                    offer.then_some(&panel.table_button),
                    branch_offer.then_some(&panel.branch_button),
                    previous_offer.then_some(&panel.previous_page),
                    next_offer.then_some(&panel.next_page),
                    Some(&panel.close),
                    paired.is_some().then_some(&panel.pair_button),
                    resume_offer.then_some(&panel.resume_find),
                    find_offer.then_some(&panel.find_button),
                    declaration_offer.then_some(&panel.declaration_button),
                    // Preserve the reverse route from the active usage to
                    // Expand/Dock and then Declaration; Find remains reachable.
                    presentation_offer.then_some(&panel.presentation_button),
                ]
                .into_iter()
                .flatten()
                .collect();
                let index = stops
                    .iter()
                    .position(|handle| handle.is_focused(w))
                    .unwrap_or(0);
                let step = if default { 1 } else { stops.len() - 1 };
                let target = stops[(index + step) % stops.len()];
                w.focus(target, c);
                if target == first {
                    panel.reveal_selected();
                }
                c.notify();
            }
            "tab" if default || key.modifiers == Modifiers::shift() => {
                if current
                    && panel.close.is_focused(w)
                    && let Some(row) = panel.selected_row()
                {
                    w.focus(row, c);
                    panel.reveal_selected();
                } else {
                    w.focus(&panel.close, c);
                }
                c.notify();
            }
            "enter" | "space" if default && panel.find_button.is_focused(w) => {
                if find_offer && !event.is_held {
                    let painted = panel.find_button.clone();
                    self.begin_lens_find(Some(&painted), w, c);
                }
            }
            "enter" | "space" if default && panel.resume_find.is_focused(w) => {
                if resume_offer && !event.is_held {
                    let painted = panel.resume_find.clone();
                    self.resume_lens_find(&painted, w, c);
                }
            }
            "enter" | "space" if default && panel.declaration_button.is_focused(w) => {
                if declaration_offer && !event.is_held {
                    let painted = panel.declaration_button.clone();
                    self.show_lens_declaration(&painted, w, c);
                }
            }
            "enter" | "space" if default && panel.presentation_button.is_focused(w) => {
                if presentation_offer
                    && !event.is_held
                    && let Some(visit) = &panel.field_visit
                {
                    let painted = panel.presentation_button.clone();
                    let expanded = visit.expanded;
                    self.toggle_binding_lens_presentation(&painted, expanded, w, c);
                }
            }
            "enter" | "space" if default && panel.branch_button.is_focused(w) => {
                if branch_offer && !event.is_held {
                    let painted = panel.branch_button.clone();
                    self.switch_binding_lens_branch(&painted, w, c);
                }
                // Retired scope focus is an inert escape hatch, not a row or
                // an invitation to dismiss/reopen the modal with Enter.
            }
            "enter" | "space" if default && panel.pair_button.is_focused(w) => {
                if !event.is_held
                    && let Some(offered) = paired
                {
                    let painted = panel.pair_button.clone();
                    self.inspect_binding_lens_pair(&painted, &offered, w, c);
                }
            }
            "pageup" | "pagedown" if default && panel.has_usage_pages() => {
                let next = key.key == "pagedown";
                if !event.is_held && current && panel.has_paging_focus(w) {
                    let painted = if next && next_offer {
                        Some(panel.next_page.clone())
                    } else if !next && previous_offer {
                        Some(panel.previous_page.clone())
                    } else {
                        None
                    };
                    if let Some(painted) = painted {
                        self.turn_binding_lens_page(&painted, next, w, c);
                    }
                }
            }
            "enter" | "space"
                if default
                    && (panel.previous_page.is_focused(w) || panel.next_page.is_focused(w)) =>
            {
                let next = panel.next_page.is_focused(w);
                let available = if next { next_offer } else { previous_offer };
                if !event.is_held && available {
                    let painted = if next {
                        panel.next_page.clone()
                    } else {
                        panel.previous_page.clone()
                    };
                    self.turn_binding_lens_page(&painted, next, w, c);
                }
            }
            "enter" | "space" if default && !event.is_held => {
                if offer && panel.table_button.is_focused(w) {
                    let painted = panel.table_button.clone();
                    self.open_binding_use_table(&painted, w, c);
                    w.prevent_default();
                    c.stop_propagation();
                    return;
                }
                let row = current
                    .then(|| panel.rows.iter().position(|handle| handle.is_focused(w)))
                    .flatten();
                if passive_find {
                    if panel.close.is_focused(w) {
                        self.close_binding_lens(None, w, c);
                    }
                } else if matches!(&panel.lens.origin, Origin::Field { .. })
                    || !panel.step_rows.is_empty()
                    || (panel.legacy_variable_list && panel.has_usage_pages())
                {
                    if let Some(index) = row {
                        // A keyboard selection uses the exact same current
                        // rendered row receipt as its pointer activation.
                        let painted = panel.rows[index].clone();
                        self.activate_binding_lens_row(index, &painted, w, c);
                    } else if panel.close.is_focused(w) {
                        self.close_binding_lens(None, w, c);
                    }
                } else {
                    self.close_binding_lens(row, w, c);
                }
            }
            "up" | "down" | "home" | "end"
                if default && current && panel.selected_row().is_some() =>
            {
                // Header and footer controls must retain their own focus.
                if let Some(at) = panel.order.iter().position(|&row| {
                    let focus = panel.row_focus(row);
                    focus.is_focused(w) && focus.is_rendered(w)
                }) {
                    let last = panel.order.len() - 1;
                    let index = match key.key.as_str() {
                        "home" => 0,
                        "end" => last,
                        "up" => at.saturating_sub(1),
                        _ => (at + 1).min(last),
                    };
                    let row = panel.order[index];
                    match row {
                        LensRow::Field(i) => {
                            panel.selected = i;
                            panel.selected_step = None;
                        }
                        LensRow::Step(i) => panel.selected_step = Some(i),
                    }
                    panel.scroll.scroll_to_item(index);
                    w.focus(panel.row_focus(row), c);
                    c.notify();
                }
            }
            _ => return,
        }
        w.prevent_default();
        c.stop_propagation();
    }

    /// The steps that use it with a form of their own.
    fn lens_steps(&self, lens: &Lens, theme: Theme) -> Stateful<Div> {
        let locale = self.locale;
        let lines = lens
            .steps
            .iter()
            .enumerate()
            .map(|(at, step)| self.lens_step_row(at, step));
        let more = (lens.more_steps > 0).then(|| {
            let more = locale.quantity(lens.more_steps);
            match locale {
                Locale::En => format!("and {more} more steps"),
                Locale::Vi => format!("và {more} bước nữa"),
            }
        });
        div()
            .id("binding-lens-steps")
            .flex()
            .flex_none()
            .flex_col()
            .gap_1()
            .max_h(px(160.))
            .overflow_y_scroll()
            .children(lines)
            .children(more.map(|more| div().text_color(rgb(theme.muted)).child(more)))
    }

    fn lens_step_row(&self, at: usize, step: &super::binding_lens_query::StepUse) -> Stateful<Div> {
        let locale = self.locale;
        let draft = self.document.editable();
        let title = draft.and_then(|draft| {
            let node = draft.node(&step.node)?;
            Some(draft.localized_title(node, locale).to_owned())
        });
        let how = locale.label(match (step.reads, step.writes) {
            (true, true) => Msg::Source("uses it and fills it", "dùng và điền mục dữ liệu này"),
            (true, false) => Msg::Source("uses it", "dùng mục dữ liệu này"),
            _ => Msg::Source("fills it", "điền mục dữ liệu này"),
        });
        let words = format!("#{} · {}: {how}", step.ordinal, title.unwrap_or_default());
        div()
            .id(format!("binding-lens-step-{}", step.node.as_str()))
            .debug_selector(move || format!("binding-lens-step-{at}"))
            .role(Role::ListItem)
            .aria_label(words.clone())
            .flex_none()
            .whitespace_normal()
            .child(words)
    }

    fn binding_lens_dock_available(&self, panel: &Panel, window: &Window) -> bool {
        // The whole window: the docked lens lies below the bar of the
        // workbench, which needs no row of its own for the window buttons.
        let viewport = window.viewport_size();
        viewport.width >= px(960.)
            && viewport.height >= px(640.)
            && panel.field_visit.is_some()
            && panel.finder.is_none()
            && panel.table.is_none()
            && self.binding_lens_current(panel)
    }

    pub(super) fn binding_lens_is_contextual(&self, panel: &Panel, window: &Window) -> bool {
        self.binding_lens_dock_available(panel, window)
            && panel
                .field_visit
                .as_ref()
                .is_some_and(|visit| !visit.expanded)
    }

    // Separate presentation aperture, never a persisted layout or editor
    // mutation. The same shell solver measures the remaining Workbench.
    fn contextual_lens_width(window: &Window) -> i32 {
        let (width, _) = adaptive::viewport(window);
        (width * 34 / 100).clamp(336, 460)
    }

    /// What the docked lens takes at the right of everything below the bar.
    pub(super) fn docked_lens_width(&self, window: &Window) -> Option<f32> {
        let (width, _) = self.contextual_lens_workbench_aperture(window)?;
        Some((adaptive::viewport(window).0 - width) as f32)
    }

    pub(super) fn contextual_lens_workbench_aperture(&self, window: &Window) -> Option<(i32, i32)> {
        let panel = self.binding_lens.as_ref()?;
        if !self.binding_lens_is_contextual(panel, window) {
            return None;
        }
        let (width, height) = adaptive::viewport(window);
        Some((width - Self::contextual_lens_width(window), height))
    }

    fn toggle_binding_lens_presentation(
        &mut self,
        painted: &FocusHandle,
        expanded: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.binding_lens.as_ref().filter(|panel| {
            panel.presentation_button == *painted
                && painted.is_rendered(window)
                && window.is_window_active()
                && self.binding_lens_dock_available(panel, window)
        }) else {
            return;
        };
        let Some(visit) = panel
            .field_visit
            .as_ref()
            .filter(|visit| visit.expanded == expanded)
        else {
            return;
        };
        let new_mode = !visit.expanded;
        let panel = self.binding_lens.as_mut().unwrap();
        panel.field_visit.as_mut().unwrap().expanded = new_mode;
        // Presentation is not a new Lens visit. Keep the actual authored row,
        // its painted identity, scope and parent Properties opener.
        if let Some(row) = panel.rows.get(panel.selected) {
            panel.reveal_selected();
            window.focus(row, cx);
        } else {
            window.focus(&panel.close, cx);
        }
        cx.notify();
    }

    fn show_lens_declaration(
        &mut self,
        painted: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(_) = self.binding_lens.as_ref().filter(|panel| {
            panel.field_visit.is_some()
                && panel.finder.is_none()
                && panel.table.is_none()
                && panel.declaration_details.is_none()
                && panel.declaration_button == *painted
                && painted.is_rendered(w)
                && w.is_window_active()
                && self.binding_lens_current(panel)
        }) else {
            return;
        };
        let details = DeclarationDetails {
            uses: cx.focus_handle().tab_stop(true),
            origin: cx.focus_handle().tab_stop(true),
        };
        w.focus(&details.uses, cx);
        self.binding_lens.as_mut().unwrap().declaration_details = Some(details);
        cx.notify();
    }

    fn close_lens_declaration(
        &mut self,
        painted: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.binding_lens.as_ref().filter(|panel| {
            panel
                .declaration_details
                .as_ref()
                .is_some_and(|detail| &detail.uses == painted && painted.is_rendered(w))
        }) else {
            return;
        };
        let current = self.binding_lens_current(panel);
        let panel = self.binding_lens.as_mut().unwrap();
        panel.declaration_details = None;
        if current && let Some(focus) = panel.rows.get(panel.selected).cloned() {
            w.focus(&focus, cx);
            Self::reveal_lens_row_after_paint(panel.selected, focus, w, cx);
        } else {
            w.focus(&panel.close, cx);
        }
        cx.notify();
    }

    fn return_from_declaration_to_field(
        &mut self,
        painted: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.binding_lens.as_ref().is_some_and(|panel| {
            panel
                .declaration_details
                .as_ref()
                .is_some_and(|detail| &detail.origin == painted && painted.is_rendered(w))
                && w.is_window_active()
                && panel.field_visit.is_some()
                && self.binding_lens_current(panel)
        }) {
            self.close_binding_lens(None, w, cx);
        }
    }

    /// Shared declared-binding summary for the actual Lens list and declaration
    /// detail. Use native Studio tokens/icons, not a second inspection table.
    /// The current gate remains at both call sites; no value is observed.
    fn lens_authored_summary(&self, panel: &Panel, theme: Theme, compact: bool) -> AnyElement {
        let variable = &panel.lens.variable;
        let scope = self.locale.label(match variable.scope {
            Scope::Local => Msg::Source("Local data item", "Mục dữ liệu cục bộ"),
            Scope::Input => Msg::Source("Workflow input", "Đầu vào quy trình"),
            Scope::Output => Msg::Source("Workflow output", "Đầu ra quy trình"),
        });
        let scope_type = format!("{scope} · {:?}", variable.ty);
        let provenance = self.locale.label(Msg::Dv21ProvenanceDeclaration);
        let withheld = self.locale.label(Msg::Dv21ValueWithheld);
        div()
            .id("binding-lens-authored-summary")
            .debug_selector(|| "binding-lens-authored-summary".into())
            .role(Role::Group)
            .aria_label(
                self.locale
                    .label(Msg::Source("Set in the workflow", "Đặt trong quy trình")),
            )
            .flex()
            .flex_col()
            .flex_none()
            .min_w_0()
            .gap_1()
            .p_2()
            .bg(rgb(theme.panel))
            .border_1()
            .border_color(rgb(theme.border))
            .rounded(px(metrics::CONTROL_RADIUS))
            .child(
                div()
                    .flex()
                    .items_start()
                    .min_w_0()
                    .gap_2()
                    .child(Icon::Variable.glyph(theme.ink))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .id("binding-lens-declaration-name")
                                    .role(Role::Label)
                                    .debug_selector(|| "binding-lens-declaration-name".into())
                                    .aria_label(panel.declaration.clone())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme.ink))
                                    .line_clamp(if compact { 1 } else { 2 })
                                    .child(panel.declaration.clone()),
                            )
                            .child(
                                div()
                                    .id("binding-lens-declaration-scope-type")
                                    .role(Role::Label)
                                    .debug_selector(|| "binding-lens-declaration-scope-type".into())
                                    .aria_label(scope_type.clone())
                                    .text_size(px(metrics::CAPTION))
                                    .text_color(rgb(theme.muted))
                                    .truncate()
                                    .child(scope_type),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .id("binding-lens-provenance")
                            .role(Role::Label)
                            .debug_selector(|| "binding-lens-provenance".into())
                            .aria_label(provenance)
                            .min_w_0()
                            .text_color(rgb(theme.muted))
                            .text_size(px(metrics::CAPTION))
                            .line_clamp(1)
                            .child(provenance),
                    )
                    .child(
                        div()
                            .id("binding-lens-value-withheld")
                            .role(Role::Status)
                            .debug_selector(|| "binding-lens-value-withheld".into())
                            .aria_label(withheld)
                            .flex()
                            .items_center()
                            .min_w_0()
                            .gap_1()
                            .text_color(rgb(theme.muted))
                            .text_size(px(metrics::CAPTION))
                            .child(Icon::Lock.glyph(theme.muted))
                            .child(div().min_w_0().line_clamp(1).child(withheld)),
                    ),
            )
            .into_any_element()
    }

    fn lens_declaration_view(
        &self,
        panel: &Panel,
        details: &DeclarationDetails,
        theme: Theme,
        contextual: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let title = self.locale.label(Msg::Source(
            "Data item in the workflow",
            "Mục dữ liệu trong quy trình",
        ));
        let back_label = self
            .locale
            .label(Msg::Source("Back to uses", "Về nơi sử dụng"));
        let current = self.binding_lens_current(panel);
        let variable = &panel.lens.variable;
        let scope = self.locale.label(match variable.scope {
            Scope::Local => Msg::Source("Local data item", "Mục dữ liệu cục bộ"),
            Scope::Input => Msg::Source("Workflow input", "Đầu vào quy trình"),
            Scope::Output => Msg::Source("Workflow output", "Đầu ra quy trình"),
        });
        let field = self
            .locale
            .label(Msg::Source("Data item ID", "ID mục dữ liệu"));
        let back = &details.uses;
        let origin = &details.origin;
        let back_click = back.clone();
        let back_key = back.clone();
        let origin_key = origin.clone();
        let origin_click = origin.clone();
        let origin_label = self.locale.label(Msg::Source("Back to field", "Về trường"));
        div()
            .id("binding-lens-declaration-dialog")
            .debug_selector(|| "binding-lens-declaration-dialog".into())
            .role(Role::Dialog)
            .aria_label(title)
            .flex()
            .flex_col()
            .gap_2()
            .when(contextual, |panel| {
                panel.w_full().h_full().min_h_0().bg(rgb(theme.workspace))
            })
            .when(!contextual, |panel| {
                panel
                    .w(px(460.))
                    .max_w_full()
                    .max_h_full()
                    .bg(rgb(theme.workspace))
                    .border_1()
                    .border_color(rgb(theme.control_outline))
                    .rounded(px(metrics::DIALOG_RADIUS))
                    .shadow_lg()
            })
            .p_3()
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, w, c| {
                let key = &event.keystroke;
                match key.key.as_str() {
                    "escape" if key.modifiers == Modifiers::default() => {
                        if !event.is_held {
                            this.close_lens_declaration(&back_key, w, c);
                        }
                    }
                    "enter" | "space" if key.modifiers == Modifiers::default() => {
                        if !event.is_held {
                            if origin_key.is_focused(w) {
                                this.return_from_declaration_to_field(&origin_key, w, c);
                            } else if back_key.is_focused(w) {
                                this.close_lens_declaration(&back_key, w, c);
                            }
                        }
                    }
                    "tab"
                        if key.modifiers == Modifiers::default()
                            || key.modifiers == Modifiers::shift() =>
                    {
                        if back_key.is_focused(w) && origin_key.is_rendered(w) {
                            w.focus(&origin_key, c);
                        } else {
                            w.focus(&back_key, c);
                        }
                    }
                    _ => return,
                }
                w.prevent_default();
                c.stop_propagation();
            }))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .when(current, |dialog| {
                let caption = format!("{} · {scope} · {:?}", panel.declaration, variable.ty);
                let identity = format!("{field}: {}", variable.id.as_str());
                dialog.child(
                    div()
                        .id("binding-lens-declaration-identity")
                        .role(Role::Label)
                        .aria_label(format!("{caption} · {identity}"))
                        .min_h_0()
                        .when(contextual, |content| content.flex_1())
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(self.lens_authored_summary(panel, theme, false))
                        .child(
                            div()
                                .id("binding-lens-declaration-stable-id")
                                .role(Role::Label)
                                .aria_label(identity.clone())
                                .debug_selector(|| "binding-lens-declaration-stable-id".into())
                                .text_size(px(metrics::CAPTION))
                                .text_color(rgb(theme.muted))
                                .whitespace_normal()
                                .child(identity),
                        ),
                )
            })
            .when(!current, |dialog| {
                dialog.child(self.locale.label(Msg::Dv21ProvenanceUnavailable))
            })
            .child(
                crate::ui::dialog::footer()
                    .child(
                        button(theme, back)
                            .debug_selector(|| "binding-lens-declaration-back".into())
                            .track_focus(back)
                            .aria_label(back_label)
                            .px_2()
                            .child(back_label)
                            .on_click(cx.listener(move |this, _, w, c| {
                                this.close_lens_declaration(&back_click, w, c);
                            })),
                    )
                    .when(current, |footer| {
                        footer.child(
                            button(theme, origin)
                                .debug_selector(|| "binding-lens-declaration-back-field".into())
                                .track_focus(origin)
                                .aria_label(origin_label)
                                .px_2()
                                .child(origin_label)
                                .on_click(cx.listener(move |this, _, w, c| {
                                    this.return_from_declaration_to_field(&origin_click, w, c);
                                })),
                        )
                    }),
            )
            .into_any_element()
    }

    pub(super) fn contextual_binding_lens(
        &self,
        panel: &Panel,
        workbench: Stateful<Div>,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let bar = px(self.bar_height.get());
        let width = px(Self::contextual_lens_width(window) as f32);
        let scrim = |id: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .absolute()
                .left_0()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, w, c| {
                    w.prevent_default();
                    c.stop_propagation();
                })
                .on_mouse_down(MouseButton::Right, |_, w, c| {
                    w.prevent_default();
                    c.stop_propagation();
                })
        };
        div()
            .id("binding-lens-contextual")
            .debug_selector(|| "binding-lens-contextual".into())
            .relative()
            .size_full()
            .overflow_hidden()
            // The bar goes on over the lens: there is one row at the top.
            .child(ContextualBackground(workbench))
            .child(
                scrim("binding-lens-bar-scrim")
                    .top_0()
                    .right_0()
                    .h(bar)
                    .children(self.bar_drag_area()),
            )
            .child(
                scrim("binding-lens-authored-workbench")
                    .top(bar)
                    .right(width)
                    .bottom_0(),
            )
            .child(
                div()
                    .id("binding-lens-side-dock")
                    .debug_selector(|| "binding-lens-side-dock".into())
                    .absolute()
                    .top(bar)
                    .right_0()
                    .bottom_0()
                    .w(width)
                    .min_h_0()
                    .border_l_1()
                    .border_color(rgb(theme.control_outline))
                    .child(self.binding_lens_view(panel, theme, true, window, cx)),
            )
    }

    pub(super) fn binding_lens_view(
        &self,
        panel: &Panel,
        theme: Theme,
        contextual: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        if let Some(finder) = &panel.finder {
            return binding_lens_overlay(theme, self.lens_find_view(panel, finder, theme, cx))
                .into_any_element();
        }
        if let Some(table) = &panel.table {
            return binding_lens_overlay(
                theme,
                self.binding_use_table_view(panel, table, theme, cx),
            )
            .into_any_element();
        }
        if let Some(details) = &panel.declaration_details {
            return self.binding_lens_shell(
                panel,
                theme,
                contextual,
                self.lens_declaration_view(panel, details, theme, contextual, cx),
            );
        }
        let lens = &panel.lens;
        let current = self.binding_lens_current(panel);
        let passive_find = self.variables_find_uses_is_open(lens);
        let declared_json = current && lens.json_declared_target;
        // Only fill the otherwise empty slot. Keep the existing Parse notice
        // or navigable rows when present, rather than duplicating provenance.
        let declared_extract =
            current && !declared_json && lens.uses.is_empty() && lens.extract_json_declared_target;
        let vi = self.locale == Locale::Vi;
        let expanded = panel
            .field_visit
            .as_ref()
            .is_some_and(|visit| visit.expanded);
        let title = self.locale.label(if contextual {
            Msg::Source(
                "Where used · Selected field",
                "Nơi sử dụng · Trường đã chọn",
            )
        } else if expanded {
            Msg::Source("Everywhere it is used", "Mọi nơi sử dụng")
        } else {
            WHERE_USED
        });
        let origin_caption = if (contextual || expanded)
            && let Origin::Field { entry, index, .. } = &lens.origin
            && let Some(field) = entry.fields().nth(*index)
            && let Some(label) = crate::catalog::binding_label(entry.id, field)
        {
            let role = self.locale.label(match field.role {
                FieldRole::Output => Msg::Source("Output", "Đầu ra"),
                _ => Msg::Source("Input", "Đầu vào"),
            });
            Some(format!(
                "{} · {role} · {}",
                self.locale.label(entry.title),
                self.locale.label(label)
            ))
        } else {
            None
        };
        let close = self.locale.label(if expanded {
            Msg::Source("Back to field", "Về trường")
        } else {
            Msg::Source("Close", "Đóng")
        });
        let scope = match lens.variable.scope {
            Scope::Input if vi => "Đầu vào quy trình",
            Scope::Output if vi => "Đầu ra quy trình",
            Scope::Local if vi => "Mục dữ liệu cục bộ",
            Scope::Input => "Workflow input",
            Scope::Output => "Workflow output",
            Scope::Local => "Local data item",
        };
        let declaration =
            current.then(|| format!("{scope} · {:?} · {}", lens.variable.ty, panel.declaration));
        let unavailable = self.locale.label(Msg::Dv21ProvenanceUnavailable);
        let aria = format!(
            "{title} · {}",
            declaration.as_deref().unwrap_or(unavailable)
        );
        let declaration_origin = matches!(&lens.origin, Origin::Variables);
        let caption = self.locale.label(if declaration_origin {
            Msg::Source("References · All branches", "Tham chiếu · Mọi nhánh")
        } else if lens.branch_only() {
            Msg::Source(
                "Fields that use it · This branch",
                "Trường đang dùng · Nhánh này",
            )
        } else {
            Msg::Source(
                "Fields that use it · All branches",
                "Trường đang dùng · Mọi nhánh",
            )
        });
        let paged = panel.has_usage_pages();
        let count = if paged {
            let (first, last) = lens.shown_range();
            let page = self.locale.label(Msg::Source("Page", "Trang"));
            format!(
                "{caption} · {first}–{last}/{} · {page} {}/{}",
                lens.total,
                lens.page() + 1,
                lens.pages()
            )
        } else {
            format!("{caption} · {}/{}", lens.shown_count(), lens.total)
        };
        let compact_rows = window_frame::screen_size(window).width < px(960.)
            || window_frame::screen_size(window).height < px(640.);
        let rows = panel
            .order
            .iter()
            .filter(|_| current)
            .map(|&row| {
                let i = match row {
                    LensRow::Field(i) => i,
                    LensRow::Step(i) => {
                        return self
                            .lens_step_row(i, &lens.steps[i])
                            .track_focus(&panel.step_rows[i])
                            .when(passive_find, |row| {
                                row.role(Role::ListBoxOption)
                                    .aria_selected(panel.selected_step == Some(i))
                            })
                            .focus_visible(move |style| {
                                theme.focus_ring(style.bg(rgb(theme.selection)))
                            })
                            .into_any_element();
                    }
                };
                let usage = &lens.uses[i];
                let field = usage
                    .entry
                    .fields()
                    .nth(usage.field_index)
                    .expect("resolved field");
                let role = match (&field.role, vi) {
                    (FieldRole::Output, true) => "Đích",
                    (FieldRole::Output, false) => "Target",
                    (_, true) => "Nguồn",
                    (_, false) => "Source",
                };
                let action = self.locale.label(usage.entry.title);
                let label = self.locale.label(
                    crate::catalog::binding_label(usage.entry.id, field).expect("form field"),
                );
                let detail = format!("{role} · {label}");
                let ordinal = format!("#{} · {action}", usage.ordinal);
                let hint = structured_hint(field);
                let mut aria = hint.map_or_else(
                    || format!("{ordinal} · {detail}"),
                    |kind| format!("{ordinal} · {detail} · {kind}"),
                );
                let branch = usage
                    .branch
                    .map(|branch| branch_location_label(self.locale, branch));
                if let Some(branch) = &branch {
                    aria.push_str(" · ");
                    aria.push_str(branch);
                }
                let painted = panel.rows[i].clone();
                // A Field usage may have a different identity at the same
                // visible index after paging or an explicit scope change.
                let id: ElementId = if matches!(&lens.origin, Origin::Field { .. })
                    || (panel.legacy_variable_list && paged)
                {
                    (&painted).into()
                } else {
                    ("binding-use", i).into()
                };
                let row = button(theme, id)
                    .debug_selector(move || format!("binding-use-{i}"))
                    .aria_label(aria)
                    .aria_description(self.locale.label(if passive_find {
                        Msg::Source(
                            "Use the arrow keys to move through the list.",
                            "Dùng phím mũi tên để duyệt nơi sử dụng.",
                        )
                    } else {
                        Msg::Source(
                            "Press Enter to open this field.",
                            "Nhấn Enter để mở trường này.",
                        )
                    }))
                    .track_focus(&panel.rows[i])
                    .px_2()
                    .h(px(match (compact_rows, branch.is_some()) {
                        (true, true) => 54.,
                        (true, false) => 42.,
                        (false, true) => 56.,
                        (false, false) => 48.,
                    }))
                    .w_full()
                    .min_w_0()
                    .when(
                        panel.selected_step.is_none() && panel.selected == i,
                        |row| row.bg(rgb(theme.selection)),
                    )
                    .when(passive_find, |row| {
                        row.role(Role::ListBoxOption)
                            .cursor_default()
                            .aria_selected(panel.selected_step.is_none() && panel.selected == i)
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(ordinal))
                            .child(div().truncate().text_color(rgb(theme.muted)).child(detail))
                            .when_some(branch, |row, branch| {
                                row.child(
                                    div()
                                        .debug_selector(move || format!("binding-use-branch-{i}"))
                                        .truncate()
                                        .text_size(px(metrics::CAPTION))
                                        .text_color(rgb(theme.muted))
                                        .child(branch),
                                )
                            }),
                    )
                    .when_some(hint, |row, kind| {
                        row.child(
                            div()
                                .debug_selector(move || format!("binding-use-structured-{i}"))
                                .flex_none()
                                .px_1()
                                .text_size(px(metrics::CAPTION))
                                .text_color(rgb(theme.muted))
                                .child(kind),
                        )
                    })
                    .when(!passive_find, |row| {
                        row.child(Icon::Right.glyph(theme.ink))
                            .on_click(cx.listener(move |this, _, w, c| {
                                this.activate_binding_lens_row(i, &painted, w, c);
                            }))
                    });
                row.into_any_element()
            })
            .collect::<Vec<_>>();
        let short = window_frame::screen_size(window).height < px(400.);
        let dialog = div()
            .id("binding-lens-dialog")
            .debug_selector(|| "binding-lens-dialog".into())
            .role(Role::Dialog)
            .aria_label(aria)
            .flex()
            .flex_col()
            .gap_2()
            .when(contextual,|panel|panel.w_full().h_full().min_h_0().bg(rgb(theme.workspace)))
            .when(!contextual,|panel|panel.w(px(if expanded {740.}else{460.})).max_w_full().max_h_full()
                .bg(rgb(theme.workspace)).border_1().border_color(rgb(theme.control_outline))
                .rounded(px(metrics::DIALOG_RADIUS)).shadow_lg())
            .p_3()
            .when(short, |dialog| dialog.p_1().gap_1())
            .on_key_down(cx.listener(Self::binding_lens_key))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().line_clamp(2).font_weight(FontWeight::SEMIBOLD).child(title))
                    .when(self.binding_lens_dock_available(panel, window), |heading| {
                        let (name, caption) = if expanded {
                            (Msg::Source("Show beside the selected field", "Hiện cạnh trường đã chọn"),
                             Msg::Source("Dock", "Gắn"))
                        } else {
                            (Msg::Source("Show everywhere it is used", "Hiện mọi nơi sử dụng"),
                             Msg::Source("Expand", "Mở rộng"))
                        };
                        let painted = panel.presentation_button.clone();
                        heading.child(
                            button(theme, &panel.presentation_button)
                                .debug_selector(|| "binding-lens-presentation-toggle".into())
                                .track_focus(&panel.presentation_button)
                                .aria_label(self.locale.label(name))
                                .flex_none()
                                .px_2()
                                .child(self.locale.label(caption))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.toggle_binding_lens_presentation(&painted, expanded, window, cx);
                                })),
                        )
                    })
                    .when(current && matches!(&lens.origin, Origin::Field { .. }) && lens.total > 0, |heading| {
                        let label = self.locale.label(Msg::Source("Find where used", "Tìm nơi sử dụng"));
                        let caption = self.locale.label(Msg::Source("Find", "Tìm"));
                        let hint = format!("{label} (Ctrl+F)");
                        let painted = panel.find_button.clone();
                        heading.child(
                            button(theme, &panel.find_button)
                                .debug_selector(|| "binding-lens-find".into())
                                .track_focus(&panel.find_button)
                                .aria_label(label)
                                .aria_description(hint.clone())
                                .tooltip(commands::tip(theme, &hint))
                                .flex_none()
                                .px_2()
                                .child(caption)
                                .on_click(cx.listener(move |this, _, w, c| {
                                    this.begin_lens_find(Some(&painted), w, c)
                                })),
                        )
                    }),
            )
            .when_some(origin_caption, |dialog, origin| {
                dialog.child(
                    div()
                        .id("binding-lens-contextual-origin")
                        .debug_selector(|| "binding-lens-contextual-origin".into())
                        .role(Role::Status)
                        .aria_label(origin.clone())
                        .text_color(rgb(theme.muted))
                        .truncate()
                        .child(origin),
                )
            })
            .when_some(declaration, |dialog, _| {
                dialog
                    .child(self.lens_authored_summary(panel,theme,window_frame::screen_size(window).width<px(600.)))
                    .when(!paged, |dialog| {
                        dialog.child(
                            div()
                                .id("binding-lens-usage-count")
                                .debug_selector(||"binding-lens-usage-count".into())
                                .role(Role::Status).aria_label(count.clone())
                                .text_size(px(metrics::CAPTION))
                                .text_color(rgb(theme.muted))
                                .child(count.clone()),
                        )
                    })
                    .when(paged, |dialog| {
                        dialog.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .id("binding-lens-page-range")
                                        .debug_selector(|| "binding-lens-page-range".into())
                                        .role(Role::Status)
                                        .aria_label(count.clone())
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(metrics::CAPTION))
                                        .text_color(rgb(theme.muted))
                                        .child(count),
                                )
                                .children([false, true].into_iter().filter_map(|next| {
                                    let handle = panel.page_control(next)?;
                                    let (selector, caption, arrow) = if next {
                                        (
                                            "binding-lens-next-page",
                                            Msg::Source("Next page (Page Down)", "Trang sau (Page Down)"),
                                            "›",
                                        )
                                    } else {
                                        (
                                            "binding-lens-previous-page",
                                            Msg::Source("Previous page (Page Up)", "Trang trước (Page Up)"),
                                            "‹",
                                        )
                                    };
                                    let painted = handle.clone();
                                    Some(
                                        button(theme, handle)
                                            .debug_selector(move || selector.into())
                                            .track_focus(handle)
                                            .aria_label(self.locale.label(caption))
                                            .w(px(30.))
                                            .justify_center()
                                            .child(arrow)
                                            .on_click(cx.listener(move |this, _, w, c| {
                                                this.turn_binding_lens_page(&painted, next, w, c);
                                            })),
                                    )
                                })),
                        )
                    })
            })
            .when(!current, |dialog| {
                dialog
                    .child(
                        div()
                            .id("binding-lens-provenance-unavailable")
                            .debug_selector(|| "binding-lens-provenance-unavailable".into())
                            .role(Role::Status).aria_label(unavailable)
                            .when_some(panel.selected_row(), |notice, focus| {
                                notice.track_focus(focus)
                            })
                            .text_color(rgb(theme.muted))
                            .child(unavailable),
                    )
                    .when(lens.can_limit_to_branch(), |dialog| {
                        // The stale scope offer is not a button or a Tab stop.
                        // Its old focus only keeps the existing Close route
                        // reachable until Escape or Tab moves off it.
                        dialog.child(
                            div()
                                .absolute()
                                .size(px(0.))
                                .track_focus(&panel.branch_button),
                        )
                    })
            })
            .when(declared_json, |dialog| {
                dialog.child(
                    div()
                        .debug_selector(|| "binding-lens-json-target".into())
                        .text_color(rgb(theme.muted))
                        .child(self.locale.label(Msg::JsonLiteralDeclaredOutput)),
                )
            })
            .when(declared_extract, |dialog| {
                let label = self.locale.label(Msg::Source(
                    "A step that takes a value out of JSON saves it here. The value is not shown.",
                    "Bước Lấy giá trị từ JSON lưu kết quả vào đây. Giá trị không được hiện.",
                ));
                dialog.child(
                    div()
                        .id("binding-lens-extract-json-target")
                        .debug_selector(|| "binding-lens-extract-json-target".into())
                        .role(Role::Label)
                        .aria_label(label)
                        .text_color(rgb(theme.muted))
                        .child(label),
                )
            })
            .when(current && !declaration_origin && lens.typed_if_conditions > 0, |dialog| {
                let caption = self.locale.label(Msg::Source(
                    "Typed If condition references",
                    "Tham chiếu điều kiện Nếu có kiểu",
                ));
                let label = format!("{caption}: {}", lens.typed_if_conditions);
                dialog.child(
                    div()
                        .id("binding-lens-typed-if-conditions")
                        .debug_selector(|| "binding-lens-typed-if-conditions".into())
                        .role(Role::Label)
                        .aria_label(label.clone())
                        .text_color(rgb(theme.muted))
                        .child(label),
                )
            })
            .when_some(if current { loop_label(lens, self.locale) } else { None }, |dialog, label| {
                dialog.child(
                    div()
                        .id("binding-lens-loops")
                        .debug_selector(|| "binding-lens-loops".into())
                        .role(Role::Label)
                        .aria_label(label.clone())
                        .text_color(rgb(theme.muted))
                        .child(label),
                )
            })
            .when(current && !declaration_origin && lens.calls > 0, |dialog| {
                let caption = self.locale.label(Msg::Source(
                    "Steps that call a subflow with it",
                    "Số bước gọi quy trình con có dùng mục dữ liệu này",
                ));
                let label = format!("{caption}: {}", lens.calls);
                dialog.child(
                    div()
                        .id("binding-lens-calls")
                        .debug_selector(|| "binding-lens-calls".into())
                        .role(Role::Label)
                        .aria_label(label.clone())
                        .text_color(rgb(theme.muted))
                        .child(label),
                )
            })
            .when(current && !declaration_origin && !lens.steps.is_empty(), |dialog| {
                dialog.child(self.lens_steps(lens, theme))
            })
            .when(
                current && lens.uses.is_empty() && lens.steps.is_empty() && !declared_json && !declared_extract
                    && lens.typed_if_conditions == 0 && lens.loops == 0 && lens.calls == 0,
                |dialog| {
                    let guidance = match lens.variable.scope {
                        Scope::Input => Msg::VariableLensEmptyInput,
                        _ => Msg::VariableLensEmptyLocal,
                    };
                    dialog.child(
                        div()
                            .debug_selector(|| "binding-lens-empty".into())
                            .text_color(rgb(theme.muted))
                            .child(self.locale.label(guidance)),
                    )
                },
            )
            .child(
                div()
                    .id("binding-uses")
                    .debug_selector(||"binding-lens-uses-list".into())
                    .when(passive_find, |list| list.role(Role::ListBox).aria_label(title))
                    .min_h_0()
                    .when(contextual,|list|list.flex_1())
                    .when(!contextual,|list|list.max_h(px(320.)))
                    .overflow_y_scroll()
                    .track_scroll(&panel.scroll)
                    .children(rows),
            )
            .child(
                crate::ui::dialog::footer()
                    .when(short, |footer| footer.text_size(px(metrics::CAPTION)))
                    .when(self.binding_lens_table_ready(panel, cx), |footer| {
                        let label = self.locale.label(Msg::Source(
                            "View binding-use table",
                            "Xem bảng nơi sử dụng",
                        ));
                        let painted = panel.table_button.clone();
                        footer.child(
                            button(theme, &panel.table_button)
                                .debug_selector(|| "binding-lens-open-table".into())
                                .track_focus(&panel.table_button)
                                .px_2()
                                .aria_label(label)
                                .child(label)
                                .on_click(cx.listener(move |this, _, w, c| {
                                    this.open_binding_use_table(&painted, w, c);
                                })),
                        )
                    })
                    .when(current && lens.can_limit_to_branch(), |footer| {
                        let label = self.locale.label(if lens.branch_only() {
                            Msg::Source("Show all branches", "Hiện mọi nhánh")
                        } else {
                            Msg::Source("Show this branch", "Hiện nhánh này")
                        });
                        let description = self.locale.label(Msg::Source(
                            "Limit to the origin branch and its nested branches. No workflow changes.",
                            "Chỉ xem nhánh của trường và các nhánh con. Không đổi quy trình.",
                        ));
                        let painted = panel.branch_button.clone();
                        footer.child(
                            button(theme, &panel.branch_button)
                                .debug_selector(|| "binding-lens-branch-scope".into())
                                .track_focus(&panel.branch_button)
                                .aria_label(label)
                                .aria_description(description)
                                .px_2()
                                .child(label)
                                .on_click(cx.listener(move |this, _, w, c| {
                                    this.switch_binding_lens_branch(&painted, w, c);
                                })),
                        )
                    })
                    .when(self.can_resume_lens_find(panel), |footer| {
                        let label = self.locale.label(Msg::Source(
                            "Back to Find results",
                            "Về kết quả tìm",
                        ));
                        let painted = panel.resume_find.clone();
                        footer.child(
                            button(theme, &panel.resume_find)
                                .debug_selector(|| "binding-lens-resume-find".into())
                                .track_focus(&panel.resume_find)
                                .aria_label(label)
                                .px_2()
                                .child(label)
                                .on_click(cx.listener(move |this, _, w, c| {
                                    this.resume_lens_find(&painted, w, c);
                                })),
                        )
                    })
                    .when(current && panel.field_visit.is_some(), |footer| {
                        let label = self.locale.label(Msg::Source("Data item details", "Chi tiết mục dữ liệu"));
                        let painted = panel.declaration_button.clone();
                        footer.child(
                            button(theme, &panel.declaration_button)
                                .debug_selector(|| "binding-lens-declaration-details".into())
                                .track_focus(&panel.declaration_button)
                                .aria_label(label)
                                .px_2()
                                .child(label)
                                .on_click(cx.listener(move |this, _, w, c| {
                                    this.show_lens_declaration(&painted, w, c);
                                }))
                        )
                    })
                    .child(
                        button(theme, "binding-lens-close")
                            .debug_selector(|| "binding-lens-close".into())
                            .track_focus(&panel.close)
                            .aria_label(close)
                            .px_2()
                            .flex_1()
                            .justify_center()
                            .child(close)
                            .on_click(
                                cx.listener(|this, _, w, c| this.close_binding_lens(None, w, c)),
                            ),
                    )
                    .when_some(self.paired_field_for_panel(panel), |footer, offered| {
                        let label = self.locale.label(Msg::Source(
                            "Other field",
                            "Trường còn lại",
                        ));
                        let painted = panel.pair_button.clone();
                        footer.child(
                            button(theme, &panel.pair_button)
                                .debug_selector(|| "binding-lens-inspect-pair".into())
                                .track_focus(&panel.pair_button)
                                .aria_label(label)
                                .px_2()
                                .child(label)
                                .on_click(cx.listener(move |this, _, w, c| {
                                    this.inspect_binding_lens_pair(&painted, &offered, w, c);
                                })),
                        )
                    }),
            );
        self.binding_lens_shell(panel, theme, contextual, dialog)
    }

    fn binding_lens_shell(
        &self,
        panel: &Panel,
        theme: Theme,
        contextual: bool,
        dialog: impl IntoElement,
    ) -> AnyElement {
        if contextual {
            div()
                .id("binding-lens-contextual-frame")
                .size_full()
                .min_w_0()
                .min_h_0()
                .occlude()
                .track_focus(&panel.context_focus)
                .flex()
                .flex_col()
                .bg(rgb(theme.workspace))
                .text_color(rgb(theme.ink))
                .font_family(super::adaptive::FAMILY)
                .text_size(px(metrics::BODY))
                .line_height(px(18.))
                .child(dialog)
                .into_any_element()
        } else {
            binding_lens_overlay(theme, dialog).into_any_element()
        }
    }
}

// Keep the real Workbench painted, but hide its complete accessibility
// subtree while the sibling modal owns input. This forwards GPUI Div layout,
// hit boxes and paint, changing only the background root's AccessKit bit.
struct ContextualBackground(Stateful<Div>);

impl Element for ContextualBackground {
    type RequestLayoutState = <Stateful<Div> as Element>::RequestLayoutState;
    type PrepaintState = <Stateful<Div> as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        Element::id(&self.0)
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        self.0.source_location()
    }

    fn a11y_role(&self) -> Option<Role> {
        self.0.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut AccessibleNode) {
        self.0.write_a11y_info(node);
        node.set_hidden();
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.0.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.0.prepaint(id, inspector, bounds, state, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0
            .paint(id, inspector, bounds, state, prepaint, window, cx);
    }
}

fn binding_lens_overlay(theme: Theme, dialog: impl IntoElement) -> impl IntoElement {
    div()
        .size_full()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .p_3()
        .bg(rgb(theme.canvas))
        .text_color(rgb(theme.ink))
        .font_family(super::adaptive::FAMILY)
        .text_size(px(metrics::BODY))
        .line_height(px(18.))
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .child(dialog)
}

#[cfg(all(test, target_os = "linux"))]
#[path = "binding_lens_test.rs"]
mod tests;

#[cfg(all(test, target_os = "linux", debug_assertions))]
mod use_table_tests {
    use super::*;
    use gpui::{ClipboardItem, TestAppContext, px, size};
    use lensweft_editor::{
        Action, Bindings, EditorSession, Id, Input, Node, Variable, WorkflowDocument,
        workflow::WorkflowDraft,
    };

    fn sample() -> Draft {
        sample_with_uses(10)
    }

    fn sample_with_uses(count: usize) -> Draft {
        let id = |s: &str| Id::new(s).unwrap();
        let mut vars = vec![
            Variable {
                id: id("table"),
                name: "Lookup source".into(),
                ty: Scalar::DataTable,
                scope: Scope::Input,
            },
            Variable {
                id: id("key"),
                name: "Lookup key".into(),
                ty: Scalar::Record,
                scope: Scope::Input,
            },
        ];
        let body = (0..count)
            .map(|i| {
                let out = id(&format!("record_{i}"));
                vars.push(Variable {
                    id: out.clone(),
                    name: format!("Result {i}"),
                    ty: Scalar::Record,
                    scope: Scope::Local,
                });
                Node::Action {
                    id: id(&format!("lookup_{i}")),
                    action: Action::catalog(
                        "data.lookup",
                        1,
                        Bindings {
                            inputs: [
                                ("table".into(), Input::Variable(id("table"))),
                                ("key".into(), Input::Variable(id("key"))),
                            ]
                            .into(),
                            outputs: [("record".into(), out)].into(),
                        },
                    )
                    .unwrap(),
                }
            })
            .collect();
        let document =
            WorkflowDocument::with_variables(id("authoring_table"), 11, body, vars).unwrap();
        Draft::new(WorkflowDraft::new(
            "Authored uses",
            EditorSession::new(document),
        ))
    }

    #[test]
    fn table_loop_distinguishes_source_from_row_and_cell_in_both_locales() {
        use lensweft_editor::{RowCell, workflow::column_identity::ColumnRef};
        let id = |s: &str| Id::new(s).unwrap();
        let sample = sample_with_uses(1);
        let mut vars = sample.document().variables().to_vec();
        vars.extend(["row", "cell"].map(|key| Variable {
            id: id(key),
            name: key.into(),
            ty: Scalar::Text,
            scope: Scope::Local,
        }));
        let mut body = sample.document().body().to_vec();
        body.push(Node::ForEach {
            id: id("each"),
            items: id("table"),
            item: id("row"),
            cells: vec![RowCell {
                item: id("cell"),
                column: ColumnRef::new(
                    id("table"),
                    "p".into(),
                    "s".into(),
                    "r".into(),
                    "col".into(),
                )
                .unwrap(),
            }],
            body: vec![],
        });
        let doc = WorkflowDocument::with_variables(id("flow"), 1, body, vars).unwrap();
        let mut draft = Draft::new(WorkflowDraft::new("Rows", EditorSession::new(doc)));
        draft.selected = Some(id("lookup_0"));
        let field = inspect(&draft, 0).unwrap();
        assert_eq!(field.variable.id, id("table"));
        let table = inspect_declaration(&draft, &id("table")).unwrap();
        assert!(
            table
                .steps
                .iter()
                .any(|step| step.node == id("each") && step.reads)
        );
        for (locale, source, local) in [
            (
                Locale::En,
                "Loops over this table: 1",
                "Each item of a loop, inside that loop only",
            ),
            (
                Locale::Vi,
                "Số vòng lặp qua bảng này: 1",
                "Từng phần tử của vòng lặp, chỉ dùng bên trong vòng lặp đó",
            ),
        ] {
            assert_eq!(loop_label(&field, locale).as_deref(), Some(source));
            assert_eq!(loop_label(&table, locale), None);
            for key in ["row", "cell"] {
                let item = inspect_declaration(&draft, &id(key)).unwrap();
                assert_eq!(loop_label(&item, locale).as_deref(), Some(local));
            }
        }
    }

    #[gpui::test]
    fn authored_kit_table_browses_later_bounded_uses_without_leaving_the_lens(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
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
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.selected.clone(),
                d.is_dirty(),
                d.editor().history_state(),
            )
        };
        for (locale, viewport, next_label) in [
            (Locale::En, size(px(1100.), px(780.)), "Next uses"),
            (Locale::Vi, size(px(352.), px(320.)), "Nơi dùng tiếp theo"),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            let before = studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(sample())), "fixture", w, app);
                w.activate_window();
                s.open_variables(w, app);
                app.write_to_clipboard(ClipboardItem::new_string("unchanged".into()));
                snapshot(s)
            });
            settle(test);
            test.simulate_keystrokes("alt-i tab tab tab tab tab enter tab enter end");
            settle(test);
            let original = studio.read_with(test, |s, app| {
                let panel = s.binding_lens.as_ref().unwrap();
                let table = panel.table.as_ref().unwrap();
                assert_eq!((panel.lens.total, table.shown), (10, 8));
                table.table.selected_id(app).unwrap()
            });
            let next = test
                .debug_bounds("binding-use-table-next-segment")
                .expect("AUTHORED_KIT_TABLE_CANNOT_BROWSE_BEYOND_INITIAL_SEGMENT");
            let dialog = test.debug_bounds("binding-use-table-dialog").unwrap();
            assert!(dialog.contains(&next.center()) && next.bottom() <= dialog.bottom());
            assert!(
                test.debug_bounds("binding-use-table-previous-segment")
                    .is_none()
            );
            if locale == Locale::En {
                let focused_label = |test: &mut gpui::VisualTestContext| {
                    test.update(|w, _| {
                        let ax: serde_json::Value =
                            serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                        ax["gpui_focus"]
                            .as_str()
                            .and_then(|id| ax["nodes"][id]["aria"]["label"].as_str())
                            .map(str::to_owned)
                    })
                };
                for _ in 0..8 {
                    if focused_label(test).as_deref() == Some(next_label) {
                        break;
                    }
                    test.simulate_keystrokes("tab");
                    settle(test);
                }
                assert_eq!(focused_label(test).as_deref(), Some(next_label));
                test.simulate_keystrokes("enter");
            } else {
                test.simulate_click(next.center(), Modifiers::default());
            }
            settle(test);
            let first_late = test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                let t = p.table.as_ref().unwrap();
                assert!(t.table.focus_handle(app).is_focused(w));
                assert_eq!((t.first, t.shown, p.selected), (8, 2, 0));
                assert_eq!(snapshot(s), before);
                let chosen = t.table.selected_id(app).unwrap();
                assert_ne!(chosen, original);
                assert_eq!(
                    authored_use_table_selection(&p.lens, chosen, locale, t.first)
                        .unwrap()
                        .0,
                    8
                );
                chosen
            });
            let previous = test
                .debug_bounds("binding-use-table-previous-segment")
                .unwrap();
            assert!(
                test.debug_bounds("binding-use-table-next-segment")
                    .is_none()
            );
            test.simulate_click(previous.center(), Modifiers::default());
            settle(test);
            test.update(|w, app| {
                let p = studio.read(app).binding_lens.as_ref().unwrap();
                let t = p.table.as_ref().unwrap();
                assert_eq!((t.first, t.shown), (0, 8));
                assert_eq!(t.table.selected_id(app), Some(original));
                assert!(t.table.focus_handle(app).is_focused(w));
            });
            let next = test.debug_bounds("binding-use-table-next-segment").unwrap();
            test.simulate_click(next.center(), Modifiers::default());
            settle(test);
            let reveal = test.debug_bounds("binding-use-table-reveal").unwrap();
            test.simulate_click(reveal.center(), Modifiers::default());
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                assert!(p.table.is_none() && p.rows[p.selected].is_focused(w));
                assert_eq!(p.lens.uses[p.selected].node.as_str(), "lookup_8");
                assert_eq!(p.last_table_use.as_ref().unwrap().selected_id, first_late);
                assert_eq!(snapshot(s), before);
                assert_eq!(
                    app.read_from_clipboard().unwrap().text().unwrap(),
                    "unchanged"
                );
            });
        }
    }

    #[gpui::test]
    fn authored_use_table_reveals_the_exact_use_from_a_later_lens_page(cx: &mut TestAppContext) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            let before = studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    Document::Editable(Box::new(sample_with_uses(70))),
                    "fixture",
                    w,
                    app,
                );
                s.document.editable_mut().unwrap().selected = Some(Id::new("lookup_0").unwrap());
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                w.activate_window();
                s.focus_where_used(0, w, app);
                app.notify();
                s.document.editable().unwrap().workflow_bytes()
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
            settle(test);
            settle(test);
            let next = test.debug_bounds("binding-lens-next-page").unwrap();
            test.simulate_click(next.center(), Modifiers::default());
            settle(test);
            studio.read_with(test, |s, _| {
                let p = s.binding_lens.as_ref().unwrap();
                assert_eq!(p.lens.page(), 1);
                assert_eq!(p.lens.uses[0].ordinal, 65);
            });
            let open = test
                .debug_bounds("binding-lens-open-table")
                .expect("AUTHORED_LATER_PAGE_TABLE_MISSING");
            assert!(
                test.debug_bounds("binding-lens-dialog")
                    .unwrap()
                    .contains(&open.center())
            );
            test.simulate_click(open.center(), Modifiers::default());
            settle(test);
            test.simulate_keystrokes("end");
            settle(test);
            let exact = test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                let table = p.table.as_ref().unwrap();
                let rows = authored_use_table_rows(&p.lens, locale, 0).unwrap();
                assert_eq!(table.shown, 6);
                assert_eq!(rows[5].ordinal, 70);
                assert!(table.table.focus_handle(app).is_focused(w));
                assert_eq!(table.table.selected_id(app), Some(rows[5].id));
                p.lens.uses[5].node.clone()
            });
            let reveal = test.debug_bounds("binding-use-table-reveal").unwrap();
            assert!(
                test.debug_bounds("binding-use-table-dialog")
                    .unwrap()
                    .contains(&reveal.center())
            );
            test.simulate_click(reveal.center(), Modifiers::default());
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                assert!(p.table.is_none());
                assert_eq!(p.lens.page(), 1);
                assert_eq!(p.lens.uses[p.selected].node, exact);
                assert_eq!(exact.as_str(), "lookup_69");
                assert!(p.rows[p.selected].is_focused(w));
                let d = s.document.editable().unwrap();
                assert_eq!(d.selected.as_ref().unwrap().as_str(), "lookup_0");
                assert_eq!(d.workflow_bytes(), before);
                assert_eq!(d.editor().undo_depth(), 0);
            });
        }
    }

    #[gpui::test]
    fn authored_use_table_keeps_the_explicit_nested_branch_filter(cx: &mut TestAppContext) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let d = sample();
            let body = d.document().body();
            let id = |value: &str| Id::new(value).unwrap();
            let doc = WorkflowDocument::with_variables(
                d.document().id().clone(),
                d.document().revision(),
                vec![Node::If {
                    id: id("lookup_route"),
                    condition: false,
                    then_body: body[..7].to_vec(),
                    else_body: vec![
                        body[7].clone(),
                        Node::If {
                            id: id("nested_route"),
                            condition: false,
                            then_body: vec![body[8].clone()],
                            else_body: vec![body[9].clone()],
                        },
                    ],
                }],
                d.document().variables().to_vec(),
            )
            .unwrap();
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            let before = studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                let draft = Draft::new(WorkflowDraft::new("Branch table", EditorSession::new(doc)));
                s.replace_document(Document::Editable(Box::new(draft)), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(id("lookup_7"));
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                w.activate_window();
                s.focus_where_used(0, w, app);
                app.notify();
                s.document.editable().unwrap().workflow_bytes()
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
            settle(test);
            settle(test);
            let scope = test.debug_bounds("binding-lens-branch-scope").unwrap();
            test.simulate_click(scope.center(), Modifiers::default());
            settle(test);
            let table = test
                .debug_bounds("binding-lens-open-table")
                .expect("AUTHORED_BRANCH_TABLE_MISSING");
            assert!(
                test.debug_bounds("binding-lens-dialog")
                    .unwrap()
                    .contains(&table.center())
            );
            test.simulate_click(table.center(), Modifiers::default());
            settle(test);
            test.simulate_keystrokes("end");
            settle(test);
            let exact = test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                let table = p.table.as_ref().unwrap();
                assert!(p.lens.branch_only());
                let rows = authored_use_table_rows(&p.lens, locale, 0).unwrap();
                assert_eq!(table.shown, 3);
                assert_eq!(
                    rows.iter().map(|row| row.ordinal).collect::<Vec<_>>(),
                    vec![9, 11, 12]
                );
                assert!(table.table.focus_handle(app).is_focused(w));
                assert_eq!(table.table.selected_id(app), Some(rows[2].id));
                p.lens.uses[2].node.clone()
            });
            let reveal = test.debug_bounds("binding-use-table-reveal").unwrap();
            assert!(
                test.debug_bounds("binding-use-table-dialog")
                    .unwrap()
                    .contains(&reveal.center())
            );
            test.simulate_click(reveal.center(), Modifiers::default());
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                assert!(p.table.is_none() && p.lens.branch_only());
                assert_eq!(p.lens.uses[p.selected].node, exact);
                assert!(p.rows[p.selected].is_focused(w));
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.selected.as_ref(), Some(&id("lookup_7")));
                assert_eq!(draft.workflow_bytes(), before);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
        }
    }

    #[test]
    fn authored_use_table_bounds_and_ids_are_independent_of_locale_and_display_order() {
        use super::super::binding_lens_query::inspect_declaration;
        let draft = sample();
        let mut lens = inspect_declaration(&draft, &Id::new("table").unwrap()).unwrap();
        assert_eq!(lens.total, 10);
        let en = authored_use_table_rows(&lens, Locale::En, 0).unwrap();
        let vi = authored_use_table_rows(&lens, Locale::Vi, 0).unwrap();
        assert_eq!(en.len(), 8);
        assert_eq!(en.iter().map(|row| row.id).collect::<HashSet<_>>().len(), 8);
        assert_eq!(
            en.iter().map(|row| row.id).collect::<Vec<_>>(),
            vi.iter().map(|row| row.id).collect::<Vec<_>>()
        );
        assert!(en.iter().all(|row| row.role == "Source"));
        assert!(vi.iter().all(|row| row.role == "Nguồn"));
        lens.uses.swap(0, 1);
        let swapped = authored_use_table_rows(&lens, Locale::En, 0).unwrap();
        assert_eq!((swapped[0].id, swapped[1].id), (en[1].id, en[0].id));
        lens.variable.ty = Scalar::Text;
        assert!(authored_use_table_rows(&lens, Locale::En, 0).is_none());
    }

    #[gpui::test]
    fn authored_kit_table_reads_selected_use_details_without_horizontal_scrolling(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, cx) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            cx.simulate_accessibility_activation();
            cx.simulate_resize(viewport);
            let before = studio.update_in(cx, |s, w, app| {
                assert!(crate::ui::studio_kit_ready(app));
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(sample())), "fixture", w, app);
                w.activate_window();
                s.open_variables(w, app);
                app.write_to_clipboard(ClipboardItem::new_string("keep".into()));
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.selected.clone(),
                    draft.editor().history_state(),
                )
            });
            cx.simulate_keystrokes("alt-i tab tab tab tab tab enter");
            let opener = cx.update(|w, app| {
                let panel = studio.read(app).binding_lens.as_ref().unwrap();
                assert_eq!(panel.lens.total, 10);
                assert!(panel.rows[0].is_focused(w));
                panel.table_button.clone()
            });
            if locale == Locale::Vi {
                let button = cx.debug_bounds("binding-lens-open-table").unwrap();
                cx.simulate_click(button.center(), Modifiers::default());
            } else {
                cx.simulate_keystrokes("tab enter");
            }
            for (key, index) in [("end", 7), ("home", 0)] {
                cx.simulate_keystrokes(key);
                let expected = cx.update(|w, app| {
                    let panel = studio.read(app).binding_lens.as_ref().unwrap();
                    let table = panel.table.as_ref().expect("actual authored Kit table");
                    assert!(table.table.focus_handle(app).is_focused(w));
                    assert_eq!(table.shown, 8);
                    let rows = authored_use_table_rows(&panel.lens, locale, 0).unwrap();
                    let row = &rows[index];
                    assert_eq!(table.table.selected_id(app), Some(row.id));
                    let heading = locale.label(Msg::Source("Selected use", "Nơi dùng đã chọn"));
                    format!(
                        "{heading} #{} · {:?} · {:?}",
                        row.ordinal, row.role, row.field
                    )
                });
                // The Kit row change itself must trigger the detail update.
                // Do not force a hidden horizontal scroll, redraw, or selection.
                let detail = cx
                    .debug_bounds("inspection-authored-use-detail")
                    .expect("selected authored use has reachable Role and Field without horizontal scrolling");
                let dialog = cx.debug_bounds("binding-use-table-dialog").unwrap();
                let back = cx.debug_bounds("binding-use-table-back").unwrap();
                assert!(
                    detail.left() >= dialog.left()
                        && detail.right() <= dialog.right()
                        && detail.top() >= dialog.top()
                        && detail.bottom() <= back.top()
                        && detail.size.height > px(0.),
                    "{locale:?}: detail {detail:?} outside dialog {dialog:?} or overlaps Back {back:?}"
                );
                cx.update(|w, _| {
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    assert!(
                        tree["nodes"].as_object().unwrap().values().any(|node| {
                            node["aria"]["role"] == "Status" && node["aria"]["label"] == expected
                        }),
                        "selected authored field metadata follows the exact Kit row"
                    );
                });
            }
            cx.simulate_keystrokes("ctrl-c escape");
            assert!(cx.debug_bounds("inspection-authored-use-detail").is_none());
            cx.update(|w, app| {
                let state = studio.read(app);
                let panel = state.binding_lens.as_ref().unwrap();
                let draft = state.document.editable().unwrap();
                assert!(panel.table.is_none() && opener.is_focused(w) && opener.is_rendered(w));
                assert_eq!(app.read_from_clipboard().unwrap().text().unwrap(), "keep");
                assert_eq!(draft.workflow_bytes(), before.0);
                assert_eq!(draft.selected, before.1);
                assert_eq!(draft.editor().history_state(), before.2);
            });
        }
    }

    #[gpui::test]
    fn authored_kit_table_keeps_full_lens_read_only_and_returns_to_its_opener(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(viewport);
            let (wire, before_selection) = studio.update_in(cx, |s, w, app| {
                assert!(crate::ui::studio_kit_ready(app));
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(sample())), "fixture", w, app);
                let draft = s.document.editable().unwrap();
                let snapshot = (draft.workflow_bytes(), draft.selected.clone());
                s.open_variables(w, app);
                app.write_to_clipboard(ClipboardItem::new_string("keep".into()));
                snapshot
            });
            cx.simulate_keystrokes("alt-i tab tab tab tab tab enter");
            cx.update(|w, app| {
                let s = studio.read(app);
                let panel = s.binding_lens.as_ref().unwrap();
                assert_eq!(panel.lens.total, 10);
                assert!(panel.rows[0].is_focused(w));
            });
            if locale == Locale::En {
                cx.simulate_keystrokes("tab enter");
            } else {
                let button = cx.debug_bounds("binding-lens-open-table").unwrap();
                let dialog = cx.debug_bounds("binding-lens-dialog").unwrap();
                assert!(dialog.contains(&button.origin) && dialog.contains(&button.bottom_right()));
                cx.simulate_click(button.center(), Modifiers::default());
            }
            cx.simulate_keystrokes("end ctrl-1 ctrl-c");
            cx.update(|w, app| {
                let s = studio.read(app);
                let panel = s.binding_lens.as_ref().unwrap();
                let table = panel.table.as_ref().unwrap();
                assert_eq!((table.shown, panel.lens.total), (8, 10));
                let rows = authored_use_table_rows(&panel.lens, locale, 0).unwrap();
                assert_eq!(table.table.selected_id(app), Some(rows[7].id));
                assert!(table.table.focus_handle(app).is_focused(w));
                assert_eq!(app.read_from_clipboard().unwrap().text().unwrap(), "keep");
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.workflow_bytes(), wire);
                assert_eq!(draft.selected, before_selection);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
            cx.simulate_keystrokes("tab shift-tab escape");
            cx.update(|w, app| {
                let s = studio.read(app);
                let panel = s.binding_lens.as_ref().unwrap();
                assert!(panel.table.is_none() && panel.table_button.is_focused(w));
                assert_eq!((panel.selected, panel.rows.len()), (0, 10));
            });
            cx.simulate_keystrokes("shift-tab enter");
            cx.update(|_, app| {
                let s = studio.read(app);
                let draft = s.document.editable().unwrap();
                assert!(s.binding_lens.is_none() && s.variables.is_none());
                assert_eq!(draft.selected.as_ref().unwrap().as_str(), "lookup_0");
                assert_eq!(draft.workflow_bytes(), wire);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
        }
    }

    #[gpui::test]
    fn authored_kit_table_reveals_exact_use_in_lens_without_selecting_an_editor_node(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            let before = studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(sample())), "fixture", w, app);
                w.activate_window();
                s.open_variables(w, app);
                app.write_to_clipboard(ClipboardItem::new_string("unchanged".into()));
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.selected.clone(),
                    d.editor().undo_depth(),
                )
            });
            test.simulate_keystrokes("alt-i tab tab tab tab tab enter tab enter end");
            let (id, exact) = test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                let table = p.table.as_ref().unwrap();
                assert!(table.table.focus_handle(app).is_focused(w));
                let rows = authored_use_table_rows(&p.lens, locale, 0).unwrap();
                assert_eq!(rows[0].action, rows[7].action);
                assert_eq!(rows[0].field, rows[7].field);
                assert_eq!(table.table.selected_id(app), Some(rows[7].id));
                (rows[7].id, p.lens.uses[7].node.clone())
            });
            test.run_until_parked();
            test.update(|w, app| {
                w.refresh();
                w.draw(app).clear(app);
            });
            let opener = test
                .debug_bounds("binding-use-table-reveal")
                .expect("AUTHORED_TABLE_OCCURRENCE_REVEAL_MISSING");
            let dialog = test.debug_bounds("binding-use-table-dialog").unwrap();
            assert!(dialog.contains(&opener.origin) && dialog.contains(&opener.bottom_right()));
            if locale == Locale::En {
                test.simulate_keystrokes("tab tab enter");
            } else {
                test.simulate_click(opener.center(), Modifiers::default());
            }
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
            test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                assert!(p.table.is_none() && s.variables.is_some());
                assert_eq!(p.selected, 7);
                assert_eq!(p.lens.uses[p.selected].node, exact);
                assert_eq!(
                    p.last_table_use.as_ref().map(|mark| mark.selected_id),
                    Some(id)
                );
                assert!(p.rows[7].is_rendered(w) && p.rows[7].is_focused(w));
                let d = s.document.editable().unwrap();
                assert_eq!(
                    (
                        d.workflow_bytes(),
                        d.selected.clone(),
                        d.editor().undo_depth()
                    ),
                    before
                );
                assert_eq!(
                    app.read_from_clipboard().unwrap().text().unwrap(),
                    "unchanged"
                );
            });
            let row = test.debug_bounds("binding-use-7").unwrap();
            let aperture = studio.read_with(test, |s, _| {
                s.binding_lens.as_ref().unwrap().scroll.bounds()
            });
            let (raw, offset, max_offset) = studio.read_with(test, |s, _| {
                let scroll = &s.binding_lens.as_ref().unwrap().scroll;
                (
                    scroll.bounds_for_item(7),
                    scroll.offset(),
                    scroll.max_offset(),
                )
            });
            eprintln!(
                "E_REVEAL_GEOMETRY locale={locale:?} row={row:?} aperture={aperture:?} raw={raw:?} offset={offset:?} max_offset={max_offset:?} x_fits={} y_fits={} center={}",
                row.left() >= aperture.left() && row.right() <= aperture.right(),
                row.top() >= aperture.top() && row.bottom() <= aperture.bottom(),
                aperture.contains(&row.center())
            );
            // A fully visible row may be flush with the viewport's right
            // and bottom edges. Bounds::contains tests half-open points.
            assert!(
                row.left() >= aperture.left()
                    && row.right() <= aperture.right()
                    && row.top() >= aperture.top()
                    && row.bottom() <= aperture.bottom(),
                "the full painted row {row:?} must fit within {aperture:?}"
            );
            test.simulate_keystrokes("escape");
            test.update(|w, app| {
                let s = studio.read(app);
                assert!(s.binding_lens.is_none());
                assert!(s.variables.as_ref().unwrap().list.is_focused(w));
            });
        }
    }

    #[gpui::test]
    fn properties_kit_table_opens_selected_step_and_returns_to_exact_use(cx: &mut TestAppContext) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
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
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            let snapshot = |s: &Studio| {
                let d = s.document.editable().unwrap();
                (d.workflow_bytes(), d.is_dirty(), d.editor().history_state())
            };
            let before = studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(sample())), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(Id::new("lookup_0").unwrap());
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                w.activate_window();
                s.focus_where_used(0, w, app);
                app.write_to_clipboard(ClipboardItem::new_string("unchanged".into()));
                app.notify();
                snapshot(s)
            });
            settle(test);
            settle(test);
            let table = test.debug_bounds("binding-lens-open-table").unwrap();
            test.simulate_click(table.center(), Modifiers::default());
            settle(test);
            test.simulate_keystrokes("end");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let panel = s.binding_lens.as_ref().unwrap();
                let table = panel.table.as_ref().unwrap();
                let rows = authored_use_table_rows(&panel.lens, locale, 0).unwrap();
                assert_eq!(rows[0].action, rows[7].action);
                assert_eq!(rows[0].field, rows[7].field);
                assert_eq!(table.table.selected_id(app), Some(rows[7].id));
                assert!(table.table.focus_handle(app).is_focused(w));
                assert_eq!(snapshot(s), before);
            });
            let open = test
                .debug_bounds("binding-use-table-open-step")
                .expect("KIT_SELECTED_USE_PROPERTIES_HANDOFF_MISSING");
            let dialog = test.debug_bounds("binding-use-table-dialog").unwrap();
            assert!(dialog.contains(&open.center()) && open.bottom() <= dialog.bottom());
            if locale == Locale::En {
                test.simulate_keystrokes("tab tab tab enter");
            } else {
                test.simulate_click(open.center(), Modifiers::default());
            }
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                assert!(s.binding_lens.is_none() && s.property.is_none());
                assert!(s.at_field(0, w, app) && s.file_focus[0].is_rendered(w));
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.selected.as_ref().unwrap().as_str(), "lookup_7");
                assert_eq!(snapshot(s), before);
            });
            let back = test
                .debug_bounds("binding-lens-return-use")
                .expect("exact use return is available at the selected Properties field");
            test.simulate_click(back.center(), Modifiers::default());
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let panel = s.binding_lens.as_ref().unwrap();
                assert!(panel.table.is_none() && panel.rows[7].is_focused(w));
                assert_eq!(panel.lens.uses[panel.selected].node.as_str(), "lookup_7");
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.selected.as_ref().unwrap().as_str(), "lookup_0");
                assert_eq!(snapshot(s), before);
                assert_eq!(
                    app.read_from_clipboard().unwrap().text().unwrap(),
                    "unchanged"
                );
            });
        }
    }

    #[gpui::test]
    fn authored_kit_table_reopens_at_exact_row_only_within_current_lens_visit(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(viewport);
            studio.update_in(cx, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(sample())), "fixture", w, app);
                s.open_variables(w, app);
            });
            cx.simulate_keystrokes("alt-i tab tab tab tab tab enter tab enter end");
            let (old_visit, target) = cx.update(|w, app| {
                let lens = studio.read(app).binding_lens.as_ref().unwrap();
                let table = lens.table.as_ref().expect("authored Kit Table opened");
                let target = authored_use_table_rows(&lens.lens, locale, 0).unwrap()[7].id;
                assert_eq!(table.table.selected_id(app), Some(target));
                assert!(table.table.focus_handle(app).is_focused(w));
                (lens.table_button.clone(), target)
            });
            cx.simulate_keystrokes("escape");
            cx.update(|w, _| assert!(old_visit.is_focused(w) && old_visit.is_rendered(w)));
            cx.simulate_keystrokes("enter");
            cx.update(|w, app| {
                let lens = studio.read(app).binding_lens.as_ref().unwrap();
                let table = lens
                    .table
                    .as_ref()
                    .expect("same authored Kit Table reopened");
                assert!(table.table.focus_handle(app).is_focused(w));
                assert_eq!(
                    table.table.selected_id(app),
                    Some(target),
                    "reopening in the same Lens visit should restore the exact selected use"
                );
            });
            assert!(cx.debug_bounds("inspection-authored-use-detail").is_some());
            cx.simulate_keystrokes("escape escape alt-i tab tab tab tab tab enter tab enter");
            cx.update(|w, app| {
                let lens = studio.read(app).binding_lens.as_ref().expect("fresh Lens");
                let table = lens.table.as_ref().expect("fresh authored Kit Table");
                assert_ne!(old_visit, lens.table_button);
                assert!(table.table.focus_handle(app).is_focused(w));
                assert_ne!(table.table.selected_id(app), Some(target));
                assert_eq!(
                    studio
                        .read(app)
                        .document
                        .editable()
                        .unwrap()
                        .editor()
                        .undo_depth(),
                    0
                );
            });
        }
    }

    #[gpui::test]
    fn authored_kit_table_opens_the_selected_late_occurrence_and_preserves_visit(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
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
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.selected.clone(),
                d.is_dirty(),
                d.editor().history_state(),
            )
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            let before = studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(sample())), "fixture", w, app);
                w.activate_window();
                s.open_variables(w, app);
                snapshot(s)
            });
            test.simulate_keystrokes("alt-i tab tab tab tab tab enter end");
            settle(test);
            let opener = test.update(|w, app| {
                let p = studio.read(app).binding_lens.as_ref().unwrap();
                assert_eq!(p.lens.uses[p.selected].node.as_str(), "lookup_9");
                assert!(p.rows[p.selected].is_focused(w));
                p.table_button.clone()
            });
            if locale == Locale::En {
                test.simulate_keystrokes("tab enter");
            } else {
                let open = test.debug_bounds("binding-lens-open-table").unwrap();
                let dialog = test.debug_bounds("binding-lens-dialog").unwrap();
                assert!(dialog.contains(&open.center()));
                test.simulate_click(open.center(), Modifiers::default());
            }
            settle(test);
            let original = test.update(|w, app| {
                let s = studio.read(app);
                let table = s.binding_lens.as_ref().unwrap().table.as_ref().unwrap();
                assert_eq!(
                    table.shown, 2,
                    "AUTHORED_TABLE_LOST_SELECTED_LATE_OCCURRENCE"
                );
                assert!(table.table.focus_handle(app).is_focused(w));
                assert_eq!(snapshot(s), before);
                table
                    .table
                    .selected_id(app)
                    .expect("selected exact late row")
            });
            test.simulate_keystrokes("home");
            let recalled = studio.read_with(test, |s, app| {
                let p = s.binding_lens.as_ref().unwrap();
                p.table.as_ref().unwrap().table.selected_id(app).unwrap()
            });
            assert_ne!(recalled, original);
            test.simulate_keystrokes("escape");
            test.update(|w, app| {
                let p = studio.read(app).binding_lens.as_ref().unwrap();
                assert!(p.table.is_none() && opener.is_focused(w));
                assert_eq!(p.lens.uses[p.selected].node.as_str(), "lookup_9");
            });
            test.simulate_keystrokes("enter");
            settle(test);
            test.update(|w, app| {
                let p = studio.read(app).binding_lens.as_ref().unwrap();
                let table = p.table.as_ref().unwrap();
                assert_eq!(table.table.selected_id(app), Some(recalled));
                assert!(table.table.focus_handle(app).is_focused(w));
            });
            test.simulate_keystrokes("end tab tab enter");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                assert!(p.table.is_none() && p.rows[p.selected].is_focused(w));
                assert_eq!(p.lens.uses[p.selected].node.as_str(), "lookup_9");
                assert_eq!(snapshot(s), before);
            });
            // Explicit navigation supersedes the saved table selection.
            test.simulate_keystrokes("home tab enter");
            settle(test);
            test.update(|w, app| {
                let p = studio.read(app).binding_lens.as_ref().unwrap();
                let table = p.table.as_ref().unwrap();
                assert_eq!(table.shown, 8);
                assert!(table.table.focus_handle(app).is_focused(w));
                assert_ne!(table.table.selected_id(app), Some(original));
                assert_ne!(table.table.selected_id(app), Some(recalled));
            });
            test.simulate_keystrokes("escape");
            settle(test);
            let point = test
                .debug_bounds("binding-lens-open-table")
                .unwrap()
                .center();
            test.simulate_mouse_down(point, MouseButton::Left, Modifiers::default());
            studio.update_in(test, |s, w, app| {
                let previous = Rc::clone(&s.document_session);
                s.replace_document(
                    Document::Editable(Box::new(sample())),
                    "same authored bytes",
                    w,
                    app,
                );
                assert!(!Rc::ptr_eq(&s.document_session, &previous));
                assert!(s.binding_lens.is_none());
            });
            settle(test);
            // Programmatic replacement retires the Lens immediately but
            // leaves Variables parked on its old session. Dismiss that
            // modal with Escape before opening a new Variables visit.
            test.update(|w, app| {
                let old_list = studio.read(app).variables.as_ref().unwrap().list.clone();
                assert!(old_list.is_rendered(w));
                w.focus(&old_list, app);
            });
            test.simulate_keystrokes("escape");
            studio.update_in(test, |s, w, app| {
                assert!(s.variables.is_none());
                s.open_variables(w, app);
            });
            settle(test);
            test.simulate_keystrokes("alt-i tab tab tab tab tab enter");
            settle(test);
            let fresh_focus = test.update(|w, app| {
                let s = studio.read(app);
                let fresh = s.binding_lens.as_ref().expect("fresh mounted Lens");
                assert_ne!(fresh.table_button, opener);
                assert!(fresh.table.is_none() && fresh.rows[0].is_focused(w));
                assert_eq!(fresh.lens.variable.id.as_str(), "table");
                assert_eq!(snapshot(s), before);
                fresh.rows[0].clone()
            });
            let offer = test.debug_bounds("binding-lens-open-table").unwrap();
            assert!(
                offer.contains(&point),
                "release crosses the fresh visible Table offer"
            );
            test.simulate_mouse_up(point, MouseButton::Left, Modifiers::default());
            test.update(|w, app| {
                let s = studio.read(app);
                let fresh = s.binding_lens.as_ref().expect("release stays in same Lens");
                assert!(fresh.table.is_none() && fresh_focus.is_focused(w));
                assert_eq!(fresh.rows[0], fresh_focus);
                assert_eq!(snapshot(s), before);
            });
        }
    }

    #[gpui::test]
    fn authored_kit_table_source_distinguishes_metadata_and_preserves_row_and_back(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(viewport);
            cx.simulate_accessibility_activation();
            let before = studio.update_in(cx, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(sample())), "fixture", w, app);
                w.activate_window();
                s.open_variables(w, app);
                s.document.editable().unwrap().workflow_bytes()
            });
            cx.simulate_keystrokes("alt-i tab tab tab tab tab enter tab enter end");
            let (row, opener, source_id) = cx.update(|_, app| {
                let p = studio.read(app).binding_lens.as_ref().unwrap();
                let row = p.table.as_ref().unwrap().table.selected_id(app).unwrap();
                (
                    row,
                    p.table_button.clone(),
                    p.lens.variable.id.as_str().to_owned(),
                )
            });
            cx.debug_bounds("binding-use-table-source-toggle")
                .expect("AUTHORED_TABLE_SOURCE_MISSING: a reachable inspection source view");
            cx.simulate_keystrokes("tab enter");
            let source = cx.debug_bounds("binding-use-table-source").unwrap();
            let toggle = cx.debug_bounds("binding-use-table-source-toggle").unwrap();
            assert!(source.bottom() <= toggle.top());
            assert!(cx.debug_bounds("inspection-authored-use-detail").is_none());
            cx.update(|w, _| {
                let accessibility: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(
                    accessibility["nodes"]
                        .as_object()
                        .unwrap()
                        .values()
                        .any(|node| {
                            node["aria"]["label"].as_str().is_some_and(|label| {
                                label.contains(&source_id) && label.contains("DataTable")
                            })
                        })
                );
            });
            cx.simulate_keystrokes("enter");
            assert!(cx.debug_bounds("binding-use-table-source").is_none());
            assert!(cx.debug_bounds("inspection-authored-use-detail").is_some());
            cx.update(|_, app| {
                let p = studio.read(app).binding_lens.as_ref().unwrap();
                assert_eq!(p.table.as_ref().unwrap().table.selected_id(app), Some(row));
            });
            cx.simulate_keystrokes("escape");
            cx.update(|w, app| {
                let s = studio.read(app);
                assert!(opener.is_focused(w));
                assert!(s.binding_lens.as_ref().unwrap().table.is_none());
                assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
                assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn authored_table_source_reveals_its_exact_selected_use_without_selecting_designer(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            let before = studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(sample())), "fixture", w, app);
                w.activate_window();
                s.open_variables(w, app);
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.selected.clone(),
                    d.editor().history_state(),
                )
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
            settle(test);
            test.simulate_keystrokes("alt-i tab tab tab tab tab enter tab enter end");
            settle(test);
            let (selected_id, exact, variable) = test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                let table = p.table.as_ref().unwrap();
                let rows = authored_use_table_rows(&p.lens, locale, 0).unwrap();
                assert_eq!(
                    rows[0].field, rows[7].field,
                    "fixture deliberately repeats the label"
                );
                assert!(table.table.focus_handle(app).is_focused(w));
                assert_eq!(table.table.selected_id(app), Some(rows[7].id));
                (
                    rows[7].id,
                    p.lens.uses[7].node.clone(),
                    p.lens.variable.id.clone(),
                )
            });
            test.simulate_keystrokes("tab enter");
            settle(test);
            assert!(test.debug_bounds("binding-use-table-source").is_some());
            assert!(
                test.debug_bounds("inspection-authored-use-detail")
                    .is_none()
            );
            let reveal = test
                .debug_bounds("binding-use-table-source-reveal")
                .expect("AUTHORED_SOURCE_CANNOT_REVEAL_EXACT_SELECTED_USE");
            let details = test
                .debug_bounds("binding-use-table-source-selected")
                .unwrap();
            let dialog = test.debug_bounds("binding-use-table-dialog").unwrap();
            assert!(details.bottom() <= reveal.top());
            assert!(dialog.contains(&reveal.center()) && reveal.bottom() <= dialog.bottom());
            test.update(|w, c| {
                let p = studio.read(c).binding_lens.as_ref().unwrap();
                assert_eq!(
                    p.table.as_ref().unwrap().table.selected_id(c),
                    Some(selected_id)
                );
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["label"]
                        .as_str()
                        .is_some_and(|label| label.contains(exact.as_str()) && label.contains("8"))
                }));
            });
            if locale == Locale::Vi {
                test.simulate_keystrokes("tab");
                settle(test);
                test.update(|w, _| {
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    let focused = tree["gpui_focus"].as_str().expect("focused source reveal");
                    assert_eq!(
                        tree["nodes"][focused]["aria"]["label"],
                        "Hiện nơi sử dụng đã chọn"
                    );
                });
                test.simulate_keystrokes("enter");
            } else {
                test.simulate_click(reveal.center(), Modifiers::default());
            }
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                assert!(p.table.is_none() && s.variables.is_some());
                assert_eq!(p.lens.variable.id, variable);
                assert_eq!(p.lens.uses[p.selected].node, exact);
                let bookmark = p.last_table_use.as_ref().expect("revealed use bookmark");
                assert_eq!(bookmark.selected_id, selected_id);
                assert_eq!(bookmark.list_index, p.selected);
                assert!(p.rows[p.selected].is_rendered(w) && p.rows[p.selected].is_focused(w));
                let d = s.document.editable().unwrap();
                assert_eq!(
                    (
                        d.workflow_bytes(),
                        d.selected.clone(),
                        d.editor().history_state()
                    ),
                    before
                );
            });
        }
    }

    #[gpui::test]
    fn authored_source_opens_the_exact_step_properties_and_returns_to_the_use(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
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
        let unchanged = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (d.workflow_bytes(), d.is_dirty(), d.editor().history_state())
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            let before = studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(sample())), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(Id::new("lookup_0").unwrap());
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                w.activate_window();
                s.focus_where_used(0, w, app);
                app.write_to_clipboard(ClipboardItem::new_string("unchanged".into()));
                app.notify();
                unchanged(s)
            });
            settle(test);
            settle(test);
            let click = |test: &mut gpui::VisualTestContext, selector| {
                let offer = test.debug_bounds(selector).unwrap();
                test.simulate_click(offer.center(), Modifiers::default());
                settle(test);
            };
            click(test, "binding-lens-open-table");
            test.simulate_keystrokes("end");
            settle(test);
            let id = test.update(|w, app| {
                let p = studio.read(app).binding_lens.as_ref().unwrap();
                let table = p.table.as_ref().unwrap();
                let rows = authored_use_table_rows(&p.lens, locale, 0).unwrap();
                assert_eq!(rows[0].action, rows[7].action);
                assert_eq!(rows[0].field, rows[7].field);
                assert_eq!(table.table.selected_id(app), Some(rows[7].id));
                assert!(table.table.focus_handle(app).is_focused(w));
                rows[7].id
            });
            if locale == Locale::En {
                test.simulate_keystrokes("tab enter");
                settle(test);
            } else {
                click(test, "binding-use-table-source-toggle");
            }
            let offer = test
                .debug_bounds("binding-use-table-source-open-step")
                .expect("LENS_SOURCE_CANNOT_OPEN_EXACT_STEP_PROPERTIES");
            let dialog = test.debug_bounds("binding-use-table-dialog").unwrap();
            assert!(dialog.contains(&offer.center()) && offer.bottom() <= dialog.bottom());
            assert!(test.debug_bounds("binding-use-table-open-step").is_none());
            // Leave and remount Source while holding its old action. The
            // fresh paint cannot claim an activation from a retired mode.
            let point = offer.center();
            test.simulate_mouse_down(point, MouseButton::Left, Modifiers::default());
            test.simulate_keystrokes("escape");
            settle(test);
            test.simulate_keystrokes("tab enter");
            settle(test);
            assert!(
                test.debug_bounds("binding-use-table-source-open-step")
                    .unwrap()
                    .contains(&point)
            );
            test.simulate_mouse_up(point, MouseButton::Left, Modifiers::default());
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                let t = p.table.as_ref().unwrap();
                assert!(t.show_source && t.source_toggle.is_focused(w));
                assert_eq!(t.table.selected_id(app), Some(id));
                assert_eq!(
                    s.document
                        .editable()
                        .unwrap()
                        .selected
                        .as_ref()
                        .unwrap()
                        .as_str(),
                    "lookup_0"
                );
                assert_eq!(unchanged(s), before);
            });
            if locale == Locale::En {
                test.simulate_keystrokes("tab tab enter");
                settle(test);
            } else {
                click(test, "binding-use-table-source-open-step");
            }
            test.update(|w, app| {
                let s = studio.read(app);
                assert!(s.binding_lens.is_none() && s.property.is_none());
                assert!(s.at_field(0, w, app) && s.file_focus[0].is_rendered(w));
                assert_eq!(
                    s.document
                        .editable()
                        .unwrap()
                        .selected
                        .as_ref()
                        .unwrap()
                        .as_str(),
                    "lookup_7"
                );
                assert_eq!(unchanged(s), before);
            });
            click(test, "binding-lens-return-use");
            test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                assert!(p.table.is_none() && p.rows[p.selected].is_focused(w));
                assert_eq!(p.lens.uses[p.selected].node.as_str(), "lookup_7");
                assert_eq!(
                    s.document
                        .editable()
                        .unwrap()
                        .selected
                        .as_ref()
                        .unwrap()
                        .as_str(),
                    "lookup_0"
                );
                assert_eq!(unchanged(s), before);
                assert_eq!(
                    app.read_from_clipboard().unwrap().text().unwrap(),
                    "unchanged"
                );
            });
        }
    }

    #[gpui::test]
    fn authored_source_escape_returns_to_the_same_keyboard_operable_kit_row(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let escape = gpui::Keystroke::parse("escape").unwrap();
        let held = KeyDownEvent {
            keystroke: escape.clone(),
            is_held: true,
            prefer_character_input: false,
        };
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
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.selected.clone(),
                d.is_dirty(),
                d.editor().history_state(),
            )
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            let before = studio.update_in(test, |s, w, app| {
                assert!(crate::ui::studio_kit_ready(app));
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(sample())), "fixture", w, app);
                w.activate_window();
                s.open_variables(w, app);
                app.write_to_clipboard(ClipboardItem::new_string("unchanged".into()));
                snapshot(s)
            });
            test.simulate_keystrokes("alt-i tab tab tab tab tab enter tab enter end");
            settle(test);
            let (table_focus, selected, opener) = test.update(|w, app| {
                let p = studio.read(app).binding_lens.as_ref().unwrap();
                let t = p.table.as_ref().unwrap();
                let focus = t.table.focus_handle(app);
                assert!(focus.is_focused(w));
                (
                    focus,
                    t.table.selected_id(app).unwrap(),
                    p.table_button.clone(),
                )
            });
            let click = |test: &mut gpui::VisualTestContext, selector| {
                let control = test.debug_bounds(selector).unwrap();
                let dialog = test.debug_bounds("binding-use-table-dialog").unwrap();
                assert!(dialog.contains(&control.center()));
                test.simulate_click(control.center(), Modifiers::default());
                settle(test);
            };
            if locale == Locale::En {
                test.simulate_keystrokes("tab enter");
                settle(test);
            } else {
                click(test, "binding-use-table-source-toggle");
            }
            assert!(test.debug_bounds("binding-use-table-source").is_some());
            test.simulate_event(held.clone());
            settle(test);
            assert!(test.debug_bounds("binding-use-table-source").is_some());
            test.simulate_event(gpui::KeyUpEvent {
                keystroke: escape.clone(),
            });
            test.simulate_keystrokes("escape");
            settle(test);
            let assert_same_table = |test: &mut gpui::VisualTestContext| {
                test.update(|w, app| {
                    let s = studio.read(app);
                    let p = s.binding_lens.as_ref().expect("original Data Lens");
                    let t = p
                        .table
                        .as_ref()
                        .expect("LENS_SOURCE_ESCAPE_SKIPPED_AUTHORED_ROWS");
                    assert!(!t.show_source);
                    assert_eq!(t.table.focus_handle(app), table_focus);
                    assert!(table_focus.is_focused(w) && table_focus.is_rendered(w));
                    assert_eq!(t.table.selected_id(app), Some(selected));
                    assert_eq!(snapshot(s), before);
                    assert_eq!(
                        app.read_from_clipboard().unwrap().text().unwrap(),
                        "unchanged"
                    );
                });
            };
            assert_same_table(test);
            test.simulate_event(held.clone());
            settle(test);
            assert_same_table(test);
            test.simulate_event(gpui::KeyUpEvent {
                keystroke: escape.clone(),
            });

            // The explicit Rows control and Escape have the same in-table
            // result; explicit Back still exits to the real Lens opener.
            click(test, "binding-use-table-source-toggle");
            click(test, "binding-use-table-source-toggle");
            assert_same_table(test);
            test.simulate_keystrokes("home end");
            settle(test);
            assert_same_table(test);
            click(test, "binding-use-table-source-toggle");
            click(test, "binding-use-table-back");
            test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                assert!(p.table.is_none() && opener.is_focused(w) && opener.is_rendered(w));
                assert_eq!(snapshot(s), before);
            });
        }
    }

    #[gpui::test]
    fn authored_kit_table_held_escape_preserves_row_and_returns_one_layer(cx: &mut TestAppContext) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let escape = gpui::Keystroke::parse("escape").unwrap();
        let held = KeyDownEvent {
            keystroke: escape.clone(),
            is_held: true,
            prefer_character_input: false,
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(viewport);
            let before = studio.update_in(cx, |s, w, app| {
                assert!(crate::ui::studio_kit_ready(app));
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(sample())), "fixture", w, app);
                let before = s.document.editable().unwrap().workflow_bytes();
                s.open_variables(w, app);
                before
            });
            cx.simulate_keystrokes("alt-i tab tab tab tab tab enter tab enter end");
            let (table_focus, back, selected_id, opener) = cx.update(|w, app| {
                let panel = studio
                    .read(app)
                    .binding_lens
                    .as_ref()
                    .expect("mounted Lens");
                let table = panel.table.as_ref().expect("mounted Kit Table");
                let focus = table.table.focus_handle(app);
                let target = authored_use_table_rows(&panel.lens, locale, 0).unwrap()[7].id;
                assert!(focus.is_focused(w) && focus.is_rendered(w));
                assert_eq!(table.table.selected_id(app), Some(target));
                (
                    focus,
                    table.back.clone(),
                    target,
                    panel.table_button.clone(),
                )
            });
            // Feed a held key through the real GPUI dispatch path, separately
            // from a new press. A collapsed table here is the distinct stock fault.
            cx.simulate_event(held.clone());
            cx.update(|w, app| {
                let panel = studio.read(app).binding_lens.as_ref().unwrap();
                let table = panel
                    .table
                    .as_ref()
                    .expect("held Escape closed the authored table");
                assert_eq!(table.back, back);
                assert!(table_focus.is_focused(w) && table_focus.is_rendered(w));
                assert_eq!(table.table.selected_id(app), Some(selected_id));
            });
            cx.simulate_event(gpui::KeyUpEvent {
                keystroke: escape.clone(),
            });
            cx.simulate_keystrokes("escape");
            cx.simulate_event(held.clone());
            cx.update(|w, app| {
                let studio = studio.read(app);
                let panel = studio
                    .binding_lens
                    .as_ref()
                    .expect("returned to original Lens");
                assert!(panel.table.is_none());
                assert_eq!(panel.table_button, opener);
                assert!(opener.is_focused(w) && opener.is_rendered(w));
                assert!(studio.variables.is_some());
                let draft = studio.document.editable().unwrap();
                assert_eq!(draft.workflow_bytes(), before);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
            cx.simulate_event(gpui::KeyUpEvent {
                keystroke: escape.clone(),
            });
            // A second fresh Escape is still the original Lens → Variables route.
            cx.simulate_keystrokes("escape");
            cx.update(|w, app| {
                let s = studio.read(app);
                assert!(s.binding_lens.is_none());
                assert!(s.variables.as_ref().unwrap().list.is_focused(w));
            });
        }
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
mod lens_branch_scope_test {
    use super::*;
    use gpui::{ClipboardItem, TestAppContext, VisualTestContext, size};
    use lensweft_editor::{
        Action, Bindings, EditorSession, Input, Variable, WorkflowDocument, workflow::WorkflowDraft,
    };

    fn fixture() -> Draft {
        let id = |value: &str| Id::new(value).unwrap();
        let trim = |name: &str| Node::Action {
            id: id(name),
            action: Action::catalog(
                "text.trim",
                1,
                Bindings {
                    inputs: [("text".into(), Input::Variable(id("source")))].into(),
                    outputs: [("text".into(), id("target"))].into(),
                },
            )
            .unwrap(),
        };
        let mut body: Vec<_> = (0..65).map(|i| trim(&format!("main_{i}"))).collect();
        body.push(Node::If {
            id: id("outer"),
            condition: false,
            then_body: vec![trim("opposite")],
            else_body: vec![
                trim("origin"),
                Node::If {
                    id: id("nested"),
                    condition: true,
                    then_body: vec![trim("nested_then")],
                    else_body: vec![trim("nested_else")],
                },
            ],
        });
        body.push(trim("trailing"));
        let document = WorkflowDocument::with_variables(
            id("lens_branch"),
            7,
            body,
            vec![
                Variable {
                    id: id("source"),
                    name: "Name".into(),
                    ty: Scalar::Text,
                    scope: Scope::Input,
                },
                Variable {
                    id: id("target"),
                    name: "Name".into(),
                    ty: Scalar::Text,
                    scope: Scope::Local,
                },
            ],
        )
        .unwrap();
        let mut draft = Draft::new(WorkflowDraft::new(
            "Branch usage",
            EditorSession::new(document),
        ));
        draft.selected = Some(id("origin"));
        draft
    }

    fn settle(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        }
    }

    #[test]
    fn scoped_usage_requeries_past_cap_and_preserves_authored_ordinals() {
        let mut draft = fixture();
        let all = inspect(&draft, 0).unwrap();
        assert!(all.can_limit_to_branch() && !all.branch_only());
        assert_eq!((all.uses.len(), all.total), (64, 70));
        assert!(all.uses.iter().all(|usage| usage.branch.is_none()));
        let branch = inspect_in_origin_branch(&draft, &all, true).unwrap();
        assert!(branch.branch_only());
        assert_eq!(branch.total, 3);
        let rows: Vec<_> = branch
            .uses
            .iter()
            .map(|usage| {
                (
                    usage.node.as_str(),
                    usage.ordinal,
                    usage.branch.unwrap().depth,
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("origin", 68, 1),
                ("nested_then", 70, 2),
                ("nested_else", 71, 2)
            ]
        );
        let nested = branch.uses[1].branch.unwrap();
        assert!(nested.enclosing == Some(BranchArm::Else) && nested.nearest == BranchArm::Then);
        let restored = inspect_in_origin_branch(&draft, &branch, false).unwrap();
        assert_eq!((restored.uses.len(), restored.total), (64, 70));
        draft.selected = Some(Id::new("opposite").unwrap());
        assert!(inspect_in_origin_branch(&draft, &all, true).is_none());
        let from_variables = inspect_declaration(&draft, &Id::new("source").unwrap()).unwrap();
        assert!(!from_variables.can_limit_to_branch());
    }

    #[test]
    fn properties_usage_pages_preserve_global_ordinals_and_current_scope() {
        let mut draft = fixture();
        let original = draft.workflow_bytes();
        let first = inspect(&draft, 0).unwrap();
        assert_eq!(
            (
                first.page(),
                first.pages(),
                first.shown_range(),
                first.total
            ),
            (0, 2, (1, 64), 70)
        );
        assert_eq!(first.adjacent_page(false), None);
        let last = inspect_lens_page(&draft, &first, first.adjacent_page(true).unwrap()).unwrap();
        assert_eq!(
            (last.page(), last.shown_range(), last.total),
            (1, (65, 70), 70)
        );
        let seen: Vec<_> = last
            .uses
            .iter()
            .map(|usage| (usage.ordinal, usage.node.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                (65, "main_64"),
                (67, "opposite"),
                (68, "origin"),
                (70, "nested_then"),
                (71, "nested_else"),
                (72, "trailing")
            ]
        );
        assert!(
            last.adjacent_page(true).is_none() && inspect_lens_page(&draft, &last, 2).is_none()
        );
        let branch = inspect_in_origin_branch(&draft, &last, true).unwrap();
        assert_eq!(
            (branch.branch_only(), branch.page(), branch.shown_range()),
            (true, 0, (1, 3))
        );
        assert!(inspect_lens_page(&draft, &branch, 1).is_none());
        let same = inspect_lens_page(&draft, &branch, 0).unwrap();
        assert_eq!(
            same.uses
                .iter()
                .map(|usage| usage.ordinal)
                .collect::<Vec<_>>(),
            [68, 70, 71],
        );
        draft.selected = Some(Id::new("opposite").unwrap());
        assert!(inspect_lens_page(&draft, &last, 0).is_none());
        assert_eq!(draft.workflow_bytes(), original);
        assert_eq!(draft.editor().undo_depth(), 0);
    }

    #[gpui::test]
    fn r4_lens_follows_saved_prior_text_without_mutation(cx: &mut TestAppContext) {
        let id = |key: &str| Id::new(key).unwrap();
        let trim = |name: &str, input, output: &str| Node::Action {
            id: id(name),
            action: Action::catalog(
                "text.trim",
                1,
                Bindings {
                    inputs: [("text".into(), input)].into(),
                    outputs: [("text".into(), id(output))].into(),
                },
            )
            .unwrap(),
        };
        let document = WorkflowDocument::with_variables(
            id("flow"),
            7,
            vec![
                trim("first", Input::Text("  a  ".into()), "prior"),
                trim("second", Input::Variable(id("prior")), "result"),
            ],
            ["prior", "result"]
                .map(|key| Variable {
                    id: id(key),
                    name: key.into(),
                    ty: Scalar::Text,
                    scope: Scope::Output,
                })
                .into(),
        )
        .unwrap();
        let mut draft = Draft::new(WorkflowDraft::new(
            "Prior Text",
            EditorSession::new(document),
        ));
        draft.selected = Some(id("second"));
        let before = draft.workflow_bytes();
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(1440.), px(900.)));
        studio.update_in(cx, |s, w, c| {
            s.replace_document(Document::Editable(Box::new(draft)), "fixture", w, c);
            w.activate_window();
            let lens = inspect(s.document.editable().unwrap(), 0).expect("saved earlier output");
            s.show_binding_lens(lens, w, c);
        });
        settle(cx);
        assert!(cx.debug_bounds("binding-lens-authored-summary").is_some());
        studio.read_with(cx, |s, _| {
            let lens = &s.binding_lens.as_ref().unwrap().lens;
            assert_eq!(lens.variable.id, id("prior"));
            assert_eq!(
                lens.uses
                    .iter()
                    .map(|usage| usage.node.as_str())
                    .collect::<Vec<_>>(),
                ["first", "second"]
            );
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
    }

    #[gpui::test]
    fn properties_lens_pages_and_reveals_the_current_exact_authored_use(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let id = |value: &str| Id::new(value).unwrap();
            let (studio, cx) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            cx.simulate_resize(viewport);
            let (wire, history, dirty) = studio.update_in(cx, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(fixture())), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(id("origin"));
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                s.focus_where_used(0, w, app);
                app.notify();
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.is_dirty(),
                )
            });
            settle(cx);
            settle(cx);
            let first_row = studio.read_with(cx, |s, _| {
                let panel = s.binding_lens.as_ref().unwrap();
                assert_eq!((panel.lens.page(), panel.rows.len()), (0, 64));
                panel.rows[0].clone()
            });
            let click_page = |cx: &mut VisualTestContext, selector: &'static str| {
                let page = cx.debug_bounds(selector).expect("visible pager control");
                let dialog = cx.debug_bounds("binding-lens-dialog").unwrap();
                assert!(dialog.contains(&page.origin));
                assert!(page.right() <= dialog.right() && page.bottom() <= dialog.bottom());
                assert!(page.size.width > px(0.) && page.size.height > px(0.));
                cx.simulate_click(page.center(), Modifiers::default());
                settle(cx);
            };
            if locale == Locale::Vi {
                click_page(cx, "binding-lens-next-page");
            } else {
                cx.simulate_keystrokes("pagedown");
                settle(cx);
            }
            assert!(cx.debug_bounds("binding-lens-page-range").is_some());
            assert!(cx.debug_bounds("binding-lens-value-withheld").is_some());
            assert!(cx.debug_bounds("binding-lens-next-page").is_none());
            cx.update(|w, app| {
                let s = studio.read(app);
                let panel = s.binding_lens.as_ref().unwrap();
                assert_eq!((panel.lens.page(), panel.rows.len()), (1, 6));
                assert_eq!(panel.lens.uses[0].ordinal, 65);
                assert_eq!(panel.lens.uses[5].ordinal, 72);
                assert!(panel.rows[0].is_focused(w));
                assert_ne!(panel.rows[0], first_row);
                assert!(!first_row.is_rendered(w));
                assert_eq!(
                    s.document.editable().unwrap().selected.as_ref(),
                    Some(&id("origin"))
                );
            });
            // Row → Branch → Previous → Close. A page shortcut while
            // Close owns focus must not act on the selected row by proxy.
            cx.simulate_keystrokes("tab tab tab pageup");
            settle(cx);
            cx.update(|w, app| {
                let panel = studio.read(app).binding_lens.as_ref().unwrap();
                assert_eq!(panel.lens.page(), 1);
                assert!(panel.close.is_focused(w));
            });
            if locale == Locale::Vi {
                click_page(cx, "binding-lens-previous-page");
            } else {
                cx.simulate_keystrokes("shift-tab shift-tab shift-tab pageup");
                settle(cx);
            }
            cx.update(|w, app| {
                let panel = studio.read(app).binding_lens.as_ref().unwrap();
                assert_eq!((panel.lens.page(), panel.rows.len()), (0, 64));
                assert!(panel.rows[0].is_focused(w));
            });
            // Choose the last exact authored row only after a new page gesture.
            cx.simulate_keystrokes("pagedown");
            settle(cx);
            cx.simulate_keystrokes("end");
            settle(cx);
            cx.simulate_keystrokes("enter");
            settle(cx);
            cx.update(|w, app| {
                let s = studio.read(app);
                let draft = s.document.editable().unwrap();
                assert!(s.binding_lens.is_none() && s.property.is_none());
                assert_eq!(draft.selected.as_ref(), Some(&id("trailing")));
                assert!(s.at_field(0, w, app));
                assert_eq!(draft.workflow_bytes(), wire);
                assert_eq!(draft.editor().history_state(), history);
                assert_eq!(draft.is_dirty(), dirty);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
        }
    }

    #[test]
    fn paired_bookmark_resolves_only_the_same_field_occurrence_in_the_same_scope() {
        let mut draft = fixture();
        let first = inspect(&draft, 0).unwrap();
        let late = inspect_lens_page(&draft, &first, 1).unwrap();
        let ticket = late.bookmark_field_use(5).unwrap();
        let pair = paired_field(&draft, &late).unwrap();
        let target = inspect_paired_field(&draft, &late, &pair).unwrap();
        assert_eq!(target.variable.id, Id::new("target").unwrap());
        assert_eq!((target.page(), target.total), (0, 70));
        assert!(ticket.restore(&draft, &target).is_none());
        assert!(
            ticket
                .restore(
                    &draft,
                    &inspect_in_origin_branch(&draft, &first, true).unwrap()
                )
                .is_none()
        );
        let (restored, row) = ticket.restore(&draft, &first).unwrap();
        assert_eq!((restored.page(), row), (1, 5));
        assert_eq!(restored.uses[row].node.as_str(), "trailing");
        assert_eq!(restored.uses[row].ordinal, 72);
        let vars = inspect_declaration(&draft, &first.variable.id).unwrap();
        assert!(paired_field(&draft, &vars).is_none());
        assert!(vars.bookmark_field_use(0).is_none());
        draft.selected = Some(Id::new("opposite").unwrap());
        assert!(paired_field(&draft, &late).is_none());
        assert!(ticket.restore(&draft, &first).is_none());
    }

    #[gpui::test]
    fn paired_fields_recall_an_exact_use_only_during_the_open_properties_lens(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, cx) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            cx.simulate_resize(viewport);
            let (wire, history) = studio.update_in(cx, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(fixture())), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(Id::new("origin").unwrap());
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                s.focus_where_used(0, w, app);
                app.notify();
                let draft = s.document.editable().unwrap();
                (draft.workflow_bytes(), draft.editor().history_state())
            });
            settle(cx);
            settle(cx);
            let scoped = locale == Locale::Vi;
            if scoped {
                cx.simulate_keystrokes("tab enter");
                settle(cx);
                cx.simulate_keystrokes("shift-tab end");
            } else {
                cx.simulate_keystrokes("pagedown end");
            }
            settle(cx);
            let expected = if scoped {
                (0, 2, "nested_else")
            } else {
                (1, 5, "trailing")
            };
            let click_pair = |cx: &mut VisualTestContext| {
                let offer = cx
                    .debug_bounds("binding-lens-inspect-pair")
                    .expect("painted pair");
                let dialog = cx.debug_bounds("binding-lens-dialog").unwrap();
                assert!(
                    dialog.contains(&offer.origin)
                        && offer.right() <= dialog.right()
                        && offer.bottom() <= dialog.bottom()
                );
                cx.simulate_click(offer.center(), Modifiers::default());
                settle(cx);
            };
            click_pair(cx);
            studio.read_with(cx, |s, _| {
                let panel = s.binding_lens.as_ref().unwrap();
                assert_eq!(panel.lens.variable.id.as_str(), "target");
                assert_eq!(
                    (panel.lens.page(), panel.selected, panel.lens.branch_only()),
                    (0, 0, scoped)
                );
            });
            cx.simulate_keystrokes("down");
            settle(cx);
            click_pair(cx);
            cx.update(|w, app| {
                let panel = studio.read(app).binding_lens.as_ref().unwrap();
                assert_eq!(panel.lens.variable.id.as_str(), "source");
                assert_eq!(
                    (panel.lens.page(), panel.selected),
                    (expected.0, expected.1)
                );
                assert_eq!(panel.lens.uses[panel.selected].node.as_str(), expected.2);
                assert!(panel.rows[panel.selected].is_focused(w));
            });
            // Same visit keeps the opposite field's independently chosen row.
            click_pair(cx);
            studio.read_with(cx, |s, _| {
                let panel = s.binding_lens.as_ref().unwrap();
                assert_eq!(panel.lens.variable.id.as_str(), "target");
                assert_eq!(panel.selected, 1);
            });
            // Changing authored scope is an explicit retirement boundary.
            cx.simulate_keystrokes("tab enter");
            settle(cx);
            studio.read_with(cx, |s, _| {
                let panel = s.binding_lens.as_ref().unwrap();
                assert_eq!(panel.lens.branch_only(), !scoped);
                assert_eq!((panel.lens.page(), panel.selected), (0, 0));
                assert!(panel.field_visit.as_ref().unwrap().counterpart.is_none());
            });
            cx.simulate_keystrokes("escape");
            settle(cx);
            cx.update(|w, app| {
                let s = studio.read(app);
                let draft = s.document.editable().unwrap();
                assert!(s.binding_lens.is_none() && s.properties_menu.is_focused(w));
                assert_eq!(draft.selected.as_ref().map(Id::as_str), Some("origin"));
                assert_eq!(draft.workflow_bytes(), wire);
                assert_eq!(draft.editor().history_state(), history);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
            studio.update_in(cx, |s, w, app| s.focus_where_used(0, w, app));
            settle(cx);
            studio.read_with(cx, |s, _| {
                let panel = s.binding_lens.as_ref().unwrap();
                assert_eq!(panel.lens.variable.id.as_str(), "source");
                assert_eq!(
                    (panel.lens.page(), panel.selected, panel.lens.branch_only()),
                    (0, 0, false)
                );
                assert!(panel.field_visit.as_ref().unwrap().counterpart.is_none());
            });
        }
    }

    #[gpui::test]
    fn paired_fields_recall_both_scopes_only_in_the_same_properties_visit(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let open_fixture = |s: &mut Studio, w: &mut Window, app: &mut Context<Studio>| {
            s.replace_document(Document::Editable(Box::new(fixture())), "fixture", w, app);
            s.document.editable_mut().unwrap().selected = Some(Id::new("origin").unwrap());
            if !s.show_panel(super::super::Panel::Properties, w) {
                s.workbench.drawer = Some(Side::Right);
            }
            s.focus_where_used(0, w, app);
            app.notify();
        };
        let snapshot = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.is_dirty(),
                draft.selected.clone(),
            )
        };
        let click = |cx: &mut VisualTestContext, selector: &'static str| {
            let control = cx.debug_bounds(selector).expect("current Lens control");
            let dialog = cx.debug_bounds("binding-lens-dialog").unwrap();
            assert!(control.size.width > px(0.) && control.size.height > px(0.));
            assert!(dialog.contains(&control.origin));
            assert!(control.right() <= dialog.right() && control.bottom() <= dialog.bottom());
            cx.simulate_click(control.center(), Modifiers::default());
            settle(cx);
        };
        let pair = "binding-lens-inspect-pair";
        let branch = "binding-lens-branch-scope";
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, cx) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            cx.simulate_resize(viewport);
            studio.update_in(cx, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                open_fixture(s, w, app);
            });
            let original = studio.read_with(cx, |s, _| snapshot(s));
            let expect =
                |cx: &mut VisualTestContext, field, scoped, page, selected, node, cold_scope| {
                    cx.update(|w, app| {
                        let s = studio.read(app);
                        let p = s.binding_lens.as_ref().unwrap();
                        assert_eq!(p.lens.variable.id.as_str(), field);
                        assert_eq!(
                            (p.lens.branch_only(), p.lens.page(), p.selected),
                            (scoped, page, selected)
                        );
                        assert_eq!(p.lens.uses[selected].node.as_str(), node);
                        let focus = if cold_scope {
                            &p.branch_button
                        } else {
                            &p.rows[selected]
                        };
                        assert!(focus.is_rendered(w) && focus.is_focused(w));
                        assert_eq!(snapshot(s), original);
                    });
                };
            settle(cx);
            studio.update_in(cx, |s, w, app| s.focus_where_used(0, w, app));
            settle(cx);
            cx.simulate_keystrokes("pagedown");
            settle(cx);
            cx.simulate_keystrokes("end");
            settle(cx);
            expect(cx, "source", false, 1, 5, "trailing", false);
            click(cx, pair);
            expect(cx, "target", false, 0, 0, "main_0", false);
            cx.simulate_keystrokes("down");
            settle(cx);
            expect(cx, "target", false, 0, 1, "main_1", false);
            let wrong_key = studio.read_with(cx, |s, _| {
                s.paired_field_for_panel(s.binding_lens.as_ref().unwrap())
                    .unwrap()
            });

            click(cx, branch);
            expect(cx, "target", true, 0, 0, "origin", true);
            cx.simulate_keystrokes("shift-tab");
            settle(cx);
            cx.simulate_keystrokes("down");
            settle(cx);
            expect(cx, "target", true, 0, 1, "nested_then", false);
            click(cx, pair);
            expect(cx, "source", true, 0, 0, "origin", false);
            cx.simulate_keystrokes("end");
            settle(cx);
            expect(cx, "source", true, 0, 2, "nested_else", false);

            click(cx, branch);
            expect(cx, "source", false, 1, 5, "trailing", false);
            click(cx, pair);
            expect(cx, "target", false, 0, 1, "main_1", false);
            click(cx, branch);
            expect(cx, "target", true, 0, 1, "nested_then", false);
            click(cx, pair);
            expect(cx, "source", true, 0, 2, "nested_else", false);
            let (retired_pair, retired_scope, correct_key, old_session) =
                studio.update_in(cx, |s, w, app| {
                    let panel = s.binding_lens.as_ref().unwrap();
                    let handles = (panel.pair_button.clone(), panel.branch_button.clone());
                    let correct = s.paired_field_for_panel(panel).unwrap();
                    assert!(correct != wrong_key);
                    // Reject a different directed field even with current paint.
                    s.inspect_binding_lens_pair(&handles.0, &wrong_key, w, app);
                    (handles.0, handles.1, correct, s.document_session.clone())
                });
            expect(cx, "source", true, 0, 2, "nested_else", false);

            cx.simulate_keystrokes("escape");
            settle(cx);
            cx.update(|w, app| {
                let s = studio.read(app);
                assert!(s.binding_lens.is_none());
                assert!(s.properties_menu.is_focused(w));
                assert_eq!(snapshot(s), original);
            });
            studio.update_in(cx, |s, w, app| s.focus_where_used(0, w, app));
            settle(cx);
            expect(cx, "source", false, 0, 0, "main_0", false);
            studio.update_in(cx, |s, w, app| {
                assert!(std::rc::Rc::ptr_eq(&old_session, &s.document_session));
                assert!(!retired_pair.is_rendered(w) && !retired_scope.is_rendered(w));
                s.inspect_binding_lens_pair(&retired_pair, &correct_key, w, app);
                s.switch_binding_lens_branch(&retired_scope, w, app);
            });
            expect(cx, "source", false, 0, 0, "main_0", false);

            // Replacing the draft with identical bytes/revision also retires
            // the old visit; none of its pinned occurrences can carry over.
            cx.simulate_keystrokes("escape");
            settle(cx);
            studio.update_in(cx, |s, w, app| open_fixture(s, w, app));
            settle(cx);
            studio.update_in(cx, |s, w, app| s.focus_where_used(0, w, app));
            settle(cx);
            studio.update_in(cx, |s, w, app| {
                assert!(!std::rc::Rc::ptr_eq(&old_session, &s.document_session));
                s.inspect_binding_lens_pair(&retired_pair, &correct_key, w, app);
                s.switch_binding_lens_branch(&retired_scope, w, app);
            });
            expect(cx, "source", false, 0, 0, "main_0", false);
        }
    }

    #[gpui::test]
    fn lens_find_button_is_keyboard_reachable_and_escape_returns_to_it(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport, activation) in [
            (Locale::En, size(px(1100.), px(780.)), "enter"),
            (Locale::Vi, size(px(352.), px(320.)), "space"),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            let before = studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(fixture())), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(Id::new("origin").unwrap());
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                w.activate_window();
                s.focus_where_used(0, w, app);
                app.notify();
                s.document.editable().unwrap().workflow_bytes()
            });
            test.run_until_parked();
            test.run_until_parked();
            let find = studio.read_with(test, |s, _| {
                s.binding_lens.as_ref().unwrap().find_button.clone()
            });
            for _ in 0..12 {
                if test.update(|w, _| find.is_focused(w)) {
                    break;
                }
                test.simulate_keystrokes("tab");
                test.run_until_parked();
            }
            assert!(
                test.update(|w, _| find.is_focused(w) && find.is_rendered(w)),
                "the painted Data Lens Find control is missing from the keyboard ring"
            );
            test.simulate_keystrokes(activation);
            test.run_until_parked();
            assert!(test.debug_bounds("binding-lens-find-dialog").is_some());
            test.simulate_keystrokes("escape");
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
            assert!(test.debug_bounds("binding-lens-find-dialog").is_none());
            assert!(test.update(|w, _| find.is_focused(w) && find.is_rendered(w)));
            studio.read_with(test, |s, _| {
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.workflow_bytes(), before);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
        }
    }

    #[gpui::test]
    fn lens_usage_navigation_does_not_steal_find_control_focus(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport, activation) in [
            (Locale::En, size(px(1100.), px(780.)), "enter"),
            (Locale::Vi, size(px(352.), px(320.)), "space"),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            let before = studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(fixture())), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(Id::new("origin").unwrap());
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                w.activate_window();
                s.focus_where_used(0, w, app);
                app.notify();
                s.document.editable().unwrap().workflow_bytes()
            });
            test.run_until_parked();
            test.run_until_parked();
            let find = studio.read_with(test, |s, _| {
                s.binding_lens.as_ref().unwrap().find_button.clone()
            });
            for _ in 0..12 {
                if test.update(|w, _| find.is_focused(w)) {
                    break;
                }
                test.simulate_keystrokes("tab");
                test.run_until_parked();
            }
            assert!(
                test.update(|w, _| find.is_focused(w) && find.is_rendered(w)),
                "the painted Data Lens Find control is missing from the keyboard ring"
            );
            let selected = studio.read_with(test, |s, _| s.binding_lens.as_ref().unwrap().selected);
            for key in ["home", "end", "up", "down"] {
                test.simulate_keystrokes(key);
                test.run_until_parked();
                assert!(
                    test.update(|w, _| find.is_focused(w)),
                    "R3_LENS_USAGE_NAV_STOLE_FIND_FOCUS: {key}"
                );
                studio.read_with(test, |s, _| {
                    assert_eq!(s.binding_lens.as_ref().unwrap().selected, selected);
                });
            }
            test.simulate_keystrokes(activation);
            test.run_until_parked();
            assert!(test.debug_bounds("binding-lens-find-dialog").is_some());
            test.simulate_keystrokes("escape");
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
            assert!(test.debug_bounds("binding-lens-find-dialog").is_none());
            assert!(test.update(|w, _| find.is_focused(w) && find.is_rendered(w)));
            for _ in 0..12 {
                if test.update(|w, app| {
                    studio.read(app).binding_lens.as_ref().unwrap().rows[selected].is_focused(w)
                }) {
                    break;
                }
                test.simulate_keystrokes("tab");
                settle(test);
            }
            assert!(test.update(|w, app| {
                studio.read(app).binding_lens.as_ref().unwrap().rows[selected].is_focused(w)
            }));
            test.simulate_keystrokes("end");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let panel = s.binding_lens.as_ref().unwrap();
                assert_eq!(panel.selected, panel.rows.len() - 1);
                assert!(panel.rows[panel.selected].is_focused(w));
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.workflow_bytes(), before);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
        }
    }

    // The scope control retains focus after a cold switch. Home/End belong
    // to the occurrence list, so traverse the mounted ring before using them.
    fn return_to_occurrences(studio: &Entity<Studio>, test: &mut VisualTestContext) {
        test.update(|w, c| {
            assert!(
                studio
                    .read(c)
                    .binding_lens
                    .as_ref()
                    .unwrap()
                    .branch_button
                    .is_focused(w)
            );
        });
        for _ in 0..2 {
            test.simulate_keystrokes("shift-tab");
            settle(test);
            if test.update(|w, c| {
                let panel = studio.read(c).binding_lens.as_ref().unwrap();
                panel.rows[panel.selected].is_focused(w)
            }) {
                return;
            }
        }
        panic!("scope must return to the selected occurrence via Shift+Tab");
    }

    #[gpui::test]
    fn lens_find_no_match_returns_to_same_authored_use_and_scope(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport, branch) in [
            (Locale::En, size(px(1100.), px(780.)), false),
            (Locale::Vi, size(px(352.), px(320.)), true),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            let before = studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(fixture())), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(Id::new("origin").unwrap());
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                w.activate_window();
                s.focus_where_used(0, w, app);
                app.notify();
                s.document.editable().unwrap().workflow_bytes()
            });
            let settle = |test: &mut VisualTestContext| {
                for _ in 0..3 {
                    test.run_until_parked();
                    test.update(|w, app| {
                        w.simulate_next_frame(app);
                        w.refresh();
                        w.draw(app).clear(app);
                    });
                }
            };
            settle(test);
            settle(test);
            if branch {
                let control = test.debug_bounds("binding-lens-branch-scope").unwrap();
                test.simulate_click(control.center(), Modifiers::default());
                settle(test);
                return_to_occurrences(&studio, test);
            }
            test.simulate_keystrokes("end");
            settle(test);
            let (row, index, page, use_id) = test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                assert!(p.rows[p.selected].is_focused(w));
                assert_eq!(p.lens.branch_only(), branch);
                (
                    p.rows[p.selected].clone(),
                    p.selected,
                    p.lens.page(),
                    p.lens.uses[p.selected].node.clone(),
                )
            });
            test.simulate_keystrokes("ctrl-f");
            settle(test);
            assert!(
                test.debug_bounds("binding-lens-find-empty-return")
                    .is_none()
            );
            test.simulate_input("never-index-this-literal");
            settle(test);
            assert!(test.debug_bounds("binding-lens-find-result-0").is_none());
            let back = test
                .debug_bounds("binding-lens-find-empty-return")
                .expect("AUTHORED_FIND_EMPTY_RECOVERY_MISSING");
            let dialog = test.debug_bounds("binding-lens-find-dialog").unwrap();
            assert!(dialog.contains(&back.center()));
            test.update(|w, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let label = locale.label(Msg::Source(
                    "No matching uses here",
                    "Không có nơi dùng phù hợp ở đây",
                ));
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Status" && node["aria"]["label"] == label
                }));
            });
            if locale == Locale::En {
                test.simulate_keystrokes("tab tab enter");
            } else {
                test.simulate_click(back.center(), Modifiers::default());
            }
            settle(test);
            assert!(test.debug_bounds("binding-lens-find-dialog").is_none());
            test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                let draft = s.document.editable().unwrap();
                assert_eq!(
                    (p.selected, p.lens.page(), p.lens.branch_only()),
                    (index, page, branch)
                );
                assert_eq!(p.lens.uses[index].node, use_id);
                assert_eq!(p.rows[index], row);
                assert!(row.is_focused(w) && row.is_rendered(w));
                assert_eq!(draft.workflow_bytes(), before);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
        }
    }

    #[gpui::test]
    fn lens_find_chosen_widened_use_returns_to_exact_standalone_branch_occurrence(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let id = |value: &str| Id::new(value).unwrap();
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.selected.clone(),
                d.is_dirty(),
                d.editor().history_state(),
            )
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            let (query, before) = studio.update_in(test, |s, w, app| {
                let fixture = fixture();
                let mut body = fixture.document().body().to_vec();
                let Node::Action { action, .. } = &body[0] else {
                    panic!("outside Trim match");
                };
                let query = crate::catalog::fold_search(
                    locale.label(crate::catalog::binding_entry(action).unwrap().title),
                );
                // Authored Replace has a second input binding, so its source
                // has no unambiguous paired Lens field. Keep multiple uses
                // in the real nested branch, all outside the Trim query.
                let replace = |name: &str| Node::Action {
                    id: id(name),
                    action: Action::catalog(
                        "text.replace",
                        1,
                        Bindings {
                            inputs: [
                                ("text".into(), Input::Variable(id("source"))),
                                ("from".into(), Input::Variable(id("needle"))),
                                ("to".into(), Input::Text("next".into())),
                            ]
                            .into(),
                            outputs: [("text".into(), id("target"))].into(),
                        },
                    )
                    .unwrap(),
                };
                let Node::If { else_body, .. } = &mut body[65] else {
                    panic!("controlling If");
                };
                else_body[0] = replace("origin");
                let Node::If {
                    then_body,
                    else_body,
                    ..
                } = &mut else_body[1]
                else {
                    panic!("nested If");
                };
                then_body[0] = replace("nested_then");
                else_body[0] = replace("nested_else");
                let mut variables = fixture.document().variables().to_vec();
                variables.push(Variable {
                    id: id("needle"),
                    name: "Needle".into(),
                    ty: Scalar::Text,
                    scope: Scope::Input,
                });
                let doc = WorkflowDocument::with_variables(
                    fixture.document().id().clone(),
                    fixture.document().revision(),
                    body,
                    variables,
                )
                .unwrap();
                let draft = Draft::new(WorkflowDraft::new(
                    "Exact standalone branch",
                    EditorSession::new(doc),
                ));
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(draft)), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(id("origin"));
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                w.activate_window();
                s.focus_where_used(0, w, app);
                app.notify();
                (query, snapshot(s))
            });
            settle(test);
            settle(test);
            assert!(test.debug_bounds("binding-lens-inspect-pair").is_none());
            let click = |test: &mut VisualTestContext, selector| {
                let control = test.debug_bounds(selector).unwrap();
                test.simulate_click(control.center(), Modifiers::default());
                settle(test);
            };
            click(test, "binding-lens-branch-scope");
            return_to_occurrences(&studio, test);
            test.simulate_keystrokes("end");
            settle(test);
            let branch_node = test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                assert!(p.lens.branch_only() && p.selected > 0);
                assert!(s.paired_field_for_panel(p).is_none());
                assert!(p.rows[p.selected].is_focused(w));
                p.lens.uses[p.selected].node.clone()
            });
            test.simulate_keystrokes("ctrl-f");
            settle(test);
            test.simulate_input(&query);
            settle(test);
            assert!(test.debug_bounds("binding-lens-find-result-0").is_none());
            if locale == Locale::En {
                test.simulate_keystrokes("tab tab tab enter");
                settle(test);
                test.simulate_keystrokes("enter");
                settle(test);
            } else {
                click(test, "binding-lens-find-widen");
                click(test, "binding-lens-find-result-0");
            }
            let verify_outside = |test: &mut VisualTestContext| {
                test.update(|w, app| {
                    let s = studio.read(app);
                    let p = s.binding_lens.as_ref().unwrap();
                    assert!(!p.lens.branch_only() && p.finder.is_none());
                    assert_eq!(p.lens.uses[p.selected].node.as_str(), "main_0");
                    assert!(p.rows[p.selected].is_focused(w));
                    assert_eq!(snapshot(s), before);
                });
            };
            verify_outside(test);
            click(test, "binding-lens-resume-find");
            assert!(test.debug_bounds("binding-lens-find-result-0").is_some());
            test.simulate_keystrokes("enter");
            settle(test);
            verify_outside(test);

            if locale == Locale::En {
                let toggle = studio.read_with(test, |s, _| {
                    s.binding_lens.as_ref().unwrap().branch_button.clone()
                });
                for _ in 0..12 {
                    if test.update(|w, _| toggle.is_focused(w)) {
                        break;
                    }
                    test.simulate_keystrokes("tab");
                    settle(test);
                }
                assert!(test.update(|w, _| toggle.is_focused(w) && toggle.is_rendered(w)));
                test.simulate_keystrokes("enter");
                settle(test);
            } else {
                click(test, "binding-lens-branch-scope");
            }
            test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                assert!(p.lens.branch_only() && p.finder.is_none());
                assert_eq!(
                    p.lens.uses[p.selected].node, branch_node,
                    "LENS_FIND_COMMITTED_WIDEN_LOST_BRANCH_OCCURRENCE"
                );
                assert!(p.rows[p.selected].is_focused(w) && p.rows[p.selected].is_rendered(w));
                assert_eq!(snapshot(s), before);
            });
        }
    }

    #[gpui::test]
    fn lens_find_cancel_after_widen_keeps_the_exact_origin_branch_and_use(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let id = |value: &str| Id::new(value).unwrap();
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.selected.clone(),
                d.is_dirty(),
                d.editor().history_state(),
            )
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            let (needle, before) = studio.update_in(test, |s, w, app| {
                let d = fixture();
                let mut body = d.document().body().to_vec();
                let action = Action::catalog(
                    "text.replace",
                    1,
                    Bindings {
                        inputs: [
                            ("text".into(), Input::Variable(id("source"))),
                            ("from".into(), Input::Text("same".into())),
                            ("to".into(), Input::Text("next".into())),
                        ]
                        .into(),
                        outputs: [("text".into(), id("target"))].into(),
                    },
                )
                .unwrap();
                let label = locale.label(crate::catalog::binding_entry(&action).unwrap().title);
                body[0] = Node::Action {
                    id: id("outside_branch_match"),
                    action,
                };
                let doc = WorkflowDocument::with_variables(
                    d.document().id().clone(),
                    d.document().revision(),
                    body,
                    d.document().variables().to_vec(),
                )
                .unwrap();
                let draft = Draft::new(WorkflowDraft::new(
                    "Widen and cancel",
                    EditorSession::new(doc),
                ));
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(draft)), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(id("origin"));
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                w.activate_window();
                s.focus_where_used(0, w, app);
                app.notify();
                (crate::catalog::fold_search(label), snapshot(s))
            });
            settle(test);
            settle(test);
            let click = |test: &mut VisualTestContext, selector| {
                let control = test.debug_bounds(selector).unwrap();
                test.simulate_click(control.center(), Modifiers::default());
                settle(test);
            };
            click(test, "binding-lens-branch-scope");
            return_to_occurrences(&studio, test);
            test.simulate_keystrokes("end ctrl-f");
            settle(test);
            let (row, index, exact) = studio.read_with(test, |s, _| {
                let p = s.binding_lens.as_ref().unwrap();
                assert!(p.lens.branch_only() && p.finder.is_some());
                assert!(p.selected > 0);
                (
                    p.rows[p.selected].clone(),
                    p.selected,
                    p.lens.uses[p.selected].node.clone(),
                )
            });
            test.simulate_input(&needle);
            settle(test);
            assert!(test.debug_bounds("binding-lens-find-result-0").is_none());
            if locale == Locale::En {
                test.simulate_keystrokes("tab tab tab enter");
                settle(test);
            } else {
                click(test, "binding-lens-find-widen");
            }
            // Widening really did search across the branch boundary; do not
            // satisfy the return test by avoiding the widened query.
            assert!(test.debug_bounds("binding-lens-find-result-0").is_some());
            assert!(test.debug_bounds("binding-lens-find-result-1").is_none());
            assert!(test.debug_bounds("binding-lens-find-widen").is_none());
            if locale == Locale::En {
                test.simulate_keystrokes("escape");
                settle(test);
            } else {
                click(test, "binding-lens-find-back");
            }
            test.update(|w, app| {
                let s = studio.read(app);
                let p = s
                    .binding_lens
                    .as_ref()
                    .expect("original authored field Lens");
                assert!(
                    p.lens.branch_only(),
                    "LENS_FIND_CANCEL_AFTER_WIDEN_LOST_EXACT_BRANCH"
                );
                assert!(p.finder.is_none());
                assert_eq!(p.selected, index);
                assert_eq!(p.lens.uses[p.selected].node, exact);
                assert_eq!(p.rows[p.selected], row);
                assert!(row.is_focused(w) && row.is_rendered(w));
                assert_eq!(snapshot(s), before);
            });
            // The next normal retry still starts in this branch, not in the
            // previously abandoned wider result set.
            test.simulate_keystrokes("ctrl-f");
            settle(test);
            test.simulate_input(&needle);
            settle(test);
            assert!(test.debug_bounds("binding-lens-find-result-0").is_none());
            assert!(test.debug_bounds("binding-lens-find-widen").is_some());
            test.simulate_keystrokes("escape");
            settle(test);
            test.update(|w, app| {
                assert!(row.is_focused(w));
                assert_eq!(snapshot(studio.read(app)), before);
            });
        }
    }

    #[gpui::test]
    fn lens_find_empty_branch_can_widen_to_the_exact_authored_use(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport, branch) in [
            (Locale::En, size(px(1100.), px(780.)), true),
            (Locale::Vi, size(px(352.), px(320.)), true),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            let before = studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                let d = fixture();
                let mut nodes = d.document().body().to_vec();
                let id = |value: &str| Id::new(value).unwrap();
                nodes[0] = Node::Action {
                    id: id("outside_branch_match"),
                    action: Action::catalog(
                        "text.replace",
                        1,
                        Bindings {
                            inputs: [
                                ("text".into(), Input::Variable(id("source"))),
                                ("from".into(), Input::Text("same".into())),
                                ("to".into(), Input::Text("next".into())),
                            ]
                            .into(),
                            outputs: [("text".into(), id("target"))].into(),
                        },
                    )
                    .unwrap(),
                };
                let doc = WorkflowDocument::with_variables(
                    d.document().id().clone(),
                    d.document().revision(),
                    nodes,
                    d.document().variables().to_vec(),
                )
                .unwrap();
                let draft = Draft::new(WorkflowDraft::new(
                    "Widen authored uses",
                    EditorSession::new(doc),
                ));
                s.replace_document(Document::Editable(Box::new(draft)), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(Id::new("origin").unwrap());
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                w.activate_window();
                s.focus_where_used(0, w, app);
                app.notify();
                s.document.editable().unwrap().workflow_bytes()
            });
            let settle = |test: &mut VisualTestContext| {
                for _ in 0..3 {
                    test.run_until_parked();
                    test.update(|w, app| {
                        w.simulate_next_frame(app);
                        w.refresh();
                        w.draw(app).clear(app);
                    });
                }
            };
            settle(test);
            settle(test);
            if branch {
                let control = test.debug_bounds("binding-lens-branch-scope").unwrap();
                test.simulate_click(control.center(), Modifiers::default());
                settle(test);
            }
            test.simulate_keystrokes("ctrl-f");
            settle(test);
            let needle = studio.read_with(test, |s, _| {
                let draft = s.document.editable().unwrap();
                let Node::Action { action, .. } = &draft.document().body()[0] else {
                    unreachable!()
                };
                locale.label(crate::catalog::binding_entry(action).unwrap().title)
            });
            test.simulate_input(&crate::catalog::fold_search(needle));
            settle(test);
            assert!(test.debug_bounds("binding-lens-find-result-0").is_none());
            let widen = test
                .debug_bounds("binding-lens-find-widen")
                .expect("LENS_FIND_WIDEN_CONTROL_MISSING");
            assert!(
                test.debug_bounds("binding-lens-find-dialog")
                    .unwrap()
                    .contains(&widen.center())
            );
            if locale == Locale::Vi {
                test.simulate_click(widen.center(), Modifiers::default());
            } else {
                test.simulate_keystrokes("tab tab tab enter");
            }
            settle(test);
            assert!(test.debug_bounds("binding-lens-find-result-0").is_some());
            assert!(test.debug_bounds("binding-lens-find-result-1").is_none());
            test.simulate_keystrokes("enter");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                let draft = s.document.editable().unwrap();
                assert!(!p.lens.branch_only() && p.finder.is_none());
                assert_eq!(
                    p.lens.uses[p.selected].node.as_str(),
                    "outside_branch_match"
                );
                assert!(p.rows[p.selected].is_focused(w));
                assert_eq!(draft.workflow_bytes(), before);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
        }
    }

    #[gpui::test]
    fn lens_find_reveals_authored_fields_beyond_the_current_page_and_keeps_scope(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let id = |value: &str| Id::new(value).unwrap();
        let setup = || {
            let d = fixture();
            let mut nodes = d.document().body().to_vec();
            let Node::If { else_body, .. } = &mut nodes[65] else {
                panic!("owning branch");
            };
            let Node::If { then_body, .. } = &mut else_body[1] else {
                panic!("nested branch");
            };
            then_body[0] = Node::Action {
                id: id("nested_then"),
                action: Action::catalog(
                    "text.replace",
                    1,
                    Bindings {
                        inputs: [
                            ("text".into(), Input::Variable(id("source"))),
                            (
                                "from".into(),
                                Input::Text("never-index-this-literal".into()),
                            ),
                            ("to".into(), Input::Text("no-private-payload".into())),
                        ]
                        .into(),
                        outputs: [("text".into(), id("target"))].into(),
                    },
                )
                .unwrap(),
            };
            let doc = WorkflowDocument::with_variables(
                d.document().id().clone(),
                d.document().revision(),
                nodes,
                d.document().variables().to_vec(),
            )
            .unwrap();
            let mut draft = Draft::new(WorkflowDraft::new(
                "Find authored uses",
                EditorSession::new(doc),
            ));
            draft.selected = Some(id("origin"));
            draft
        };
        let state = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.is_dirty(),
                d.editor().history_state(),
                d.selected.clone(),
            )
        };
        let click = |test: &mut VisualTestContext, selector: &'static str| {
            let bounds = test
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("missing {selector}"));
            test.simulate_click(bounds.center(), Modifiers::default());
            settle(test);
        };
        for (locale, viewport, branch) in [
            (Locale::En, size(px(1100.), px(780.)), false),
            (Locale::Vi, size(px(352.), px(320.)), true),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(setup())), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(id("origin"));
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                w.activate_window();
                s.focus_where_used(0, w, app);
                app.notify();
            });
            let before = studio.read_with(test, |s, _| state(s));
            settle(test);
            settle(test);
            if branch {
                click(test, "binding-lens-branch-scope");
                return_to_occurrences(&studio, test);
            }
            test.simulate_keystrokes("home end");
            settle(test);
            let (original_page, original_row) = studio.read_with(test, |s, _| {
                let panel = s.binding_lens.as_ref().unwrap();
                assert_eq!(panel.lens.branch_only(), branch);
                assert_eq!(panel.lens.page(), 0);
                (panel.selected, panel.rows[panel.selected].clone())
            });
            test.simulate_keystrokes("ctrl-f");
            settle(test);
            assert!(test.debug_bounds("binding-lens-find-dialog").is_some());
            test.simulate_input("never-index-this-literal");
            settle(test);
            assert!(test.debug_bounds("binding-lens-find-result-0").is_none());
            click(test, "binding-lens-find-clear");
            assert!(test.debug_bounds("binding-lens-find-result-0").is_none());
            test.simulate_keystrokes("escape");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let panel = s.binding_lens.as_ref().unwrap();
                assert_eq!(
                    (panel.lens.page(), panel.selected, panel.lens.branch_only()),
                    (0, original_page, branch)
                );
                assert!(original_row.is_focused(w) && panel.rows[original_page] == original_row);
                assert_eq!(state(s), before);
            });

            if branch {
                click(test, "binding-lens-find");
            } else {
                test.simulate_keystrokes("ctrl-f");
                settle(test);
            }
            let replace = setup();
            let Node::If { else_body, .. } = &replace.document().body()[65] else {
                unreachable!()
            };
            let Node::If { then_body, .. } = &else_body[1] else {
                unreachable!()
            };
            let Node::Action { action, .. } = &then_body[0] else {
                unreachable!()
            };
            let label = locale.label(crate::catalog::binding_entry(action).unwrap().title);
            test.simulate_input(&crate::catalog::fold_search(label));
            settle(test);
            let bounds = test.debug_bounds("binding-lens-find-result-0").unwrap();
            assert!(test.debug_bounds("binding-lens-find-result-1").is_none());
            if branch {
                let dialog = test.debug_bounds("binding-lens-find-dialog").unwrap();
                assert!(dialog.contains(&bounds.center()));
                test.simulate_click(bounds.center(), Modifiers::default());
            } else {
                test.simulate_keystrokes("down enter");
            }
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let panel = s.binding_lens.as_ref().unwrap();
                assert_eq!(panel.lens.branch_only(), branch);
                assert_eq!(panel.lens.page(), if branch { 0 } else { 1 });
                let usage = &panel.lens.uses[panel.selected];
                assert_eq!(
                    (usage.node.as_str(), usage.ordinal, usage.field_index),
                    ("nested_then", 70, 0)
                );
                assert!(panel.rows[panel.selected].is_focused(w));
                assert_eq!(state(s), before);
            });
        }
    }

    #[gpui::test]
    fn lens_find_query_change_cannot_select_the_previous_result_ordinal(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let id = |value: &str| Id::new(value).unwrap();
        let setup = || {
            let draft = fixture();
            let doc = draft.document();
            let mut nodes = doc.body().to_vec();
            for (index, node) in nodes.iter_mut().take(3).enumerate() {
                *node = Node::Action {
                    id: id(&format!("replace_{index}")),
                    action: Action::catalog(
                        "text.replace",
                        1,
                        Bindings {
                            inputs: [
                                ("text".into(), Input::Variable(id("source"))),
                                ("from".into(), Input::Text("opaque from".into())),
                                ("to".into(), Input::Text("opaque to".into())),
                            ]
                            .into(),
                            outputs: [("text".into(), id("target"))].into(),
                        },
                    )
                    .unwrap(),
                };
            }
            let doc = WorkflowDocument::with_variables(
                doc.id().clone(),
                doc.revision(),
                nodes,
                doc.variables().to_vec(),
            )
            .unwrap();
            let mut draft = Draft::new(WorkflowDraft::new("Find visits", EditorSession::new(doc)));
            draft.selected = Some(id("origin"));
            draft
        };
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.selected.clone(),
                d.is_dirty(),
                d.editor().history_state(),
            )
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            let before = studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(setup())), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(id("origin"));
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                w.activate_window();
                s.focus_where_used(0, w, app);
                app.notify();
                snapshot(s)
            });
            settle(test);
            settle(test);
            let (trim, replace) = studio.read_with(test, |s, _| {
                let rows = &s.binding_lens.as_ref().unwrap().lens.uses;
                let name = |index: usize| {
                    crate::catalog::fold_search(locale.label(rows[index].entry.title))
                };
                assert_eq!(rows[0].node.as_str(), "replace_0");
                assert_eq!(rows[3].node.as_str(), "main_3");
                (name(3), name(0))
            });
            assert_ne!(trim, replace);
            if locale == Locale::En {
                test.simulate_keystrokes("ctrl-f");
            } else {
                let find = test.debug_bounds("binding-lens-find").unwrap();
                test.simulate_click(find.center(), Modifiers::default());
            }
            settle(test);
            test.simulate_input(&trim);
            test.simulate_keystrokes("down down down");
            settle(test);
            assert!(test.debug_bounds("binding-lens-find-result-3").is_some());
            // Take the ordinary keyboard route into a replacement query,
            // then use Tab (not Down, which would separately reset the cursor).
            test.simulate_keystrokes("shift-tab ctrl-a");
            test.simulate_input(&replace);
            settle(test);
            assert!(test.debug_bounds("binding-lens-find-result-2").is_some());
            assert!(test.debug_bounds("binding-lens-find-result-3").is_none());
            test.simulate_keystrokes("tab enter");
            settle(test);
            let selection = |test: &mut VisualTestContext| {
                test.update(|w, app| {
                    let s = studio.read(app);
                    let p = s.binding_lens.as_ref().unwrap();
                    assert!(p.finder.is_none() && p.rows[p.selected].is_focused(w));
                    assert_eq!(snapshot(s), before);
                    p.lens.uses[p.selected].node.clone()
                })
            };
            assert_eq!(
                selection(test).as_str(),
                "replace_0",
                "LENS_FIND_NEW_QUERY_INHERITED_RETIRED_RESULT_ORDINAL"
            );
            let resume = |test: &mut VisualTestContext| {
                let resume = test.debug_bounds("binding-lens-resume-find").unwrap();
                test.simulate_click(resume.center(), Modifiers::default());
                settle(test);
            };
            resume(test);
            test.simulate_keystrokes("down enter");
            settle(test);
            assert_eq!(selection(test).as_str(), "replace_1");
            resume(test);
            test.simulate_keystrokes("enter");
            settle(test);
            assert_eq!(selection(test).as_str(), "replace_1");
        }
    }

    #[gpui::test]
    fn lens_find_announces_and_reveals_the_exact_keyboard_occurrence(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.selected.clone(),
                d.is_dirty(),
                d.editor().history_state(),
            )
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            let before = studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(fixture())), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(Id::new("origin").unwrap());
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                w.activate_window();
                s.focus_where_used(0, w, app);
                app.notify();
                snapshot(s)
            });
            settle(test);
            settle(test);
            if locale == Locale::En {
                test.simulate_keystrokes("ctrl-f");
            } else {
                let button = test.debug_bounds("binding-lens-find").unwrap();
                test.simulate_click(button.center(), Modifiers::default());
            }
            settle(test);
            let (query, expected) = studio.read_with(test, |s, _| {
                let p = s.binding_lens.as_ref().unwrap();
                let target = &p.lens.uses[1];
                assert_eq!(target.node.as_str(), "main_1");
                (
                    crate::catalog::fold_search(locale.label(target.entry.title)),
                    (target.node.clone(), target.ordinal),
                )
            });
            let assert_results = |test: &mut VisualTestContext, current: Option<usize>| {
                test.update(|w, app| {
                    let s = studio.read(app);
                    assert!(s.binding_lens.as_ref().unwrap().finder.is_some());
                    let label = locale.label(Msg::Source("Matching uses", "Các nơi dùng phù hợp"));
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    let nodes = tree["nodes"].as_object().unwrap();
                    let list = nodes
                        .values()
                        .find(|node| {
                            node["aria"]["role"] == "ListBox" && node["aria"]["label"] == label
                        })
                        .expect(
                            "LENS_FIND_AX_RESULTS_MISSING: authored uses need listbox semantics",
                        );
                    let size = list["aria"]["size_of_set"].as_u64().unwrap() as usize;
                    let mut active = nodes.values().filter_map(|node| {
                        let item = &node["aria"];
                        (item["role"] == "ListBoxOption" && item["selected"] == true)
                            .then_some(item)
                    });
                    if let Some(position) = current {
                        let item = active.next().expect("exact active authored result");
                        assert!(active.next().is_none());
                        assert!(size >= 2);
                        assert_eq!(item["position_in_set"], position);
                        let label = item["label"].as_str().unwrap();
                        if position == 1 {
                            assert!(label.starts_with(&format!("#{} · ", expected.1)));
                        }
                    } else {
                        assert_eq!(size, 0);
                        assert!(active.next().is_none());
                    }
                    assert_eq!(snapshot(s), before);
                });
            };
            test.simulate_input(&query);
            settle(test);
            test.simulate_keystrokes("down");
            settle(test);
            assert_results(test, Some(0));
            test.simulate_keystrokes("down");
            settle(test);
            assert_results(test, Some(1));

            // A zero-match replacement must retire the advertised selection,
            // and Enter must not activate the previous painted result.
            test.simulate_keystrokes("shift-tab ctrl-a");
            test.simulate_input("no-authored-action-matches-this");
            test.simulate_keystrokes("enter");
            settle(test);
            assert_results(test, None);
            assert!(test.debug_bounds("binding-lens-find-result-0").is_none());

            test.simulate_keystrokes("ctrl-a");
            test.simulate_input(&query);
            test.simulate_keystrokes("down down enter");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                assert!(p.finder.is_none() && p.rows[p.selected].is_focused(w));
                assert_eq!(p.lens.uses[p.selected].node, expected.0);
                assert_eq!(snapshot(s), before);
            });
        }
    }

    #[gpui::test]
    fn lens_find_keyboard_pages_and_resumes_exact_nonfirst_authored_use(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.selected.clone(),
                d.editor().history_state(),
            )
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(fixture())), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(Id::new("origin").unwrap());
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                w.activate_window();
                s.focus_where_used(0, w, app);
                app.notify();
            });
            let before = studio.read_with(test, |s, _| snapshot(s));
            settle(test);
            settle(test);
            test.simulate_keystrokes("ctrl-f");
            settle(test);
            let label = studio.read_with(test, |s, _| {
                locale.label(s.binding_lens.as_ref().unwrap().lens.uses[0].entry.title)
            });
            test.simulate_input(&crate::catalog::fold_search(label));
            settle(test);
            assert!(test.debug_bounds("binding-lens-find-result-63").is_some());
            test.simulate_keystrokes("down pagedown enter");
            settle(test);
            let selection = |test: &mut VisualTestContext| {
                test.update(|w, app| {
                    let s = studio.read(app);
                    let panel = s.binding_lens.as_ref().unwrap();
                    assert!(panel.finder.is_none() && panel.rows[panel.selected].is_focused(w));
                    assert_eq!(snapshot(s), before);
                    panel.lens.uses[panel.selected].node.clone()
                })
            };
            let target = selection(test);
            assert_ne!(target.as_str(), "main_0", "LENS_FIND_PAGEDOWN_STAYED_FIRST");
            let resume = |test: &mut VisualTestContext| {
                let button = test.debug_bounds("binding-lens-resume-find").unwrap();
                let modal = test.debug_bounds("binding-lens-dialog").unwrap();
                assert!(modal.contains(&button.center()));
                test.simulate_click(button.center(), Modifiers::default());
                settle(test);
            };
            resume(test);
            test.simulate_keystrokes("enter");
            settle(test);
            assert_eq!(selection(test), target);
            resume(test);
            test.simulate_keystrokes("pageup enter");
            settle(test);
            assert_eq!(selection(test).as_str(), "main_0");
        }
    }

    #[gpui::test]
    fn revealed_lens_use_can_resume_exact_scoped_find_results_without_retyping(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let id = |value: &str| Id::new(value).unwrap();
        let setup = || {
            let d = fixture();
            let mut nodes = d.document().body().to_vec();
            let Node::If { else_body, .. } = &mut nodes[65] else {
                panic!("owning branch");
            };
            let Node::If { then_body, .. } = &mut else_body[1] else {
                panic!("nested branch");
            };
            then_body[0] = Node::Action {
                id: id("nested_then"),
                action: Action::catalog(
                    "text.replace",
                    1,
                    Bindings {
                        inputs: [
                            ("text".into(), Input::Variable(id("source"))),
                            (
                                "from".into(),
                                Input::Text("never-index-this-literal".into()),
                            ),
                            ("to".into(), Input::Text("no-private-payload".into())),
                        ]
                        .into(),
                        outputs: [("text".into(), id("target"))].into(),
                    },
                )
                .unwrap(),
            };
            let doc = WorkflowDocument::with_variables(
                d.document().id().clone(),
                d.document().revision(),
                nodes,
                d.document().variables().to_vec(),
            )
            .unwrap();
            let mut draft = Draft::new(WorkflowDraft::new(
                "Find authored uses",
                EditorSession::new(doc),
            ));
            draft.selected = Some(id("origin"));
            draft
        };
        let state = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.is_dirty(),
                d.editor().history_state(),
                d.selected.clone(),
            )
        };
        let click = |test: &mut VisualTestContext, selector: &'static str| {
            let bounds = test
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("missing {selector}"));
            test.simulate_click(bounds.center(), Modifiers::default());
            settle(test);
        };
        for (locale, viewport, branch) in [
            (Locale::En, size(px(1100.), px(780.)), false),
            (Locale::Vi, size(px(352.), px(320.)), true),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(setup())), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(id("origin"));
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                w.activate_window();
                s.focus_where_used(0, w, app);
                app.notify();
            });
            let before = studio.read_with(test, |s, _| state(s));
            settle(test);
            settle(test);
            if branch {
                click(test, "binding-lens-branch-scope");
            }
            test.simulate_keystrokes("ctrl-f");
            settle(test);
            assert!(test.debug_bounds("binding-lens-find-dialog").is_some());
            let replace = setup();
            let Node::If { else_body, .. } = &replace.document().body()[65] else {
                unreachable!()
            };
            let Node::If { then_body, .. } = &else_body[1] else {
                unreachable!()
            };
            let Node::Action { action, .. } = &then_body[0] else {
                unreachable!()
            };
            let label = locale.label(crate::catalog::binding_entry(action).unwrap().title);
            test.simulate_input(&crate::catalog::fold_search(label));
            settle(test);
            let bounds = test.debug_bounds("binding-lens-find-result-0").unwrap();
            assert!(test.debug_bounds("binding-lens-find-result-1").is_none());
            if branch {
                let dialog = test.debug_bounds("binding-lens-find-dialog").unwrap();
                assert!(dialog.contains(&bounds.center()));
                test.simulate_click(bounds.center(), Modifiers::default());
            } else {
                test.simulate_keystrokes("down enter");
            }
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let panel = s.binding_lens.as_ref().unwrap();
                assert_eq!(panel.lens.branch_only(), branch);
                assert_eq!(panel.lens.page(), if branch { 0 } else { 1 });
                let usage = &panel.lens.uses[panel.selected];
                assert_eq!(
                    (usage.node.as_str(), usage.ordinal, usage.field_index),
                    ("nested_then", 70, 0)
                );
                assert!(panel.rows[panel.selected].is_focused(w));
                assert_eq!(state(s), before);
            });
            let resume = test
                .debug_bounds("binding-lens-resume-find")
                .expect("LENS_FIND_RESULT_RETURN_MISSING");
            let dialog = test.debug_bounds("binding-lens-dialog").unwrap();
            assert!(dialog.contains(&resume.center()));
            test.simulate_click(resume.center(), Modifiers::default());
            settle(test);
            assert!(test.debug_bounds("binding-lens-find-result-0").is_some());
            assert!(test.debug_bounds("binding-lens-find-result-1").is_none());
            // Enter directly on the reminted list must reveal without typing again.
            test.simulate_keystrokes("enter");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let panel = s.binding_lens.as_ref().unwrap();
                assert_eq!(panel.lens.branch_only(), branch);
                assert_eq!(panel.lens.page(), if branch { 0 } else { 1 });
                assert_eq!(panel.lens.uses[panel.selected].node.as_str(), "nested_then");
                assert!(panel.rows[panel.selected].is_focused(w));
                assert_eq!(state(s), before);
            });
        }
    }

    #[test]
    fn lens_find_count_and_retained_rows_respect_the_same_authoring_scope() {
        use super::super::binding_lens_query::find_lens_uses;
        let mut draft = fixture();
        let all = inspect(&draft, 0).unwrap();
        let title = Locale::En.label(all.uses[0].entry.title);
        let label = crate::catalog::fold_search(title);
        let found = find_lens_uses(&draft, &all, &label, Locale::En).unwrap();
        assert_eq!((found.rows.len(), found.total), (64, 70));
        assert_eq!((found.rows[63].page, found.rows[63].row), (0, 63));
        assert!(found.rows[63].matches(&all.uses[63]));
        let branch = inspect_in_origin_branch(&draft, &all, true).unwrap();
        let found = find_lens_uses(&draft, &branch, &label, Locale::En).unwrap();
        assert_eq!((found.rows.len(), found.total), (3, 3));
        assert!(found.rows.iter().map(|usage| usage.node.as_str()).eq([
            "origin",
            "nested_then",
            "nested_else"
        ]));
        assert!(
            find_lens_uses(&draft, &all, "name", Locale::En)
                .unwrap()
                .rows
                .is_empty(),
            "declaration names are not indexed",
        );
        draft.selected = Some(Id::new("opposite").unwrap());
        assert!(find_lens_uses(&draft, &all, &label, Locale::En).is_none());
    }

    #[gpui::test]
    fn chosen_use_parks_properties_focus_until_exact_draft_and_field_revalidate(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(fixture())), "fixture", w, app);
            });
            let open = |test: &mut VisualTestContext| {
                studio.update_in(test, |s, w, app| {
                    if !s.show_panel(super::super::Panel::Properties, w) {
                        s.workbench.drawer = Some(Side::Right);
                    }
                    s.focus_where_used(0, w, app);
                    app.notify();
                });
                settle(test);
                settle(test);
                test.update(|w, app| {
                    let s = studio.read(app);
                    let panel = s.binding_lens.as_ref().unwrap();
                    assert!(panel.rows[0].is_rendered(w) && panel.rows[0].is_focused(w));
                    assert_eq!(panel.lens.uses[0].node.as_str(), "main_0");
                });
            };
            let editor_state = |s: &Studio| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.document().revision(),
                    draft.editor().history_state(),
                    draft.is_dirty(),
                )
            };
            open(test);
            let (fallback, target, replace, layout) = studio.update_in(test, |s, w, app| {
                let before = editor_state(s);
                let panel = s.binding_lens.as_ref().unwrap();
                let row = panel.rows[0].clone();
                let chosen = panel.lens.uses[0].node.clone();
                let old_session = s.document_session.clone();
                let fallback = s.focus.clone();
                let target = s.file_focus[0].clone();
                assert!(row.is_rendered(w));
                // Deliver the real mounted row's action, then inject a same-wire
                // replacement before layout. No public concurrent Open is claimed.
                s.activate_binding_lens_row(0, &row, w, app);
                assert!(s.binding_lens.is_none());
                assert!(
                    fallback.is_focused(w) && !target.is_focused(w),
                    "a chosen Lens row must park focus until its exact typed target has rendered"
                );
                assert_eq!(
                    s.document.editable().unwrap().selected.as_ref(),
                    Some(&chosen)
                );
                assert_eq!(editor_state(s), before);
                let OpenedWorkflow::Editable(doc) = decode(&before.0).unwrap() else {
                    panic!("SETUP: same bytes decode to the same editable workflow");
                };
                let mut same = Draft::new(doc);
                same.selected = Some(chosen);
                s.replace_document(Document::Editable(Box::new(same)), "same wire", w, app);
                assert!(!Rc::ptr_eq(&old_session, &s.document_session));
                assert_eq!(editor_state(s), before);
                s.workbench.drawer = Some(Side::Right);
                app.notify();
                (fallback, target, before, s.workbench.clone())
            });
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                assert_eq!(s.file_focus[0], target);
                assert!(
                    target.is_rendered(w),
                    "the same reused typed handle is mounted again"
                );
                assert!(fallback.is_focused(w) && !target.is_focused(w));
                assert_eq!(editor_state(s), replace);
                assert_eq!(s.workbench, layout);
                assert_eq!(
                    s.document
                        .editable()
                        .unwrap()
                        .selected
                        .as_ref()
                        .unwrap()
                        .as_str(),
                    "main_0"
                );
            });
            open(test);
            if locale == Locale::En {
                test.simulate_keystrokes("enter");
            } else {
                let row = test.debug_bounds("binding-use-0").unwrap();
                let viewport = test.update(|_, app| {
                    studio
                        .read(app)
                        .binding_lens
                        .as_ref()
                        .unwrap()
                        .scroll
                        .bounds()
                });
                assert!(viewport.contains(&row.center()));
                test.simulate_click(row.center(), Modifiers::default());
            }
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                assert!(s.binding_lens.is_none() && s.reached(&target, w, app));
                assert_eq!(editor_state(s), replace);
                assert_eq!(
                    s.document
                        .editable()
                        .unwrap()
                        .selected
                        .as_ref()
                        .unwrap()
                        .as_str(),
                    "main_0"
                );
            });
        }
    }

    #[gpui::test]
    fn legacy_variables_keyboard_reveals_read_only_steps_and_first_field_after_logs(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, test) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
        test.simulate_resize(size(px(640.), px(430.)));
        test.simulate_accessibility_activation();
        let source = fixture();
        let source = source.document();
        let log = Action::catalog(
            "system.log",
            1,
            Bindings {
                inputs: [(
                    "message".into(),
                    Input::Variable(Id::new("source").unwrap()),
                )]
                .into(),
                outputs: Default::default(),
            },
        )
        .unwrap();
        let mut body: Vec<_> = (0..96)
            .map(|i| Node::Action {
                id: Id::new(&format!("log_{i}")).unwrap(),
                action: log.clone(),
            })
            .collect();
        body.push(source.body()[0].clone());
        let doc = WorkflowDocument::with_variables(
            source.id().clone(),
            7,
            body,
            source.variables().to_vec(),
        )
        .unwrap();
        let mut draft = Draft::new(WorkflowDraft::new(
            "Read-only uses",
            EditorSession::new(doc),
        ));
        draft.selected = None;
        studio.update_in(test, |s, w, app| {
            s.replace_document(Document::Editable(Box::new(draft)), "fixture", w, app);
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
        test.simulate_keystrokes("enter alt-i tab tab tab tab tab enter");
        settle(test);
        let check_step = |test: &mut VisualTestContext, i: usize, selector: &'static str| {
            let bounds = test.debug_bounds(selector).unwrap();
            test.update(|w, app| {
                let s = studio.read(app);
                let panel = s.binding_lens.as_ref().unwrap();
                assert!(panel.step_rows[i].is_focused(w));
                assert!(panel.scroll.bounds().contains(&bounds.center()));
                assert!(s.document.editable().unwrap().selected.is_none());
                assert_eq!(snapshot(s, app), before);
            });
        };
        check_step(test, 0, "binding-lens-step-0");
        test.simulate_keystrokes("end");
        settle(test);
        check_step(test, 63, "binding-lens-step-63");
        test.simulate_keystrokes("enter space tab shift-tab home down");
        settle(test);
        check_step(test, 1, "binding-lens-step-1");
        test.simulate_keystrokes("pagedown");
        settle(test);
        let field = test.debug_bounds("binding-use-0").unwrap();
        test.update(|w, app| {
            let panel = studio.read(app).binding_lens.as_ref().unwrap();
            assert_eq!(panel.lens.shown_range(), (65, 97));
            assert_eq!(panel.lens.uses[0].node.as_str(), "main_0");
            assert!(panel.rows[0].is_focused(w));
            assert!(panel.scroll.bounds().contains(&field.center()));
        });
        test.simulate_keystrokes("up enter");
        settle(test);
        check_step(test, 31, "binding-lens-step-31");
        test.simulate_keystrokes("down enter");
        settle(test);
        studio.read_with(test, |s, app| {
            assert!(s.binding_lens.is_none());
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "main_0");
            assert_eq!(snapshot(s, app), before);
        });
    }

    #[gpui::test]
    fn legacy_variables_pages_to_a_late_use_and_returns_to_its_scoped_declaration(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            let snapshot = |s: &Studio, _: &gpui::App| {
                let d = s.document.editable().unwrap();
                (d.workflow_bytes(), d.editor().history_state(), d.is_dirty())
            };
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                let mut draft = fixture();
                draft.selected = None;
                s.replace_document(Document::Editable(Box::new(draft)), "fixture", w, app);
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            test.simulate_keystrokes("alt-i tab tab tab tab tab");
            settle(test);
            let list = test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert!(form.list.is_focused(w));
                let draft = s.document.editable().unwrap();
                let input = draft
                    .document()
                    .variables()
                    .iter()
                    .find(|v| v.id.as_str() == "source" && v.scope == Scope::Input)
                    .unwrap();
                assert_eq!(
                    form.legacy_inspected_declaration_index(&s.document_session, draft, input, app),
                    Some(0)
                );
                form.list.clone()
            });
            test.simulate_keystrokes("enter");
            settle(test);
            let (retired_row, retired_next) = test.update(|w, app| {
                let panel = studio.read(app).binding_lens.as_ref().unwrap();
                assert!(
                    panel.legacy_variable_list && matches!(panel.lens.origin, Origin::Variables)
                );
                assert_eq!(panel.lens.variable.id.as_str(), "source");
                assert_eq!(
                    (panel.lens.page(), panel.lens.uses.len(), panel.lens.total),
                    (0, 64, 70)
                );
                assert!(panel.rows[0].is_focused(w));
                (panel.rows[0].clone(), panel.next_page.clone())
            });
            let next = test
                .debug_bounds("binding-lens-next-page")
                .expect("a scoped declaration with over 64 authored uses has a real Next page");
            let dialog = test.debug_bounds("binding-lens-dialog").unwrap();
            assert!(dialog.contains(&next.center()));
            if locale == Locale::Vi {
                test.simulate_click(next.center(), Modifiers::default());
            } else {
                test.simulate_keystrokes("pagedown");
            }
            settle(test);
            studio.update_in(test, |s, w, app| {
                assert!(!retired_row.is_rendered(w) && !retired_next.is_rendered(w));
                // A held control from the previous paint cannot act on this
                // page's same numeric index. Current controls remain live.
                s.activate_binding_lens_row(0, &retired_row, w, app);
                s.turn_binding_lens_page(&retired_next, true, w, app);
                let panel = s.binding_lens.as_ref().unwrap();
                assert!(panel.legacy_variable_list);
                assert_eq!((panel.lens.page(), panel.lens.shown_range()), (1, (65, 70)));
                assert_eq!(panel.lens.uses[0].node.as_str(), "main_64");
                assert!(panel.rows[0].is_focused(w));
                assert!(s.variables.as_ref().is_some_and(|form| form.list == list));
                assert!(s.document.editable().unwrap().selected.is_none());
            });
            test.simulate_keystrokes("end");
            settle(test);
            let late = test.debug_bounds("binding-use-5").unwrap();
            test.update(|w, app| {
                let panel = studio.read(app).binding_lens.as_ref().unwrap();
                assert_eq!(panel.lens.uses[5].node.as_str(), "trailing");
                assert!(panel.rows[5].is_focused(w));
                assert!(panel.scroll.bounds().contains(&late.center()));
            });
            if locale == Locale::Vi {
                test.simulate_click(late.center(), Modifiers::default());
            } else {
                test.simulate_keystrokes("enter");
            }
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                assert!(s.variables.is_none() && s.binding_lens.is_none());
                assert!(s.at_field(0, w, app));
                assert_eq!(
                    s.document
                        .editable()
                        .unwrap()
                        .selected
                        .as_ref()
                        .unwrap()
                        .as_str(),
                    "trailing"
                );
                assert_eq!(snapshot(s, app), before);
            });
            for _ in 0..14 {
                if test.update(|w, app| {
                    studio
                        .read(app)
                        .binding_scroll
                        .declaration_return
                        .borrow()
                        .as_ref()
                        .is_some_and(|offer| offer.focus.is_focused(w))
                }) {
                    break;
                }
                test.simulate_keystrokes("shift-tab");
                settle(test);
            }
            let back = test
                .debug_bounds("binding-lens-return-declaration")
                .unwrap();
            test.update(|w, app| {
                let s = studio.read(app);
                let slot = s.binding_scroll.declaration_return.borrow();
                let offer = slot.as_ref().unwrap();
                assert!(offer.focus.is_focused(w) && offer.focus.is_rendered(w));
                assert!(s.form_area().contains(&back.center()));
            });
            if locale == Locale::Vi {
                test.simulate_click(back.center(), Modifiers::default());
            } else {
                test.simulate_keystrokes("enter");
            }
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert_eq!(form.list, list);
                assert!(form.list.is_focused(w) && s.binding_lens.is_none());
                let draft = s.document.editable().unwrap();
                let declaration = draft
                    .document()
                    .variables()
                    .iter()
                    .find(|v| v.id.as_str() == "source" && v.scope == Scope::Input)
                    .unwrap();
                assert_eq!(
                    form.legacy_inspected_declaration_index(
                        &s.document_session,
                        draft,
                        declaration,
                        app
                    ),
                    Some(0)
                );
                assert_eq!(snapshot(s, app), before);
            });
        }
    }

    #[gpui::test]
    fn properties_lens_limits_branch_and_opens_exact_nested_use(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let id = |value: &str| Id::new(value).unwrap();
            let (studio, cx) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            cx.simulate_resize(viewport);
            let (wire, dirty) = studio.update_in(cx, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(fixture())), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(id("origin"));
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                s.focus_where_used(0, w, app);
                app.write_to_clipboard(ClipboardItem::new_string("keep".into()));
                app.notify();
                let draft = s.document.editable().unwrap();
                (draft.workflow_bytes(), draft.is_dirty())
            });
            settle(cx);
            settle(cx);
            let (retired_scope, retired_row) = studio.read_with(cx, |s, _| {
                let panel = s.binding_lens.as_ref().unwrap();
                assert_eq!((panel.rows.len(), panel.lens.total), (64, 70));
                (panel.branch_button.clone(), panel.rows[0].clone())
            });
            if locale == Locale::En {
                // Row → scope. B has no paired field or return-to-origin controls here.
                cx.simulate_keystrokes("tab enter");
            } else {
                let rect = cx.debug_bounds("binding-lens-branch-scope").unwrap();
                let dialog = cx.debug_bounds("binding-lens-dialog").unwrap();
                assert!(dialog.contains(&rect.origin) && dialog.contains(&rect.bottom_right()));
                cx.simulate_click(rect.center(), Modifiers::default());
            }
            settle(cx);
            assert!(cx.debug_bounds("binding-use-branch-1").is_some());
            studio.update_in(cx, |s, w, app| {
                // Inject the retired paint receipt; this is not a native timing test.
                assert!(!retired_scope.is_rendered(w) && !retired_row.is_rendered(w));
                s.switch_binding_lens_branch(&retired_scope, w, app);
                // The same visible index now denotes a different stable row.
                s.activate_binding_lens_row(0, &retired_row, w, app);
                let panel = s.binding_lens.as_ref().unwrap();
                assert!(panel.lens.branch_only() && panel.branch_button.is_focused(w));
                assert_eq!((panel.rows.len(), panel.lens.total), (3, 3));
                assert_eq!(
                    s.document.editable().unwrap().selected.as_ref(),
                    Some(&id("origin"))
                );
            });
            cx.simulate_keystrokes("shift-tab down enter");
            settle(cx);
            cx.update(|w, app| {
                let s = studio.read(app);
                assert!(s.binding_lens.is_none() && s.property.is_none());
                assert!(s.at_field(0, w, app));
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.selected.as_ref(), Some(&id("nested_then")));
                assert_eq!(draft.workflow_bytes(), wire);
                assert_eq!(draft.is_dirty(), dirty);
                assert_eq!(draft.editor().undo_depth(), 0);
                assert_eq!(app.read_from_clipboard().unwrap().text().unwrap(), "keep");
            });
        }
    }

    #[gpui::test]
    fn authored_use_returns_from_target_properties_to_nested_inspection(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let id = |value: &str| Id::new(value).unwrap();
            let (studio, cx) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            cx.simulate_resize(viewport);
            let (wire, dirty) = studio.update_in(cx, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(fixture())), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(id("origin"));
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                w.activate_window();
                s.focus_where_used(0, w, app);
                app.write_to_clipboard(ClipboardItem::new_string("keep".into()));
                app.notify();
                let draft = s.document.editable().unwrap();
                (draft.workflow_bytes(), draft.is_dirty())
            });
            settle(cx);
            settle(cx);
            cx.simulate_accessibility_activation();
            settle(cx);
            let scope = cx.debug_bounds("binding-lens-branch-scope").unwrap();
            cx.simulate_click(scope.center(), Modifiers::default());
            settle(cx);
            cx.simulate_keystrokes("shift-tab down enter");
            settle(cx);
            cx.update(|w, app| {
                let s = studio.read(app);
                assert!(s.binding_lens.is_none() && s.property.is_none());
                assert!(s.at_field(0, w, app));
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.selected.as_ref(), Some(&id("nested_then")));
                assert_eq!(draft.workflow_bytes(), wire);
                assert_eq!(draft.is_dirty(), dirty);
                assert_eq!(draft.editor().undo_depth(), 0);
                assert_eq!(app.read_from_clipboard().unwrap().text().unwrap(), "keep");
            });
            let back = cx
                .debug_bounds("binding-lens-return-use")
                .expect("AUTHORED_USE_RETURN_CONTROL_MISSING");
            cx.update(|w, app| {
                assert!(
                    w.is_window_active(),
                    "actual TestApp window active before Return"
                );
                let fields = studio.read(app).fields_area();
                let viewport = Bounds::new(Point::default(), w.viewport_size());
                assert!(
                    viewport.contains(&back.origin)
                        && viewport.contains(&back.bottom_right())
                        && back.bottom() <= fields.top(),
                    "RETURN_CONTROL_CLIPPED {locale:?}: {back:?}, fields {fields:?}"
                );
            });
            cx.simulate_click(back.center(), Modifiers::default());
            settle(cx);
            cx.update(|w, app| {
                let s = studio.read(app);
                let p = s
                    .binding_lens
                    .as_ref()
                    .expect("remounted origin inspection");
                assert!(p.lens.branch_only() && p.rows[p.selected].is_focused(w));
                assert_eq!(p.lens.uses[p.selected].node, id("nested_then"));
                let d = s.document.editable().unwrap();
                assert_eq!(d.selected.as_ref(), Some(&id("origin")));
                assert_eq!(d.workflow_bytes(), wire);
                assert_eq!(d.editor().undo_depth(), 0);
            });
        }
    }

    #[gpui::test]
    fn authored_use_return_held_press_retires_on_same_byte_replacement(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let id = |value: &str| Id::new(value).unwrap();
            let (studio, cx) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            cx.simulate_resize(viewport);
            let (wire, dirty) = studio.update_in(cx, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(fixture())), "fixture", w, app);
                s.document.editable_mut().unwrap().selected = Some(id("origin"));
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                w.activate_window();
                s.focus_where_used(0, w, app);
                app.write_to_clipboard(ClipboardItem::new_string("keep".into()));
                app.notify();
                let draft = s.document.editable().unwrap();
                (draft.workflow_bytes(), draft.is_dirty())
            });
            settle(cx);
            settle(cx);
            cx.simulate_accessibility_activation();
            settle(cx);
            let scope = cx.debug_bounds("binding-lens-branch-scope").unwrap();
            cx.simulate_click(scope.center(), Modifiers::default());
            settle(cx);
            cx.simulate_keystrokes("shift-tab down enter");
            settle(cx);
            cx.update(|w, app| {
                let s = studio.read(app);
                assert!(s.binding_lens.is_none() && s.property.is_none());
                assert!(s.at_field(0, w, app));
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.selected.as_ref(), Some(&id("nested_then")));
                assert_eq!(draft.workflow_bytes(), wire);
                assert_eq!(draft.is_dirty(), dirty);
                assert_eq!(draft.editor().undo_depth(), 0);
                assert_eq!(app.read_from_clipboard().unwrap().text().unwrap(), "keep");
            });
            let back = cx
                .debug_bounds("binding-lens-return-use")
                .expect("AUTHORED_USE_RETURN_CONTROL_MISSING");
            cx.update(|w, app| {
                assert!(
                    w.is_window_active(),
                    "actual TestApp window active before Return"
                );
                let fields = studio.read(app).fields_area();
                let viewport = Bounds::new(Point::default(), w.viewport_size());
                assert!(
                    viewport.contains(&back.origin)
                        && viewport.contains(&back.bottom_right())
                        && back.bottom() <= fields.top(),
                    "RETURN_CONTROL_CLIPPED {locale:?}: {back:?}, fields {fields:?}"
                );
            });
            let (before_session, before_history) = studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                (s.document_session.clone(), d.editor().history_state())
            });
            cx.simulate_mouse_down(back.center(), gpui::MouseButton::Left, Modifiers::default());
            studio.update_in(cx, |s, w, app| {
                let OpenedWorkflow::Editable(document) = decode(&wire).unwrap() else {
                    panic!("reopen exact authored fixture");
                };
                let mut replacement = Draft::new(document);
                replacement.selected = Some(id("nested_then"));
                s.replace_document(
                    Document::Editable(Box::new(replacement)),
                    "same bytes",
                    w,
                    app,
                );
                if !s.show_panel(super::super::Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                app.notify();
            });
            settle(cx);
            assert!(cx.debug_bounds("binding-lens-return-use").is_none());
            cx.simulate_mouse_up(back.center(), gpui::MouseButton::Left, Modifiers::default());
            settle(cx);
            studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                assert!(s.binding_lens.is_none() && s.property.is_none() && s.no_open_form());
                assert!(s.binding_scroll.use_return.borrow().is_none());
                assert!(!Rc::ptr_eq(&s.document_session, &before_session));
                assert_eq!(d.selected.as_ref(), Some(&id("nested_then")));
                assert_eq!(d.workflow_bytes(), wire);
                assert_eq!(d.editor().history_state(), before_history);
            });
        }
    }

    #[gpui::test]
    fn retired_branch_scope_keeps_escape_and_tab_without_revealing_rows(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let id = |value: &str| Id::new(value).unwrap();
        let (studio, cx) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
        cx.simulate_resize(size(px(352.), px(320.)));
        let before = studio.update_in(cx, |s, w, app| {
            s.locale = Locale::Vi;
            s.apply_theme(true, app);
            s.replace_document(Document::Editable(Box::new(fixture())), "fixture", w, app);
            s.document.editable_mut().unwrap().selected = Some(id("origin"));
            if !s.show_panel(super::super::Panel::Properties, w) {
                s.workbench.drawer = Some(Side::Right);
            }
            s.focus_where_used(0, w, app);
            app.notify();
            s.document.editable().unwrap().workflow_bytes()
        });
        settle(cx);
        settle(cx);
        cx.simulate_keystrokes("tab enter");
        settle(cx);
        studio.update_in(cx, |s, w, app| {
            let panel = s.binding_lens.as_ref().unwrap();
            assert!(panel.lens.branch_only() && panel.branch_button.is_focused(w));
            // Model source invalidation without claiming that Studio exposes
            // a public selection change while this exclusive modal is open.
            s.document.editable_mut().unwrap().selected = Some(id("opposite"));
            app.notify();
        });
        settle(cx);
        assert!(
            cx.debug_bounds("binding-lens-provenance-unavailable")
                .is_some()
        );
        assert!(cx.debug_bounds("binding-lens-branch-scope").is_none());
        assert!(cx.debug_bounds("binding-use-0").is_none());
        cx.update(|w, app| {
            let panel = studio.read(app).binding_lens.as_ref().unwrap();
            assert!(panel.branch_button.is_rendered(w) && panel.branch_button.is_focused(w));
        });
        cx.simulate_keystrokes("enter");
        cx.update(|w, app| {
            let panel = studio.read(app).binding_lens.as_ref().unwrap();
            assert!(panel.lens.branch_only() && panel.branch_button.is_focused(w));
        });
        cx.simulate_keystrokes("tab");
        cx.update(|w, app| {
            let panel = studio.read(app).binding_lens.as_ref().unwrap();
            assert!(panel.close.is_focused(w));
        });
        cx.simulate_keystrokes("escape");
        settle(cx);
        cx.update(|w, app| {
            let s = studio.read(app);
            assert!(s.binding_lens.is_none() && s.property.is_none() && s.focus.is_focused(w));
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected.as_ref(), Some(&id("opposite")));
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
mod legacy_declaration_return_test {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext, size};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    fn settle(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        }
    }

    #[gpui::test]
    fn properties_returns_only_to_the_exact_legacy_variables_list_visit(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport, scope, variable, action, field) in [
            (
                Locale::En,
                size(px(1100.), px(780.)),
                Scope::Local,
                "local",
                "trim",
                1,
            ),
            (
                Locale::Vi,
                size(px(352.), px(320.)),
                Scope::Input,
                "src",
                "replace",
                0,
            ),
        ] {
            let OpenedWorkflow::Editable(doc) =
                decode(include_bytes!("../samples/typed-provenance.lwflow")).unwrap()
            else {
                panic!("embedded typed declarations");
            };
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    Document::Editable(Box::new(Draft::new(doc))),
                    "fixture",
                    w,
                    app,
                );
                w.focus(&s.search_trigger, app);
                w.activate_window();
            });
            let pristine = |s: &Studio, _: &gpui::App| {
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.editor().undo_depth(),
                    d.is_dirty(),
                )
            };
            let before = studio.read_with(test, pristine);
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("view.variables");
            test.simulate_keystrokes("enter");
            if scope == Scope::Input {
                test.simulate_keystrokes("alt-i");
            }
            test.simulate_keystrokes("tab tab tab tab tab");
            settle(test);
            let original = test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert!(form.list.is_focused(w));
                assert_eq!(
                    form.legacy_inspected_declaration_index(
                        &s.document_session,
                        s.document.editable().unwrap(),
                        s.document
                            .editable()
                            .unwrap()
                            .document()
                            .variables()
                            .iter()
                            .find(|row| row.id.as_str() == variable)
                            .unwrap(),
                        app,
                    ),
                    Some(0)
                );
                form.list.clone()
            });
            test.simulate_keystrokes("enter");
            settle(test);
            studio.read_with(test, |s, _| {
                let panel = s.binding_lens.as_ref().unwrap();
                assert!(panel.legacy_variable_list && panel.lens.variable.id.as_str() == variable);
            });
            test.simulate_keystrokes("enter");
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                assert!(s.variables.is_none() && s.binding_lens.is_none());
                assert!(s.at_field(field, w, app));
                assert_eq!(
                    s.document
                        .editable()
                        .unwrap()
                        .selected
                        .as_ref()
                        .unwrap()
                        .as_str(),
                    action
                );
                assert_eq!(pristine(s, app), before);
            });

            // Use only the actual public Tab order to pan the nested field group.
            for _ in 0..14 {
                let focused = test.update(|w, app| {
                    let s = studio.read(app);
                    s.binding_scroll
                        .declaration_return
                        .borrow()
                        .as_ref()
                        .is_some_and(|offer| offer.focus.is_focused(w))
                });
                if focused {
                    break;
                }
                test.simulate_keystrokes("shift-tab");
                settle(test);
            }
            let marker = test
                .debug_bounds("binding-lens-return-declaration")
                .unwrap();
            let (old_focus, old_paint) = test.update(|w, app| {
                let s = studio.read(app);
                let slot = s.binding_scroll.declaration_return.borrow();
                let offer = slot.as_ref().unwrap();
                assert!(offer.focus.is_focused(w) && offer.focus.is_rendered(w));
                assert!(s.form_area().contains(&marker.center()));
                (offer.focus.clone(), Rc::clone(&offer.paint))
            });

            // A superseded paint must refuse even under the same selected
            // action, revision, scope, declaration, field, and focus handle.
            settle(test);
            studio.update_in(test, |s, w, app| {
                assert!(!Rc::ptr_eq(
                    &s.binding_scroll
                        .declaration_return
                        .borrow()
                        .as_ref()
                        .unwrap()
                        .paint,
                    &old_paint,
                ));
                s.return_to_inspected_declaration(&old_focus, &old_paint, w, app);
                assert!(s.variables.is_none());
                assert_eq!(pristine(s, app), before);
            });
            if locale == Locale::En {
                test.simulate_keystrokes("enter");
            } else {
                let marker = test
                    .debug_bounds("binding-lens-return-declaration")
                    .unwrap();
                test.simulate_click(marker.center(), Modifiers::default());
            }
            settle(test);
            test.update(|w, app| {
                let s = studio.read(app);
                let form = s.variables.as_ref().unwrap();
                assert_eq!(form.list, original);
                assert!(form.list.is_focused(w) && s.binding_lens.is_none());
                assert!(s.binding_scroll.declaration_return.borrow().is_none());
                assert_eq!(pristine(s, app), before);
            });
            test.simulate_keystrokes("escape");
            settle(test);
            studio.update_in(test, |s, w, app| {
                assert!(s.at_field(field, w, app));
                s.return_to_inspected_declaration(&old_focus, &old_paint, w, app);
                assert!(s.variables.is_none());
                assert_eq!(pristine(s, app), before);
            });
        }
    }
}
