//! Editor-side Debugger; this pane is never a run or an observer endpoint.
use super::*;
use gpui::{EntityId, Modifiers, Subscription};
use gpui_component::input::InputState;
use lensweft_catalog::Role as FieldRole;
use lensweft_editor::{Id, Input as AuthoredInput, TextField};
use lensweft_runtime::live_observation::View as WaveKView;
#[path = "debugger_observation.rs"]
pub(super) mod observation;
pub(super) use observation::measured_elapsed;

type ContextPath = Option<(Id, Branch)>;
const ROW_LIMIT: usize = 256;

// The caller resolves the canonical Designer ID in the existing projection.
// The shortcut changes only Search; it cannot escape an explicit mark scope.
fn designer_filter_row(
    raw: Option<usize>,
    query: &str,
    id: &str,
    marked: Option<&[usize]>,
) -> Option<usize> {
    let raw = raw?;
    let query = query.trim();
    (raw < ROW_LIMIT
        && !query.is_empty()
        && query != id
        && marked.is_none_or(|rows| rows.binary_search(&raw).is_ok()))
    .then_some(raw)
}

// The strictly current automatic query can spend exactly one previous query.
fn previous_designer_query<'a>(
    previous: &'a str,
    post_generation: u64,
    generation: u64,
    query: &str,
    designer: &str,
) -> Option<&'a str> {
    (generation == post_generation
        && query == designer
        && !previous.trim().is_empty()
        && previous.trim() != designer)
        .then_some(previous)
}

// Authoring guidance only, never a readiness check. Keep only canonical
// required-text field identifiers, not any authored value or diagnostic plan.
fn authored_blank_text_inputs(action: &Action, direct_review: bool) -> Vec<TextField> {
    match action {
        Action::Catalog(action) if direct_review => action.blank_fields().collect(),
        _ => Vec::new(),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct AuthoredIf {
    condition: bool,
    then_count: usize,
    else_count: usize,
}

impl AuthoredIf {
    // This describes one authored edge, not runtime reachability of the path.
    fn matches_arm(self, arm: Branch) -> bool {
        (arm == Branch::Then) == self.condition
    }

    // Direct authored children, never a trace or a recursive action count.
    fn arms(self) -> [(Branch, usize, bool); 2] {
        [
            (
                Branch::Then,
                self.then_count,
                self.matches_arm(Branch::Then),
            ),
            (
                Branch::Else,
                self.else_count,
                self.matches_arm(Branch::Else),
            ),
        ]
    }
}

fn authored_if(node: &Node, direct_review: bool) -> Option<AuthoredIf> {
    if !direct_review {
        return None;
    }
    let Node::If {
        condition,
        then_body,
        else_body,
        ..
    } = node
    else {
        return None;
    };
    Some(AuthoredIf {
        condition: *condition,
        then_count: then_body.len(),
        else_count: else_body.len(),
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BindingMode {
    Literal,
    VariableReference,
    VariableDestination,
    NotSet,
}

fn authored_binding_mode(
    role: &FieldRole,
    input: Option<&AuthoredInput>,
    has_output: bool,
) -> Option<BindingMode> {
    Some(match role {
        FieldRole::Input => match input {
            // Structured Text belongs only to Call, never a catalog field.
            Some(AuthoredInput::TextParts(_)) => return None,
            Some(AuthoredInput::Variable(_)) => BindingMode::VariableReference,
            Some(
                AuthoredInput::Text(_)
                | AuthoredInput::Boolean(_)
                | AuthoredInput::FilePath(_)
                | AuthoredInput::FolderPath(_)
                | AuthoredInput::Date(_)
                | AuthoredInput::Integer(_)
                | AuthoredInput::Duration(_)
                | AuthoredInput::TargetRef(_)
                | AuthoredInput::Json(_)
                | AuthoredInput::PdfPageList(_)
                | AuthoredInput::FilePathList(_),
            ) => BindingMode::Literal,
            None => BindingMode::NotSet,
        },
        FieldRole::Output if has_output => BindingMode::VariableDestination,
        FieldRole::Output => BindingMode::NotSet,
        _ => return None,
    })
}

#[cfg(test)]
#[test]
fn authored_json_is_classified_as_literal_without_projecting_its_value() {
    let literal = AuthoredInput::Json(
        lensweft_editor::workflow::JsonLiteral::parse(r#"{"synthetic":null}"#).unwrap(),
    );
    assert_eq!(
        authored_binding_mode(&FieldRole::Input, Some(&literal), false),
        Some(BindingMode::Literal)
    );
}

struct BindingShape {
    key: &'static str,
    label: Msg,
    output: bool,
    mode: BindingMode,
}

fn authored_bindings(action: &Action, direct_review: bool) -> Vec<BindingShape> {
    let Action::Catalog(node) = action else {
        return Vec::new();
    };
    if !direct_review {
        return Vec::new();
    }
    // Same finite editable fields and labels as existing Studio forms, not
    // a second catalog, editor, data-value read or permission/validation pass.
    let Some(entry) = crate::catalog::binding_entry(action) else {
        return Vec::new();
    };
    let bindings = node.bindings();
    entry
        .fields()
        .filter_map(|field| {
            Some(BindingShape {
                key: field.key,
                label: crate::catalog::binding_label(field)?,
                output: field.role == FieldRole::Output,
                mode: authored_binding_mode(
                    &field.role,
                    bindings.inputs.get(field.key),
                    bindings.outputs.contains_key(field.key),
                )?,
            })
        })
        .collect()
}

struct Step {
    id: Id,
    title: String,
    path: ContextPath,
    action: bool,
    action_identity: Option<crate::catalog::action_factory::ActionIdentity<'static>>,
    blank_text_inputs: Vec<TextField>,
    authored_if: Option<AuthoredIf>,
    bindings: Vec<BindingShape>,
}

struct DesignerLocation {
    step: Step,
    ancestors: Vec<(Step, Branch)>,
}

struct Steps {
    visible: Vec<Step>,
    total: usize,
    designer_location: Option<DesignerLocation>,
}

fn steps(draft: &Draft, locale: Locale, direct_review: bool) -> Steps {
    let step = |node: &Node, path| Step {
        id: node.id().clone(),
        title: locale.label(draft.title_key(node)).to_owned(),
        path,
        action: matches!(node, Node::Action { .. }),
        // Passive review keeps its prior Action/If classification, without
        // retaining the new authored identity metadata.
        action_identity: match node {
            Node::Action { action, .. } if direct_review => {
                Some(crate::catalog::action_factory::ActionIdentity {
                    id: action.id(),
                    version: action.version(),
                })
            }
            _ => None,
        },
        blank_text_inputs: match node {
            Node::Action { action, .. } => authored_blank_text_inputs(action, direct_review),
            _ => Vec::new(),
        },
        authored_if: authored_if(node, direct_review),
        bindings: match node {
            Node::Action { action, .. } => authored_bindings(action, direct_review),
            _ => Vec::new(),
        },
    };
    let mut visible = Vec::new();
    let mut total = 0;
    let mut designer_location = None;
    let mut selected_for_location = draft.selected.as_ref().filter(|_| direct_review);
    // Same single canonical preorder. Keep only the browse cap and at most
    // one already-selected Designer step outside it, never a second index.
    let max_ancestors = lensweft_editor::workflow::MAX_JSON_DEPTH;
    let mut pending = vec![(draft.document().body(), None::<(&Node, Branch)>, 0usize)];
    let mut ancestors = Vec::new();
    while let Some((nodes, parent, depth)) = pending.pop() {
        // A deferred sibling shares the first depth - 1 branch links; the
        // frame supplies the final link. Restore only this capped path.
        if selected_for_location.is_some() {
            ancestors.truncate(depth.saturating_sub(1));
            if let Some(link) = parent.filter(|_| depth <= max_ancestors) {
                ancestors.push(link);
            }
        }
        let Some((node, rest)) = nodes.split_first() else {
            continue;
        };
        if !rest.is_empty() {
            pending.push((rest, parent, depth));
        }
        total += 1;
        if visible.len() < ROW_LIMIT {
            visible.push(step(node, parent.map(|(n, arm)| (n.id().clone(), arm))));
        } else if depth <= max_ancestors && selected_for_location == Some(node.id()) {
            designer_location = Some(DesignerLocation {
                step: step(node, None),
                ancestors: ancestors
                    .iter()
                    .map(|(parent, arm)| (step(parent, None), *arm))
                    .collect(),
            });
        }
        if selected_for_location == Some(node.id()) {
            selected_for_location = None;
            ancestors.clear();
        }
        for (arm, nodes) in node.arms().rev() {
            if !nodes.is_empty() {
                pending.push((nodes, Some((node, arm)), depth + 1));
            }
        }
    }
    Steps {
        visible,
        total,
        designer_location,
    }
}

struct DraftPin {
    workflow: Id,
    revision: u64,
    instance: Rc<()>,
}

#[derive(Clone)]
struct SearchPin {
    input: EntityId,
    generation: u64,
}

struct DraftSearch {
    input: Entity<InputState>,
    query: String,
    generation: u64,
    // A Draft-only display projection over the canonical revision marks.
    // None represents All; Some(empty) is still an explicit Marked-only scope.
    marked_rows: Option<Vec<usize>>,
    ime_escape: Option<String>,
    _watch: Subscription,
}

impl DraftSearch {
    fn new(w: &mut Window, c: &mut Context<Studio>) -> Self {
        let input =
            c.new(|cx| ui::search_input(w, cx).validate(|value, _| value.chars().count() <= 128));
        let watch = c.observe(&input, |studio, input, cx| {
            let Some(panel) = &mut studio.debugger else {
                return;
            };
            let Some(search) = &mut panel.search else {
                return;
            };
            if input.entity_id() != search.input.entity_id() {
                return;
            }
            let value = input.read(cx);
            if search.ime_escape.is_none()
                && !value.is_composing()
                && search.query != value.value().as_str()
            {
                search.commit_query(value.value().to_string());
                // A committed query, even an A→B→A edit, retires this return.
                panel.designer_search_return = None;
                panel.scroll.scroll_to_item(0);
                cx.notify();
            }
        });
        Self {
            input,
            query: String::new(),
            generation: 0,
            marked_rows: None,
            ime_escape: None,
            _watch: watch,
        }
    }

    fn commit_query(&mut self, value: String) {
        self.query = value;
        self.generation = self.generation.wrapping_add(1);
    }

    fn set_input_query(&mut self, value: String, w: &mut Window, c: &mut Context<Studio>) {
        // The observer sees the synchronized value and does not commit a
        // second generation or override the caller's reveal.
        self.commit_query(value.clone());
        self.input.update(c, |input, cx| {
            input.set_value(value, w, cx);
        });
    }

    fn pin(&self) -> SearchPin {
        SearchPin {
            input: self.input.entity_id(),
            generation: self.generation,
        }
    }

    fn ready(&self, cx: &App) -> bool {
        let input = self.input.read(cx);
        !input.is_composing() && input.value().as_str() == self.query
    }

    fn matches(&self, pin: &SearchPin, cx: &App) -> bool {
        self.input.entity_id() == pin.input && self.generation == pin.generation && self.ready(cx)
    }
}

impl SearchPin {
    fn element(&self, name: &str, id: &Id) -> String {
        // GPUI retains pending mouse state for the same element ID across
        // repaints. Never carry a press into a different query or row.
        format!("{name}-{}-{}-{}", self.input, self.generation, id.as_str())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LocationSource {
    Result,
    Designer,
    Finding,
}

impl LocationSource {
    fn choice(self) -> Pick {
        match self {
            Self::Result => Pick::Location,
            Self::Designer => Pick::DesignerLocation,
            Self::Finding => Pick::Check,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LocationDirection {
    Previous,
    Next,
}

// Use only the existing filtered result order. A retired or hidden current
// result has no adjacent result; never wrap or choose a replacement origin.
fn adjacent_location_result(
    mut visible: impl Iterator<Item = usize>,
    current: usize,
    direction: LocationDirection,
) -> Option<usize> {
    let mut previous = None;
    visible.find(|&raw| {
        if raw == current {
            true
        } else {
            previous = Some(raw);
            false
        }
    })?;
    match direction {
        LocationDirection::Previous => previous,
        LocationDirection::Next => visible.next(),
    }
}

#[derive(Clone, PartialEq, Eq)]
struct LocationNavPaint {
    visit: FocusHandle,
    epoch: u64,
    origin: Id,
    target: Id,
    direction: LocationDirection,
}

#[derive(Clone, PartialEq, Eq)]
struct SelectLocationPaint {
    visit: FocusHandle,
    epoch: u64,
    search: (EntityId, u64),
    origin: Id,
    target: Id,
}

#[derive(Clone, PartialEq, Eq)]
struct LocationMarkPaint {
    visit: FocusHandle,
    control: FocusHandle,
    epoch: u64,
    id: Id,
    marked: bool,
}

fn set_review_mark(draft: &mut Draft, id: &Id, marked: bool) {
    if marked {
        draft.debugger_marks.1.insert(id.clone());
    } else {
        draft.debugger_marks.1.remove(id);
    }
}

#[derive(Clone, PartialEq, Eq)]
struct FindingContextPaint {
    control: FocusHandle,
    epoch: u64,
    origin: Id,
    target: Id,
    returns: bool,
}

struct FindingDetail {
    summary: String,
    problems: super::draft_test::FindingReturn,
    back: FocusHandle,
    context: FocusHandle,
    parked_finding_scroll: Option<ScrollHandle>,
}

struct StepLocation {
    source: LocationSource,
    pin: SearchPin,
    // The original result stays selected; only this detail page browses.
    id: Id,
    result: Id,
    finding: Option<FindingDetail>,
    epoch: u64,
    body: FocusHandle,
    previous: FocusHandle,
    next: FocusHandle,
    back: FocusHandle,
    show_result: Option<FocusHandle>,
    select_result: Option<FocusHandle>,
    mark_result: Option<FocusHandle>,
    scroll: ScrollHandle,
}

impl StepLocation {
    fn nav_handle(&self, direction: LocationDirection) -> &FocusHandle {
        match direction {
            LocationDirection::Previous => &self.previous,
            LocationDirection::Next => &self.next,
        }
    }

    fn owns_focus(&self, w: &Window) -> bool {
        [&self.body, &self.previous, &self.next, &self.back]
            .into_iter()
            .chain(
                self.finding
                    .iter()
                    .flat_map(|finding| [&finding.context, &finding.back]),
            )
            .chain(self.mark_result.iter())
            .chain(self.show_result.iter())
            .chain(self.select_result.iter())
            .any(|handle| handle.is_focused(w))
    }
}

// Move, never clone, the exact suspended authored Review into one Problems visit.
pub(super) struct ReviewReturn(Box<Panel>);

impl ReviewReturn {
    pub(super) fn matches(&self, s: &Studio, c: &App) -> bool {
        s.document
            .editable()
            .is_some_and(|draft| self.0.current(draft))
            && self
                .0
                .draft_search()
                .is_some_and(|search| search.ime_escape.is_none() && search.ready(c))
    }

    pub(super) fn finding_visible(&self, s: &Studio, c: &App, id: &Id) -> bool {
        self.matches(s, c)
            && self.0.location.is_none()
            && self.0.visible_steps().any(|(_, step)| &step.id == id)
    }

    pub(super) fn finding_inspectable(&self, s: &Studio, c: &App, id: &Id) -> bool {
        self.matches(s, c)
            && self.0.location.is_none()
            && self.0.authored_finding_index(id).is_some()
    }
}

struct DesignerSearchReturn {
    previous: String,
    cursor: Option<(usize, Id)>,
    post: SearchPin,
    designer: Id,
}

pub(super) struct Panel {
    draft: Option<DraftPin>,
    // Retain the previous passive Studio panel, not another host or attachment.
    from_live: Option<super::live_presentation::Panel>,
    steps: Steps,
    selected: usize,
    search: Option<DraftSearch>,
    restore: FocusHandle,
    list: FocusHandle,
    location_button: FocusHandle,
    designer_location_button: FocusHandle,
    designer_filter_button: FocusHandle,
    designer_back_button: FocusHandle,
    designer_search_return: Option<DesignerSearchReturn>,
    location: Option<StepLocation>,
    location_epoch: u64,
    mark_filter: FocusHandle,
    clear_search: FocusHandle,
    recover_scope: FocusHandle,
    show: FocusHandle,
    show_condition: FocusHandle,
    then_child: FocusHandle,
    else_child: FocusHandle,
    parent_in_list: FocusHandle,
    evidence: FocusHandle,
    evidence_body: FocusHandle,
    review_notes: FocusHandle,
    review_notes_scroll: ScrollHandle,
    evidence_scroll: ScrollHandle,
    evidence_refresh: Option<gpui::Task<()>>,
    observing: bool,
    mark: FocusHandle,
    vars: FocusHandle,
    check: FocusHandle,
    resumed_from_problems: bool,
    close: FocusHandle,
    scroll: ScrollHandle,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Pick {
    Evidence,
    Show,
    ShowCondition,
    Location,
    DesignerLocation,
    FilterDesigner,
    BackDesignerSearch,
    Arm(Branch),
    ParentInList,
    Mark,
    Variables,
    Check,
    Close,
}

#[derive(Clone, Copy)]
enum ArmDirection {
    ToChild,
    ToParent,
}

#[derive(Clone)]
struct ArmTarget {
    pin: SearchPin,
    parent: Id,
    arm: Branch,
    child: Id,
    direction: ArmDirection,
}

impl ArmTarget {
    fn choice(&self) -> Pick {
        match self.direction {
            ArmDirection::ToChild => Pick::Arm(self.arm),
            ArmDirection::ToParent => Pick::ParentInList,
        }
    }

    fn origin(&self) -> &Id {
        match self.direction {
            ArmDirection::ToChild => &self.parent,
            ArmDirection::ToParent => &self.child,
        }
    }

    fn destination(&self) -> &Id {
        match self.direction {
            ArmDirection::ToChild => &self.child,
            ArmDirection::ToParent => &self.parent,
        }
    }
}

impl Panel {
    fn current(&self, draft: &Draft) -> bool {
        self.draft.as_ref().is_some_and(|pin| {
            Rc::ptr_eq(&pin.instance, &draft.debugger_draft)
                && draft.document().id() == &pin.workflow
                && draft.document().revision() == pin.revision
        })
    }

    fn draft_search(&self) -> Option<&DraftSearch> {
        if self.observing || self.from_live.is_some() {
            None
        } else {
            self.search.as_ref()
        }
    }

    fn marked_rows(&self, draft: &Draft) -> impl Iterator<Item = usize> {
        let same_revision = draft.debugger_marks.0 == Some(draft.document().revision());
        self.steps
            .visible
            .iter()
            .enumerate()
            .filter_map(move |(raw, step)| {
                (same_revision && step.action && draft.debugger_marks.1.contains(&step.id))
                    .then_some(raw)
            })
    }

    fn mark_filter_available(&self, draft: &Draft) -> bool {
        self.draft_search().is_some_and(|search| {
            search.marked_rows.is_some() || self.marked_rows(draft).next().is_some()
        })
    }

    fn set_mark_scope(&mut self, marks: Option<Vec<usize>>) {
        if let Some(search) = &mut self.search {
            search.marked_rows = marks;
            self.designer_search_return = None;
            // Retire old row, Show/Mark and filter callbacks for the same query.
            search.generation = search.generation.wrapping_add(1);
            let position = self.display_index(self.selected).unwrap_or(0);
            self.scroll.scroll_to_item(position);
        }
    }

    fn visible_steps(&self) -> impl Iterator<Item = (usize, &Step)> {
        self.visible_steps_in_scope(self.draft_search().and_then(|s| s.marked_rows.as_deref()))
    }

    fn visible_steps_in_scope<'a>(
        &'a self,
        marked: Option<&'a [usize]>,
    ) -> impl Iterator<Item = (usize, &'a Step)> + 'a {
        let search = self.draft_search();
        let query = search.map_or("", |search| search.query.trim());
        let exact = !query.is_empty()
            && self
                .steps
                .visible
                .iter()
                .any(|step| step.id.as_str() == query);
        // Preserve stable authored-ID precedence before selecting canonical
        // action matches. Do not treat action IDs as fuzzy aliases.
        let qualified = crate::catalog::versioned_action_query(query)
            .map(|(id, version)| (id, version.parse::<u32>().ok()));
        let matches_action = move |step: &Step| {
            step.action_identity
                .is_some_and(|identity| match qualified {
                    Some((id, version)) => {
                        identity.id.eq_ignore_ascii_case(id) && version == Some(identity.version)
                    }
                    None => identity.id.eq_ignore_ascii_case(query),
                })
        };
        let exact_action = search.is_some()
            && !exact
            && !query.is_empty()
            && (qualified.is_some() || self.steps.visible.iter().any(matches_action));
        let folded = crate::catalog::fold_search(query);
        self.steps
            .visible
            .iter()
            .enumerate()
            .filter(move |(raw, step)| {
                if marked.is_some_and(|rows| rows.binary_search(raw).is_err()) {
                    return false;
                }
                if exact {
                    step.id.as_str() == query
                } else if exact_action {
                    matches_action(step)
                } else {
                    folded.is_empty()
                        || crate::catalog::fold_search(step.id.as_str()).contains(&folded)
                        || crate::catalog::fold_search(&step.title).contains(&folded)
                }
            })
    }

    fn scope_recovery(&self) -> Option<usize> {
        let search = self.draft_search()?;
        if search.marked_rows.is_none()
            || search.query.trim().is_empty()
            || self.visible_steps().next().is_some()
        {
            return None;
        }
        self.visible_steps_in_scope(None)
            .next()
            .map(|(index, _)| index)
    }

    fn row(&self) -> Option<&Step> {
        self.visible_steps()
            .find_map(|(index, step)| (index == self.selected).then_some(step))
    }

    fn display_index(&self, index: usize) -> Option<usize> {
        self.visible_steps().position(|(i, _)| i == index)
    }

    fn page_step(&self, backward: bool) -> Option<usize> {
        let start = self.display_index(self.selected)?;
        let viewport = self.scroll.bounds();
        let origin = self.scroll.bounds_for_item(start)?;
        if viewport.size.height <= px(0.)
            || viewport.size.width <= px(0.)
            || origin.size.height <= px(0.)
            || origin.size.width <= px(0.)
        {
            return None;
        }

        // GPUI child bounds are unscrolled. Subtract the two laid-out row
        // centers, and keep the filtered child position distinct from the raw
        // draft index used for selection and stable IDs.
        let filtered: Vec<_> = self.visible_steps().map(|(raw, _)| raw).collect();
        let mut position = start;
        let mut target = self.selected;
        let mut distance = px(0.);
        loop {
            let next = if backward {
                position.checked_sub(1)
            } else {
                Some(position + 1)
            };
            let Some((next, &raw)) =
                next.and_then(|next| filtered.get(next).map(|raw| (next, raw)))
            else {
                return Some(target);
            };
            let row = self.scroll.bounds_for_item(next)?;
            let advance = if backward {
                origin.center().y - row.center().y
            } else {
                row.center().y - origin.center().y
            };
            if row.size.height <= px(0.) || row.size.width <= px(0.) || advance <= distance {
                return None;
            }
            if advance > viewport.size.height {
                // If even the adjacent row exceeds one page, still move one
                // row in the intended direction.
                return Some(if position == start { raw } else { target });
            }
            position = next;
            target = raw;
            distance = advance;
        }
    }

    fn controlling_if(&self) -> Option<&Id> {
        self.draft_search()?;
        let (parent, _) = self.row()?.path.as_ref()?;
        // The parent's preorder entry always precedes the selected child.
        // Consult the pinned projection, not its current Search/Marked view.
        self.steps
            .visible
            .iter()
            .find(|step| &step.id == parent && !step.action)
            .map(|step| &step.id)
    }

    /// The selected step is directly inside a loop, not an If.
    fn in_loop(&self) -> bool {
        self.row()
            .and_then(|row| row.path.as_ref())
            .is_some_and(|(_, arm)| *arm == Branch::Body)
    }

    fn arm_child(&self, arm: Branch) -> Option<(usize, &Step)> {
        self.draft_search()?;
        let parent = self.row().filter(|row| !row.action)?;
        self.visible_steps().find(|(_, row)| {
            row.path
                .as_ref()
                .is_some_and(|(id, branch)| id == &parent.id && *branch == arm)
        })
    }

    fn arm_target(&self, arm: Branch) -> Option<ArmTarget> {
        let pin = self.draft_search()?.pin();
        let parent = self.row()?.id.clone();
        let (_, step) = self.arm_child(arm)?;
        Some(ArmTarget {
            pin,
            parent,
            arm,
            child: step.id.clone(),
            direction: ArmDirection::ToChild,
        })
    }

    fn visible_controlling_if(&self) -> Option<(usize, &Step)> {
        let parent = self.controlling_if()?;
        self.visible_steps().find(|(_, row)| &row.id == parent)
    }

    fn parent_target(&self) -> Option<ArmTarget> {
        let pin = self.draft_search()?.pin();
        let child = self.row()?;
        let (_, arm) = child.path.as_ref()?;
        let (_, parent) = self.visible_controlling_if()?;
        Some(ArmTarget {
            pin,
            parent: parent.id.clone(),
            arm: *arm,
            child: child.id.clone(),
            direction: ArmDirection::ToParent,
        })
    }

    // Ancestors precede their child in the bounded canonical preorder, even
    // when the current query or Marked only excludes them from the results.
    fn authored_path(&self) -> Option<Vec<(&Step, Branch)>> {
        self.row()?;
        self.authored_path_from(self.selected)
    }

    // Problems supplies an exact diagnosed ID, not a search result or editable
    // target. Read only the already-bounded authored preorder and require its
    // complete ancestor path before offering an inspection.
    fn authored_finding_index(&self, id: &Id) -> Option<usize> {
        let raw = self.steps.visible.iter().position(|step| &step.id == id)?;
        self.authored_path_from(raw)?;
        Some(raw)
    }

    fn authored_path_from(&self, raw: usize) -> Option<Vec<(&Step, Branch)>> {
        let mut child = self.steps.visible.get(raw)?;
        let mut path = Vec::new();
        let mut before = raw;
        while let Some((id, branch)) = &child.path {
            before = self.steps.visible[..before]
                .iter()
                .rposition(|parent| &parent.id == id && !parent.action)?;
            child = &self.steps.visible[before];
            path.push((child, *branch));
        }
        path.reverse();
        Some(path)
    }

    fn handle(&self, pick: Pick) -> &FocusHandle {
        match pick {
            Pick::Show => &self.show,
            Pick::ShowCondition => &self.show_condition,
            Pick::Location => &self.location_button,
            Pick::DesignerLocation => &self.designer_location_button,
            Pick::FilterDesigner => &self.designer_filter_button,
            Pick::BackDesignerSearch => &self.designer_back_button,
            Pick::Arm(Branch::Then | Branch::Body | Branch::Try) => &self.then_child,
            Pick::Arm(Branch::Else | Branch::Catch) => &self.else_child,
            Pick::ParentInList => &self.parent_in_list,
            Pick::Evidence => &self.evidence,
            Pick::Mark => &self.mark,
            Pick::Variables => &self.vars,
            Pick::Check => &self.check,
            Pick::Close => &self.close,
        }
    }

    fn designer_location(&self, draft: &Draft, c: &App) -> Option<&DesignerLocation> {
        let search = self.draft_search()?;
        let location = self.steps.designer_location.as_ref()?;
        (self.current(draft)
            && draft.selected.as_ref() == Some(&location.step.id)
            && search.ready(c)
            && search.ime_escape.is_none()
            && search.query.trim().is_empty()
            && search.marked_rows.is_none())
        .then_some(location)
    }

    fn designer_filter_target(&self, draft: &Draft, c: &App) -> Option<(usize, &Id)> {
        let search = self.draft_search()?;
        if !self.current(draft) || !search.ready(c) || search.ime_escape.is_some() {
            return None;
        }
        let selected = draft.selected.as_ref()?;
        let raw = designer_filter_row(
            self.steps
                .visible
                .iter()
                .position(|step| &step.id == selected),
            &search.query,
            selected.as_str(),
            search.marked_rows.as_deref(),
        )?;
        Some((raw, &self.steps.visible[raw].id))
    }

    fn designer_search_return(&self, draft: &Draft, c: &App) -> Option<&DesignerSearchReturn> {
        let search = self.draft_search()?;
        let receipt = self.designer_search_return.as_ref()?;
        if !self.current(draft)
            || draft.selected.as_ref() != Some(&receipt.designer)
            || search.input.entity_id() != receipt.post.input
            || search.ime_escape.is_some()
            || !search.ready(c)
        {
            return None;
        }
        previous_designer_query(
            &receipt.previous,
            receipt.post.generation,
            search.generation,
            &search.query,
            receipt.designer.as_str(),
        )?;
        Some(receipt)
    }

    fn retired_search_focus(&self, w: &Window) -> bool {
        let row = self.row();
        (self.list.is_focused(w) && self.visible_steps().next().is_none())
            || ((self.show.is_focused(w) || self.location_button.is_focused(w)) && row.is_none())
            || (self.show_condition.is_focused(w) && self.controlling_if().is_none())
            || (self.then_child.is_focused(w)
                && self.arm_child(Branch::Then).is_none()
                && self.arm_child(Branch::Body).is_none())
            || (self.else_child.is_focused(w) && self.arm_child(Branch::Else).is_none())
            || (self.parent_in_list.is_focused(w) && self.visible_controlling_if().is_none())
            || (self.mark.is_focused(w) && row.is_none_or(|row| !row.action))
    }

    fn choices(&self, current: bool, attached: bool) -> Vec<Pick> {
        let mut choices = vec![Pick::Close];
        if self.draft.is_some() && (attached || self.observing) {
            choices.push(Pick::Evidence);
        }
        if current && !self.observing {
            if let Some(row) = self.row() {
                choices.push(Pick::Show);
                if row.action {
                    choices.push(Pick::Mark);
                }
            }
            choices.extend([Pick::Variables, Pick::Check]);
            if self.draft_search().is_some() && self.row().is_some() {
                choices.push(Pick::Location);
            }
            if self.draft_search().is_some() && self.steps.designer_location.is_some() {
                choices.push(Pick::DesignerLocation);
            }
            if self.controlling_if().is_some() {
                choices.push(Pick::ShowCondition);
            }
            for arm in [
                Branch::Body,
                Branch::Then,
                Branch::Else,
                Branch::Try,
                Branch::Catch,
            ] {
                if self.arm_child(arm).is_some() {
                    choices.push(Pick::Arm(arm));
                }
            }
            if self.visible_controlling_if().is_some() {
                choices.push(Pick::ParentInList);
            }
        }
        choices
    }
}

impl Studio {
    pub(super) fn open_debugger(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let _ = self.open_debugger_panel(None, w, c);
    }

    #[cfg(test)]
    pub(super) fn live_operation_recovery_focus(&self) -> Option<FocusHandle> {
        let panel = self.debugger.as_ref()?;
        (panel.from_live.is_some() && panel.observing).then(|| panel.evidence_body.clone())
    }

    pub(super) fn open_live_operation_detail(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if !self.live_operation_detail_available() {
            return;
        }
        let Some(live) = self.live_presentation.take() else {
            return;
        };
        let live = self.open_debugger_panel(Some(live), w, c);
        if let Some(live) = live {
            // Refusals never remove the mounted Studio presentation.
            self.restore_live_operation_summary(live, w, c);
        } else {
            self.debug_pick(Pick::Evidence, w, c);
        }
    }

    fn open_debugger_panel(
        &mut self,
        from_live: Option<super::live_presentation::Panel>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> Option<super::live_presentation::Panel> {
        if self.blocked(c)
            || self.debugger.is_some()
            || self.test_panel.is_some()
            || self.variables.is_some()
            || self.binding_lens.is_some()
            || self.live_presentation.is_some()
        {
            return from_live;
        }
        let (draft, steps, selected) = if let Some(draft) = self.document.editable_mut() {
            let pin = DraftPin {
                workflow: draft.document().id().clone(),
                revision: draft.document().revision(),
                instance: draft.debugger_draft.clone(),
            };
            if draft.debugger_marks.0 != Some(pin.revision) {
                draft.debugger_marks = (Some(pin.revision), Default::default());
            }
            let steps = steps(draft, self.locale, from_live.is_none());
            let selected = draft
                .selected
                .as_ref()
                .and_then(|id| steps.visible.iter().position(|step| &step.id == id))
                .unwrap_or(0);
            (Some(pin), steps, selected)
        } else if from_live.is_some() {
            // Passive observation is independent of the current editor draft.
            (
                None,
                Steps {
                    visible: Vec::new(),
                    total: 0,
                    designer_location: None,
                },
                0,
            )
        } else {
            return None;
        };
        let search = (draft.is_some() && from_live.is_none()).then(|| DraftSearch::new(w, c));
        let panel = Panel {
            draft,
            from_live,
            steps,
            selected,
            search,
            restore: w
                .focused(c)
                .filter(|f| f.is_rendered(w))
                .unwrap_or_else(|| self.focus.clone()),
            list: c.focus_handle(),
            location_button: c.focus_handle(),
            designer_location_button: c.focus_handle(),
            designer_filter_button: c.focus_handle(),
            designer_back_button: c.focus_handle(),
            designer_search_return: None,
            location: None,
            location_epoch: 0,
            mark_filter: c.focus_handle(),
            clear_search: c.focus_handle(),
            recover_scope: c.focus_handle(),
            show: c.focus_handle(),
            show_condition: c.focus_handle(),
            then_child: c.focus_handle(),
            else_child: c.focus_handle(),
            parent_in_list: c.focus_handle(),
            evidence: c.focus_handle(),
            evidence_body: c.focus_handle(),
            review_notes: c.focus_handle(),
            review_notes_scroll: ScrollHandle::new(),
            evidence_scroll: ScrollHandle::new(),
            evidence_refresh: None,
            observing: false,
            mark: c.focus_handle(),
            vars: c.focus_handle(),
            check: c.focus_handle(),
            resumed_from_problems: false,
            close: c.focus_handle(),
            scroll: ScrollHandle::new(),
        };
        self.cancel_resize();
        self.cancel_navigation();
        c.stop_active_drag(w);
        if panel.row().is_some() {
            w.focus(&panel.list, c);
            panel.scroll.scroll_to_item(selected);
        } else {
            w.focus(&panel.close, c);
        }
        self.debugger = Some(panel);
        c.notify();
        None
    }

    fn review_check_current(&self, pin: &SearchPin, w: &Window, c: &App) -> bool {
        !self.blocked(c)
            && self.test_panel.is_none()
            && self.variables.is_none()
            && self.binding_lens.is_none()
            && self.live_presentation.is_none()
            && self.debugger.as_ref().is_some_and(|panel| {
                panel.check.is_rendered(w)
                    && self
                        .document
                        .editable()
                        .is_some_and(|draft| panel.current(draft))
                    && panel
                        .draft_search()
                        .is_some_and(|search| search.ime_escape.is_none() && search.matches(pin, c))
            })
    }

    fn check_from_review(&mut self, pin: &SearchPin, w: &mut Window, c: &mut Context<Self>) {
        if self.review_check_current(pin, w, c) {
            let panel = self.debugger.take().expect("current Review");
            self.check_draft_from_review(ReviewReturn(Box::new(panel)), w, c);
        }
    }

    pub(super) fn restore_checked_review(
        &mut self,
        receipt: ReviewReturn,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> bool {
        if self.blocked(c)
            || self.test_panel.is_some()
            || self.debugger.is_some()
            || self.variables.is_some()
            || self.binding_lens.is_some()
            || self.live_presentation.is_some()
            || !receipt.matches(self, c)
        {
            return false;
        }
        let mut panel = *receipt.0;
        // Retire old painted receipts without recreating Search or changing
        // the query, selected row, marks, scroll handle or Designer caller.
        let search = panel.search.as_mut().expect("direct Draft Review");
        search.generation = search.generation.wrapping_add(1);
        panel.resumed_from_problems = true;
        w.focus(&panel.check, c);
        self.debugger = Some(panel);
        c.notify();
        true
    }

    pub(super) fn restore_review_finding(
        &mut self,
        receipt: ReviewReturn,
        id: &Id,
        summary: String,
        problems: super::draft_test::FindingReturn,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !receipt.finding_inspectable(self, c, id) || !self.restore_checked_review(receipt, w, c)
        {
            return;
        }
        let Some(pin) = self
            .debugger
            .as_ref()
            .and_then(Panel::draft_search)
            .map(DraftSearch::pin)
        else {
            return;
        };
        if self.debug_finding_target(&pin, id, c).is_none() {
            return;
        }
        self.mount_step_location(LocationSource::Finding, &pin, id, w, c);
        if let Some(location) = self
            .debugger
            .as_mut()
            .and_then(|panel| panel.location.as_mut())
        {
            location.finding = Some(FindingDetail {
                summary,
                problems,
                back: c.focus_handle(),
                context: c.focus_handle(),
                parked_finding_scroll: None,
            });
        }
    }

    fn debug_pick(&mut self, pick: Pick, w: &mut Window, c: &mut Context<Self>) {
        // Branch-review navigation only accepts a painted, visible endpoint.
        // It never enters the close/open Inspector dispatch below.
        if matches!(
            pick,
            Pick::Arm(_)
                | Pick::ParentInList
                | Pick::Location
                | Pick::DesignerLocation
                | Pick::FilterDesigner
                | Pick::BackDesignerSearch
        ) {
            return;
        }
        if pick == Pick::Evidence {
            let attached = self
                .wave_k_debugger()
                .is_some_and(|(view, _)| view != WaveKView::Detached);
            if let Some(panel) = &mut self.debugger
                && (attached || panel.observing)
            {
                panel.observing = !panel.observing;
                if panel.observing {
                    w.focus(&panel.evidence_body, c);
                    let executor = c.background_executor().clone();
                    let mut before = self.wave_k_debugger().map(|(view, _)| view);
                    let refresh = c.spawn(async move |studio, cx| {
                        loop {
                            // Wake only the visible page, and redraw only a
                            // real change. K's own display cutoff remains the
                            // authority; this never advances or samples a run.
                            executor.timer(std::time::Duration::from_millis(250)).await;
                            let active = studio.update(cx, |studio, cx| {
                                if !studio.debugger.as_ref().is_some_and(|p| p.observing) {
                                    return false;
                                }
                                let current = studio.wave_k_debugger().map(|(view, _)| view);
                                if current != before {
                                    before = current;
                                    cx.notify();
                                }
                                true
                            });
                            if !matches!(active, Ok(true)) {
                                break;
                            }
                        }
                    });
                    self.debugger
                        .as_mut()
                        .expect("open debugger")
                        .evidence_refresh = Some(refresh);
                } else if self.document.editable().is_some_and(|d| panel.current(d))
                    && panel.row().is_some()
                {
                    w.focus(&panel.list, c);
                    let position = panel
                        .display_index(panel.selected)
                        .unwrap_or(panel.selected);
                    panel.scroll.scroll_to_item(position);
                } else {
                    w.focus(&panel.close, c);
                }
                if let Some(panel) = &mut self.debugger
                    && !panel.observing
                {
                    panel.evidence_refresh = None;
                }
                c.notify();
            }
            return;
        }
        let Some(panel) = self.debugger.as_ref() else {
            return;
        };
        if pick == Pick::Check && panel.search.is_some() {
            // The direct Draft route is owned by the current painted Check
            // control, including its matched keyboard release.
            return;
        }
        let mut focus = panel.restore.clone();
        let mut designer_target = None;
        if pick == Pick::ShowCondition && !self.debugger_condition_geometry(w) {
            return;
        }
        if matches!(pick, Pick::Show | Pick::ShowCondition | Pick::Mark)
            && panel.draft_search().is_some_and(|search| !search.ready(c))
        {
            return;
        }
        if pick != Pick::Close {
            let Some(draft) = self.document.editable_mut().filter(|d| panel.current(d)) else {
                w.focus(&panel.close, c);
                c.notify();
                return;
            };
            match pick {
                Pick::Mark => {
                    let Some(row) = panel.row().filter(|s| s.action) else {
                        return;
                    };
                    let marked = draft.debugger_marks.1.contains(&row.id);
                    set_review_mark(draft, &row.id, !marked);
                    if panel
                        .draft_search()
                        .is_some_and(|s| s.marked_rows.is_some())
                    {
                        let rows = panel.marked_rows(draft).collect();
                        if let Some(panel) = &mut self.debugger {
                            panel.set_mark_scope(Some(rows));
                        }
                    }
                    c.notify();
                    return;
                }
                Pick::Show | Pick::ShowCondition => {
                    let target = if pick == Pick::ShowCondition {
                        panel.controlling_if()
                    } else {
                        panel.row().map(|row| &row.id)
                    };
                    let Some(target) = target else { return };
                    let previous = draft.selected.replace(target.clone());
                    if pick == Pick::ShowCondition
                        && !matches!(draft.selected_node(), Some(Node::If { .. }))
                    {
                        // Confirm the exact authored node before the navigation
                        // reaches any view or focus state.
                        draft.selected = previous;
                        return;
                    }
                    if panel.draft_search().is_some() {
                        designer_target = Some((target.clone(), draft.view));
                    }
                    focus = match draft.selected_node() {
                        Some(Node::If { .. }) => self.condition_focus.clone(),
                        Some(Node::Action {
                            action: Action::Log { .. },
                            ..
                        }) => self.message_focus.clone(),
                        Some(Node::Action { action, .. })
                            if crate::catalog::binding_entry(action).is_some() =>
                        {
                            self.file_focus[0].clone()
                        }
                        _ => self.properties_trigger.clone(),
                    };
                    if pick == Pick::Show && !self.show_panel(super::Panel::Properties, w) {
                        self.workbench.drawer = Some(Side::Right);
                    }
                }
                _ => {}
            }
        }
        let panel = self.debugger.take().expect("open debugger");
        if pick == Pick::Close
            && let Some(live) = panel.from_live
        {
            self.restore_live_operation_summary(live, w, c);
            return;
        }
        let designer_target = designer_target.zip(panel.draft);
        if matches!(pick, Pick::Show | Pick::ShowCondition) {
            self.show_properties_tab();
        }
        // The new route hands focus to the condition only after its field
        // has actually been laid out. Keep the established Show route intact.
        if pick == Pick::ShowCondition {
            w.focus(&self.focus, c);
        } else {
            w.focus(&focus, c);
        }
        if pick == Pick::Variables {
            self.open_variables(w, c);
        } else if pick == Pick::Check {
            // This is the existing effect-free draft diagnostic entry only.
            self.check_draft(w, c);
        } else {
            c.on_next_frame(w, move |s, w, c| {
                if pick == Pick::Show {
                    s.reveal_binding(w, c);
                }
                if pick != Pick::ShowCondition && focus.is_focused(w) && !focus.is_rendered(w) {
                    w.focus(&s.focus, c);
                }
                if let Some(((node, view), pin)) = designer_target {
                    // on_next_frame precedes layout: wait for the restored
                    // Designer's measured controls, not the old full pane.
                    c.on_next_frame(w, move |s, w, c| {
                        if pick == Pick::ShowCondition {
                            let viewport = s.scroll.bounds();
                            if !s.debugger_condition_geometry(w)
                                || viewport.size.width <= px(0.)
                                || viewport.size.height <= px(0.)
                                || !s.focus.is_focused(w)
                                || !focus.is_rendered(w)
                                || !s.debugger_designer_current(&pin, &node, view, c)
                            {
                                return;
                            }
                            w.focus(&focus, c);
                        }
                        s.reveal_debugger_step(&pin, &node, view, &focus, w, c);
                    });
                }
            });
        }
        c.notify();
    }

    fn debugger_designer_current(&self, pin: &DraftPin, node: &Id, view: View, c: &App) -> bool {
        self.debugger.is_none()
            && self.binding_lens.is_none()
            && self.variables.is_none()
            && self.test_panel.is_none()
            && self.live_presentation.is_none()
            && !self.blocked(c)
            && self.document.editable().is_some_and(|draft| {
                Rc::ptr_eq(&pin.instance, &draft.debugger_draft)
                    && draft.document().id() == &pin.workflow
                    && draft.document().revision() == pin.revision
                    && draft.view == view
                    && draft.selected.as_ref() == Some(node)
            })
    }

    fn reveal_debugger_step(
        &self,
        pin: &DraftPin,
        node: &Id,
        view: View,
        focus: &FocusHandle,
        w: &mut Window,
        c: &App,
    ) {
        let (width, height) = super::adaptive::viewport(w);
        if crate::workbench::Band::of(width) != crate::workbench::Band::Wide
            || self
                .presentation()
                .solve(width, height)
                .panel(Side::Right)
                .mode
                != Mode::Docked
            // The keyboard went on to the first field of the step.
            || !(focus.is_focused(w) && focus.is_rendered(w) || self.step_form_has_keys(w, c))
            || !self.debugger_designer_current(pin, node, view, c)
        {
            return;
        }
        let viewport = self.scroll.bounds();
        let controls = self.canvas_controls.borrow();
        if let Some(control) = controls
            .get(&format!("node-{}", node.as_str()))
            .filter(|control| {
                control.drawn && control.node.as_ref() == Some(node) && control.focus.is_rendered(w)
            })
        {
            let bounds = control.bounds.get();
            if viewport.size.width > px(0.)
                && viewport.size.height > px(0.)
                && bounds.size.width > px(0.)
                && bounds.size.height > px(0.)
            {
                self.reveal(bounds, w);
            }
        }
    }

    fn debug_move(&mut self, index: usize, w: &mut Window, c: &mut Context<Self>) {
        if let Some(panel) = &mut self.debugger
            && self
                .document
                .editable()
                .is_some_and(|draft| panel.current(draft))
            && panel.draft_search().is_none_or(|search| search.ready(c))
            && let Some(position) = panel.display_index(index)
        {
            panel.selected = index;
            panel.scroll.scroll_to_item(position);
            w.focus(&panel.list, c);
            c.notify();
        }
    }

    fn current_debugger_list(
        &self,
        pin: &SearchPin,
        w: &Window,
        c: &App,
    ) -> Option<(&Panel, &Draft)> {
        let draft = self.document.editable()?;
        let panel = self.debugger.as_ref().filter(|panel| {
            panel.current(draft)
                && panel.list.is_focused(w)
                && panel.list.is_rendered(w)
                && panel
                    .draft_search()
                    .is_some_and(|search| search.ime_escape.is_none() && search.matches(pin, c))
        })?;
        Some((panel, draft))
    }

    fn debugger_page_key(
        &mut self,
        pin: &SearchPin,
        event: &KeyDownEvent,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let backward = match event.keystroke.key.as_str() {
            "pageup" => true,
            "pagedown" => false,
            _ => return,
        };
        if event.keystroke.modifiers != Modifiers::default() {
            return;
        }
        let Some((panel, _)) = self.current_debugger_list(pin, w, c) else {
            return;
        };
        let Some(next) = panel.page_step(backward) else {
            return;
        };
        if next != panel.selected {
            self.debug_move(next, w, c);
        }
        w.prevent_default();
        c.stop_propagation();
    }

    fn debugger_mark_key(
        &mut self,
        pin: &SearchPin,
        event: &KeyDownEvent,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let backward = if event.keystroke.modifiers == Modifiers::shift() {
            true
        } else if event.keystroke.modifiers == Modifiers::default() {
            false
        } else {
            return;
        };
        let Some((panel, draft)) = self.current_debugger_list(pin, w, c) else {
            return;
        };
        let aperture = panel.scroll.bounds();
        if draft.debugger_marks.0 != Some(draft.document().revision())
            || aperture.size.width <= px(0.)
            || aperture.size.height <= px(0.)
        {
            return;
        }
        let next = {
            let mut matching = panel
                .visible_steps()
                .filter_map(|(raw, step)| {
                    (step.action && draft.debugger_marks.1.contains(&step.id)).then_some(raw)
                })
                .peekable();
            if matching.peek().is_none() {
                return;
            }
            let current = panel.row().map(|_| panel.selected);
            if backward {
                matching
                    .take_while(|raw| current.is_none_or(|at| *raw < at))
                    .last()
            } else {
                matching.find(|&raw| current.is_none_or(|at| raw > at))
            }
        };
        // At the edge of the visible marks, retain the selection and don't
        // wrap, change the query, activate Show, or modify a mark.
        if let Some(next) = next
            && panel.display_index(next).is_some_and(|position| {
                panel
                    .scroll
                    .bounds_for_item(position)
                    .is_some_and(|row| row.size.height > px(0.) && row.size.width > px(0.))
            })
        {
            self.debug_move(next, w, c);
        }
        w.prevent_default();
        c.stop_propagation();
    }

    fn debug_search_target(&self, pin: &SearchPin, id: &Id, c: &App) -> Option<usize> {
        let panel = self.debugger.as_ref()?;
        if !self.document.editable().is_some_and(|d| panel.current(d))
            || !panel
                .draft_search()
                .is_some_and(|search| search.matches(pin, c))
        {
            return None;
        }
        panel
            .visible_steps()
            .find_map(|(i, row)| (&row.id == id).then_some(i))
    }

    fn debug_finding_target(&self, pin: &SearchPin, id: &Id, c: &App) -> Option<usize> {
        let panel = self.debugger.as_ref()?;
        if !self.document.editable().is_some_and(|d| panel.current(d))
            || !panel
                .draft_search()
                .is_some_and(|search| search.ime_escape.is_none() && search.matches(pin, c))
        {
            return None;
        }
        panel.authored_finding_index(id)
    }

    fn capture_debugger_escape(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if let Some(panel) = &mut self.debugger
            && !panel.observing
            && panel.from_live.is_none()
            && let Some(search) = &mut panel.search
        {
            // Retain the committed filter if the platform ends its preedit
            // before this event returns through the search view.
            search.ime_escape = (event.keystroke.key == "escape"
                && event.keystroke.modifiers == Modifiers::default()
                && search.input.focus_handle(c).is_focused(w)
                && search.input.read(c).is_composing())
            .then(|| search.query.clone());
        }
    }

    fn cancel_debugger_search_composition(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> bool {
        let Some(panel) = &mut self.debugger else {
            return false;
        };
        let Some(search) = &mut panel.search else {
            return false;
        };
        let Some(before) = search.ime_escape.take() else {
            return false;
        };
        let input = search.input.read(c);
        if !input.is_composing() && input.value().as_str() != before {
            // A cancelled preedit must not become the new filter.
            search.input.update(c, |input, c| {
                input.set_value(before, w, c);
            });
        }
        true
    }

    fn scope_recovery_target(&self, pin: &SearchPin, w: &Window, c: &App) -> Option<usize> {
        let draft = self.document.editable()?;
        let panel = self.debugger.as_ref().filter(|panel| {
            panel.current(draft) && panel.location.is_none() && panel.recover_scope.is_rendered(w)
        })?;
        panel
            .draft_search()
            .filter(|s| s.ime_escape.is_none() && s.matches(pin, c))?;
        panel.scope_recovery()
    }

    fn recover_debugger_scope(&mut self, pin: &SearchPin, w: &mut Window, c: &mut Context<Self>) {
        let Some(index) = self.scope_recovery_target(pin, w, c) else {
            return;
        };
        self.debugger
            .as_mut()
            .expect("current Draft Review")
            .set_mark_scope(None);
        self.debug_move(index, w, c);
    }

    fn debugger_clear_current(&self, pin: &SearchPin, w: &Window, c: &App) -> bool {
        self.document.editable().is_some_and(|draft| {
            self.debugger.as_ref().is_some_and(|panel| {
                panel.current(draft)
                    && panel.location.is_none()
                    && panel.clear_search.is_rendered(w)
                    && panel.draft_search().is_some_and(|search| {
                        search.ime_escape.is_none()
                            && !search.query.is_empty()
                            && search.matches(pin, c)
                    })
            })
        })
    }

    fn clear_debugger_search(&mut self, pin: &SearchPin, w: &mut Window, c: &mut Context<Self>) {
        if !self.debugger_clear_current(pin, w, c) {
            return;
        }
        let panel = self.debugger.as_mut().expect("current Draft Review");
        let search = panel.search.as_mut().expect("current Draft search");
        search.set_input_query(String::new(), w, c);
        let focus = search.input.focus_handle(c);
        panel.designer_search_return = None;
        panel
            .scroll
            .scroll_to_item(panel.display_index(panel.selected).unwrap_or(0));
        w.focus(&focus, c);
        c.notify();
    }

    fn toggle_debugger_mark_filter(
        &mut self,
        pin: &SearchPin,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(draft) = self.document.editable() else {
            return;
        };
        let Some(panel) = self.debugger.as_ref().filter(|panel| {
            panel.current(draft)
                && panel.mark_filter.is_rendered(w)
                && panel.mark_filter_available(draft)
        }) else {
            return;
        };
        let Some(search) = panel
            .draft_search()
            .filter(|search| search.ime_escape.is_none() && search.matches(pin, c))
        else {
            return;
        };
        let enabling = search.marked_rows.is_none();
        let focus = if enabling || panel.marked_rows(draft).next().is_some() {
            panel.mark_filter.clone()
        } else {
            // Clearing the scope after the final mark was removed also
            // retires the toggle; return to the existing search input.
            search.input.focus_handle(c)
        };
        let marks = enabling.then(|| panel.marked_rows(draft).collect());
        if let Some(panel) = &mut self.debugger {
            panel.set_mark_scope(marks);
            w.focus(&focus, c);
            c.notify();
        }
    }

    fn debugger_condition_geometry(&self, w: &Window) -> bool {
        let (width, height) = super::adaptive::viewport(w);
        let layout = self.presentation().solve(width, height);
        layout.band == crate::workbench::Band::Wide
            && layout.panel(Side::Right).mode == Mode::Docked
            && layout.drawer.is_none()
            && layout.canvas.w > 0
            && layout.canvas.h > 0
    }

    fn show_debugger_controlling_if(
        &mut self,
        pin: &SearchPin,
        child: &Id,
        parent: &Id,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.blocked(c)
            || !self.debugger_condition_geometry(w)
            || !self
                .debug_search_target(pin, child, c)
                .is_some_and(|index| {
                    self.debugger.as_ref().is_some_and(|panel| {
                        panel.selected == index
                            && panel.controlling_if() == Some(parent)
                            && panel.show_condition.is_rendered(w)
                            && panel.draft_search().is_some_and(|s| s.ime_escape.is_none())
                    })
                })
        {
            return;
        }
        self.debug_pick(Pick::ShowCondition, w, c);
    }

    fn current_step_location(&self, pin: &SearchPin, id: &Id, c: &App) -> bool {
        self.debug_search_target(pin, id, c).is_some_and(|raw| {
            self.debugger.as_ref().is_some_and(|panel| {
                panel.selected == raw
                    && panel
                        .draft_search()
                        .is_some_and(|search| search.ime_escape.is_none())
            })
        })
    }

    fn location_current(&self, source: LocationSource, pin: &SearchPin, id: &Id, c: &App) -> bool {
        match source {
            LocationSource::Result => self.current_step_location(pin, id, c),
            LocationSource::Finding => self.debug_finding_target(pin, id, c).is_some(),
            LocationSource::Designer => self.debugger.as_ref().is_some_and(|panel| {
                panel
                    .draft_search()
                    .is_some_and(|search| search.matches(pin, c))
                    && self
                        .document
                        .editable()
                        .and_then(|draft| panel.designer_location(draft, c))
                        .is_some_and(|location| &location.step.id == id)
            }),
        }
    }

    fn can_open_step_location(
        &self,
        pin: &SearchPin,
        id: &Id,
        epoch: u64,
        w: &Window,
        c: &App,
    ) -> bool {
        self.can_open_location(LocationSource::Result, pin, id, epoch, w, c)
    }

    fn can_open_location(
        &self,
        source: LocationSource,
        pin: &SearchPin,
        id: &Id,
        epoch: u64,
        w: &Window,
        c: &App,
    ) -> bool {
        !self.blocked(c)
            && self.location_current(source, pin, id, c)
            && self.debugger.as_ref().is_some_and(|panel| {
                let viewport = panel.scroll.bounds();
                panel.location_epoch == epoch
                    && !panel
                        .location
                        .as_ref()
                        .is_some_and(|location| location.owns_focus(w))
                    && panel.handle(source.choice()).is_rendered(w)
                    && (source == LocationSource::Designer
                        || (viewport.size.width > px(0.)
                            && viewport.size.height > px(0.)
                            && panel.authored_path().is_some()))
            })
    }

    fn open_step_location(
        &mut self,
        pin: &SearchPin,
        id: &Id,
        epoch: u64,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.can_open_step_location(pin, id, epoch, w, c) {
            self.mount_step_location(LocationSource::Result, pin, id, w, c);
        }
    }

    fn mount_step_location(
        &mut self,
        source: LocationSource,
        pin: &SearchPin,
        id: &Id,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let body = c.focus_handle();
        let back = c.focus_handle();
        self.debugger
            .as_mut()
            .expect("current Draft Review")
            .location = Some(StepLocation {
            source,
            pin: pin.clone(),
            id: id.clone(),
            result: id.clone(),
            finding: None,
            epoch: 0,
            body: body.clone(),
            previous: c.focus_handle(),
            next: c.focus_handle(),
            back,
            show_result: (source == LocationSource::Result).then(|| c.focus_handle()),
            select_result: (source == LocationSource::Result).then(|| c.focus_handle()),
            mark_result: (source == LocationSource::Result).then(|| c.focus_handle()),
            scroll: ScrollHandle::new(),
        });
        w.focus(&body, c);
        c.notify();
    }

    fn close_step_location(&mut self, back: &FocusHandle, w: &mut Window, c: &mut Context<Self>) {
        let Some(panel) = &self.debugger else { return };
        let Some(location) = panel
            .location
            .as_ref()
            .filter(|location| &location.back == back && location.back.is_rendered(w))
        else {
            return;
        };
        if !self.location_current(location.source, &location.pin, &location.id, c) {
            return;
        }
        let focus = panel.handle(location.source.choice()).clone();
        // Leave the original selected index, marks, query and list ScrollHandle
        // untouched. Returning to the invoker doesn't choose a Designer node.
        let panel = self.debugger.as_mut().expect("current Draft Review");
        panel.location = None;
        panel.location_epoch = panel.location_epoch.wrapping_add(1);
        w.focus(&focus, c);
        c.notify();
    }

    fn finding_context_paint(
        &self,
        location: &StepLocation,
        c: &App,
    ) -> Option<FindingContextPaint> {
        let finding = location.finding.as_ref()?;
        if location.source != LocationSource::Finding
            || location.epoch == u64::MAX
            || !finding.problems.matches(self, &location.id)
            || !self.location_current(location.source, &location.pin, &location.id, c)
        {
            return None;
        }
        let returns = location.result != location.id;
        let target = if returns {
            location.id.clone()
        } else {
            let panel = self.debugger.as_ref()?;
            let raw = self.debug_finding_target(&location.pin, &location.id, c)?;
            let path = panel.authored_path_from(raw)?;
            path.last()?.0.id.clone()
        };
        Some(FindingContextPaint {
            control: finding.context.clone(),
            epoch: location.epoch,
            origin: location.result.clone(),
            target,
            returns,
        })
    }

    fn finding_context_current(&self, paint: &FindingContextPaint, w: &Window, c: &App) -> bool {
        !self.blocked(c)
            && w.is_window_active()
            && paint.control.is_rendered(w)
            && self
                .debugger
                .as_ref()
                .and_then(|p| p.location.as_ref())
                .and_then(|location| self.finding_context_paint(location, c))
                .as_ref()
                == Some(paint)
    }

    fn navigate_finding_context(
        &mut self,
        paint: &FindingContextPaint,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !self.finding_context_current(paint, w, c) {
            return;
        }
        let Some(location) = self.debugger.as_mut().and_then(|p| p.location.as_mut()) else {
            return;
        };
        // Keep the diagnosed child and its parked Problems receipt. Only the
        // authored detail being read changes; neither cursor nor draft moves.
        let Some(finding) = &mut location.finding else {
            return;
        };
        if paint.returns {
            let Some(scroll) = finding.parked_finding_scroll.take() else {
                return;
            };
            location.scroll = scroll;
        } else {
            finding.parked_finding_scroll = Some(std::mem::take(&mut location.scroll));
        }
        location.result = paint.target.clone();
        location.epoch += 1;
        w.focus(&location.body, c);
        c.notify();
    }

    fn finding_context_button(
        &self,
        paint: FindingContextPaint,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let caption = self.locale.label(if paint.returns {
            Msg::Source("Back to finding", "Về bước có vấn đề")
        } else if self
            .document
            .editable()
            .is_some_and(|draft| draft.is_loop(&paint.target))
        {
            Msg::Source("Inspect enclosing loop", "Xem vòng lặp chứa bước")
        } else {
            Msg::Source("Inspect controlling If", "Xem If điều khiển")
        });
        let pressed = paint.clone();
        button(
            self.theme(),
            ElementId::from((
                ElementId::from(&paint.control),
                format!(
                    "debugger-finding-context-{}-{}",
                    paint.epoch,
                    paint.target.as_str()
                ),
            )),
        )
        .debug_selector(|| "debugger-location-finding-context".into())
        .track_focus(&paint.control)
        .aria_label(format!("{caption} · {}", paint.target.as_str()))
        .px_2()
        .child(caption)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, _: &gpui::MouseDownEvent, w, c| {
                if !s.finding_context_current(&pressed, w, c) {
                    w.prevent_default();
                    c.stop_propagation();
                }
            }),
        )
        .on_click(cx.listener(move |s, _, w, c| {
            if paint.control.is_focused(w) {
                s.navigate_finding_context(&paint, w, c);
            }
        }))
    }

    fn finding_return_current(&self, paint: &FocusHandle, w: &Window, c: &App) -> bool {
        !self.blocked(c)
            && self.test_panel.is_none()
            && self.variables.is_none()
            && self.binding_lens.is_none()
            && self.live_presentation.is_none()
            && self
                .debugger
                .as_ref()
                .and_then(|panel| panel.location.as_ref())
                .is_some_and(|location| {
                    location.source == LocationSource::Finding
                        && self.location_current(location.source, &location.pin, &location.id, c)
                        && location.finding.as_ref().is_some_and(|finding| {
                            &finding.back == paint
                                && paint.is_rendered(w)
                                && finding.problems.matches(self, &location.id)
                        })
                })
    }

    fn back_to_finding_problems(
        &mut self,
        paint: &FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !paint.is_focused(w) || !self.finding_return_current(paint, w, c) {
            return;
        }
        let mut review = self.debugger.take().expect("current exact Review");
        let Some(finding) = review.location.take().and_then(|location| location.finding) else {
            unreachable!("current finding owns the Problems visit");
        };
        review.location_epoch = review.location_epoch.wrapping_add(1);
        let search = review.search.as_mut().expect("direct Draft Review");
        search.generation = search.generation.wrapping_add(1);
        // Move in opposite direction only after cutting the nested detail.
        // No path calls diagnose here or transfers more than one receipt.
        finding
            .problems
            .restore(self, ReviewReturn(Box::new(review)), w, c);
    }

    fn location_mark_paint(&self, location: &StepLocation, c: &App) -> Option<LocationMarkPaint> {
        if location.source != LocationSource::Result
            || location.result == location.id
            || location.epoch == u64::MAX
            || !self.current_step_location(&location.pin, &location.id, c)
        {
            return None;
        }
        let panel = self.debugger.as_ref()?;
        // In Marked-only scope removing a mark retires the browsed row
        // itself. The existing main-list Mark command owns that transition.
        if panel.draft_search()?.marked_rows.is_some() {
            return None;
        }
        let raw = self.debug_search_target(&location.pin, &location.result, c)?;
        let step = panel.steps.visible.get(raw)?;
        let draft = self.document.editable()?;
        if !step.action || draft.debugger_marks.0 != Some(draft.document().revision()) {
            return None;
        }
        Some(LocationMarkPaint {
            visit: location.body.clone(),
            control: location.mark_result.clone()?,
            epoch: location.epoch,
            id: step.id.clone(),
            marked: draft.debugger_marks.1.contains(&step.id),
        })
    }

    fn location_mark_current(&self, paint: &LocationMarkPaint, w: &Window, c: &App) -> bool {
        !self.blocked(c)
            && w.is_window_active()
            && paint.control.is_rendered(w)
            && self
                .debugger
                .as_ref()
                .and_then(|p| p.location.as_ref())
                .and_then(|location| self.location_mark_paint(location, c))
                .as_ref()
                == Some(paint)
    }

    fn mark_inspected_result(
        &mut self,
        paint: &LocationMarkPaint,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !paint.control.is_focused(w) || !self.location_mark_current(paint, w, c) {
            return;
        }
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        // The same transient mark store powers the list and this detail.
        // Leave the cursor, query and workflow/Undo entirely untouched.
        set_review_mark(draft, &paint.id, !paint.marked);
        c.notify();
    }

    fn select_location_paint(
        &self,
        location: &StepLocation,
        c: &App,
    ) -> Option<SelectLocationPaint> {
        if location.source != LocationSource::Result
            || location.result == location.id
            || location.epoch == u64::MAX
            || !self.current_step_location(&location.pin, &location.id, c)
        {
            return None;
        }
        // Use only the canonical Review projection, never a hidden choice.
        self.debug_search_target(&location.pin, &location.result, c)?;
        Some(SelectLocationPaint {
            visit: location.body.clone(),
            epoch: location.epoch,
            search: (location.pin.input, location.pin.generation),
            origin: location.id.clone(),
            target: location.result.clone(),
        })
    }

    fn select_location_current(
        &self,
        paint: &SelectLocationPaint,
        w: &Window,
        c: &App,
    ) -> Option<usize> {
        if self.blocked(c)
            || self.test_panel.is_some()
            || self.variables.is_some()
            || self.binding_lens.is_some()
            || self.live_presentation.is_some()
        {
            return None;
        }
        let panel = self.debugger.as_ref()?;
        let location = panel.location.as_ref()?;
        let control = location.select_result.as_ref()?;
        if !control.is_rendered(w)
            || self.select_location_paint(location, c).as_ref() != Some(paint)
        {
            return None;
        }
        self.debug_search_target(&location.pin, &paint.target, c)
    }

    fn show_location_current(
        &self,
        paint: &SelectLocationPaint,
        w: &Window,
        c: &App,
    ) -> Option<usize> {
        let control = self
            .debugger
            .as_ref()?
            .location
            .as_ref()?
            .show_result
            .as_ref()?;
        if !w.is_window_active() || !control.is_rendered(w) {
            return None;
        }
        self.select_location_current(paint, w, c)
    }

    fn show_inspected_result(
        &mut self,
        paint: &SelectLocationPaint,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(raw) = self.show_location_current(paint, w, c) else {
            return;
        };
        let panel = self.debugger.as_mut().expect("current Draft Review");
        if !panel
            .location
            .as_ref()
            .and_then(|location| location.show_result.as_ref())
            .is_some_and(|control| control.is_focused(w))
        {
            return;
        }
        panel.selected = raw;
        panel.location = None;
        panel.location_epoch = panel.location_epoch.wrapping_add(1);
        self.debug_pick(Pick::Show, w, c);
    }

    fn select_inspected_result(
        &mut self,
        paint: &SelectLocationPaint,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(raw) = self.select_location_current(paint, w, c) else {
            return;
        };
        let panel = self.debugger.as_mut().expect("current Review");
        let Some(control) = panel
            .location
            .as_ref()
            .and_then(|location| location.select_result.as_ref())
        else {
            return;
        };
        if !control.is_focused(w) {
            return;
        }
        panel.location = None;
        panel.location_epoch = panel.location_epoch.wrapping_add(1);
        // Canonical presentation-only scroll + focus. No Show / Inspector,
        // no Search or scope edits and no Draft transaction.
        self.debug_move(raw, w, c);
    }

    fn select_location_button(
        &self,
        control: &FocusHandle,
        paint: SelectLocationPaint,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let label = self
            .locale
            .label(Msg::Source("Select this result", "Chọn kết quả này"));
        let pressed = paint.clone();
        button(
            self.theme(),
            ElementId::from((
                ElementId::from(&paint.visit),
                format!(
                    "debugger-select-location-{}-{}-{}",
                    paint.epoch,
                    paint.origin.as_str(),
                    paint.target.as_str()
                ),
            )),
        )
        .debug_selector(|| "debugger-location-select-result".into())
        .track_focus(control)
        .aria_label(format!("{label} · {}", paint.target.as_str()))
        .px_2()
        .child(label)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, _: &gpui::MouseDownEvent, w, c| {
                if s.select_location_current(&pressed, w, c).is_none() {
                    w.prevent_default();
                    c.stop_propagation();
                }
            }),
        )
        .on_click(cx.listener(move |s, click, w, c| {
            if let gpui::ClickEvent::Keyboard(key) = click
                && (key.bounds.size.width <= px(0.) || key.bounds.size.height <= px(0.))
            {
                return;
            }
            s.select_inspected_result(&paint, w, c);
        }))
    }

    fn location_nav_paint(
        &self,
        panel: &Panel,
        location: &StepLocation,
        direction: LocationDirection,
        c: &App,
    ) -> Option<LocationNavPaint> {
        if location.source != LocationSource::Result || location.epoch == u64::MAX {
            return None;
        }
        let current = self.debug_search_target(&location.pin, &location.result, c)?;
        let target = adjacent_location_result(
            panel.visible_steps().map(|(raw, _)| raw),
            current,
            direction,
        )?;
        panel.authored_path_from(target)?;
        Some(LocationNavPaint {
            visit: location.body.clone(),
            epoch: location.epoch,
            origin: location.result.clone(),
            target: panel.steps.visible.get(target)?.id.clone(),
            direction,
        })
    }

    fn location_nav_current(&self, paint: &LocationNavPaint, w: &Window, c: &App) -> bool {
        !self.blocked(c)
            && self.debugger.as_ref().is_some_and(|panel| {
                panel.location.as_ref().is_some_and(|location| {
                    location.owns_focus(w)
                        && location.nav_handle(paint.direction).is_rendered(w)
                        && self.location_current(location.source, &location.pin, &location.id, c)
                        && self
                            .location_nav_paint(panel, location, paint.direction, c)
                            .as_ref()
                            == Some(paint)
                })
            })
    }

    fn navigate_location(
        &mut self,
        paint: &LocationNavPaint,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !self.location_nav_current(paint, w, c) {
            return;
        }
        let location = self
            .debugger
            .as_mut()
            .and_then(|panel| panel.location.as_mut())
            .expect("checked current painted location");
        location.epoch += 1;
        location.result = paint.target.clone();
        // The list scroll handle and cursor stay untouched. The new detail
        // starts at its own top and never calls Show or a Designer command.
        location.scroll = ScrollHandle::new();
        w.focus(&location.body, c);
        c.notify();
    }

    fn location_nav_button(
        &self,
        location: &StepLocation,
        paint: LocationNavPaint,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let (name, label) = match paint.direction {
            LocationDirection::Previous => (
                "debugger-location-previous-result",
                Msg::Source("Previous result", "Kết quả trước"),
            ),
            LocationDirection::Next => (
                "debugger-location-next-result",
                Msg::Source("Next result", "Kết quả sau"),
            ),
        };
        let label = self.locale.label(label);
        let receipt = paint.clone();
        button(
            self.theme(),
            ElementId::from((
                ElementId::from(&paint.visit),
                format!(
                    "{name}-{}-{}-{}",
                    paint.epoch,
                    paint.origin.as_str(),
                    paint.target.as_str()
                ),
            )),
        )
        .debug_selector(move || name.into())
        .track_focus(location.nav_handle(paint.direction))
        .aria_label(label)
        .flex_none()
        .child(label)
        .capture_any_mouse_down(cx.listener(move |s, event: &gpui::MouseDownEvent, w, c| {
            if event.button == MouseButton::Left && !s.location_nav_current(&receipt, w, c) {
                w.prevent_default();
                c.stop_propagation();
            }
        }))
        .on_click(cx.listener(move |s, click, w, c| {
            if let gpui::ClickEvent::Keyboard(key) = click
                && (key.bounds.size.width <= px(0.) || key.bounds.size.height <= px(0.))
            {
                return;
            }
            s.navigate_location(&paint, w, c);
        }))
    }

    fn step_location_keys(
        &mut self,
        event: &KeyDownEvent,
        paints: &[Option<LocationNavPaint>; 2],
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(location) = self.debugger.as_ref().and_then(|p| p.location.as_ref()) else {
            return;
        };
        if !self.location_current(location.source, &location.pin, &location.id, c) {
            return;
        }
        let modifiers = event.keystroke.modifiers;
        let plain = modifiers == Modifiers::default();
        match event.keystroke.key.as_str() {
            "escape" if plain && !event.is_held => {
                if let Some(paint) = self
                    .finding_context_paint(location, c)
                    .filter(|p| p.returns)
                {
                    self.navigate_finding_context(&paint, w, c);
                } else {
                    let back = location.back.clone();
                    self.close_step_location(&back, w, c);
                }
            }
            "f" if modifiers == Modifiers::control()
                && !event.is_held
                && location.source == LocationSource::Result =>
            {
                let Some(search) = self
                    .debugger
                    .as_ref()
                    .and_then(Panel::draft_search)
                    .filter(|s| s.ime_escape.is_none() && s.ready(c))
                else {
                    return;
                };
                let focus = search.input.focus_handle(c);
                let back = location.back.clone();
                // Reuse the exact nested visit's existing close guard.
                self.close_step_location(&back, w, c);
                if self.debugger.as_ref().is_some_and(|p| p.location.is_none()) {
                    w.focus(&focus, c);
                }
            }
            "tab" if plain || modifiers == Modifiers::shift() => {
                let handles: Vec<_> = [
                    &location.body,
                    &location.back,
                    &location.previous,
                    &location.next,
                ]
                .into_iter()
                .chain(
                    location
                        .finding
                        .iter()
                        .flat_map(|finding| [&finding.context, &finding.back]),
                )
                .chain(location.mark_result.iter())
                .chain(location.show_result.iter())
                .chain(location.select_result.iter())
                .filter(|handle| handle.is_rendered(w))
                .collect();
                if let Some(index) = handles.iter().position(|handle| handle.is_focused(w)) {
                    let next = if modifiers == Modifiers::shift() {
                        (index + handles.len() - 1) % handles.len()
                    } else {
                        (index + 1) % handles.len()
                    };
                    w.focus(handles[next], c);
                }
            }
            "left" | "right"
                if plain
                    && location.source == LocationSource::Result
                    && w.is_window_active()
                    && location.body.is_focused(w)
                    && location.body.is_rendered(w) =>
            {
                let direction = usize::from(event.keystroke.key == "right");
                if !event.is_held
                    && let Some(paint) = &paints[direction]
                {
                    self.navigate_location(paint, w, c);
                }
            }
            "up" | "down" | "pageup" | "pagedown" | "home" | "end"
                if plain && location.body.is_focused(w) =>
            {
                let scroll = &location.scroll;
                let height = scroll.bounds().size.height;
                let limit = scroll.max_offset().y;
                let y = scroll.offset().y;
                let next = match event.keystroke.key.as_str() {
                    "up" => y + px(24.),
                    "down" => y - px(24.),
                    "pageup" => y + height,
                    "pagedown" => y - height,
                    "home" => px(0.),
                    _ => -limit,
                };
                scroll.set_offset(point(px(0.), next.clamp(-limit, px(0.))));
                c.notify();
            }
            _ => return,
        }
        w.prevent_default();
        c.stop_propagation();
    }

    fn debugger_arm_index(&self, target: &ArmTarget, w: &Window, c: &App) -> Option<usize> {
        if self.blocked(c) {
            return None;
        }
        self.debugger.as_ref().and_then(|panel| {
            let draft = self.document.editable()?;
            let search = panel.draft_search()?;
            if !panel.current(draft)
                || search.ime_escape.is_some()
                || !search.matches(&target.pin, c)
                || panel.row().map(|row| &row.id) != Some(target.origin())
                || !panel.handle(target.choice()).is_rendered(w)
            {
                return None;
            }
            let (raw, destination) = match target.direction {
                ArmDirection::ToChild => panel.arm_child(target.arm)?,
                ArmDirection::ToParent => {
                    let (parent, arm) = panel.row()?.path.as_ref()?;
                    if parent != &target.parent || *arm != target.arm {
                        return None;
                    }
                    panel.visible_controlling_if()?
                }
            };
            if &destination.id != target.destination() {
                return None;
            }
            let bounds = panel.scroll.bounds();
            let child_bounds = panel.scroll.bounds_for_item(panel.display_index(raw)?)?;
            (bounds.size.width > px(0.)
                && bounds.size.height > px(0.)
                && child_bounds.size.width > px(0.)
                && child_bounds.size.height > px(0.))
            .then_some(raw)
        })
    }

    fn move_debugger_arm(&mut self, target: &ArmTarget, w: &mut Window, c: &mut Context<Self>) {
        if let Some(raw) = self.debugger_arm_index(target, w, c) {
            self.debug_move(raw, w, c);
        }
    }

    fn designer_filter_current(
        &self,
        pin: &SearchPin,
        id: &Id,
        w: &Window,
        c: &App,
    ) -> Option<usize> {
        if self.blocked(c) {
            return None;
        }
        let panel = self.debugger.as_ref()?;
        let draft = self.document.editable()?;
        let search = panel.draft_search()?;
        let (raw, target) = panel.designer_filter_target(draft, c)?;
        (target == id && panel.designer_filter_button.is_rendered(w) && search.matches(pin, c))
            .then_some(raw)
    }

    fn filter_to_designer_step(
        &mut self,
        pin: &SearchPin,
        id: &Id,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(raw) = self.designer_filter_current(pin, id, w, c) else {
            return;
        };
        let panel = self.debugger.as_mut().expect("current direct Review");
        let cursor = panel
            .steps
            .visible
            .get(panel.selected)
            .map(|step| (panel.selected, step.id.clone()));
        let search = panel.search.as_mut().expect("current Draft search");
        let previous = search.query.clone();
        search.set_input_query(id.as_str().to_owned(), w, c);
        panel.designer_search_return = Some(DesignerSearchReturn {
            previous,
            cursor,
            post: search.pin(),
            designer: id.clone(),
        });
        self.debug_move(raw, w, c);
    }

    fn designer_back_current(&self, pin: &SearchPin, id: &Id, w: &Window, c: &App) -> bool {
        !self.blocked(c)
            && self.debugger.as_ref().is_some_and(|panel| {
                panel.designer_back_button.is_rendered(w)
                    && self
                        .document
                        .editable()
                        .and_then(|d| panel.designer_search_return(d, c))
                        .is_some_and(|receipt| {
                            receipt.post.input == pin.input
                                && receipt.post.generation == pin.generation
                                && &receipt.designer == id
                        })
            })
    }

    fn back_to_designer_search(
        &mut self,
        pin: &SearchPin,
        id: &Id,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !self.designer_back_current(pin, id, w, c) {
            return;
        }
        let panel = self.debugger.as_mut().expect("current direct Review");
        let receipt = panel
            .designer_search_return
            .take()
            .expect("fresh one-shot receipt");
        let search = panel.search.as_mut().expect("current Draft search");
        search.set_input_query(receipt.previous, w, c);
        let search_focus = search.input.focus_handle(c);
        if let Some((raw, id)) = receipt.cursor
            && panel.steps.visible.get(raw).is_some_and(|row| row.id == id)
        {
            panel.selected = raw;
            if panel.display_index(raw).is_some() {
                self.debug_move(raw, w, c);
                return;
            }
        }
        // The previous filter did not expose this cursor. Do not select a
        // substitute row; restore focus to the still-current Search input.
        panel.scroll.scroll_to_item(0);
        w.focus(&search_focus, c);
        c.notify();
    }

    fn debugger_keys(&mut self, event: &KeyDownEvent, w: &mut Window, c: &mut Context<Self>) {
        if event.keystroke.key == "escape" && self.cancel_debugger_search_composition(w, c) {
            w.prevent_default();
            c.stop_propagation();
            return;
        }
        let Some(panel) = &self.debugger else { return };
        let current = self.document.editable().is_some_and(|d| panel.current(d));
        if event.keystroke.key == "f"
            && event.keystroke.modifiers
                == (Modifiers {
                    control: true,
                    ..Modifiers::default()
                })
            && !event.is_held
            && current
            && !panel.observing
            && panel.location.is_none()
            && let Some(search) = panel
                .draft_search()
                .filter(|s| s.ime_escape.is_none() && s.ready(c))
        {
            let focus = search.input.focus_handle(c);
            if focus.is_rendered(w) {
                w.focus(&focus, c);
                w.prevent_default();
                c.stop_propagation();
                return;
            }
        }
        let attached = self
            .wave_k_debugger()
            .is_some_and(|(view, _)| view != WaveKView::Detached);
        let mut choices = panel.choices(current, attached);
        if panel.designer_filter_button.is_rendered(w)
            && self
                .document
                .editable()
                .and_then(|d| panel.designer_filter_target(d, c))
                .is_some()
        {
            choices.push(Pick::FilterDesigner);
        }
        if panel.designer_back_button.is_rendered(w)
            && self
                .document
                .editable()
                .and_then(|d| panel.designer_search_return(d, c))
                .is_some()
        {
            choices.push(Pick::BackDesignerSearch);
        }
        let designer_location = self
            .document
            .editable()
            .and_then(|draft| panel.designer_location(draft, c));
        choices.retain(|pick| {
            *pick != Pick::DesignerLocation
                || (designer_location.is_some() && panel.designer_location_button.is_rendered(w))
        });
        if !self.debugger_condition_geometry(w) {
            choices.retain(|pick| *pick != Pick::ShowCondition);
        }
        let arm_ready = panel
            .draft_search()
            .is_some_and(|s| s.ime_escape.is_none() && s.ready(c));
        choices.retain(|pick| {
            !matches!(pick, Pick::Arm(_) | Pick::ParentInList | Pick::Location)
                || (arm_ready && panel.handle(*pick).is_rendered(w))
        });
        let focused = choices
            .iter()
            .position(|&pick| panel.handle(pick).is_focused(w));
        let search = panel.draft_search();
        let search_focus = search.is_some_and(|s| s.input.focus_handle(c).is_focused(w));
        let mark_filter = self.document.editable().is_some_and(|draft| {
            current && panel.mark_filter_available(draft) && panel.mark_filter.is_rendered(w)
        });
        let clear_search =
            search.is_some_and(|search| self.debugger_clear_current(&search.pin(), w, c));
        let recover_scope =
            search.is_some_and(|search| self.scope_recovery_target(&search.pin(), w, c).is_some());
        let list_focus = !panel.observing && current && panel.list.is_focused(w);
        let evidence = panel.observing && panel.evidence_body.is_focused(w);
        let notes_rendered = current && !panel.observing && panel.review_notes.is_rendered(w);
        let notes_focus = notes_rendered && panel.review_notes.is_focused(w);
        let unmodified = event.keystroke.modifiers == Modifiers::default();
        if unmodified
            && event.is_held
            && event.keystroke.key == "escape"
            && (panel.location_button.is_focused(w)
                || panel.designer_location_button.is_focused(w)
                || (panel.resumed_from_problems && panel.check.is_focused(w)))
        {
            // A held Escape from a nested view must not also dismiss the
            // restored Review results.
            w.prevent_default();
            c.stop_propagation();
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" if unmodified => self.debug_pick(Pick::Close, w, c),
            "tab" if unmodified || event.keystroke.modifiers == Modifiers::shift() => {
                let mut handles: Vec<_> = choices.iter().map(|&pick| panel.handle(pick)).collect();
                if panel.observing {
                    handles.insert(0, &panel.evidence_body);
                } else if current && panel.visible_steps().next().is_some() {
                    handles.insert(0, &panel.list);
                }
                let search_handle = search.filter(|_| current).map(|s| s.input.focus_handle(c));
                if let Some(handle) = &search_handle {
                    handles.insert(0, handle);
                }
                let no_matches = panel.visible_steps().next().is_none();
                if clear_search && no_matches {
                    handles.insert(1, &panel.clear_search);
                }
                if recover_scope {
                    handles.insert(
                        1 + usize::from(clear_search && no_matches),
                        &panel.recover_scope,
                    );
                }
                if clear_search && !no_matches {
                    handles.push(&panel.clear_search);
                }
                let return_to_query = search.is_some_and(|search| !search.query.is_empty());
                if mark_filter && !return_to_query {
                    handles.push(&panel.mark_filter);
                }
                if notes_rendered
                    && (notes_focus || panel.review_notes_scroll.max_offset().y > px(0.))
                {
                    handles.push(&panel.review_notes);
                }
                // Marked only closes the tab cycle so one Tab returns to the
                // query. Adding Clear or a scrollable notes pane must not
                // intercept that return after a scope change.
                if mark_filter && return_to_query {
                    handles.push(&panel.mark_filter);
                }
                let at = handles.iter().position(|h| h.is_focused(w)).unwrap_or(0);
                let by = if unmodified { 1 } else { handles.len() - 1 };
                w.focus(handles[(at + by) % handles.len()], c);
            }
            "enter" | "space" if unmodified && !event.is_held => {
                if panel.show_condition.is_focused(w)
                    || panel.then_child.is_focused(w)
                    || panel.else_child.is_focused(w)
                    || panel.parent_in_list.is_focused(w)
                    || panel.location_button.is_focused(w)
                    || panel.designer_location_button.is_focused(w)
                    || panel.designer_filter_button.is_focused(w)
                    || panel.designer_back_button.is_focused(w)
                    || (panel.search.is_some() && panel.check.is_focused(w))
                {
                    // These buttons own their focus-generation-matched key
                    // release. Do not forward a held key to a new surface
                    // or mistake it for activating the selected step.
                    return;
                }
                if panel.clear_search.is_focused(w) {
                    if let Some(search) = search {
                        if clear_search {
                            self.clear_debugger_search(&search.pin(), w, c);
                        } else {
                            w.focus(&search.input.focus_handle(c), c);
                        }
                    }
                    w.prevent_default();
                    c.stop_propagation();
                    return;
                }
                if recover_scope && panel.recover_scope.is_focused(w) {
                    self.recover_debugger_scope(&search.expect("current Draft search").pin(), w, c);
                    w.prevent_default();
                    c.stop_propagation();
                    return;
                }
                if mark_filter && panel.mark_filter.is_focused(w) {
                    if let Some(pin) = search.map(DraftSearch::pin) {
                        self.toggle_debugger_mark_filter(&pin, w, c);
                    }
                    w.prevent_default();
                    c.stop_propagation();
                    return;
                }
                if let Some(search) = search.filter(|_| current && panel.retired_search_focus(w)) {
                    w.focus(&search.input.focus_handle(c), c);
                    w.prevent_default();
                    c.stop_propagation();
                    return;
                }
                if evidence || notes_focus || search_focus || (list_focus && panel.row().is_none())
                {
                    // Neither the search nor an empty/unselected list owns Show.
                    return;
                }
                let pick = if list_focus {
                    Pick::Show
                } else {
                    focused.map_or(Pick::Close, |i| choices[i])
                };
                self.debug_pick(pick, w, c);
            }
            "up" | "down" | "home" | "end" if unmodified && list_focus => {
                let indices: Vec<_> = panel.visible_steps().map(|(i, _)| i).collect();
                let Some(last) = indices.len().checked_sub(1) else {
                    return;
                };
                let at = panel.display_index(panel.selected);
                let next = match event.keystroke.key.as_str() {
                    "up" => at.map_or(last, |i| i.saturating_sub(1)),
                    "down" => at.map_or(0, |i| (i + 1).min(last)),
                    "home" => 0,
                    _ => last,
                };
                self.debug_move(indices[next], w, c);
            }
            "up" | "down" | "pageup" | "pagedown" | "home" | "end"
                if unmodified && (evidence || notes_focus) =>
            {
                let scroll = if notes_focus {
                    &panel.review_notes_scroll
                } else {
                    &panel.evidence_scroll
                };
                let height = scroll.bounds().size.height;
                let limit = scroll.max_offset().y;
                let y = scroll.offset().y;
                let next = match event.keystroke.key.as_str() {
                    "up" => y + px(24.),
                    "down" => y - px(24.),
                    "pageup" => y + height,
                    "pagedown" => y - height,
                    "home" => px(0.),
                    _ => -limit,
                };
                scroll.set_offset(point(px(0.), next.clamp(-limit, px(0.))));
                c.notify();
            }
            "b" if unmodified && !event.is_held && list_focus => self.debug_pick(Pick::Mark, w, c),
            _ => return,
        }
        w.prevent_default();
        c.stop_propagation();
    }

    fn step_location_view(
        &self,
        panel: &Panel,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let location = panel.location.as_ref().filter(|item| {
            item.owns_focus(w) && self.location_current(item.source, &item.pin, &item.id, cx)
        })?;
        let (step, path) = match location.source {
            LocationSource::Result | LocationSource::Finding => {
                let raw = if location.source == LocationSource::Finding {
                    self.debug_finding_target(&location.pin, &location.result, cx)?
                } else {
                    self.debug_search_target(&location.pin, &location.result, cx)?
                };
                (
                    panel.steps.visible.get(raw)?,
                    panel.authored_path_from(raw)?,
                )
            }
            LocationSource::Designer => {
                let selected = panel.steps.designer_location.as_ref()?;
                (
                    &selected.step,
                    selected
                        .ancestors
                        .iter()
                        .map(|(node, branch)| (node, *branch))
                        .collect(),
                )
            }
        };
        let theme = self.theme();
        let label = |msg| self.locale.label(msg);
        let heading = label(Msg::Source("Step location", "Vị trí bước"));
        let back = label(Msg::Source("Back to results", "Về kết quả"));
        let identity = format!("{} · {}", step.title, step.id.as_str());
        let back_handle = location.back.clone();
        let mark = self.location_mark_paint(location, cx);
        let paints = [LocationDirection::Previous, LocationDirection::Next]
            .map(|direction| self.location_nav_paint(panel, location, direction, cx));
        let mut navigation = paints
            .iter()
            .flatten()
            .cloned()
            .map(|paint| self.location_nav_button(location, paint, cx))
            .collect::<Vec<_>>();
        let shortcuts = match (paints[0].is_some(), paints[1].is_some()) {
            (true, true) => "Control+F ArrowLeft ArrowRight",
            (true, false) => "Control+F ArrowLeft",
            (false, true) => "Control+F ArrowRight",
            (false, false) => "Control+F",
        };
        let back_button = button(
            theme,
            ElementId::from((ElementId::from(&back_handle), "debugger-location-back")),
        )
        .debug_selector(|| "debugger-location-back".into())
        .track_focus(&location.back)
        .aria_label(back)
        .flex_none()
        .child(back)
        .on_click(cx.listener(move |s, _, w, c| {
            s.close_step_location(&back_handle, w, c);
        }));
        if let Some(context) = self.finding_context_paint(location, cx) {
            navigation.push(self.finding_context_button(context, cx));
        }
        if let Some(finding) = &location.finding {
            let back = label(Msg::Source("Back to Problems", "Quay lại vấn đề"));
            let painted = finding.back.clone();
            let pressed = painted.clone();
            navigation.push(
                button(
                    theme,
                    ElementId::from((ElementId::from(&painted), "debugger-location-problems-back")),
                )
                .debug_selector(|| "debugger-location-problems-back".into())
                .track_focus(&finding.back)
                .aria_label(back)
                .px_2()
                .child(back)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, _: &gpui::MouseDownEvent, w, c| {
                        if !s.finding_return_current(&pressed, w, c) {
                            w.prevent_default();
                            c.stop_propagation();
                        }
                    }),
                )
                .on_click(cx.listener(move |s, click, w, c| {
                    if let gpui::ClickEvent::Keyboard(key) = click
                        && (key.bounds.size.width <= px(0.) || key.bounds.size.height <= px(0.))
                    {
                        return;
                    }
                    s.back_to_finding_problems(&painted, w, c);
                })),
            );
        }
        if let (Some(control), Some(paint)) = (
            &location.show_result,
            self.select_location_paint(location, cx),
        ) {
            let pressed = paint.clone();
            let text = label(Msg::Source("Show in Designer", "Hiện trong thiết kế"));
            let key = paint.clone();
            navigation.push(
                button(
                    theme,
                    ElementId::from((
                        ElementId::from(control),
                        format!(
                            "debugger-show-location-{}-{}-{}",
                            paint.epoch,
                            paint.origin.as_str(),
                            paint.target.as_str()
                        ),
                    )),
                )
                .debug_selector(|| "debugger-location-show-designer".into())
                .track_focus(control)
                .key_context("ActivateChoice")
                .aria_label(format!("{text} · {}", paint.target.as_str()))
                .px_2()
                .child(text)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, _: &gpui::MouseDownEvent, w, c| {
                        if s.show_location_current(&pressed, w, c).is_none() {
                            w.prevent_default();
                            c.stop_propagation();
                        }
                    }),
                )
                .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                    s.show_inspected_result(&key, w, c);
                }))
                .on_click(cx.listener(move |s, click, w, c| {
                    if let gpui::ClickEvent::Keyboard(key) = click
                        && (key.bounds.size.width <= px(0.) || key.bounds.size.height <= px(0.))
                    {
                        return;
                    }
                    s.show_inspected_result(&paint, w, c);
                })),
            );
        }
        if let (Some(control), Some(paint)) = (
            &location.select_result,
            self.select_location_paint(location, cx),
        ) {
            navigation.push(self.select_location_button(control, paint, cx));
        }
        let footer = crate::ui::dialog::footer()
            .child(back_button)
            .children(navigation);
        Some(
            div()
                .id("debugger-location")
                .debug_selector(|| "debugger-location".into())
                .role(Role::Dialog)
                .aria_label(heading)
                .flex()
                .flex_col()
                .gap_2()
                .w(px(630.))
                .max_w_full()
                .max_h_full()
                .p_2()
                .bg(rgb(theme.workspace))
                .border_1()
                .border_color(rgb(theme.control_outline))
                .rounded(px(metrics::DIALOG_RADIUS))
                .on_key_down(cx.listener(move |studio, event, window, cx| {
                    studio.step_location_keys(event, &paints, window, cx);
                }))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(heading))
                        .when_some(mark, |header, paint| {
                            let pressed = paint.clone();
                            let text = label(if paint.marked {
                                Msg::DebuggerClear
                            } else {
                                Msg::DebuggerSet
                            });
                            header.child(
                                button(
                                    theme,
                                    ElementId::from((
                                        ElementId::from(&paint.control),
                                        format!("debugger-location-mark-{}-{}-{}", paint.epoch, paint.id.as_str(), paint.marked),
                                    )),
                                )
                                .debug_selector(|| "debugger-location-mark-result".into())
                                .track_focus(&paint.control)
                                .aria_label(format!("{text} · {}", paint.id.as_str()))
                                .aria_toggled(toggled(paint.marked))
                                .px_2()
                                .child(text)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |s, _: &gpui::MouseDownEvent, w, c| {
                                        if !s.location_mark_current(&pressed, w, c) {
                                            w.prevent_default();
                                            c.stop_propagation();
                                        }
                                    }),
                                )
                                .on_click(cx.listener(move |s, click, w, c| {
                                    if let gpui::ClickEvent::Keyboard(key) = click
                                        && (key.bounds.size.width <= px(0.) || key.bounds.size.height <= px(0.))
                                    {
                                        return;
                                    }
                                    s.mark_inspected_result(&paint, w, c);
                                })),
                            )
                        }),
                )
                .child(
                    div()
                        .id("debugger-location-body")
                        .debug_selector(|| "debugger-location-body".into())
                        .role(Role::Group)
                        .aria_label(identity.clone())
                        .when(location.source == LocationSource::Result, |d| {
                            d.aria_keyshortcuts(shortcuts)
                        })
                        .track_focus(&location.body)
                        .focus_visible(move |style| theme.focus_ring(style))
                        .min_h_0()
                        .max_h(px(328.))
                        .overflow_y_scroll()
                        .track_scroll(&location.scroll)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .min_w_0()
                                .whitespace_normal()
                                .child(div().child(identity))
                                .when_some(
                                    location.finding.as_ref().filter(|_| location.result == location.id),
                                    |d, finding| {
                                    let heading = label(Msg::Source(
                                        "Selected finding",
                                        "Vấn đề đã chọn",
                                    ));
                                    let description = format!("{heading}: {}", finding.summary);
                                    d.child(
                                        div()
                                            .id("debugger-location-finding")
                                            .debug_selector(|| "debugger-location-finding".into())
                                            .role(Role::Group)
                                            .aria_label(description.clone())
                                            .child(description),
                                    )
                                })
                                .when_some(step.action_identity, |d, identity| {
                                    let id = identity.id;
                                    let text = format!(
                                        "{}: {id}",
                                        label(Msg::Source("Action ID", "ID hành động")),
                                    );
                                    d.child(
                                        div()
                                            .id("debugger-location-action-id")
                                            .debug_selector(|| "debugger-location-action-id".into())
                                            .role(Role::Group)
                                            .aria_label(text.clone())
                                            .aria_description(format!("{id}@{}", identity.version))
                                            .child(format!("{text}@{}", identity.version)),
                                    )
                                })
                                .when(!step.blank_text_inputs.is_empty(), |d| {
                                    let heading = label(Msg::Source(
                                        "Incomplete text setup",
                                        "Thiết lập văn bản còn thiếu",
                                    ));
                                    d.child(
                                        div()
                                            .id("debugger-location-text-guidance")
                                            .debug_selector(|| {
                                                "debugger-location-text-guidance".into()
                                            })
                                            .role(Role::Group)
                                            .aria_label(heading)
                                            .child(
                                                div()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(heading),
                                            )
                                            .children(step.blank_text_inputs.iter().copied().map(
                                                |field| {
                                                    let guidance =
                                                        file_form::required(field, self.locale);
                                                    div()
                                                        .id(ElementId::from((
                                                            ElementId::from(
                                                                "debugger-location-text-field",
                                                            ),
                                                            field.key(),
                                                        )))
                                                        .debug_selector(move || {
                                                            format!(
                                                                "debugger-location-text-field-{}",
                                                                field.key()
                                                            )
                                                        })
                                                        .role(Role::Group)
                                                        .aria_label(guidance)
                                                        .child(guidance)
                                                },
                                            )),
                                    )
                                })
                                .when_some(step.authored_if, |d, authored| {
                                    let condition = format!(
                                        "{}: {}",
                                        label(Msg::Source(
                                            "Condition in the draft",
                                            "Điều kiện trong bản nháp"
                                        )),
                                        label(if authored.condition {
                                            Msg::True
                                        } else {
                                            Msg::False
                                        }),
                                    );
                                    d.child(
                                        div()
                                            .id("debugger-location-if")
                                            .debug_selector(|| "debugger-location-if".into())
                                            .role(Role::Group)
                                            .aria_label(condition.clone())
                                            .child(
                                                div()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(condition),
                                            )
                                            .children(authored.arms().into_iter().map(
                                                |(branch, count, matches_literal)| {
                                                    let (id, title) = match branch {
                                                        Branch::Body => ("debugger-loop-body", Msg::Source("Loop body", "Thân vòng lặp")),
                                                        Branch::Then => (
                                                            "debugger-location-if-then",
                                                            Msg::ThenBranch,
                                                        ),
                                                        Branch::Else => (
                                                            "debugger-location-if-else",
                                                            Msg::ElseBranch,
                                                        ),
                                                        Branch::Try => (
                                                            "debugger-location-try",
                                                            crate::model::TRY_ARM,
                                                        ),
                                                        Branch::Catch => (
                                                            "debugger-location-catch",
                                                            crate::model::CATCH_ARM,
                                                        ),
                                                    };
                                                    let mut text = format!(
                                                        "{} · {}: {count}",
                                                        label(title),
                                                        label(Msg::Source(
                                                            "Direct steps",
                                                            "Bước trực tiếp"
                                                        )),
                                                    );
                                                    if matches_literal {
                                                        text.push_str(" · ");
                                                        text.push_str(label(Msg::Source(
                                                            "Matches the condition",
                                                            "Khớp điều kiện",
                                                        )));
                                                    }
                                                    div()
                                                        .id(id)
                                                        .debug_selector(move || id.into())
                                                        .role(Role::Group)
                                                        .aria_label(text.clone())
                                                        .child(text)
                                                },
                                            )),
                                    )
                                })
                                .when(!step.bindings.is_empty(), |d| {
                                    let heading = label(Msg::Source(
                                        "How each field gets its value",
                                        "Cách mỗi trường nhận giá trị",
                                    ));
                                    d.child(
                                        div()
                                            .id("debugger-location-bindings")
                                            .debug_selector(|| "debugger-location-bindings".into())
                                            .role(Role::Group)
                                            .aria_label(heading)
                                            .child(
                                                div()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(heading),
                                            )
                                            .children(step.bindings.iter().map(|field| {
                                                let direction = if field.output {
                                                    Msg::Source("Output", "Đầu ra")
                                                } else {
                                                    Msg::Source("Input", "Đầu vào")
                                                };
                                                let mode = match field.mode {
                                                    BindingMode::Literal => {
                                                        Msg::Source("Literal", "Giá trị trực tiếp")
                                                    }
                                                    BindingMode::VariableReference => Msg::Source(
                                                        "Data item reference",
                                                        "Tham chiếu mục dữ liệu",
                                                    ),
                                                    BindingMode::VariableDestination => {
                                                        Msg::Source(
                                                            "Data item destination",
                                                            "Mục dữ liệu đích",
                                                        )
                                                    }
                                                    BindingMode::NotSet => Msg::NotSet,
                                                };
                                                let text = format!(
                                                    "{} · {}: {}",
                                                    label(direction),
                                                    label(field.label),
                                                    label(mode)
                                                );
                                                // Some fields have the same key in both directions.
                                                let direction_id = if field.output {
                                                    "debugger-location-binding-output"
                                                } else {
                                                    "debugger-location-binding-input"
                                                };
                                                let key = field.key;
                                                div()
                                                    .id(ElementId::from((
                                                        ElementId::from(direction_id),
                                                        key,
                                                    )))
                                                    .debug_selector(move || {
                                                        format!("{direction_id}-{key}")
                                                    })
                                                    .role(Role::Group)
                                                    .aria_label(text.clone())
                                                    .child(text)
                                            })),
                                    )
                                })
                                .when(location.source == LocationSource::Designer, |d| {
                                    d.child(div().child(label(Msg::Source(
                                        "Selected in Designer · outside the browse/search list",
                                        "Đã chọn trong Thiết kế · ngoài danh sách duyệt/tìm kiếm",
                                    ))))
                                })
                                .child(div().child(label(Msg::DraftMain)))
                                .children(path.into_iter().enumerate().map(
                                    |(depth, (parent, branch))| {
                                        let arm = label(match branch {
                                            Branch::Body => Msg::Source("Loop body", "Thân vòng lặp"),
                                            Branch::Then => Msg::ThenBranch,
                                            Branch::Else => Msg::ElseBranch,
                                            Branch::Try => crate::model::TRY_ARM,
                                            Branch::Catch => crate::model::CATCH_ARM,
                                        });
                                        let text = format!(
                                            "{} · {} · {arm}",
                                            parent.title,
                                            parent.id.as_str()
                                        );
                                        div()
                                            .id(("debugger-location-branch", depth))
                                            .debug_selector(move || {
                                                format!("debugger-location-branch-{depth}")
                                            })
                                            .role(Role::Group)
                                            .aria_label(text.clone())
                                            .child(text)
                                            .when_some(parent.authored_if, |d, authored| {
                                                let value = label(if authored.condition { Msg::True } else { Msg::False });
                                                let relation = label(if authored.matches_arm(branch) {
                                                    Msg::Source("Matches this arm", "Khớp nhánh này")
                                                } else {
                                                    Msg::Source("Does not match this arm", "Không khớp nhánh này")
                                                });
                                                let note = format!(
                                                    "{}: {value} · {relation}",
                                                    label(Msg::Source("Condition in the draft", "Điều kiện trong bản nháp")),
                                                );
                                                d.child(
                                                    div()
                                                        .id(("debugger-location-arm-condition", depth))
                                                        .debug_selector(move || format!("debugger-location-arm-condition-{depth}"))
                                                        .role(Role::Group)
                                                        .aria_label(note.clone())
                                                        .text_color(rgb(theme.muted))
                                                        .child(note),
                                                )
                                            })
                                    },
                                )),
                        ),
                )
                .child(footer),
        )
    }

    pub(super) fn debugger_view(
        &self,
        panel: &Panel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let dialog = self
            .step_location_view(panel, window, cx)
            .unwrap_or_else(|| self.debugger_results(panel, window, cx));
        div()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p_1()
            .bg(rgb(theme.canvas))
            .text_color(rgb(theme.ink))
            .font_family(super::adaptive::FAMILY)
            .text_size(px(metrics::BODY))
            .line_height(px(18.))
            .on_mouse_down(MouseButton::Left, |_, w, c| {
                w.prevent_default();
                c.stop_propagation();
            })
            .child(dialog)
    }

    fn debugger_results(
        &self,
        panel: &Panel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let theme = self.theme();
        let locale = self.locale;
        let label = |key| locale.label(key);
        let draft = self.document.editable().filter(|d| panel.current(d));
        let current = draft.is_some();
        let designer_location = draft.and_then(|d| panel.designer_location(d, cx));
        let designer_target = draft.and_then(|d| panel.designer_filter_target(d, cx));
        let designer_previous = draft.and_then(|d| panel.designer_search_return(d, cx));
        // The host lens is sampled at paint, never copied to Panel. The draft
        // revision and run usually differ; never substitute one for the other.
        let observed = self
            .wave_k_observation
            .as_ref()
            .map(crate::wave_k_presentation::LabObservation::evidence);
        let attached = observed
            .as_ref()
            .is_some_and(|fact| fact.view != WaveKView::Detached);
        if !panel.observing
            && ((!current && !panel.close.is_focused(window))
                || (!attached && panel.evidence.is_focused(window)))
        {
            // The pinned list and action buttons disappear on invalidation.
            window.focus(&panel.close, cx);
        }
        let marked = |step: &Step| draft.is_some_and(|d| d.debugger_marks.1.contains(&step.id));
        let total = panel.steps.visible.len();
        let visible: Vec<_> = panel.visible_steps().collect();
        let matches = visible.len();
        let search = panel.draft_search();
        let compact_draft = current && search.is_some() && Self::compact(window);
        let condition_geometry = self.debugger_condition_geometry(window);
        let arm_ready = search.is_some_and(|s| s.ime_escape.is_none() && s.ready(cx));
        let marks_shortcut = search.is_some_and(|s| s.ime_escape.is_none() && s.ready(cx))
            && draft.is_some_and(|d| d.debugger_marks.0 == Some(d.document().revision()))
            && visible.iter().any(|(_, row)| row.action && marked(row));
        if let Some(search) = search.filter(|_| {
            current
                && (panel
                    .location
                    .as_ref()
                    .is_some_and(|p| p.owns_focus(window))
                    || (!compact_draft && panel.review_notes.is_focused(window))
                    || panel.retired_search_focus(window)
                    || (panel.recover_scope.is_focused(window) && panel.scope_recovery().is_none())
                    || (designer_location.is_none()
                        && panel.designer_location_button.is_focused(window))
                    || (designer_target.is_none()
                        && panel.designer_filter_button.is_focused(window))
                    || (designer_previous.is_none()
                        && panel.designer_back_button.is_focused(window))
                    || (!condition_geometry && panel.show_condition.is_focused(window))
                    || (!arm_ready
                        && (panel.then_child.is_focused(window)
                            || panel.else_child.is_focused(window)
                            || panel.parent_in_list.is_focused(window)
                            || panel.location_button.is_focused(window))))
        }) {
            window.focus(&search.input.focus_handle(cx), cx);
        }
        let page_pin = search.map(DraftSearch::pin);
        let rows = visible.into_iter().enumerate().map(|(position, (i, row))| {
            let context = if let Some((id, branch)) = &row.path {
                let arm = label(match branch {
                    Branch::Body => Msg::Source("Loop body", "Thân vòng lặp"),
                    Branch::Then => Msg::ThenBranch,
                    Branch::Else => Msg::ElseBranch,
                    Branch::Try => crate::model::TRY_ARM,
                    Branch::Catch => crate::model::CATCH_ARM,
                });
                format!("{id} · {arm}", id = id.as_str())
            } else {
                label(Msg::DraftMain).to_owned()
            };
            let title = format!("{:02} · {} · {}", i + 1, row.title, row.id.as_str());
            let is_marked = marked(row);
            let description = if is_marked {
                format!("{title} · {context} · {}", label(Msg::DebuggerMarked))
            } else {
                format!("{title} · {context}")
            };
            let pin = search.map(DraftSearch::pin);
            let id = row.id.clone();
            let element = pin.as_ref().map_or_else(
                || format!("debugger-step-{i}"),
                |pin| pin.element("debugger-step", &id),
            );
            div()
                .id(element)
                .debug_selector(move || format!("debugger-step-{i}"))
                .role(Role::ListBoxOption)
                .aria_label(description)
                .aria_selected(i == panel.selected)
                .aria_position_in_set(position)
                .when(i == panel.selected, |d| {
                    d.bg(rgb(theme.selection)).aria_active_descendant()
                })
                .flex_none()
                .p_1()
                .px_2()
                .border_b_1()
                .border_color(rgb(theme.border))
                .cursor_pointer()
                .on_click(cx.listener(move |s, _, w, c| {
                    let index = match &pin {
                        Some(pin) => s.debug_search_target(pin, &id, c),
                        None => Some(i),
                    };
                    if let Some(index) = index {
                        s.debug_move(index, w, c);
                    }
                }))
                .child(div().truncate().child(title))
                .child(
                    div()
                        .truncate()
                        .text_color(rgb(theme.muted))
                        .text_size(px(metrics::CAPTION))
                        .child(if is_marked {
                            format!("{context} · {}", label(Msg::DebuggerMarked))
                        } else {
                            context
                        }),
                )
        });
        let mut picks = panel.choices(current, attached);
        picks.retain(|pick| *pick != Pick::DesignerLocation || designer_location.is_some());
        if designer_target.is_some() {
            picks.push(Pick::FilterDesigner);
        }
        if designer_previous.is_some() {
            picks.push(Pick::BackDesignerSearch);
        }
        if !condition_geometry {
            picks.retain(|pick| *pick != Pick::ShowCondition);
        }
        if !arm_ready {
            picks
                .retain(|pick| !matches!(pick, Pick::Arm(_) | Pick::ParentInList | Pick::Location));
        }
        let choices = picks.into_iter().map(|pick| {
            let (id, text) = match pick {
                Pick::Close => (
                    "debugger-close",
                    label(if panel.from_live.is_some() {
                        Msg::DebuggerReturnLive
                    } else {
                        Msg::Close
                    }),
                ),
                Pick::Evidence => (
                    "debugger-evidence",
                    label(if panel.observing {
                        Msg::DebuggerDraftSteps
                    } else {
                        Msg::DebuggerEvidenceView
                    }),
                ),
                Pick::Show => ("debugger-show-step", label(Msg::DebuggerShow)),
                Pick::ShowCondition => (
                    "debugger-show-condition",
                    label(if panel.in_loop() {
                        Msg::Source("Show enclosing loop", "Hiện vòng lặp chứa bước")
                    } else {
                        Msg::DraftRevealCondition
                    }),
                ),
                Pick::Location => (
                    "debugger-step-location",
                    label(Msg::Source("Step location", "Vị trí bước")),
                ),
                Pick::BackDesignerSearch => (
                    "debugger-back-designer-search",
                    label(Msg::Source(
                        "Back to previous search",
                        "Quay lại tìm kiếm trước",
                    )),
                ),
                Pick::FilterDesigner => (
                    "debugger-filter-designer",
                    label(Msg::Source(
                        "Filter to Designer step",
                        "Lọc theo bước trong Thiết kế",
                    )),
                ),
                Pick::DesignerLocation => (
                    "debugger-designer-location",
                    label(Msg::Source(
                        "Inspect Designer selection",
                        "Xem bước đã chọn trong Thiết kế",
                    )),
                ),
                Pick::Arm(Branch::Body) => (
                    "debugger-body-child",
                    label(Msg::Source("Loop body", "Thân vòng lặp")),
                ),
                Pick::Arm(Branch::Then) => ("debugger-then-child", label(Msg::ThenBranch)),
                Pick::Arm(Branch::Else) => ("debugger-else-child", label(Msg::ElseBranch)),
                Pick::Arm(Branch::Try) => ("debugger-try-child", label(crate::model::TRY_ARM)),
                Pick::Arm(Branch::Catch) => {
                    ("debugger-catch-child", label(crate::model::CATCH_ARM))
                }
                Pick::ParentInList => (
                    "debugger-parent-in-list",
                    label(if panel.in_loop() {
                        Msg::Source("Parent loop in list", "Vòng lặp cha trong danh sách")
                    } else {
                        Msg::Source("Parent If in list", "If cha trong danh sách")
                    }),
                ),
                Pick::Mark => (
                    "debugger-mark",
                    if panel.row().is_some_and(marked) {
                        label(Msg::DebuggerClear)
                    } else {
                        label(Msg::DebuggerSet)
                    },
                ),
                Pick::Variables => ("debugger-variables", label(Msg::DebuggerVariables)),
                Pick::Check => ("debugger-check", label(Msg::TestDraft)),
            };
            let source = match pick {
                Pick::Location => Some(LocationSource::Result),
                Pick::DesignerLocation => Some(LocationSource::Designer),
                _ => None,
            };
            let target = if pick == Pick::BackDesignerSearch {
                designer_previous.map(|receipt| (receipt.post.clone(), receipt.designer.clone()))
            } else if pick == Pick::FilterDesigner {
                search
                    .zip(designer_target)
                    .map(|(search, (_, id))| (search.pin(), id.clone()))
            } else if pick == Pick::DesignerLocation {
                search
                    .zip(designer_location)
                    .map(|(search, selection)| (search.pin(), selection.step.id.clone()))
            } else if matches!(
                pick,
                Pick::Show | Pick::ShowCondition | Pick::Mark | Pick::Location
            ) {
                search
                    .zip(panel.row())
                    .map(|(search, row)| (search.pin(), row.id.clone()))
            } else {
                None
            };
            let parent = if pick == Pick::ShowCondition {
                panel.controlling_if().cloned()
            } else {
                None
            };
            let arm_target = match pick {
                Pick::Arm(arm) => panel.arm_target(arm),
                Pick::ParentInList => panel.parent_target(),
                _ => None,
            };
            let check_pin = (pick == Pick::Check)
                .then(|| search.map(DraftSearch::pin))
                .flatten();
            let location_epoch = panel.location_epoch;
            let element = if let Some(pin) = &check_pin {
                ElementId::from((
                    ElementId::from(&panel.check),
                    pin.element(id, draft.expect("current Draft Review").document().id()),
                ))
            } else if source.is_some() {
                target.as_ref().map_or_else(
                    || id.into(),
                    |(pin, step)| {
                        ElementId::from((
                            ElementId::from(pin.element(id, step)),
                            format!("location-{location_epoch}"),
                        ))
                    },
                )
            } else if let Some(arm) = &arm_target {
                ElementId::from((
                    ElementId::from(arm.pin.element(id, arm.origin())),
                    arm.destination().as_str().to_owned(),
                ))
            } else {
                target
                    .as_ref()
                    .map_or_else(|| id.into(), |(pin, step)| pin.element(id, step).into())
            };
            let name =
                if let Some((_, id)) = target.as_ref().filter(|_| pick == Pick::FilterDesigner) {
                    format!("{text} · {}", id.as_str()).into()
                } else {
                    arm_target.as_ref().map_or_else(
                        || SharedString::from(text),
                        |arm| format!("{text} · {}", arm.destination().as_str()).into(),
                    )
                };
            button(theme, element)
                .debug_selector(move || id.into())
                .track_focus(panel.handle(pick))
                .aria_label(name)
                .when(pick == Pick::Mark, |d| d.aria_keyshortcuts("B"))
                .px_2()
                .py_1()
                .h_auto()
                .min_h(px(metrics::BUTTON))
                .max_w_full()
                .child(div().min_w_0().child(text))
                .when_some(arm_target.clone(), |button, target| {
                    button.capture_any_mouse_down(cx.listener(
                        move |s, event: &gpui::MouseDownEvent, w, c| {
                            // Refuse old paint before GPUI's bubble handlers
                            // store a pending press or take focus from Search.
                            if event.button == MouseButton::Left
                                && s.debugger_arm_index(&target, w, c).is_none()
                            {
                                w.prevent_default();
                                c.stop_propagation();
                            }
                        },
                    ))
                })
                .when_some(source.zip(target.clone()), |button, (source, (pin, id))| {
                    button.capture_any_mouse_down(cx.listener(
                        move |s, event: &gpui::MouseDownEvent, w, c| {
                            if event.button == MouseButton::Left
                                && !s.can_open_location(source, &pin, &id, location_epoch, w, c)
                            {
                                w.prevent_default();
                                c.stop_propagation();
                            }
                        },
                    ))
                })
                .when_some(check_pin.clone(), |button, pin| {
                    button.capture_any_mouse_down(cx.listener(
                        move |s, event: &gpui::MouseDownEvent, w, c| {
                            if event.button == MouseButton::Left
                                && !s.review_check_current(&pin, w, c)
                            {
                                w.prevent_default();
                                c.stop_propagation();
                            }
                        },
                    ))
                })
                .when_some(
                    target.clone().filter(|_| pick == Pick::FilterDesigner),
                    |button, (pin, id)| {
                        button.capture_any_mouse_down(cx.listener(
                            move |s, event: &gpui::MouseDownEvent, w, c| {
                                if event.button == MouseButton::Left
                                    && s.designer_filter_current(&pin, &id, w, c).is_none()
                                {
                                    w.prevent_default();
                                    c.stop_propagation();
                                }
                            },
                        ))
                    },
                )
                .when_some(
                    target.clone().filter(|_| pick == Pick::BackDesignerSearch),
                    |button, (pin, id)| {
                        button.capture_any_mouse_down(cx.listener(
                            move |s, event: &gpui::MouseDownEvent, w, c| {
                                if event.button == MouseButton::Left
                                    && !s.designer_back_current(&pin, &id, w, c)
                                {
                                    w.prevent_default();
                                    c.stop_propagation();
                                }
                            },
                        ))
                    },
                )
                .on_click(cx.listener(move |s, click, w, c| {
                    if pick == Pick::BackDesignerSearch {
                        if let gpui::ClickEvent::Keyboard(key) = click
                            && (key.bounds.size.width <= px(0.) || key.bounds.size.height <= px(0.))
                        {
                            return;
                        }
                        if let Some((pin, id)) = &target {
                            s.back_to_designer_search(pin, id, w, c);
                        }
                        return;
                    }
                    if pick == Pick::FilterDesigner {
                        if let gpui::ClickEvent::Keyboard(key) = click
                            && (key.bounds.size.width <= px(0.) || key.bounds.size.height <= px(0.))
                        {
                            return;
                        }
                        if let Some((pin, id)) = &target {
                            s.filter_to_designer_step(pin, id, w, c);
                        }
                        return;
                    }
                    if let Some(pin) = &check_pin {
                        if let gpui::ClickEvent::Keyboard(key) = click
                            && (key.bounds.size.width <= px(0.) || key.bounds.size.height <= px(0.))
                        {
                            return;
                        }
                        s.check_from_review(pin, w, c);
                        return;
                    }
                    if let Some(source) = source {
                        if let gpui::ClickEvent::Keyboard(key) = click
                            && (key.bounds.size.width <= px(0.) || key.bounds.size.height <= px(0.))
                        {
                            return;
                        }
                        if let Some((pin, id)) = &target {
                            if source == LocationSource::Result {
                                s.open_step_location(pin, id, location_epoch, w, c);
                            } else if s.can_open_location(source, pin, id, location_epoch, w, c) {
                                s.mount_step_location(source, pin, id, w, c);
                            }
                        }
                        return;
                    }
                    if let Some(target) = &arm_target {
                        if let gpui::ClickEvent::Keyboard(key) = click
                            && (key.bounds.size.width <= px(0.) || key.bounds.size.height <= px(0.))
                        {
                            return;
                        }
                        s.move_debugger_arm(target, w, c);
                        return;
                    }
                    if pick == Pick::ShowCondition {
                        if let gpui::ClickEvent::Keyboard(key) = click
                            && (key.bounds.size.width <= px(0.) || key.bounds.size.height <= px(0.))
                        {
                            return;
                        }
                        if let (Some((pin, child)), Some(parent)) = (&target, &parent) {
                            s.show_debugger_controlling_if(pin, child, parent, w, c);
                        }
                        return;
                    }
                    if let Some((pin, id)) = &target
                        && !s.debug_search_target(pin, id, c).is_some_and(|i| {
                            s.debugger.as_ref().is_some_and(|panel| panel.selected == i)
                        })
                    {
                        return;
                    }
                    s.debug_pick(pick, w, c);
                }))
        });
        // In a compact Draft Review, bound the explanatory content
        // independently. It must not drive the action row below the window
        // or consume the focused results scroller's entire height.
        let mut notes = Vec::new();
        if !panel.observing && !attached {
            notes.push(
                div()
                    .flex_none()
                    .text_color(rgb(theme.muted))
                    .text_size(px(metrics::CAPTION))
                    .child(label(Msg::DebuggerRuntimeUnavailable))
                    .into_any_element(),
            );
        }
        if !panel.observing
            && let Some(draft) = draft
        {
            let mut context = format!(
                "{} · r{} · {}/{} · {}: {}",
                label(Msg::DebuggerDraftSteps),
                draft.document().revision(),
                total,
                panel.steps.total,
                label(Msg::DebuggerDeclared),
                draft.document().variables().len()
            );
            if search.is_some() && panel.steps.total > total {
                context.push_str(" · ");
                context.push_str(label(Msg::Source(
                    "Browse/search covers the first",
                    "Duyệt/tìm kiếm chỉ trong số bước đầu:",
                )));
                context.push_str(&format!(" {total}"));
            }
            notes.push(
                div()
                    .flex_none()
                    .text_size(px(metrics::CAPTION))
                    .child(context)
                    .into_any_element(),
            );
            notes.push(
                div()
                    .flex_none()
                    .text_color(rgb(theme.muted))
                    .text_size(px(metrics::CAPTION))
                    .child(label(Msg::DebuggerMarkScope))
                    .into_any_element(),
            );
            if marks_shortcut {
                notes.push(
                    div()
                        .id("debugger-mark-shortcuts")
                        .debug_selector(|| "debugger-mark-shortcuts".into())
                        .flex_none()
                        .text_color(rgb(theme.muted))
                        .text_size(px(metrics::CAPTION))
                        .child(format!(
                            "{} · {}",
                            label(Msg::DebuggerMarked),
                            label(Msg::Source(
                                "F3: next · Shift+F3: previous",
                                "F3: kế tiếp · Shift+F3: trước đó",
                            ))
                        ))
                        .into_any_element(),
                );
            }
        }
        let notes = if compact_draft {
            vec![
                div()
                    .id("debugger-review-notes")
                    .debug_selector(|| "debugger-review-notes".into())
                    .role(Role::Group)
                    .aria_label(label(Msg::Source(
                        "Draft Review notes",
                        "Ghi chú xem xét bản nháp",
                    )))
                    .aria_keyshortcuts("PageUp PageDown Home End")
                    .track_focus(&panel.review_notes)
                    .focus_visible(move |style| theme.focus_ring(style))
                    .track_scroll(&panel.review_notes_scroll)
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap_1()
                    .min_h_0()
                    .max_h(px(58.))
                    .overflow_y_scroll()
                    .children(notes)
                    .into_any_element(),
            ]
        } else {
            notes
        };
        div()
            .id("debugger-review")
            .debug_selector(|| "debugger-review".into())
            .role(Role::Dialog)
            .aria_label(label(Msg::DebuggerReview))
            .when(current && !panel.observing && search.is_some(), |d| {
                d.aria_keyshortcuts("Control+F")
            })
            .flex()
            .flex_col()
            .gap_1()
            .w(px(630.))
            .max_w_full()
            .max_h_full()
            .when(compact_draft, |d| d.h_full().min_h_0())
            .p_2()
            .bg(rgb(theme.workspace))
            .border_1()
            .border_color(rgb(theme.control_outline))
            .rounded(px(metrics::DIALOG_RADIUS))
            .capture_key_down(cx.listener(Self::capture_debugger_escape))
            .on_key_down(cx.listener(Self::debugger_keys))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label(if panel.observing {
                        Msg::DebuggerSessionDetails
                    } else {
                        Msg::DebuggerReview
                    })),
            )
            .children(notes)
            .when(panel.observing, |d| {
                d.child(
                    div()
                        .id("debugger-evidence-body")
                        .aria_label(label(Msg::DebuggerEvidenceTitle))
                        .track_focus(&panel.evidence_body)
                        .focus_visible(move |style| theme.focus_ring(style))
                        .min_h_0()
                        .max_h(px(372.))
                        .overflow_y_scroll()
                        .track_scroll(&panel.evidence_scroll)
                        // The stand-in lab has no trusted owner HistoryView;
                        // do not turn the current operation into a history row.
                        .child(observation::card(observed.as_ref(), None, locale, theme)),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(label(Msg::DebuggerEvidenceNoFrame)),
                )
            })
            .when(!panel.observing && current, |d| {
                let draft = draft.expect("current draft");
                d.when_some(search, |d, search| {
                    let name = label(Msg::Source(
                        "Search steps by title, step ID or Action ID",
                        "Tìm bước theo tên, ID bước hoặc ID hành động",
                    ));
                    let hint = label(Msg::Source(
                        "Ctrl+F · Title, step ID or Action ID",
                        "Ctrl+F · Tên, ID bước hoặc ID hành động",
                    ));
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .flex_none()
                            .child(
                                div()
                                    .id("debugger-search")
                                    .debug_selector(|| "debugger-search".into())
                                    .flex_1()
                                    .min_w_0()
                                    .child(ui::SearchField {
                                        state: search.input.clone(),
                                        id: "lensweft.debugger.draft-search",
                                        label: name,
                                        placeholder: hint,
                                        icon: None,
                                        quiet: false,
                                    }),
                            )
                            .when(
                                !search.query.is_empty()
                                    && search.ime_escape.is_none()
                                    && search.ready(cx),
                                |row| {
                                    let pin = search.pin();
                                    let down = pin.clone();
                                    let text = label(Msg::Source("Clear search", "Xóa tìm kiếm"));
                                    row.child(
                                        button(
                                            theme,
                                            pin.element(
                                                "debugger-clear-search",
                                                draft.document().id(),
                                            ),
                                        )
                                        .debug_selector(|| "debugger-clear-search".into())
                                        .track_focus(&panel.clear_search)
                                        .aria_label(text)
                                        .px_2()
                                        .text_size(px(metrics::CAPTION))
                                        .child(text)
                                        .capture_any_mouse_down(cx.listener(
                                            move |studio, event: &gpui::MouseDownEvent, w, c| {
                                                if event.button == MouseButton::Left
                                                    && !studio.debugger_clear_current(&down, w, c)
                                                {
                                                    w.prevent_default();
                                                    c.stop_propagation();
                                                }
                                            },
                                        ))
                                        .on_click(
                                            cx.listener(move |studio, _, w, c| {
                                                studio.clear_debugger_search(&pin, w, c)
                                            }),
                                        ),
                                    )
                                },
                            )
                            .when(panel.mark_filter_available(draft), |row| {
                                let pin = search.pin();
                                let active = search.marked_rows.is_some();
                                let text = label(Msg::Source("Marked only", "Chỉ hiện điểm dừng"));
                                row.child(
                                    button(
                                        theme,
                                        pin.element("debugger-mark-filter", draft.document().id()),
                                    )
                                    .debug_selector(|| "debugger-mark-filter".into())
                                    .track_focus(&panel.mark_filter)
                                    .aria_label(text)
                                    .aria_toggled(toggled(active))
                                    .when(active, |d| d.bg(rgb(theme.selection)))
                                    .px_2()
                                    .text_size(px(metrics::CAPTION))
                                    .child(text)
                                    .on_click(cx.listener(
                                        move |studio, _, w, c| {
                                            studio.toggle_debugger_mark_filter(&pin, w, c);
                                        },
                                    )),
                                )
                            }),
                    )
                })
                .child(
                    div()
                        .id("debugger-steps")
                        .debug_selector(|| "debugger-steps".into())
                        .role(Role::ListBox)
                        .aria_label(label(Msg::DebuggerDraftSteps))
                        .aria_size_of_set(matches)
                        .when(matches > 0, |d| d.track_focus(&panel.list))
                        .when(marks_shortcut, |d| d.aria_keyshortcuts("F3 Shift+F3"))
                        .when_some(page_pin, |d, pin| {
                            d.on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
                                if event.keystroke.key == "f3" {
                                    s.debugger_mark_key(&pin, event, w, c);
                                } else {
                                    s.debugger_page_key(&pin, event, w, c);
                                }
                            }))
                        })
                        .focus_visible(move |style| theme.focus_ring(style))
                        .min_h_0()
                        .overflow_y_scroll()
                        .max_h(px(328.))
                        .when(compact_draft, |d| d.flex_1())
                        .track_scroll(&panel.scroll)
                        .when(matches == 0, |d| {
                            let message = label(if total == 0 {
                                Msg::DebuggerEmpty
                            } else if search.is_some_and(|s| s.marked_rows.is_some()) {
                                Msg::Source(
                                    "No matching marked steps",
                                    "Không tìm thấy bước đã đánh dấu phù hợp",
                                )
                            } else if search.is_some() && panel.steps.total > total {
                                Msg::Source(
                                    "No matching steps in the browse list",
                                    "Không có bước phù hợp trong danh sách duyệt",
                                )
                            } else {
                                Msg::Source(
                                    "No matching draft steps",
                                    "Không tìm thấy bước nào trong bản nháp",
                                )
                            });
                            d.child(
                                div()
                                    .id("debugger-search-empty")
                                    .p_2()
                                    .role(Role::Status)
                                    .aria_label(message)
                                    .child(message),
                            )
                            .when_some(
                                search.filter(|s| {
                                    s.ime_escape.is_none()
                                        && s.ready(cx)
                                        && panel.scope_recovery().is_some()
                                }),
                                |results, search| {
                                    let pin = search.pin();
                                    let down = pin.clone();
                                    let text = label(Msg::Source(
                                        "Show all matching steps",
                                        "Hiện mọi bước phù hợp",
                                    ));
                                    results.child(
                                        button(
                                            theme,
                                            pin.element(
                                                "debugger-recover-scope",
                                                draft.document().id(),
                                            ),
                                        )
                                        .debug_selector(|| "debugger-recover-scope".into())
                                        .track_focus(&panel.recover_scope)
                                        .aria_label(text)
                                        .px_2()
                                        .text_size(px(metrics::CAPTION))
                                        .child(text)
                                        .capture_any_mouse_down(cx.listener(
                                            move |studio, event: &gpui::MouseDownEvent, w, c| {
                                                if event.button == MouseButton::Left
                                                    && studio
                                                        .scope_recovery_target(&down, w, c)
                                                        .is_none()
                                                {
                                                    w.prevent_default();
                                                    c.stop_propagation();
                                                }
                                            },
                                        ))
                                        .on_click(
                                            cx.listener(move |studio, _, w, c| {
                                                studio.recover_debugger_scope(&pin, w, c)
                                            }),
                                        ),
                                    )
                                },
                            )
                        })
                        .children(rows),
                )
            })
            .when(!panel.observing && !current, |d| {
                d.child(
                    div()
                        .id("debugger-stale")
                        .role(Role::Alert)
                        .child(label(Msg::DebuggerStale)),
                )
            })
            .child(crate::ui::dialog::footer().children(choices))
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "debugger_test.rs"]
mod tests;

#[cfg(all(test, target_os = "linux"))]
mod search_tests {
    use super::*;
    use gpui::{Keystroke, TestAppContext, VisualTestContext};

    fn repaint(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
    }

    fn route_request(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/route-request.lwflow");
        cx.simulate_keystrokes("ctrl-o");
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| Some(vec![path]));
        repaint(cx);
        (studio, cx)
    }

    #[cfg(debug_assertions)]
    fn tab_to_review_control(
        studio: &Entity<Studio>,
        cx: &mut VisualTestContext,
        key: &str,
        name: &str,
        target: impl Fn(&Panel, &App) -> FocusHandle,
    ) {
        let read_focus = |cx: &mut VisualTestContext| {
            cx.update(|w, c| {
                let panel = studio
                    .read(c)
                    .debugger
                    .as_ref()
                    .expect("mounted Draft Review");
                let target = target(panel, c);
                assert!(
                    target.is_rendered(w),
                    "{name} must be rendered in Draft Review"
                );
                (
                    w.focused(c).expect("Draft Review has keyboard focus"),
                    target.is_focused(w),
                )
            })
        };
        let (start, reached) = read_focus(cx);
        assert!(!reached, "must reach {name} using keyboard traversal");
        let mut visited = vec![start];
        // Bound a traversal even if the mounted controls unexpectedly change.
        for _ in 0..24 {
            cx.simulate_keystrokes(key);
            let (focused, reached) = read_focus(cx);
            if reached {
                return;
            }
            assert!(
                !visited.contains(&focused),
                "focus cycled without reaching {name}"
            );
            visited.push(focused);
        }
        panic!("keyboard traversal did not reach {name}");
    }

    fn open_review(cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("ctrl-k");
        repaint(cx);
        cx.simulate_input("view.debugger");
        repaint(cx);
        cx.simulate_keystrokes("enter");
        repaint(cx);
    }

    fn query(cx: &mut VisualTestContext, value: &str) {
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(value);
        repaint(cx);
    }

    #[gpui::test]
    fn ready_draft_check_back_restores_review_context_without_simulating(cx: &mut TestAppContext) {
        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        for (locale, compact) in [(Locale::En, false), (Locale::Vi, true)] {
            cx.simulate_resize(if compact {
                size(px(640.), px(430.))
            } else {
                size(px(1320.), px(820.))
            });
            studio.update(cx, |s, c| {
                s.locale = locale;
                s.apply_theme(compact, c);
                c.notify();
            });
            open_review(cx);
            cx.simulate_keystrokes("ctrl-f");
            repaint(cx);
            query(cx, "accepted");
            cx.simulate_keystrokes("tab end");
            repaint(cx);
            let snapshot = |s: &Studio, c: &App| {
                let panel = s.debugger.as_ref().expect("Review restored");
                let search = panel.draft_search().unwrap();
                let draft = s.document.editable().unwrap();
                (
                    search.input.entity_id(),
                    search.input.read(c).value().to_owned(),
                    panel.row().unwrap().id.clone(),
                    panel.scroll.offset(),
                    draft.workflow_bytes(),
                    draft.selected.clone(),
                    draft.editor().history_state(),
                )
            };
            let before = studio.read_with(cx, snapshot);
            assert_eq!(before.1, "accepted");
            assert_eq!(before.2.as_str(), "accepted");

            let check = cx.debug_bounds("debugger-check").unwrap();
            cx.simulate_click(check.center(), Modifiers::default());
            repaint(cx);
            assert!(cx.debug_bounds("debugger-review").is_none());
            studio.read_with(cx, |s, _| assert!(s.draft_check_ready_for_test()));
            if compact {
                cx.simulate_keystrokes("escape");
            } else {
                let back = cx.debug_bounds("test-back").unwrap();
                cx.simulate_click(back.center(), Modifiers::default());
            }
            repaint(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.test_panel.is_none());
                assert!(s.debugger.as_ref().unwrap().check.is_focused(w));
                assert_eq!(snapshot(s, c), before);
            });
            cx.simulate_keystrokes("escape");
            repaint(cx);
            assert!(cx.debug_bounds("debugger-review").is_none());
        }
    }

    #[gpui::test]
    fn draft_review_search_shortcut_returns_from_result_details_without_changing_results(
        cx: &mut TestAppContext,
    ) {
        let (studio, cx) = route_request(cx);
        cx.simulate_resize(size(px(640.), px(430.)));
        open_review(cx);
        let snapshot = |s: &Studio, _: &App| {
            let p = s.debugger.as_ref().unwrap();
            let d = s.document.editable().unwrap();
            (
                p.draft_search().unwrap().query.clone(),
                p.row().unwrap().id.clone(),
                p.scroll.offset(),
                d.workflow_bytes(),
                d.selected.clone(),
                d.editor().history_state(),
            )
        };
        let before = studio.read_with(cx, snapshot);
        let detail = cx.debug_bounds("debugger-step-location").unwrap();
        cx.simulate_click(detail.center(), Modifiers::default());
        repaint(cx);
        assert!(cx.debug_bounds("debugger-location-body").is_some());
        cx.simulate_keystrokes("ctrl-f");
        repaint(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let p = s.debugger.as_ref().unwrap();
            assert!(p.location.is_none(), "Ctrl+F returns from result details");
            let search = p.draft_search().unwrap().input.focus_handle(c);
            assert!(search.is_rendered(w) && search.is_focused(w));
            assert_eq!(snapshot(s, c), before);
        });
    }

    #[gpui::test]
    fn draft_review_empty_search_recovers_without_showing_a_step(cx: &mut TestAppContext) {
        let (studio, cx) = route_request(cx);
        cx.simulate_resize(size(px(640.), px(430.)));
        open_review(cx);
        cx.simulate_keystrokes("shift-tab");
        repaint(cx);
        let before = cx.update(|w, c| {
            let s = studio.read(c);
            assert!(
                s.debugger
                    .as_ref()
                    .unwrap()
                    .draft_search()
                    .unwrap()
                    .input
                    .focus_handle(c)
                    .is_focused(w)
            );
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected.clone(),
            )
        });
        query(cx, "no-such-authored-step");
        assert!(
            cx.debug_bounds("debugger-clear-search").is_some(),
            "REVIEW_NO_MATCH_CLEAR: a no-match result must expose an explicit clear route"
        );
        query(cx, "different-unmatched-query");
        cx.simulate_keystrokes("tab enter");
        repaint(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let p = s
                .debugger
                .as_ref()
                .expect("clear must not leave Draft Review");
            let search = p.draft_search().unwrap();
            assert!(search.query.is_empty());
            assert!(search.input.focus_handle(c).is_focused(w));
            assert!(p.visible_steps().next().is_some());
            assert!(s.property.is_none());
            let d = s.document.editable().unwrap();
            assert_eq!(
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone()
                ),
                before
            );
        });
    }

    #[gpui::test]
    fn draft_review_clears_matching_search_without_losing_selected_authored_step(
        app: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};
        app.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        for (locale, width, height) in [(Locale::En, 1320., 820.), (Locale::Vi, 352., 320.)] {
            let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let mut wire: Value =
                serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
            wire["body"] = (0..72).map(|i| json!({
                "id": format!("clear_{i:02}"),"kind":"action","action":"system.log","version":1,
                "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":"synthetic"}}},
                "outputs":{}
            })).collect::<Vec<_>>().into();
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("editable authored review fixture")
            };
            cx.simulate_resize(size(px(width), px(height)));
            cx.simulate_accessibility_activation();
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(
                    Document::Editable(Box::new(Draft::new(workflow))),
                    "Fixture",
                    w,
                    c,
                );
                w.activate_window();
            });
            repaint(cx);
            open_review(cx);
            cx.simulate_keystrokes("ctrl-f");
            repaint(cx);
            query(cx, "clear_71");
            cx.simulate_keystrokes("tab end");
            repaint(cx);
            let before = studio.read_with(cx, |s, _| {
                let p = s.debugger.as_ref().unwrap();
                let d = s.document.editable().unwrap();
                assert_eq!(p.row().unwrap().id.as_str(), "clear_71");
                (
                    p.selected,
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone(),
                )
            });
            let clear = cx
                .debug_bounds("debugger-clear-search")
                .expect("DRAFT_REVIEW_MATCHING_QUERY_CANNOT_CLEAR");
            assert!(
                cx.debug_bounds("debugger-review")
                    .unwrap()
                    .contains(&clear.center())
            );
            if locale == Locale::En {
                cx.simulate_click(clear.center(), Default::default());
            } else {
                let mut found = false;
                for _ in 0..24 {
                    cx.simulate_keystrokes("tab");
                    repaint(cx);
                    found = cx.update(|w, c| {
                        studio
                            .read(c)
                            .debugger
                            .as_ref()
                            .unwrap()
                            .clear_search
                            .is_focused(w)
                    });
                    if found {
                        break;
                    }
                }
                assert!(found, "Clear must be keyboard reachable");
                cx.simulate_keystrokes("enter");
            }
            repaint(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.debugger.as_ref().unwrap();
                let d = s.document.editable().unwrap();
                let search = p.draft_search().unwrap();
                assert!(search.query.is_empty() && search.input.focus_handle(c).is_focused(w));
                assert_eq!(p.selected, before.0);
                assert_eq!(p.row().unwrap().id.as_str(), "clear_71");
                assert_eq!(p.visible_steps().count(), 72);
                let mut row = p
                    .scroll
                    .bounds_for_item(p.display_index(p.selected).unwrap())
                    .unwrap();
                row.origin += p.scroll.offset();
                assert!(row.intersects(&p.scroll.bounds()));
                assert_eq!(d.workflow_bytes(), before.1);
                assert_eq!(d.editor().history_state(), before.2);
                assert_eq!(d.selected, before.3);
            });
        }
    }

    #[gpui::test]
    fn draft_review_empty_search_recovers_on_the_same_in_memory_sample(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let OpenedWorkflow::Editable(workflow) =
            decode(include_bytes!("../samples/route-request.lwflow")).unwrap()
        else {
            panic!("SETUP: editable in-memory route-request fixture");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "In-memory route request fixture",
                w,
                c,
            );
        });
        repaint(cx);
        cx.simulate_resize(size(px(640.), px(430.)));
        open_review(cx);
        cx.simulate_keystrokes("shift-tab");
        repaint(cx);
        let before = cx.update(|w, c| {
            let s = studio.read(c);
            assert!(
                s.debugger
                    .as_ref()
                    .unwrap()
                    .draft_search()
                    .unwrap()
                    .input
                    .focus_handle(c)
                    .is_focused(w)
            );
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected.clone(),
            )
        });
        query(cx, "no-such-authored-step");
        assert!(
            cx.debug_bounds("debugger-clear-search").is_some(),
            "REVIEW_NO_MATCH_CLEAR: a no-match result must expose an explicit clear route"
        );
        query(cx, "different-unmatched-query");
        cx.simulate_keystrokes("tab enter");
        repaint(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let p = s
                .debugger
                .as_ref()
                .expect("clear must not leave Draft Review");
            let search = p.draft_search().unwrap();
            assert!(search.query.is_empty());
            assert!(search.input.focus_handle(c).is_focused(w));
            assert!(p.visible_steps().next().is_some());
            assert!(s.property.is_none());
            let d = s.document.editable().unwrap();
            assert_eq!(
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone()
                ),
                before
            );
        });
    }

    #[gpui::test]
    fn draft_review_recovers_exact_match_outside_marked_scope(cx: &mut TestAppContext) {
        for (locale, compact) in [(Locale::En, false), (Locale::Vi, true)] {
            let (studio, cx) = route_request(cx);
            cx.simulate_resize(if compact {
                size(px(640.), px(430.))
            } else {
                size(px(1320.), px(820.))
            });
            studio.update(cx, |s, c| {
                s.locale = locale;
                s.apply_theme(compact, c);
                c.notify();
            });
            open_review(cx);
            cx.simulate_keystrokes("shift-tab");
            query(cx, "ready_for_review");
            cx.simulate_keystrokes("tab home b");
            repaint(cx);
            let mark_filter = cx.debug_bounds("debugger-mark-filter").unwrap();
            cx.simulate_click(mark_filter.center(), Modifiers::default());
            repaint(cx);
            let snapshot = |s: &Studio, _: &App| {
                let d = s.document.editable().unwrap();
                (
                    d.debugger_marks.1.clone(),
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone(),
                )
            };
            let before = studio.read_with(cx, snapshot);
            assert!(before.0.contains(&Id::new("ready_for_review").unwrap()));
            cx.simulate_keystrokes("ctrl-f");
            query(cx, "missing_attachment");
            studio.read_with(cx, |s, _| {
                let p = s.debugger.as_ref().unwrap();
                assert!(p.draft_search().unwrap().marked_rows.is_some());
                assert!(p.visible_steps().next().is_none());
            });
            let recover = cx
                .debug_bounds("debugger-recover-scope")
                .expect("visible exact search recovery");
            let list = cx.debug_bounds("debugger-steps").unwrap();
            assert!(list.contains(&recover.center()));
            if compact {
                cx.simulate_keystrokes("tab tab enter");
            } else {
                cx.simulate_click(recover.center(), Modifiers::default());
            }
            repaint(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.debugger.as_ref().unwrap();
                let search = p.draft_search().unwrap();
                assert_eq!(search.query, "missing_attachment");
                assert!(search.marked_rows.is_none());
                assert_eq!(p.row().unwrap().id.as_str(), "missing_attachment");
                assert!(p.list.is_focused(w));
                assert!(s.property.is_none() && s.test_panel.is_none());
                assert_eq!(snapshot(s, c), before);
            });
            assert!(cx.debug_bounds("debugger-recover-scope").is_none());
        }
    }

    #[gpui::test]
    fn draft_review_scope_recovery_keeps_exact_marks_on_the_same_in_memory_sample(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        for (locale, compact) in [(Locale::En, false), (Locale::Vi, true)] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/route-request.lwflow")).unwrap()
            else {
                panic!("SETUP: editable in-memory route-request fixture");
            };
            studio.update_in(cx, |s, w, c| {
                s.replace_document(
                    Document::Editable(Box::new(Draft::new(workflow))),
                    "In-memory route request fixture",
                    w,
                    c,
                );
                assert!(s.document.editable().unwrap().path().is_none());
            });
            repaint(cx);
            cx.simulate_resize(if compact {
                size(px(640.), px(430.))
            } else {
                size(px(1320.), px(820.))
            });
            studio.update(cx, |s, c| {
                s.locale = locale;
                s.apply_theme(compact, c);
                c.notify();
            });
            open_review(cx);
            cx.simulate_keystrokes("shift-tab");
            query(cx, "ready_for_review");
            cx.simulate_keystrokes("tab home b");
            repaint(cx);
            let mark_filter = cx.debug_bounds("debugger-mark-filter").unwrap();
            cx.simulate_click(mark_filter.center(), Modifiers::default());
            repaint(cx);
            let snapshot = |s: &Studio, _: &App| {
                let d = s.document.editable().unwrap();
                (
                    d.debugger_marks.1.clone(),
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone(),
                )
            };
            let before = studio.read_with(cx, snapshot);
            assert!(before.0.contains(&Id::new("ready_for_review").unwrap()));
            cx.simulate_keystrokes("ctrl-f");
            query(cx, "missing_attachment");
            studio.read_with(cx, |s, _| {
                let p = s.debugger.as_ref().unwrap();
                assert!(p.draft_search().unwrap().marked_rows.is_some());
                assert!(p.visible_steps().next().is_none());
            });
            let recover = cx
                .debug_bounds("debugger-recover-scope")
                .expect("visible exact search recovery");
            let list = cx.debug_bounds("debugger-steps").unwrap();
            assert!(list.contains(&recover.center()));
            if compact {
                cx.simulate_keystrokes("tab tab enter");
            } else {
                cx.simulate_click(recover.center(), Modifiers::default());
            }
            repaint(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.debugger.as_ref().unwrap();
                let search = p.draft_search().unwrap();
                assert_eq!(search.query, "missing_attachment");
                assert!(search.marked_rows.is_none());
                assert_eq!(p.row().unwrap().id.as_str(), "missing_attachment");
                assert!(p.list.is_focused(w));
                assert!(s.property.is_none() && s.test_panel.is_none());
                assert_eq!(snapshot(s, c), before);
                assert!(s.document.editable().unwrap().path().is_none());
            });
            assert!(cx.debug_bounds("debugger-recover-scope").is_none());
        }
    }

    #[gpui::test]
    fn compact_draft_review_notes_scroll_without_moving_authored_results(cx: &mut TestAppContext) {
        let (studio, cx) = route_request(cx);
        cx.simulate_accessibility_activation();
        cx.simulate_resize(size(px(320.), px(320.)));
        studio.update(cx, |s, c| {
            s.locale = Locale::Vi;
            s.apply_theme(true, c);
        });
        open_review(cx);
        cx.simulate_keystrokes("end b");
        repaint(cx);
        let snapshot = |s: &Studio, _: &App| {
            let panel = s.debugger.as_ref().unwrap();
            let draft = s.document.editable().unwrap();
            (
                panel.row().map(|row| row.id.clone()),
                panel.scroll.offset(),
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
            )
        };
        let before = studio.read_with(cx, snapshot);
        cx.simulate_keystrokes("ctrl-f shift-tab");
        repaint(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let panel = s.debugger.as_ref().unwrap();
            assert!(panel.review_notes.is_focused(w));
            assert!(panel.review_notes_scroll.max_offset().y > px(0.));
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "Group"
                    && node["aria"]["label"] == "Ghi chú xem xét bản nháp"
            }));
        });
        cx.simulate_keystrokes("pagedown enter space b");
        repaint(cx);
        assert!(studio.read_with(cx, |s, _| {
            s.debugger.as_ref().unwrap().review_notes_scroll.offset().y < px(0.)
        }));
        assert_eq!(studio.read_with(cx, snapshot), before);
        cx.simulate_keystrokes("home");
        repaint(cx);
        assert_eq!(
            studio.read_with(cx, |s, _| {
                s.debugger.as_ref().unwrap().review_notes_scroll.offset().y
            }),
            px(0.)
        );
        cx.simulate_resize(size(px(1320.), px(820.)));
        repaint(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let panel = s.debugger.as_ref().unwrap();
            assert!(!panel.review_notes.is_rendered(w));
            assert!(
                panel
                    .draft_search()
                    .unwrap()
                    .input
                    .focus_handle(c)
                    .is_focused(w)
            );
            assert_eq!(snapshot(s, c).0, before.0);
            assert_eq!(snapshot(s, c).2, before.2);
            assert_eq!(snapshot(s, c).3, before.3);
        });
    }

    #[gpui::test]
    fn draft_review_find_restores_search_focus_without_moving_results(cx: &mut TestAppContext) {
        let (studio, cx) = route_request(cx);
        for (locale, compact, text) in [
            (Locale::En, false, "log"),
            (Locale::Vi, true, "ghi nhat ky"),
        ] {
            cx.simulate_resize(if compact {
                size(px(640.), px(430.))
            } else {
                size(px(1320.), px(820.))
            });
            studio.update(cx, |s, c| {
                s.locale = locale;
                s.apply_theme(compact, c);
                c.notify();
            });
            open_review(cx);
            cx.simulate_keystrokes("shift-tab");
            repaint(cx);
            query(cx, text);
            cx.simulate_keystrokes("tab end");
            repaint(cx);
            let snapshot = |s: &Studio, c: &App| {
                let panel = s.debugger.as_ref().unwrap();
                let search = panel.draft_search().unwrap();
                let draft = s.document.editable().unwrap();
                (
                    search.input.read(c).value().to_owned(),
                    panel.row().unwrap().id.clone(),
                    panel.scroll.offset(),
                    draft.selected.clone(),
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                )
            };
            let before = cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.debugger.as_ref().unwrap().list.is_focused(w));
                snapshot(s, c)
            });
            assert_eq!(before.0, text);
            cx.simulate_event(KeyDownEvent {
                keystroke: Keystroke::parse("ctrl-f").unwrap(),
                is_held: true,
                prefer_character_input: false,
            });
            cx.update(|w, c| {
                assert!(studio.read(c).debugger.as_ref().unwrap().list.is_focused(w));
            });
            cx.simulate_keystrokes("ctrl-f");
            repaint(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let panel = s.debugger.as_ref().unwrap();
                let search = panel.draft_search().unwrap();
                assert!(search.input.focus_handle(c).is_focused(w));
                assert_eq!(snapshot(s, c), before);
                assert!(s.property.is_none() && s.test_panel.is_none());
            });
            cx.simulate_keystrokes("escape");
            repaint(cx);
        }
    }

    #[gpui::test]
    fn draft_review_search_filters_stable_ids_without_activating_steps(cx: &mut TestAppContext) {
        let (studio, cx) = route_request(cx);
        cx.simulate_accessibility_activation();
        for (locale, width, height, title, dark) in [
            (Locale::En, 1320., 820., "log", false),
            (Locale::Vi, 352., 320., "ghi nhat ky", true),
        ] {
            cx.simulate_resize(size(px(width), px(height)));
            studio.update(cx, |s, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                c.notify();
            });
            let original = studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.document().revision(),
                    d.editor().history_state(),
                )
            });
            open_review(cx);
            cx.update(|w, c| assert!(studio.read(c).debugger.as_ref().unwrap().list.is_focused(w)));
            cx.simulate_keystrokes("tab");
            cx.update(|w, c| {
                assert!(
                    studio
                        .read(c)
                        .debugger
                        .as_ref()
                        .unwrap()
                        .close
                        .is_focused(w)
                )
            });
            cx.simulate_keystrokes("shift-tab shift-tab");
            cx.update(|w, c| {
                let p = studio.read(c).debugger.as_ref().unwrap();
                assert!(
                    p.search
                        .as_ref()
                        .unwrap()
                        .input
                        .focus_handle(c)
                        .is_focused(w)
                );
            });
            query(cx, title);
            let old = studio.read_with(cx, |s, _| {
                let panel = s.debugger.as_ref().unwrap();
                let ids: Vec<_> = panel
                    .visible_steps()
                    .map(|(_, row)| row.id.as_str())
                    .collect();
                assert_eq!(ids, ["ready_for_review", "missing_attachment"]);
                panel.search.as_ref().unwrap().pin()
            });
            query(cx, "missing_attachment");
            let id = Id::new("missing_attachment").unwrap();
            studio.read_with(cx, |s, c| {
                let panel = s.debugger.as_ref().unwrap();
                assert_eq!(panel.visible_steps().count(), 1);
                assert!(s.debug_search_target(&old, &id, c).is_none());
            });

            let before =
                studio.read_with(cx, |s, _| s.document.editable().unwrap().selected.clone());
            query(cx, "not-an-authored-step");
            cx.simulate_keystrokes("enter space");
            repaint(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.debugger.as_ref().expect("typing must not close or show");
                assert_eq!(p.visible_steps().count(), 0);
                assert!(p.row().is_none());
                let choices = p.choices(true, false);
                assert!(!choices.contains(&Pick::Show) && !choices.contains(&Pick::Mark));
                assert!(
                    p.search
                        .as_ref()
                        .unwrap()
                        .input
                        .focus_handle(c)
                        .is_focused(w)
                );
                assert_eq!(s.document.editable().unwrap().selected, before);
            });
            assert!(cx.debug_bounds("debugger-show-step").is_none());
            assert!(cx.debug_bounds("debugger-mark").is_none());
            studio.update_in(cx, |s, w, c| {
                let show = s.debugger.as_ref().unwrap().show.clone();
                // A retained focus handle is an injected stale control, not
                // a fresh click on a Show button (there is none).
                w.focus(&show, c);
                assert!(show.is_focused(w));
                s.debugger_keys(
                    &KeyDownEvent {
                        keystroke: Keystroke::parse("enter").unwrap(),
                        is_held: false,
                        prefer_character_input: false,
                    },
                    w,
                    c,
                );
                let p = s.debugger.as_ref().expect("retired Show must not close");
                assert!(
                    p.search
                        .as_ref()
                        .unwrap()
                        .input
                        .focus_handle(c)
                        .is_focused(w)
                );
                assert_eq!(s.document.editable().unwrap().selected, before);
            });

            query(cx, "missing_attachment");
            cx.simulate_keystrokes("enter");
            repaint(cx);
            assert!(studio.read_with(cx, |s, _| s.debugger.is_some()));
            cx.simulate_keystrokes("tab down");
            repaint(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.debugger.as_ref().unwrap();
                assert!(p.list.is_focused(w));
                assert_eq!(p.row().unwrap().id, id);
                assert_eq!(p.row().unwrap().path.as_ref().unwrap().1, Branch::Else);
                assert_eq!(s.document.editable().unwrap().selected, before);
            });
            #[cfg(debug_assertions)]
            {
                let dialog = cx.debug_bounds("debugger-review").unwrap();
                for selector in ["debugger-search", "debugger-show-step", "debugger-close"] {
                    let child = cx.debug_bounds(selector).unwrap();
                    assert!(child.left() >= dialog.left() && child.right() <= dialog.right());
                    assert!(child.top() >= dialog.top() && child.bottom() <= dialog.bottom());
                }
                let row = cx.debug_bounds("debugger-step-2").unwrap();
                assert!(row.size.height > px(0.) && row.bottom() <= dialog.bottom());
            }

            cx.simulate_keystrokes("tab tab tab tab");
            cx.update(|w, c| assert!(studio.read(c).debugger.as_ref().unwrap().vars.is_focused(w)));
            cx.simulate_keystrokes("shift-tab shift-tab shift-tab shift-tab enter");
            repaint(cx);
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                assert!(s.debugger.is_none());
                assert_eq!(draft.selected.as_ref(), Some(&id));
                assert!(draft.debugger_marks.1.is_empty());
                assert_eq!(
                    (
                        draft.workflow_bytes(),
                        draft.document().revision(),
                        draft.editor().history_state(),
                    ),
                    original
                );
            });
        }
    }

    #[gpui::test]
    fn draft_review_search_rejects_retired_sessions_and_keeps_ime_escape_local(
        cx: &mut TestAppContext,
    ) {
        use gpui::EntityInputHandler as _;

        let (studio, cx) = route_request(cx);
        open_review(cx);
        cx.simulate_keystrokes("shift-tab");
        query(cx, "log");
        let (old, origin) = studio.read_with(cx, |s, _| {
            let panel = s.debugger.as_ref().unwrap();
            (panel.search.as_ref().unwrap().pin(), panel.restore.clone())
        });
        let input = studio.read_with(cx, |s, _| {
            s.debugger
                .as_ref()
                .unwrap()
                .search
                .as_ref()
                .unwrap()
                .input
                .clone()
        });
        input.update_in(cx, |input, w, c| {
            input.replace_and_mark_text_in_range(Some(0..3), "Lô", None, w, c);
        });
        repaint(cx);
        for key in ["enter", "ctrl-enter", "shift-enter", "escape"] {
            cx.simulate_keystrokes(key);
            repaint(cx);
            cx.update(|w, c| {
                let search = studio
                    .read(c)
                    .debugger
                    .as_ref()
                    .unwrap()
                    .search
                    .as_ref()
                    .unwrap();
                assert!(input.focus_handle(c).is_focused(w), "focus after {key}");
                assert!(input.read(c).is_composing(), "composition after {key}");
                assert_eq!(search.pin().input, old.input);
                assert_eq!(search.pin().generation, old.generation);
            });
        }
        input.update_in(cx, |input, w, c| {
            input.replace_text_in_range(None, "log", w, c)
        });
        let id = Id::new("missing_attachment").unwrap();
        let escape = KeyDownEvent {
            keystroke: Keystroke::parse("escape").unwrap(),
            is_held: false,
            prefer_character_input: false,
        };
        studio.update_in(cx, |s, w, c| {
            let search = s.debugger.as_mut().unwrap().search.as_mut().unwrap();
            // Exercise the mounted parent phase with the receipt captured
            // before a cancelled preedit was unmarked by the platform.
            search.ime_escape = Some(search.query.clone());
            search.input.update(c, |input, c| {
                input.set_value("cancelled preedit", w, c);
            });
            s.debugger_keys(&escape, w, c);
            let p = s.debugger.as_ref().unwrap();
            let search = p.search.as_ref().unwrap();
            assert!(search.input.focus_handle(c).is_focused(w));
            assert_eq!(search.input.read(c).value(), "log");
            assert!(search.ime_escape.is_none());
        });
        cx.simulate_keystrokes("escape");
        repaint(cx);
        cx.update(|w, c| {
            assert!(studio.read(c).debugger.is_none() && origin.is_focused(w));
        });

        open_review(cx);
        cx.simulate_keystrokes("shift-tab");
        query(cx, "log");
        studio.update_in(cx, |s, _, c| {
            let p = s.debugger.as_ref().unwrap();
            let pin = p.search.as_ref().unwrap().pin();
            assert!(s.debug_search_target(&old, &id, c).is_none());
            assert!(s.debug_search_target(&pin, &id, c).is_some());
            // Negative only: no host/observer is created or called.
            s.debugger.as_mut().unwrap().observing = true;
            assert!(s.debugger.as_ref().unwrap().draft_search().is_none());
            assert!(s.debug_search_target(&pin, &id, c).is_none());
            s.debugger.as_mut().unwrap().observing = false;
            let revision = s.document.editable().unwrap().document().revision();
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/route-request.lwflow");
            s.document = Document::open(path).unwrap();
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.document().revision(), revision);
            assert!(!s.debugger.as_ref().unwrap().current(draft));
            assert!(s.debug_search_target(&pin, &id, c).is_none());
        });
        repaint(cx);
        assert!(cx.debug_bounds("debugger-search").is_none());
        cx.simulate_keystrokes("escape ctrl-o");
        let readonly = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../crates/lensweft-editor/tests/fixtures/future.lwflow");
        cx.simulate_path_prompt_response(|_| Some(vec![readonly]));
        repaint(cx);
        open_review(cx);
        studio.read_with(cx, |s, _| {
            assert!(s.document.editable().is_none() && s.debugger.is_none());
        });
    }

    fn measured_page_journey(cx: &mut TestAppContext, compact: bool) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::json;

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let (locale, viewport) = if compact {
            (Locale::Vi, size(px(352.), px(320.)))
        } else {
            (Locale::En, size(px(1320.), px(820.)))
        };
        let body: Vec<_> = (0..72)
            .map(|i| {
                let prefix = if i % 3 == 0 {
                    "review_candidate"
                } else {
                    "other"
                };
                json!({
                    "id": format!("{prefix}_{i:02}"),
                    "kind": "action", "action": "system.log", "version": 1,
                    "inputs": { "message": { "kind": "literal",
                        "value": { "type": "Text", "value": "Synthetic witness" }
                    }},
                    "outputs": {}
                })
            })
            .collect();
        let wire = serde_json::to_vec(&json!({
            "schema_version": 1, "workflow_id": "paging_witness", "revision": 1,
            "name": "Paging witness", "variables": [], "resources": [], "subflows": [],
            "layout": {"positions":{}}, "body": body
        }))
        .unwrap();
        let OpenedWorkflow::Editable(workflow) = decode(&wire).unwrap() else {
            panic!("SETUP: synthetic draft must be editable");
        };
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = locale;
            s.apply_theme(compact, c);
            c.notify();
        });
        cx.simulate_resize(viewport);
        repaint(cx);
        cx.update(|w, _| assert_eq!(w.viewport_size(), viewport));
        open_review(cx);
        let snapshot = |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.selected.clone(),
                    draft.editor().history_state(),
                    draft.debugger_marks.clone(),
                )
            })
        };
        let before = snapshot(cx);
        let (retired, restore) = studio.read_with(cx, |s, _| {
            let panel = s.debugger.as_ref().expect("SETUP: mounted Draft Debugger");
            (panel.draft_search().unwrap().pin(), panel.restore.clone())
        });

        cx.simulate_keystrokes("shift-tab");
        query(cx, "review_candidate_");
        cx.simulate_keystrokes("pagedown");
        repaint(cx);
        cx.update(|w, c| {
            let panel = studio.read(c).debugger.as_ref().unwrap();
            assert!(
                panel
                    .draft_search()
                    .unwrap()
                    .input
                    .focus_handle(c)
                    .is_focused(w)
            );
            assert_eq!(panel.selected, 0);
            assert!(
                panel
                    .visible_steps()
                    .map(|(raw, _)| raw)
                    .eq((0..72).step_by(3)),
                "SETUP: sparse raw source order"
            );
        });
        cx.simulate_keystrokes("tab home");
        repaint(cx);

        let expect = |cx: &mut VisualTestContext, raw: usize| {
            cx.update(|w, c| {
                let panel = studio
                    .read(c)
                    .debugger
                    .as_ref()
                    .expect("paging must not activate");
                assert!(panel.list.is_focused(w) && panel.list.is_rendered(w));
                assert_eq!(panel.selected, raw);
                assert_eq!(
                    panel.row().unwrap().id.as_str(),
                    format!("review_candidate_{raw:02}")
                );
                let view = panel.scroll.bounds();
                let mut child = panel
                    .scroll
                    .bounds_for_item(raw / 3)
                    .expect("painted filtered slot");
                child.origin += panel.scroll.offset();
                assert!(view.size.height > px(0.) && child.intersects(&view));
                if view.size.height >= child.size.height {
                    assert!(
                        child.top() >= view.top() - px(1.)
                            && child.bottom() <= view.bottom() + px(1.)
                    );
                } else {
                    assert!((child.top() - view.top()).abs() <= px(1.));
                }
            });
        };
        let measured = |cx: &mut VisualTestContext, from: usize, backward: bool| {
            studio.read_with(cx, |s, _| {
                let panel = s.debugger.as_ref().unwrap();
                let area = panel.scroll.bounds();
                let origin = panel.scroll.bounds_for_item(from / 3).unwrap().center().y;
                let indices: Vec<_> = if backward {
                    (0..from / 3).rev().collect()
                } else {
                    (from / 3 + 1..24).collect()
                };
                let mut ahead = indices.iter().copied().filter(|&slot| {
                    let y = panel.scroll.bounds_for_item(slot).unwrap().center().y;
                    (y - origin).abs() <= area.size.height
                });
                // Evaluate the geometry independently of the production raw index walk.
                ahead.next().map_or_else(
                    || indices[0] * 3,
                    |first| ahead.next_back().unwrap_or(first) * 3,
                )
            })
        };
        expect(cx, 0);
        cx.simulate_keystrokes("pageup shift-pagedown");
        repaint(cx);
        expect(cx, 0);
        let down = measured(cx, 0, false);
        if !compact {
            assert!(down > 3, "SETUP: a wide page must pass an adjacent row");
        }
        cx.simulate_keystrokes("pagedown");
        repaint(cx);
        expect(cx, down);
        let up = measured(cx, down, true);
        cx.simulate_keystrokes("pageup");
        repaint(cx);
        expect(cx, up);

        cx.simulate_keystrokes("home");
        repaint(cx);
        let event = KeyDownEvent {
            keystroke: Keystroke::parse("pagedown").unwrap(),
            is_held: false,
            prefer_character_input: false,
        };
        studio.update_in(cx, |s, w, c| {
            let search = s.debugger.as_ref().unwrap().draft_search().unwrap();
            let fresh = search.pin();
            let input = search.input.clone();
            let committed = search.query.clone();
            // Synthetic negative controls, not native IME or queued-event evidence.
            s.debugger_page_key(&retired, &event, w, c);
            assert_eq!(s.debugger.as_ref().unwrap().selected, 0);
            input.update(c, |input, c| input.set_value("still uncommitted", w, c));
            assert!(
                !s.debugger
                    .as_ref()
                    .unwrap()
                    .draft_search()
                    .unwrap()
                    .ready(c)
            );
            s.debugger_page_key(&fresh, &event, w, c);
            assert_eq!(s.debugger.as_ref().unwrap().selected, 0);
            input.update(c, |input, c| input.set_value(committed.clone(), w, c));
            s.debugger
                .as_mut()
                .unwrap()
                .search
                .as_mut()
                .unwrap()
                .ime_escape = Some(committed);
            s.debugger_page_key(&fresh, &event, w, c);
            assert_eq!(s.debugger.as_ref().unwrap().selected, 0);
            s.debugger
                .as_mut()
                .unwrap()
                .search
                .as_mut()
                .unwrap()
                .ime_escape = None;
        });
        repaint(cx);
        expect(cx, 0);
        cx.simulate_keystrokes("end");
        repaint(cx);
        expect(cx, 69);
        cx.simulate_keystrokes("pagedown");
        repaint(cx);
        expect(cx, 69);
        assert_eq!(snapshot(cx), before);
        cx.simulate_keystrokes("escape");
        repaint(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.debugger.is_none() && restore.is_focused(w));
        });
        assert_eq!(snapshot(cx), before);
    }

    #[gpui::test]
    fn draft_review_pages_use_sparse_measured_rows_en_wide(cx: &mut TestAppContext) {
        measured_page_journey(cx, false);
    }

    #[gpui::test]
    fn draft_review_pages_use_sparse_measured_rows_vi_compact(cx: &mut TestAppContext) {
        measured_page_journey(cx, true);
    }

    fn show_reveal_journey(cx: &mut TestAppContext, view: View, compact: bool) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        // Reuse an existing approved literal Log wire shape, with synthetic stable IDs.
        let mut wire: Value =
            serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
        let template = wire["body"][0]["then"][0].clone();
        wire["body"] = Value::Array(
            (0..72)
                .map(|i| {
                    let mut step = template.clone();
                    step["id"] = json!(format!("reveal_{i:02}"));
                    step
                })
                .collect(),
        );
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("SETUP: in-memory draft");
        };
        let target = Id::new("reveal_71").unwrap();
        let key = format!("node-{}", target.as_str());
        studio.update(cx, |s, c| {
            let mut draft = Draft::new(workflow);
            draft.select_view(view);
            s.document = Document::Editable(Box::new(draft));
            s.locale = if compact { Locale::Vi } else { Locale::En };
            s.apply_theme(compact, c);
            c.notify();
        });
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        let settle = |cx: &mut VisualTestContext| {
            for _ in 0..3 {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.simulate_next_frame(c);
                    w.refresh();
                    w.draw(c).clear(c);
                });
            }
        };
        settle(cx);
        let (before_y, before_state) = studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            let controls = s.canvas_controls.borrow();
            let row = controls.get(&key).expect("SETUP: actual Designer node");
            let aperture = s.scroll.bounds();
            assert!(row.drawn && aperture.size.height > px(0.));
            assert!(
                row.bounds.get().top() >= aperture.bottom(),
                "SETUP: target must be offscreen before invoking Show"
            );
            (
                s.scroll.offset().y,
                (d.workflow_bytes(), d.editor().history_state()),
            )
        });
        open_review(cx);
        cx.simulate_keystrokes("shift-tab");
        query(cx, target.as_str());
        cx.simulate_keystrokes("tab home");
        settle(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let p = s.debugger.as_ref().unwrap();
            assert!(p.list.is_focused(w));
            assert_eq!(&p.row().unwrap().id, &target);
            assert!(s.document.editable().unwrap().selected.is_none());
        });
        cx.simulate_keystrokes("enter");
        if !compact {
            // Draw the restored Designer, without delivering the deferred
            // reveal yet. Inject only the retired instance receipt.
            repaint(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let draft = s.document.editable().unwrap();
                let old = DraftPin {
                    workflow: draft.document().id().clone(),
                    revision: draft.document().revision(),
                    instance: Rc::new(()),
                };
                let offset = s.scroll.offset();
                // The keyboard is on its way to the field of the message.
                assert!(s.message_focus.is_focused(w) || s.at_field(0, w, c));
                assert!(
                    !s.scroll
                        .bounds()
                        .intersects(&s.canvas_controls.borrow()[&key].bounds.get())
                );
                s.reveal_debugger_step(&old, &target, view, &s.message_focus, w, c);
                assert_eq!(s.scroll.offset(), offset, "retired receipt cannot reveal");
            });
        }
        settle(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(s.debugger.is_none());
            // The keyboard is in the field of the message.
            assert!(s.message_focus.is_focused(w) || s.at_field(0, w, c));
            assert_eq!(d.selected.as_ref(), Some(&target));
            assert!(d.view == view);
            assert_eq!(
                (d.workflow_bytes(), d.editor().history_state()),
                before_state
            );
            assert!(s.property.is_none() && s.test_panel.is_none());
            let bounds = s.canvas_controls.borrow()[&key].bounds.get();
            let aperture = s.scroll.bounds();
            if compact {
                assert_eq!(s.workbench.drawer, Some(Side::Right));
                assert_eq!(
                    s.scroll.offset().y,
                    before_y,
                    "overlay must not move the canvas"
                );
            } else {
                assert!(s.scroll.offset().y < before_y);
                assert!(
                    aperture.intersects(&bounds)
                        && bounds.top() >= aperture.top() - px(1.)
                        && bounds.bottom() <= aperture.bottom() + px(1.),
                    "Show remains in Inspector and reveals the exact Designer node"
                );
            }
        });
    }

    #[gpui::test]
    fn draft_show_reveals_selected_steps_row_in_existing_inspector(cx: &mut TestAppContext) {
        show_reveal_journey(cx, View::Steps, false);
    }

    #[gpui::test]
    fn draft_show_reveals_selected_flowchart_node_in_existing_inspector(cx: &mut TestAppContext) {
        show_reveal_journey(cx, View::Flowchart, false);
    }

    #[gpui::test]
    fn draft_show_preserves_compact_inspector_without_repositioning_designer(
        cx: &mut TestAppContext,
    ) {
        show_reveal_journey(cx, View::Steps, true);
    }

    fn draft_mark_journey(cx: &mut TestAppContext, compact: bool) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut wire: Value =
            serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
        let template = wire["body"][0]["then"][0].clone();
        wire["body"] = Value::Array(
            (0..36)
                .map(|i| {
                    let mut step = template.clone();
                    let prefix = if [0, 18, 31].contains(&i) {
                        "visible"
                    } else {
                        "hidden"
                    };
                    step["id"] = json!(format!("{prefix}_{i:02}"));
                    step
                })
                .collect(),
        );
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("SETUP: in-memory draft");
        };
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = if compact { Locale::Vi } else { Locale::En };
            s.apply_theme(compact, c);
            c.notify();
        });
        repaint(cx);
        open_review(cx);
        let before = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            (draft.workflow_bytes(), draft.editor().history_state())
        });
        let expect = |cx: &mut VisualTestContext, id: &str| {
            cx.update(|w, c| {
                let s = studio.read(c);
                let panel = s.debugger.as_ref().expect("must not invoke Show");
                assert!(panel.list.is_focused(w) && panel.list.is_rendered(w));
                assert_eq!(panel.row().unwrap().id.as_str(), id);
                assert!(s.document.editable().unwrap().selected.is_none());
                assert!(s.property.is_none() && s.test_panel.is_none());
            });
        };
        cx.simulate_keystrokes("f3");
        repaint(cx);
        expect(cx, "visible_00");
        #[cfg(debug_assertions)]
        assert!(cx.debug_bounds("debugger-mark-shortcuts").is_none());
        cx.simulate_keystrokes("b");
        repaint(cx);
        for id in ["hidden_05", "visible_18", "visible_31"] {
            cx.simulate_keystrokes("shift-tab");
            query(cx, id);
            cx.simulate_keystrokes("tab home b");
            repaint(cx);
            expect(cx, id);
        }
        let (retired, marked) = studio.read_with(cx, |s, _| {
            let marks = &s.document.editable().unwrap().debugger_marks.1;
            assert_eq!(marks.len(), 4);
            assert!(marks.contains(&Id::new("hidden_05").unwrap()));
            (
                s.debugger.as_ref().unwrap().draft_search().unwrap().pin(),
                marks.clone(),
            )
        });

        cx.simulate_keystrokes("shift-tab");
        query(cx, "visible_");
        cx.simulate_keystrokes("f3");
        repaint(cx);
        cx.update(|w, c| {
            let p = studio.read(c).debugger.as_ref().unwrap();
            let search = p.draft_search().unwrap();
            assert!(search.input.focus_handle(c).is_focused(w));
            assert_eq!(search.input.read(c).value(), "visible_");
            assert_eq!(p.row().unwrap().id.as_str(), "visible_31");
        });
        #[cfg(debug_assertions)]
        {
            let hint = cx
                .debug_bounds("debugger-mark-shortcuts")
                .expect("visible affordance");
            let dialog = cx.debug_bounds("debugger-review").unwrap();
            assert!(hint.size.height > px(0.) && hint.top() >= dialog.top());
            assert!(hint.bottom() <= dialog.bottom());
        }

        cx.simulate_keystrokes("tab home shift-f3 ctrl-f3");
        repaint(cx);
        expect(cx, "visible_00");
        studio.update_in(cx, |s, w, c| {
            let event = KeyDownEvent {
                keystroke: Keystroke::parse("f3").unwrap(),
                is_held: false,
                prefer_character_input: false,
            };
            // Inject only a retired filter paint token; not a native queued event.
            s.debugger_mark_key(&retired, &event, w, c);
            assert_eq!(
                s.debugger.as_ref().unwrap().row().unwrap().id.as_str(),
                "visible_00"
            );
        });
        for (key, id) in [
            ("f3", "visible_18"),
            ("f3", "visible_31"),
            ("f3", "visible_31"),
            ("shift-f3", "visible_18"),
            ("shift-f3", "visible_00"),
        ] {
            cx.simulate_keystrokes(key);
            repaint(cx);
            expect(cx, id);
            cx.update(|_, c| {
                let p = studio.read(c).debugger.as_ref().unwrap();
                let mut row = p
                    .scroll
                    .bounds_for_item(p.display_index(p.selected).unwrap())
                    .unwrap();
                row.origin += p.scroll.offset();
                assert!(
                    row.intersects(&p.scroll.bounds()),
                    "selected mark is in the list viewport"
                );
            });
        }
        cx.simulate_keystrokes("shift-tab");
        query(cx, "hidden_02");
        #[cfg(debug_assertions)]
        assert!(cx.debug_bounds("debugger-mark-shortcuts").is_none());
        cx.simulate_keystrokes("tab home f3 shift-f3");
        repaint(cx);
        expect(cx, "hidden_02");
        cx.simulate_keystrokes("escape");
        repaint(cx);
        studio.read_with(cx, |s, _| {
            assert!(s.debugger.is_none());
            let draft = s.document.editable().unwrap();
            assert_eq!(
                (draft.workflow_bytes(), draft.editor().history_state()),
                before
            );
            assert_eq!(draft.debugger_marks.1, marked);
            assert!(draft.selected.is_none() && !draft.is_dirty());
        });
    }

    #[gpui::test]
    fn draft_review_jumps_between_filtered_marks_en_wide(cx: &mut TestAppContext) {
        draft_mark_journey(cx, false);
    }

    #[gpui::test]
    fn draft_review_jumps_between_filtered_marks_vi_compact(cx: &mut TestAppContext) {
        draft_mark_journey(cx, true);
    }

    #[cfg(debug_assertions)]
    fn marked_only_journey(cx: &mut TestAppContext, compact: bool) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut wire: Value =
            serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
        let template = wire["body"][0]["then"][0].clone();
        wire["body"] = Value::Array(
            ["shared_00", "shared_01", "audit_02", "shared_03", "solo_04"]
                .into_iter()
                .map(|id| {
                    let mut step = template.clone();
                    step["id"] = json!(id);
                    step
                })
                .collect(),
        );
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("SETUP: in-memory draft");
        };
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = if compact { Locale::Vi } else { Locale::En };
            s.apply_theme(compact, c);
            c.notify();
        });
        repaint(cx);
        open_review(cx);
        assert!(cx.debug_bounds("debugger-mark-filter").is_none());
        let before = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            (draft.workflow_bytes(), draft.editor().history_state())
        });
        cx.simulate_keystrokes("home b down down b down b");
        repaint(cx);
        cx.simulate_keystrokes("shift-tab");
        query(cx, "shared_");
        cx.simulate_keystrokes("tab home down");
        repaint(cx);
        let retired = studio.read_with(cx, |s, c| {
            let panel = s.debugger.as_ref().unwrap();
            assert_eq!(panel.row().unwrap().id.as_str(), "shared_01");
            assert_eq!(s.document.editable().unwrap().debugger_marks.1.len(), 3);
            let search = panel.draft_search().unwrap();
            assert_eq!(search.input.read(c).value(), "shared_");
            search.pin()
        });
        let expect = |cx: &mut VisualTestContext, active, results: &[usize], selected| {
            studio.read_with(cx, |s, _| {
                let panel = s.debugger.as_ref().expect("filter must not activate Show");
                assert_eq!(panel.draft_search().unwrap().marked_rows.is_some(), active);
                assert!(
                    panel
                        .visible_steps()
                        .map(|(raw, _)| raw)
                        .eq(results.iter().copied())
                );
                assert_eq!(panel.selected, selected);
                assert_eq!(panel.row().is_some(), results.contains(&selected));
                assert!(s.document.editable().unwrap().selected.is_none());
                assert!(s.property.is_none() && s.no_open_form());
            });
        };

        let toggle = cx.debug_bounds("debugger-mark-filter").unwrap();
        let search = cx.debug_bounds("debugger-search").unwrap();
        let dialog = cx.debug_bounds("debugger-review").unwrap();
        assert!(toggle.size.width > px(0.) && search.size.width > px(0.));
        assert!(toggle.left() >= search.right() && toggle.right() <= dialog.right());
        assert!(toggle.top() >= dialog.top() && toggle.bottom() <= dialog.bottom());
        cx.simulate_click(toggle.center(), Modifiers::default());
        repaint(cx);
        expect(cx, true, &[0, 3], 1);
        studio.update_in(cx, |s, w, c| {
            let panel = s.debugger.as_ref().unwrap();
            assert!(panel.mark_filter.is_focused(w) && panel.mark_filter.is_rendered(w));
            assert_eq!(
                panel.draft_search().unwrap().input.read(c).value(),
                "shared_"
            );
            assert!(!panel.choices(true, false).contains(&Pick::Show));
            // Inject only the retired scope token. It cannot clear the current projection.
            s.toggle_debugger_mark_filter(&retired, w, c);
            assert!(
                s.debugger
                    .as_ref()
                    .unwrap()
                    .draft_search()
                    .unwrap()
                    .marked_rows
                    .is_some()
            );
        });

        cx.simulate_keystrokes("enter");
        repaint(cx);
        expect(cx, false, &[0, 1, 3], 1);
        cx.simulate_keystrokes("space tab");
        repaint(cx);
        query(cx, "solo_04");
        expect(cx, true, &[], 1);
        assert!(cx.debug_bounds("debugger-mark-filter").is_some());
        assert!(cx.debug_bounds("debugger-show-step").is_none());
        cx.simulate_keystrokes("shift-tab enter");
        repaint(cx);
        expect(cx, false, &[4], 1);

        cx.simulate_keystrokes("tab");
        query(cx, "shared_");
        cx.simulate_keystrokes("shift-tab enter tab tab end");
        repaint(cx);
        expect(cx, true, &[0, 3], 3);
        cx.simulate_keystrokes("b");
        repaint(cx);
        expect(cx, true, &[0], 3);
        cx.simulate_keystrokes("home b");
        repaint(cx);
        expect(cx, true, &[], 0);
        // An empty scope hands list focus back to the Search input. Clear
        // the final remaining mark outside the previous query as well.
        query(cx, "audit_02");
        cx.simulate_keystrokes("tab home b");
        repaint(cx);
        expect(cx, true, &[], 2);
        cx.simulate_keystrokes("shift-tab enter");
        repaint(cx);
        expect(cx, false, &[2], 2);
        assert!(cx.debug_bounds("debugger-mark-filter").is_none());
        cx.update(|w, c| {
            let p = studio.read(c).debugger.as_ref().unwrap();
            let search = p.draft_search().unwrap();
            assert!(search.input.focus_handle(c).is_focused(w));
            assert_eq!(search.input.read(c).value(), "audit_02");
        });

        // Re-enable with one real mark and then invoke the existing Show
        // deliberately, not via either filter action.
        query(cx, "shared_00");
        cx.simulate_keystrokes("tab home b shift-tab shift-tab enter tab tab home");
        repaint(cx);
        expect(cx, true, &[0], 0);
        cx.simulate_keystrokes("enter");
        repaint(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert!(s.debugger.is_none() && s.step_form_has_keys(w, c));
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "shared_00");
            assert!(
                draft
                    .debugger_marks
                    .1
                    .contains(&Id::new("shared_00").unwrap())
            );
            assert_eq!(draft.debugger_marks.1.len(), 1);
            assert_eq!(
                (draft.workflow_bytes(), draft.editor().history_state()),
                before
            );
            assert!(!draft.is_dirty());
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_marked_only_intersects_and_restores_en_wide(cx: &mut TestAppContext) {
        marked_only_journey(cx, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_marked_only_intersects_and_restores_vi_compact(cx: &mut TestAppContext) {
        marked_only_journey(cx, true);
    }

    #[cfg(debug_assertions)]
    fn controlling_if_journey(cx: &mut TestAppContext, compact: bool) {
        use gpui::KeyUpEvent;
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut source: Value =
            serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
        let branch = source["body"][0]["else"][0].clone();
        let mut sibling = branch.clone();
        sibling["id"] = json!("alternate_else");
        source["body"][0]["else"] = json!([{
            "id": "inner_guard",
            "kind": "if",
            "condition": {"kind":"literal", "value":{"type":"Boolean", "value":true}},
            "then": [],
            "else": [branch, sibling]
        }]);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&source).unwrap()).unwrap()
        else {
            panic!("SETUP: nested synthetic authoring fixture");
        };
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = if compact { Locale::Vi } else { Locale::En };
            s.apply_theme(compact, c);
            c.notify();
        });
        repaint(cx);
        let before = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            (draft.workflow_bytes(), draft.editor().history_state())
        });
        let child = Id::new("missing_attachment").unwrap();
        let parent = Id::new("inner_guard").unwrap();
        let outer = Id::new("has_attachment").unwrap();
        let choose = |cx: &mut VisualTestContext, name: &str| {
            cx.simulate_keystrokes("shift-tab");
            query(cx, name);
            cx.simulate_keystrokes("tab home");
            repaint(cx);
        };
        open_review(cx);
        assert!(cx.debug_bounds("debugger-show-condition").is_none());
        choose(cx, child.as_str());
        let prior = studio.read_with(cx, |s, _| {
            let panel = s.debugger.as_ref().unwrap();
            assert_eq!(panel.controlling_if(), Some(&parent));
            assert_eq!(panel.row().unwrap().path.as_ref().unwrap().1, Branch::Else);
            assert!(panel.visible_steps().map(|(_, row)| &row.id).eq([&child]));
            panel.draft_search().unwrap().pin()
        });

        if compact {
            cx.simulate_keystrokes("b");
            repaint(cx);
            let marked = cx.debug_bounds("debugger-mark-filter").unwrap();
            cx.simulate_click(marked.center(), Modifiers::default());
            repaint(cx);
            studio.read_with(cx, |s, _| {
                let p = s.debugger.as_ref().unwrap();
                assert!(p.draft_search().unwrap().marked_rows.is_some());
                assert!(p.visible_steps().map(|(_, row)| &row.id).eq([&child]));
                assert_eq!(p.controlling_if(), Some(&parent));
            });
            assert!(cx.debug_bounds("debugger-show-condition").is_none());
            studio.update_in(cx, |s, w, c| {
                let panel = s.debugger.as_ref().unwrap();
                let receipt = panel.draft_search().unwrap().pin();
                let original_drawer = s.workbench.drawer;
                assert!(!panel.show_condition.is_rendered(w));
                s.show_debugger_controlling_if(&receipt, &child, &parent, w, c);
                assert!(s.debugger.is_some());
                assert_eq!(s.workbench.drawer, original_drawer);
                let draft = s.document.editable().unwrap();
                assert!(draft.selected.is_none());
                assert_eq!(
                    (draft.workflow_bytes(), draft.editor().history_state()),
                    before
                );
            });
            return;
        }
        // Both rows share the same controlling If. A fresh token cannot
        // make a previously painted child eligible under the new selection.
        choose(cx, "alternate_else");
        studio.update_in(cx, |s, w, c| {
            let panel = s.debugger.as_ref().unwrap();
            let fresh = panel.draft_search().unwrap().pin();
            assert!(panel.show_condition.is_rendered(w));
            assert_eq!(panel.controlling_if(), Some(&parent));
            s.show_debugger_controlling_if(&fresh, &child, &parent, w, c);
            assert!(s.debugger.is_some());
            assert!(s.document.editable().unwrap().selected.is_none());
        });
        cx.simulate_keystrokes("escape");
        repaint(cx);
        open_review(cx);
        choose(cx, child.as_str());
        studio.update_in(cx, |s, w, c| {
            let panel = s.debugger.as_ref().unwrap();
            let fresh = panel.draft_search().unwrap().pin();
            assert_ne!(fresh.input, prior.input);
            assert!(panel.show_condition.is_rendered(w));
            // Inject old visit and wrong existing ancestor receipts.
            s.show_debugger_controlling_if(&prior, &child, &parent, w, c);
            s.show_debugger_controlling_if(&fresh, &child, &outer, w, c);
            assert!(s.debugger.is_some());
            assert!(s.document.editable().unwrap().selected.is_none());
            // Revision fault injection changes only the retained pin, not
            // the current source or published UI.
            let revision = s
                .debugger
                .as_ref()
                .unwrap()
                .draft
                .as_ref()
                .unwrap()
                .revision;
            s.debugger
                .as_mut()
                .unwrap()
                .draft
                .as_mut()
                .unwrap()
                .revision = revision.wrapping_add(1);
            s.show_debugger_controlling_if(&fresh, &child, &parent, w, c);
            assert!(s.debugger.is_some());
            assert!(s.document.editable().unwrap().selected.is_none());
            s.debugger
                .as_mut()
                .unwrap()
                .draft
                .as_mut()
                .unwrap()
                .revision = revision;
        });
        repaint(cx);
        cx.simulate_keystrokes("b");
        repaint(cx);
        let marked = cx.debug_bounds("debugger-mark-filter").unwrap();
        cx.simulate_click(marked.center(), Modifiers::default());
        repaint(cx);
        studio.read_with(cx, |s, _| {
            let p = s.debugger.as_ref().unwrap();
            assert!(p.draft_search().unwrap().marked_rows.is_some());
            assert!(p.visible_steps().map(|(_, row)| &row.id).eq([&child]));
            assert_eq!(p.controlling_if(), Some(&parent));
        });

        let button = cx.debug_bounds("debugger-show-condition").unwrap();
        let dialog = cx.debug_bounds("debugger-review").unwrap();
        assert!(button.size.width > px(0.) && button.size.height > px(0.));
        assert!(button.top() >= dialog.top() && button.bottom() <= dialog.bottom());
        assert!(button.left() >= dialog.left() && button.right() <= dialog.right());
        tab_to_review_control(&studio, cx, "shift-tab", "controlling If", |p, _| {
            p.show_condition.clone()
        });
        repaint(cx);
        cx.update(|w, c| {
            let p = studio.read(c).debugger.as_ref().unwrap();
            assert!(p.show_condition.is_rendered(w) && p.show_condition.is_focused(w));
        });
        let enter = Keystroke::parse("enter").unwrap();
        for is_held in [false, true, true] {
            cx.simulate_event(KeyDownEvent {
                keystroke: enter.clone(),
                is_held,
                prefer_character_input: false,
            });
            repaint(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s
                    .debugger
                    .as_ref()
                    .expect("hold must not open the Inspector");
                assert!(p.show_condition.is_focused(w));
                let draft = s.document.editable().unwrap();
                assert!(draft.selected.is_none());
                assert_eq!(
                    (draft.workflow_bytes(), draft.editor().history_state()),
                    before
                );
            });
        }
        // A Variables tab left on this step yields to the field it covers.
        studio.update(cx, |s, _| s.leave_check_on(&parent));
        cx.simulate_event(KeyUpEvent { keystroke: enter });
        for _ in 0..2 {
            cx.update(|w, c| {
                assert!(w.simulate_next_frame(c) > 0);
                w.refresh();
                w.draw(c).clear(c);
            });
        }
        cx.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert!(s.debugger.is_none() && s.test_panel.is_none());
            assert!(s.condition_focus.is_rendered(w) && s.condition_focus.is_focused(w));
            assert_eq!(draft.selected.as_ref(), Some(&parent));
            assert!(matches!(
                draft.selected_node(),
                Some(Node::If {
                    condition: true,
                    ..
                })
            ));
            assert!(s.property.is_none() && s.no_open_form());
            assert!(s.workbench.drawer.is_none());
            assert_eq!(
                (draft.workflow_bytes(), draft.editor().history_state()),
                before
            );
            assert!(!draft.is_dirty());
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_controlling_if_waits_for_key_release_and_refuses_stale_targets(
        cx: &mut TestAppContext,
    ) {
        controlling_if_journey(cx, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_controlling_if_refuses_compact_marked_results_without_opening_drawer(
        cx: &mut TestAppContext,
    ) {
        controlling_if_journey(cx, true);
    }

    #[cfg(debug_assertions)]
    fn direct_arm_journey(cx: &mut TestAppContext, compact: bool) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut source: Value =
            serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
        let template = source["body"][0]["else"][0].clone();
        let action = |id: &str| {
            let mut step = template.clone();
            step["id"] = json!(id);
            step
        };
        source["body"][0]["id"] = json!("review_parent");
        source["body"][0]["then"] = json!([
            {
                "id": "hidden_nested_guard",
                "kind": "if",
                "condition": {"kind":"literal", "value":{"type":"Boolean", "value":true}},
                "then": [action("review_nested_only")],
                "else": []
            },
            action("review_then_1"),
            action("review_then_2")
        ]);
        source["body"][0]["else"] = json!([action("review_else_1")]);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&source).unwrap()).unwrap()
        else {
            panic!("SETUP: nested synthetic authoring fixture");
        };
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = if compact { Locale::Vi } else { Locale::En };
            s.apply_theme(compact, c);
            c.notify();
        });
        repaint(cx);
        let before = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            (draft.workflow_bytes(), draft.editor().history_state())
        });
        open_review(cx);
        cx.simulate_keystrokes("shift-tab");
        query(cx, "review_parent");
        cx.simulate_keystrokes("tab home");
        repaint(cx);
        assert!(cx.debug_bounds("debugger-then-child").is_none());
        assert!(cx.debug_bounds("debugger-else-child").is_none());

        cx.simulate_keystrokes("shift-tab");
        query(cx, "review_");
        cx.simulate_keystrokes("tab home");
        repaint(cx);
        let prior = studio.read_with(cx, |s, _| {
            let p = s.debugger.as_ref().unwrap();
            assert_eq!(p.row().unwrap().id.as_str(), "review_parent");
            assert!(
                p.visible_steps()
                    .any(|(_, step)| step.id.as_str() == "review_nested_only")
            );
            let receipt = p.arm_target(Branch::Then).unwrap();
            assert_eq!(receipt.child.as_str(), "review_then_1");
            assert_eq!(
                p.arm_target(Branch::Else).unwrap().child.as_str(),
                "review_else_1"
            );
            receipt
        });
        let expect_list = |cx: &mut VisualTestContext, id: &str| {
            cx.update(|w, c| {
                let s = studio.read(c);
                let panel = s
                    .debugger
                    .as_ref()
                    .expect("arm navigation must stay in Draft Review");
                assert!(panel.list.is_rendered(w) && panel.list.is_focused(w));
                assert_eq!(panel.row().unwrap().id.as_str(), id);
                let draft = s.document.editable().unwrap();
                assert!(draft.selected.is_none());
                assert_eq!(
                    (draft.workflow_bytes(), draft.editor().history_state()),
                    before
                );
                assert!(s.property.is_none() && s.test_panel.is_none() && s.no_open_form());
            });
        };
        let then = cx.debug_bounds("debugger-then-child").unwrap();
        let dialog = cx.debug_bounds("debugger-review").unwrap();
        assert!(then.size.width > px(0.) && then.size.height > px(0.));
        assert!(then.top() >= dialog.top() && then.bottom() <= dialog.bottom());
        assert!(then.left() >= dialog.left() && then.right() <= dialog.right());
        cx.simulate_keystrokes("shift-tab");
        repaint(cx);
        let then = cx.debug_bounds("debugger-then-child").unwrap();
        studio.update(cx, |s, _| {
            let search = s.debugger.as_mut().unwrap().search.as_mut().unwrap();
            // Test-only in-flight receipt with no intermediate repaint.
            // The actual pointer pair still dispatches through GPUI.
            search.ime_escape = Some(search.query.clone());
        });
        cx.simulate_mouse_down(then.center(), MouseButton::Left, Modifiers::default());
        cx.update(|w, c| {
            let p = studio.read(c).debugger.as_ref().unwrap();
            assert!(
                p.draft_search()
                    .unwrap()
                    .input
                    .focus_handle(c)
                    .is_focused(w)
            );
        });
        studio.update(cx, |s, _| {
            s.debugger
                .as_mut()
                .unwrap()
                .search
                .as_mut()
                .unwrap()
                .ime_escape = None;
        });
        cx.simulate_mouse_up(then.center(), MouseButton::Left, Modifiers::default());
        cx.update(|w, c| {
            let p = studio.read(c).debugger.as_ref().unwrap();
            assert!(
                p.draft_search()
                    .unwrap()
                    .input
                    .focus_handle(c)
                    .is_focused(w)
            );
            assert_eq!(p.row().unwrap().id.as_str(), "review_parent");
        });
        // The synthetic IME receipt can retire the painted arm controls.
        // The rejected press and release above are already checked. Paint the
        // now-ready results and take the target for a separate fresh gesture.
        repaint(cx);
        let fresh_then = cx
            .debug_bounds("debugger-then-child")
            .expect("ready Review paints a fresh Then control");
        let dialog = cx.debug_bounds("debugger-review").unwrap();
        assert!(fresh_then.size.width > px(0.) && fresh_then.size.height > px(0.));
        assert!(fresh_then.top() >= dialog.top() && fresh_then.bottom() <= dialog.bottom());
        assert!(fresh_then.left() >= dialog.left() && fresh_then.right() <= dialog.right());
        cx.simulate_click(fresh_then.center(), Modifiers::default());
        repaint(cx);
        expect_list(cx, "review_then_1");
        cx.update(|_, c| {
            let p = studio.read(c).debugger.as_ref().unwrap();
            let mut row = p
                .scroll
                .bounds_for_item(p.display_index(p.selected).unwrap())
                .unwrap();
            row.origin += p.scroll.offset();
            assert!(
                row.intersects(&p.scroll.bounds()),
                "eligible direct child was revealed"
            );
        });
        assert!(cx.debug_bounds("debugger-then-child").is_none());

        // A marked Action is eligible, but its If cannot become a marked
        // result. Filter activation must not offer any stale branch shortcut.
        cx.simulate_keystrokes("b");
        repaint(cx);
        let marked = cx.debug_bounds("debugger-mark-filter").unwrap();
        cx.simulate_click(marked.center(), Modifiers::default());
        repaint(cx);
        assert!(cx.debug_bounds("debugger-then-child").is_none());
        assert!(cx.debug_bounds("debugger-else-child").is_none());
        studio.read_with(cx, |s, _| {
            let p = s.debugger.as_ref().unwrap();
            assert!(p.draft_search().unwrap().marked_rows.is_some());
            assert!(
                p.visible_steps()
                    .map(|(_, step)| step.id.as_str())
                    .eq(["review_then_1"])
            );
        });

        cx.simulate_keystrokes("enter tab tab home");
        repaint(cx);
        expect_list(cx, "review_parent");
        studio.update_in(cx, |s, w, c| {
            let p = s.debugger.as_ref().unwrap();
            let fresh = p.arm_target(Branch::Then).unwrap();
            assert!(p.then_child.is_rendered(w) && p.else_child.is_rendered(w));
            assert_ne!(fresh.pin.generation, prior.pin.generation);
            assert_eq!(fresh.parent, prior.parent);
            assert_eq!(fresh.child, prior.child);
            // Inject a retired paint receipt and a fresh receipt with the
            // wrong nested target; neither is a native queued event.
            s.move_debugger_arm(&prior, w, c);
            let wrong = ArmTarget {
                child: Id::new("review_nested_only").unwrap(),
                ..fresh
            };
            s.move_debugger_arm(&wrong, w, c);
            assert_eq!(
                s.debugger.as_ref().unwrap().row().unwrap().id.as_str(),
                "review_parent"
            );
        });
        tab_to_review_control(&studio, cx, "shift-tab", "Else child", |p, _| {
            p.else_child.clone()
        });
        repaint(cx);
        cx.update(|w, c| {
            let p = studio.read(c).debugger.as_ref().unwrap();
            assert!(p.else_child.is_rendered(w) && p.else_child.is_focused(w));
        });
        let enter = Keystroke::parse("enter").unwrap();
        for is_held in [false, true] {
            cx.simulate_event(KeyDownEvent {
                keystroke: enter.clone(),
                is_held,
                prefer_character_input: false,
            });
            repaint(cx);
            cx.update(|w, c| {
                let p = studio.read(c).debugger.as_ref().unwrap();
                assert!(p.else_child.is_focused(w));
                assert_eq!(p.row().unwrap().id.as_str(), "review_parent");
            });
        }
        cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
        repaint(cx);
        expect_list(cx, "review_else_1");
        studio.read_with(cx, |s, c| {
            let p = s.debugger.as_ref().unwrap();
            assert_eq!(p.draft_search().unwrap().input.read(c).value(), "review_");
            let marks = &s.document.editable().unwrap().debugger_marks.1;
            assert_eq!(marks.len(), 1);
            assert!(marks.contains(&Id::new("review_then_1").unwrap()));
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_arm_controls_move_only_to_filtered_direct_children_en_wide(
        cx: &mut TestAppContext,
    ) {
        direct_arm_journey(cx, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_arm_controls_move_only_to_filtered_direct_children_vi_compact(
        cx: &mut TestAppContext,
    ) {
        direct_arm_journey(cx, true);
    }

    #[cfg(debug_assertions)]
    fn parent_in_list_journey(cx: &mut TestAppContext, compact: bool) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut source: Value =
            serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
        let template = source["body"][0]["else"][0].clone();
        let action = |id: &str| {
            let mut step = template.clone();
            step["id"] = json!(id);
            step
        };
        source["body"][0]["id"] = json!("review_outer");
        source["body"][0]["then"] = json!([]);
        source["body"][0]["else"] = json!([{
            "id": "review_inner",
            "kind": "if",
            "condition": {"kind":"literal", "value":{"type":"Boolean", "value":true}},
            "then": [action("review_then")],
            "else": [action("review_else")]
        }]);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&source).unwrap()).unwrap()
        else {
            panic!("SETUP: nested synthetic authoring fixture");
        };
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = if compact { Locale::Vi } else { Locale::En };
            s.apply_theme(compact, c);
            c.notify();
        });
        repaint(cx);
        let before = studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                s.workbench.drawer,
            )
        });
        open_review(cx);
        assert!(cx.debug_bounds("debugger-parent-in-list").is_none());
        cx.simulate_keystrokes("shift-tab");
        query(cx, "review_");
        cx.simulate_keystrokes("tab home down");
        repaint(cx);

        let expect = |cx: &mut VisualTestContext, id: &str| {
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s
                    .debugger
                    .as_ref()
                    .expect("list navigation must stay in Review");
                assert!(p.list.is_rendered(w) && p.list.is_focused(w));
                assert_eq!(p.row().unwrap().id.as_str(), id);
                let d = s.document.editable().unwrap();
                assert!(d.selected.is_none());
                assert_eq!(
                    (
                        d.workflow_bytes(),
                        d.editor().history_state(),
                        s.workbench.drawer
                    ),
                    before
                );
                assert!(s.property.is_none() && s.no_open_form() && s.test_panel.is_none());
            });
        };
        let click = |cx: &mut VisualTestContext, control: &'static str| {
            let button = cx.debug_bounds(control).unwrap();
            let dialog = cx.debug_bounds("debugger-review").unwrap();
            assert!(button.size.width > px(0.) && button.size.height > px(0.));
            assert!(button.top() >= dialog.top() && button.bottom() <= dialog.bottom());
            assert!(button.left() >= dialog.left() && button.right() <= dialog.right());
            cx.simulate_click(button.center(), Modifiers::default());
            repaint(cx);
        };

        expect(cx, "review_inner");
        click(cx, "debugger-then-child");
        expect(cx, "review_then");
        let old = studio.read_with(cx, |s, _| {
            let p = s.debugger.as_ref().unwrap();
            let target = p.parent_target().unwrap();
            assert_eq!(target.parent.as_str(), "review_inner");
            assert_eq!(target.child.as_str(), "review_then");
            target
        });
        assert_eq!(
            cx.debug_bounds("debugger-show-condition").is_some(),
            !compact
        );
        cx.simulate_keystrokes("shift-tab");
        query(cx, "review_then");
        cx.simulate_keystrokes("tab");
        repaint(cx);
        expect(cx, "review_then");
        assert!(cx.debug_bounds("debugger-parent-in-list").is_none());
        studio.update_in(cx, |s, w, c| {
            // Direct receipt injection, not a claim about native pointer timing.
            s.move_debugger_arm(&old, w, c);
            assert_eq!(
                s.debugger.as_ref().unwrap().row().unwrap().id.as_str(),
                "review_then"
            );
        });
        cx.simulate_keystrokes("shift-tab");
        query(cx, "review_");
        cx.simulate_keystrokes("tab");
        repaint(cx);
        expect(cx, "review_then");
        studio.update_in(cx, |s, w, c| {
            let p = s.debugger.as_ref().unwrap();
            let new = p.parent_target().unwrap();
            assert_ne!(old.pin.generation, new.pin.generation);
            assert_eq!(old.parent, new.parent);
            assert_eq!(old.child, new.child);
            assert!(p.parent_in_list.is_rendered(w));
            s.move_debugger_arm(&old, w, c);
            assert_eq!(
                s.debugger.as_ref().unwrap().row().unwrap().id.as_str(),
                "review_then"
            );
        });
        click(cx, "debugger-parent-in-list");
        expect(cx, "review_inner");
        cx.update(|_, c| {
            let p = studio.read(c).debugger.as_ref().unwrap();
            let mut row = p
                .scroll
                .bounds_for_item(p.display_index(p.selected).unwrap())
                .unwrap();
            row.origin += p.scroll.offset();
            assert!(row.intersects(&p.scroll.bounds()));
        });

        click(cx, "debugger-else-child");
        expect(cx, "review_else");
        cx.simulate_keystrokes("b");
        repaint(cx);
        click(cx, "debugger-mark-filter");
        assert!(cx.debug_bounds("debugger-parent-in-list").is_none());
        cx.simulate_keystrokes("enter tab tab");
        repaint(cx);
        expect(cx, "review_else");
        tab_to_review_control(&studio, cx, "shift-tab", "Parent in list", |p, _| {
            p.parent_in_list.clone()
        });
        repaint(cx);
        cx.update(|w, c| {
            let p = studio.read(c).debugger.as_ref().unwrap();
            assert!(p.parent_in_list.is_rendered(w) && p.parent_in_list.is_focused(w));
        });
        let enter = Keystroke::parse("enter").unwrap();
        for is_held in [false, true] {
            cx.simulate_event(KeyDownEvent {
                keystroke: enter.clone(),
                is_held,
                prefer_character_input: false,
            });
            repaint(cx);
            studio.read_with(cx, |s, _| {
                assert_eq!(
                    s.debugger.as_ref().unwrap().row().unwrap().id.as_str(),
                    "review_else"
                );
            });
        }
        cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
        repaint(cx);
        expect(cx, "review_inner");
        studio.read_with(cx, |s, c| {
            let p = s.debugger.as_ref().unwrap();
            assert_eq!(p.draft_search().unwrap().input.read(c).value(), "review_");
            let marks = &s.document.editable().unwrap().debugger_marks.1;
            assert_eq!(marks.len(), 1);
            assert!(marks.contains(&Id::new("review_else").unwrap()));
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_returns_to_visible_parent_if_without_showing_inspector_en_wide(
        cx: &mut TestAppContext,
    ) {
        parent_in_list_journey(cx, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_returns_to_visible_parent_if_without_showing_inspector_vi_compact(
        cx: &mut TestAppContext,
    ) {
        parent_in_list_journey(cx, true);
    }
    #[cfg(debug_assertions)]
    fn authored_location_journey(cx: &mut TestAppContext, compact: bool) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut wire: Value =
            serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
        let log = wire["body"][0]["else"][0].clone();
        let selected_id = format!("location_selected_{}", "x".repeat(65));
        let mut selected = log.clone();
        selected["id"] = json!(&selected_id);
        let inner = json!({
            "id": "inner_location",
            "kind": "if",
            "condition": {"kind":"literal","value":{"type":"Boolean","value":true}},
            "then": [selected],
            "else": []
        });
        wire["body"][0]["id"] = json!("outer_location");
        wire["body"][0]["then"] = json!([]);
        wire["body"][0]["else"] = json!([inner]);
        let body = wire["body"].as_array_mut().unwrap();
        drop(body.splice(
            0..0,
            (0..28).map(|i| {
                let mut row = log.clone();
                row["id"] = json!(format!("location_item_{i:02}"));
                row
            }),
        ));
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("SETUP: valid memory-only workflow");
        };
        let locale = if compact { Locale::Vi } else { Locale::En };
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = locale;
            s.apply_theme(compact, c);
            c.notify();
        });
        repaint(cx);
        open_review(cx);
        cx.simulate_accessibility_activation();
        cx.simulate_keystrokes("shift-tab");
        if compact {
            query(cx, &selected_id);
            cx.simulate_keystrokes("tab end b");
            repaint(cx);
            let filter = cx.debug_bounds("debugger-mark-filter").unwrap();
            cx.simulate_click(filter.center(), Modifiers::default());
        } else {
            query(cx, "location");
            cx.simulate_keystrokes("tab end");
        }
        repaint(cx);
        let read_review = |s: &Studio, c: &App| {
            let p = s.debugger.as_ref().unwrap();
            let search = p.draft_search().unwrap();
            let d = s.document.editable().unwrap();
            (
                search.input.read(c).value().to_owned(),
                search.marked_rows.is_some(),
                p.row().unwrap().id.clone(),
                p.scroll.offset().y,
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected.clone(),
                d.debugger_marks.1.clone(),
            )
        };
        let before = studio.read_with(cx, read_review);
        assert_eq!(before.1, compact);
        assert_eq!(before.2.as_str(), selected_id);
        if !compact {
            assert!(
                before.3 < px(0.),
                "wide results must have actually scrolled"
            );
        }
        let (old_pin, old_id, old_epoch) = studio.read_with(cx, |s, _| {
            let p = s.debugger.as_ref().unwrap();
            (
                p.draft_search().unwrap().pin(),
                p.row().unwrap().id.clone(),
                p.location_epoch,
            )
        });
        let location = cx.debug_bounds("debugger-step-location").unwrap();
        let review = cx.debug_bounds("debugger-review").unwrap();
        assert!(location.size.width > px(0.) && location.size.height > px(0.));
        assert!(location.left() >= review.left() && location.right() <= review.right());
        assert!(location.top() >= review.top() && location.bottom() <= review.bottom());
        cx.simulate_click(location.center(), Modifiers::default());
        repaint(cx);
        let details = cx.debug_bounds("debugger-location").unwrap();
        for selector in ["debugger-location-body", "debugger-location-back"] {
            let child = cx.debug_bounds(selector).unwrap();
            assert!(child.size.width > px(0.) && child.size.height > px(0.));
            assert!(child.left() >= details.left() && child.right() <= details.right());
            assert!(child.top() >= details.top() && child.bottom() <= details.bottom());
        }
        assert!(cx.debug_bounds("debugger-review").is_none());
        assert!(cx.debug_bounds("debugger-show-step").is_none());
        assert!(cx.debug_bounds("debugger-mark").is_none());
        assert!(cx.debug_bounds("debugger-location-branch-0").is_some());
        assert!(cx.debug_bounds("debugger-location-branch-1").is_some());
        assert!(cx.debug_bounds("debugger-location-branch-2").is_none());
        let old_back = cx.update(|w, c| {
            let p = studio.read(c).debugger.as_ref().unwrap();
            let current = p.location.as_ref().unwrap();
            assert!(current.body.is_rendered(w) && current.body.is_focused(w));
            let path = p.authored_path().unwrap();
            assert_eq!(
                path.iter()
                    .map(|(step, branch)| (step.id.as_str(), *branch))
                    .collect::<Vec<_>>(),
                [
                    ("outer_location", Branch::Else),
                    ("inner_location", Branch::Then)
                ]
            );
            let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let nodes = tree["nodes"].as_object().unwrap();
            let has = |role: &str, text: &str| {
                nodes
                    .values()
                    .any(|n| n["aria"]["role"] == role && n["aria"]["label"] == text)
            };
            let heading = locale.label(Msg::Source("Step location", "Vị trí bước"));
            let back = locale.label(Msg::Source("Back to results", "Về kết quả"));
            assert!(has("Dialog", heading) && has("Button", back));
            assert!(has(
                "Group",
                &format!("{} · {selected_id}", p.row().unwrap().title)
            ));
            for (parent, branch) in path {
                let translated = locale.label(if branch == Branch::Then {
                    Msg::ThenBranch
                } else {
                    Msg::ElseBranch
                });
                assert!(has(
                    "Group",
                    &format!("{} · {} · {translated}", parent.title, parent.id.as_str())
                ));
            }
            assert!(!tree.to_string().contains("Request incomplete."));
            current.back.clone()
        });

        cx.simulate_keystrokes("ctrl-s ctrl-k b tab");
        repaint(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let p = s.debugger.as_ref().unwrap();
            let page = p.location.as_ref().unwrap();
            assert!(page.back.is_focused(w) && page.back.is_rendered(w));
            assert!(s.property.is_none() && s.palette.is_none() && !s.file_busy);
        });
        // An explicit GPUI key release, not the KeyDown-only helper, invokes Back.
        let enter = Keystroke::parse("enter").unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: enter.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        assert!(studio.read_with(cx, |s, _| s.debugger.as_ref().unwrap().location.is_some()));
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: enter.clone(),
        });
        repaint(cx);
        assert_eq!(studio.read_with(cx, read_review), before);
        studio.update_in(cx, |s, w, c| {
            let p = s.debugger.as_ref().unwrap();
            assert!(p.location_button.is_rendered(w) && p.location_button.is_focused(w));
            assert!(!s.can_open_step_location(&old_pin, &old_id, old_epoch, w, c));
            // Inject only the old control token; do not claim a native race.
            s.open_step_location(&old_pin, &old_id, old_epoch, w, c);
            assert!(s.debugger.as_ref().unwrap().location.is_none());
        });

        cx.simulate_event(KeyDownEvent {
            keystroke: enter.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
        repaint(cx);
        studio.update_in(cx, |s, w, c| {
            let p = s.debugger.as_ref().unwrap().location.as_ref().unwrap();
            assert_ne!(p.back, old_back);
            s.close_step_location(&old_back, w, c);
            assert!(s.debugger.as_ref().unwrap().location.is_some());
        });
        cx.simulate_keystrokes("escape");
        repaint(cx);
        cx.simulate_event(KeyDownEvent {
            keystroke: Keystroke::parse("escape").unwrap(),
            is_held: true,
            prefer_character_input: false,
        });
        repaint(cx);
        assert_eq!(studio.read_with(cx, read_review), before);
        assert!(cx.debug_bounds("debugger-location").is_none());
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.debugger.as_ref().unwrap().location_button.is_focused(w));
            assert!(
                s.property.is_none() && s.test_panel.is_none() && s.live_presentation.is_none()
            );
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_step_location_returns_to_scrolled_results_en_wide(cx: &mut TestAppContext) {
        authored_location_journey(cx, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_step_location_preserves_marked_exact_query_vi_compact(cx: &mut TestAppContext) {
        authored_location_journey(cx, true);
    }
    #[cfg(debug_assertions)]
    fn designer_location_beyond_rows(cx: &mut TestAppContext, compact: bool) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut wire: Value =
            serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
        let template = wire["body"][0]["else"][0].clone();
        let log = |id: String| {
            let mut step = template.clone();
            step["id"] = json!(id);
            step
        };
        wire["body"][0]["id"] = json!("boundary_outer");
        wire["body"][0]["then"] = json!([log("earlier_arm".into())]);
        wire["body"][0]["else"] = json!([{
            "id": "boundary_inner",
            "kind": "if",
            "condition": {"kind":"literal","value":{"type":"Boolean","value":false}},
            "then": [log("deep_selected".into())],
            "else": []
        }]);
        drop(
            wire["body"]
                .as_array_mut()
                .unwrap()
                .splice(0..0, (0..255).map(|n| log(format!("prefix_{n:03}")))),
        );
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("SETUP: bounded synthetic long draft");
        };
        let locale = if compact { Locale::Vi } else { Locale::En };
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = locale;
            s.apply_theme(compact, c);
            c.notify();
        });
        repaint(cx);

        // Real Designer route: End in Steps selects the last stable ID.
        cx.simulate_keystrokes("alt-3 end");
        repaint(cx);
        let before = cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "deep_selected");
            assert!(
                s.canvas_controls.borrow()["node-deep_selected"]
                    .focus
                    .is_focused(w)
            );
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected.clone(),
            )
        });
        open_review(cx);
        cx.simulate_accessibility_activation();
        repaint(cx);
        let (pin, selected, epoch) = studio.read_with(cx, |s, _| {
            let p = s.debugger.as_ref().unwrap();
            assert_eq!(p.steps.total, 259);
            assert_eq!(p.steps.visible.len(), 256);
            assert_eq!(p.visible_steps().count(), 256);
            assert!(
                p.steps
                    .visible
                    .iter()
                    .take(255)
                    .enumerate()
                    .all(|(i, row)| row.id.as_str() == format!("prefix_{i:03}"))
            );
            assert_eq!(
                p.steps.visible.last().unwrap().id.as_str(),
                "boundary_outer"
            );
            let selected = p.steps.designer_location.as_ref().unwrap();
            assert_eq!(selected.step.id.as_str(), "deep_selected");
            (
                p.draft_search().unwrap().pin(),
                selected.step.id.clone(),
                p.location_epoch,
            )
        });

        // Same revision is not enough: an explicitly injected change to the
        // Designer selection retires the old Review receipt without navigation.
        studio.update_in(cx, |s, w, c| {
            let d = s.document.editable_mut().unwrap();
            let original = d.selected.replace(Id::new("prefix_000").unwrap());
            assert!(!s.can_open_location(LocationSource::Designer, &pin, &selected, epoch, w, c));
            s.document.editable_mut().unwrap().selected = original;
        });

        cx.simulate_keystrokes("shift-tab");
        query(cx, "deep_selected");
        repaint(cx);
        assert!(cx.debug_bounds("debugger-designer-location").is_none());
        cx.update(|w, c| {
            let s = studio.read(c);
            assert_eq!(s.debugger.as_ref().unwrap().visible_steps().count(), 0);
            assert!(!s.can_open_location(LocationSource::Designer, &pin, &selected, epoch, w, c));
            let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let label = locale.label(Msg::Source(
                "No matching steps in the browse list",
                "Không có bước phù hợp trong danh sách duyệt",
            ));
            assert!(
                tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|n| n["aria"]["role"] == "Status" && n["aria"]["label"] == label)
            );
        });
        cx.simulate_keystrokes("ctrl-a backspace tab b");
        repaint(cx);
        let marks = cx.debug_bounds("debugger-mark-filter").unwrap();
        cx.simulate_click(marks.center(), Modifiers::default());
        repaint(cx);
        assert!(cx.debug_bounds("debugger-designer-location").is_none());
        studio.read_with(cx, |s, _| {
            assert_eq!(s.debugger.as_ref().unwrap().visible_steps().count(), 1);
        });
        let marks = cx.debug_bounds("debugger-mark-filter").unwrap();
        cx.simulate_click(marks.center(), Modifiers::default());
        repaint(cx);
        tab_to_review_control(&studio, cx, "tab", "Review results", |p, _| p.list.clone());
        cx.simulate_keystrokes("b");
        repaint(cx);
        studio.read_with(cx, |s, c| {
            let search = s.debugger.as_ref().unwrap().draft_search().unwrap();
            assert!(search.query.is_empty() && search.ready(c) && search.marked_rows.is_none());
            assert!(s.document.editable().unwrap().debugger_marks.1.is_empty());
        });

        let button = cx.debug_bounds("debugger-designer-location").unwrap();
        let review = cx.debug_bounds("debugger-review").unwrap();
        assert!(button.size.width > px(0.) && button.size.height > px(0.));
        assert!(button.left() >= review.left() && button.right() <= review.right());
        assert!(button.top() >= review.top() && button.bottom() <= review.bottom());
        if compact {
            // Reach the rendered control by Tab and activate only on matching key release.
            tab_to_review_control(&studio, cx, "tab", "Designer Location", |p, _| {
                p.designer_location_button.clone()
            });
            cx.update(|w, c| {
                assert!(
                    studio
                        .read(c)
                        .debugger
                        .as_ref()
                        .unwrap()
                        .designer_location_button
                        .is_focused(w)
                )
            });
            let enter = Keystroke::parse("enter").unwrap();
            cx.simulate_event(KeyDownEvent {
                keystroke: enter.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            assert!(studio.read_with(cx, |s, _| s.debugger.as_ref().unwrap().location.is_none()));
            cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
        } else {
            cx.simulate_click(button.center(), Modifiers::default());
        }
        repaint(cx);
        assert!(
            cx.debug_bounds("debugger-location").is_some()
                && cx.debug_bounds("debugger-review").is_none()
        );
        cx.update(|w, c| {
            let s = studio.read(c);
            let p = s.debugger.as_ref().unwrap();
            let location = p.location.as_ref().unwrap();
            assert!(location.source == LocationSource::Designer && location.body.is_focused(w));
            let selected = p.steps.designer_location.as_ref().unwrap();
            assert_eq!(
                selected
                    .ancestors
                    .iter()
                    .map(|(node, arm)| (node.id.as_str(), *arm))
                    .collect::<Vec<_>>(),
                [
                    ("boundary_outer", Branch::Else),
                    ("boundary_inner", Branch::Then)
                ]
            );
            let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let nodes = tree["nodes"].as_object().unwrap();
            let has = |label: &str| {
                nodes
                    .values()
                    .any(|n| n["aria"]["role"] == "Group" && n["aria"]["label"] == label)
            };
            assert!(has(&format!("{} · deep_selected", selected.step.title)));
            for (parent, branch) in &selected.ancestors {
                let arm = locale.label(if *branch == Branch::Then {
                    Msg::ThenBranch
                } else {
                    Msg::ElseBranch
                });
                assert!(has(&format!(
                    "{} · {} · {arm}",
                    parent.title,
                    parent.id.as_str()
                )));
            }
            assert!(!tree.to_string().contains("Request incomplete."));
        });

        cx.simulate_keystrokes("escape");
        repaint(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let p = s.debugger.as_ref().unwrap();
            let d = s.document.editable().unwrap();
            assert!(p.location.is_none() && p.designer_location_button.is_focused(w));
            assert_eq!(p.visible_steps().count(), 256);
            assert_eq!(
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone()
                ),
                before
            );
            assert!(
                d.debugger_marks.1.is_empty() && s.test_panel.is_none() && s.property.is_none()
            );
        });
        cx.simulate_keystrokes("escape");
        repaint(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(
                s.debugger.is_none()
                    && s.canvas_controls.borrow()["node-deep_selected"]
                        .focus
                        .is_focused(w)
            );
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_inspects_selected_designer_step_beyond_cap_en_wide(cx: &mut TestAppContext) {
        designer_location_beyond_rows(cx, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_inspects_selected_designer_step_beyond_cap_vi_compact(cx: &mut TestAppContext) {
        designer_location_beyond_rows(cx, true);
    }
    #[cfg(debug_assertions)]
    fn blocked_review_fixture(
        cx: &mut TestAppContext,
        compact: bool,
    ) -> (Entity<Studio>, &mut VisualTestContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut source: Value =
            serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
        let template = source["body"][0]["else"][0].clone();
        let mut nodes: Vec<_> = (0..26)
            .map(|i| {
                let mut node = template.clone();
                node["id"] = json!(format!("review_row_{i:02}"));
                node
            })
            .collect();
        let mut blank = template;
        blank["id"] = json!("review_row_26");
        // Actual Blocked branch with an existing controlling-If action.
        blank["inputs"]["message"]["value"]["value"] = json!("");
        nodes.push(json!({
            "id": "control_boundary", "kind": "if",
            "condition": {"kind":"literal","value":{"type":"Boolean","value":true}},
            "then": [blank], "else": []
        }));
        source["body"] = Value::Array(nodes);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&source).unwrap()).unwrap()
        else {
            panic!("SETUP: memory-only editable workflow");
        };
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = if compact { Locale::Vi } else { Locale::En };
            s.apply_theme(compact, c);
            c.notify();
        });
        repaint(cx);
        (studio, cx)
    }

    #[cfg(debug_assertions)]
    fn check_return_journey(cx: &mut TestAppContext, compact: bool) {
        let (studio, cx) = blocked_review_fixture(cx, compact);
        open_review(cx);
        cx.simulate_accessibility_activation();
        cx.simulate_keystrokes("shift-tab");
        query(cx, "review_row");
        cx.simulate_keystrokes("tab home");
        for _ in 0..27 {
            cx.simulate_keystrokes("b down");
        }
        repaint(cx);
        let mark_filter = cx.debug_bounds("debugger-mark-filter").unwrap();
        cx.simulate_click(mark_filter.center(), Modifiers::default());
        repaint(cx);
        cx.simulate_keystrokes("tab tab end");
        repaint(cx);
        let snapshot = |s: &Studio, c: &App| {
            let panel = s.debugger.as_ref().unwrap();
            let search = panel.draft_search().unwrap();
            let draft = s.document.editable().unwrap();
            (
                search.input.entity_id(),
                search.input.read(c).value().to_owned(),
                search.marked_rows.clone(),
                panel.row().unwrap().id.clone(),
                panel.scroll.offset(),
                panel.visible_steps().count(),
                draft.debugger_marks.1.clone(),
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
            )
        };
        let before = studio.read_with(cx, snapshot);
        assert_eq!(before.1, "review_row");
        assert_eq!(before.2.as_ref().unwrap().len(), 27);
        assert_eq!(before.3.as_str(), "review_row_26");
        assert!(before.4.y < px(0.));
        assert_eq!(before.5, 27);
        let retired = studio.read_with(cx, |s, _| {
            s.debugger.as_ref().unwrap().draft_search().unwrap().pin()
        });

        if compact {
            cx.simulate_keystrokes("tab tab tab tab tab");
            repaint(cx);
            cx.update(|w, c| {
                assert!(
                    studio
                        .read(c)
                        .debugger
                        .as_ref()
                        .unwrap()
                        .check
                        .is_focused(w)
                )
            });
            let enter = Keystroke::parse("enter").unwrap();
            for is_held in [false, true] {
                cx.simulate_event(KeyDownEvent {
                    keystroke: enter.clone(),
                    is_held,
                    prefer_character_input: false,
                });
            }
            assert!(studio.read_with(cx, |s, _| s.debugger.is_some() && s.test_panel.is_none()));
            cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
        } else {
            let check = cx.debug_bounds("debugger-check").unwrap();
            cx.simulate_click(check.center(), Modifiers::default());
        }
        repaint(cx);
        assert!(cx.debug_bounds("debugger-review").is_none());
        assert!(cx.debug_bounds("test-results").is_some());
        studio.read_with(cx, |s, _| {
            assert!(
                s.debugger.is_none()
                    && s.test_panel.is_some()
                    && s.property.is_none()
                    && s.no_open_form()
                    && s.live_presentation.is_none()
            )
        });

        // First Escape from an actual Guide visit stays in Problems.
        cx.simulate_keystrokes("f1");
        repaint(cx);
        assert!(cx.debug_bounds("test-help-body").is_some());
        cx.simulate_keystrokes("escape");
        repaint(cx);
        assert!(cx.debug_bounds("test-help-body").is_none());
        let results = cx.debug_bounds("test-results").unwrap();
        let back = cx.debug_bounds("test-back").unwrap();
        let if_control = cx.debug_bounds("test-condition").unwrap();
        let action = cx.debug_bounds("test-action").unwrap();
        assert!(results.bottom() <= action.top());
        assert!(back.size.width > px(0.) && back.size.height > px(0.));
        assert!(back.right() <= if_control.left() && if_control.right() <= action.left());
        if compact {
            assert!(
                back.left() >= px(0.) && action.right() <= px(352.) && action.bottom() <= px(320.)
            );
        }
        cx.update(|w, c| {
            let label = studio
                .read(c)
                .locale
                .label(Msg::Source("Back to Draft Review", "Quay lại xem bản nháp"));
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            assert!(
                tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|n| n["aria"]["role"] == "Button" && n["aria"]["label"] == label)
            );
        });
        if compact {
            cx.simulate_keystrokes("escape");
            repaint(cx);
            cx.simulate_event(KeyDownEvent {
                keystroke: Keystroke::parse("escape").unwrap(),
                is_held: true,
                prefer_character_input: false,
            });
        } else {
            let back = cx.debug_bounds("test-back").unwrap();
            cx.simulate_click(back.center(), Modifiers::default());
        }
        repaint(cx);
        assert!(cx.debug_bounds("test-results").is_none());
        assert!(cx.debug_bounds("debugger-review").is_some());
        assert_eq!(studio.read_with(cx, snapshot), before);
        studio.update_in(cx, |s, w, c| {
            let restored = s.debugger.as_ref().unwrap();
            assert!(restored.check.is_rendered(w) && restored.check.is_focused(w));
            assert_ne!(
                restored.draft_search().unwrap().generation,
                retired.generation
            );
            // Synthetic old paint token after returning; it cannot reopen Check.
            s.check_from_review(&retired, w, c);
            assert!(s.debugger.is_some() && s.test_panel.is_none());
        });
        cx.simulate_keystrokes("escape");
        repaint(cx);
        assert!(studio.read_with(cx, |s, _| s.debugger.is_none()));
        // Opened by itself, it still owns the old diagnostic return, not Review.
        cx.simulate_keystrokes("ctrl-alt-f5");
        repaint(cx);
        assert!(cx.debug_bounds("test-results").is_some());
        cx.simulate_keystrokes("escape");
        repaint(cx);
        assert!(studio.read_with(cx, |s, _| s.debugger.is_none()
            && s.test_panel.is_none()
            && s.property.is_none()
            && s.no_open_form()));
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_check_returns_to_exact_marked_results_en_wide(cx: &mut TestAppContext) {
        check_return_journey(cx, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_check_returns_to_exact_marked_results_vi_compact(cx: &mut TestAppContext) {
        check_return_journey(cx, true);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_check_return_refuses_same_wire_replacement(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        let (studio, cx) = blocked_review_fixture(cx, false);
        open_review(cx);
        let at = cx.debug_bounds("debugger-check").unwrap();
        cx.simulate_click(at.center(), Modifiers::default());
        repaint(cx);
        assert!(cx.debug_bounds("test-results").is_some());
        studio.update(cx, |s, c| {
            // Synthetic draft-instance race, deliberately keep workflow ID,
            // bytes, revision and the outer Studio session token identical.
            let same_wire = s.document.editable().unwrap().workflow_bytes();
            let OpenedWorkflow::Editable(replacement) = decode(&same_wire).unwrap() else {
                panic!("SETUP: replacement must be editable");
            };
            s.document = Document::Editable(Box::new(Draft::new(replacement)));
            c.notify();
        });
        repaint(cx);
        cx.simulate_keystrokes("escape");
        repaint(cx);
        assert!(studio.read_with(cx, |s, _| s.test_panel.is_none()
            && s.debugger.is_none()
            && s.property.is_none()
            && s.no_open_form()));
    }
    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_copied_action_version_filters_only_exact_authored_steps(
        app: &mut TestAppContext,
    ) {
        app.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        for locale in [Locale::En, Locale::Vi] {
            let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let mut source: serde_json::Value =
                serde_json::from_str(include_str!("../samples/test-portable-text.lwflow")).unwrap();
            source["body"] = serde_json::json!([
                {"id":"wait_legacy","kind":"action","action":"system.wait","version":1,
                 "inputs":{"duration":{"kind":"literal","value":{"type":"Duration","value":0}}},"outputs":{}},
                {"id":"wait_modern","kind":"action","action":"system.wait","version":2,
                 "inputs":{"duration":{"kind":"literal","value":{"type":"Duration","value":0}}},"outputs":{}}
            ]);
            let lensweft_editor::workflow::OpenedWorkflow::Editable(workflow) =
                lensweft_editor::workflow::decode(&serde_json::to_vec(&source).unwrap()).unwrap()
            else {
                panic!("expected two authored Wait versions");
            };
            cx.simulate_resize(if locale == Locale::En {
                size(px(1320.), px(820.))
            } else {
                size(px(352.), px(320.))
            });
            cx.simulate_accessibility_activation();
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(
                    Document::Editable(Box::new(Draft::new(workflow))),
                    "Fixture",
                    w,
                    c,
                );
                w.activate_window();
            });
            let capture = |s: &Studio, _: &App| {
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone(),
                )
            };
            let before = studio.read_with(cx, capture);
            repaint(cx);
            open_review(cx);
            cx.simulate_keystrokes("ctrl-f");
            repaint(cx);
            for (needle, expected) in [
                ("system.wait", vec!["wait_legacy", "wait_modern"]),
                ("  SYSTEM.WAIT@1  ", vec!["wait_legacy"]),
                ("system.wait@3", vec![]),
                ("system.wait@4294967296", vec![]),
                ("wait_legacy", vec!["wait_legacy"]),
                ("system.wait@2", vec!["wait_modern"]),
            ] {
                query(cx, needle);
                studio.read_with(cx, |s, _| {
                    let p = s.debugger.as_ref().unwrap();
                    assert!(
                        p.visible_steps()
                            .map(|(_, step)| step.id.as_str())
                            .eq(expected),
                        "DRAFT_REVIEW_VERSIONED_ACTION_ID_MISSING: {needle}"
                    );
                });
            }
            cx.simulate_keystrokes("tab home");
            repaint(cx);
            let location = cx.debug_bounds("debugger-step-location").unwrap();
            cx.simulate_click(location.center(), Default::default());
            repaint(cx);
            studio.read_with(cx, |s, _| {
                assert_eq!(
                    s.debugger
                        .as_ref()
                        .unwrap()
                        .location
                        .as_ref()
                        .unwrap()
                        .result
                        .as_str(),
                    "wait_modern"
                );
            });
            cx.simulate_keystrokes("escape");
            repaint(cx);
            studio.read_with(cx, |s, c| {
                let p = s.debugger.as_ref().unwrap();
                assert_eq!(p.draft_search().unwrap().query, "system.wait@2");
                assert_eq!(p.row().unwrap().id.as_str(), "wait_modern");
                assert_eq!(capture(s, c), before);
            });
        }
    }

    #[cfg(debug_assertions)]
    fn action_id_review_journey(cx: &mut TestAppContext, compact: bool) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut source: Value =
            serde_json::from_str(include_str!("../samples/test-portable-text.lwflow")).unwrap();
        let mut destination = source["variables"][0].clone();
        destination["id"] = json!("clean_second");
        destination["name"] = json!("Second result");
        source["variables"]
            .as_array_mut()
            .unwrap()
            .push(destination);
        source["body"][0]["id"] = json!("replace_target");
        let mut second = source["body"][0].clone();
        second["id"] = json!("another_step");
        second["outputs"]["text"] = json!("clean_second");
        source["body"].as_array_mut().unwrap().extend([second, json!({
            "id":"replace_target_copy", "kind":"action", "action":"system.log", "version":1,
            "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":"synthetic nonmatch"}}},
            "outputs":{}
        }), json!({
            "id":"condition_step", "kind":"if",
            "condition":{"kind":"literal","value":{"type":"Boolean","value":false}},
            "then":[], "else":[]
        })]);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&source).unwrap()).unwrap()
        else {
            panic!("SETUP: in-memory catalog and node identities");
        };
        let locale = if compact { Locale::Vi } else { Locale::En };
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = locale;
            s.apply_theme(compact, c);
            c.notify();
        });
        repaint(cx);
        let before = studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected.clone(),
            )
        });

        open_review(cx);
        cx.simulate_accessibility_activation();
        cx.simulate_keystrokes("shift-tab");
        let title = studio.read_with(cx, |s, _| {
            s.debugger.as_ref().unwrap().steps.visible[0].title.clone()
        });
        let results = |cx: &mut VisualTestContext, expected: &[&str]| {
            studio.read_with(cx, |s, _| {
                let p = s.debugger.as_ref().unwrap();
                assert!(
                    p.visible_steps()
                        .map(|(_, step)| step.id.as_str())
                        .eq(expected.iter().copied())
                );
            });
        };
        query(cx, &crate::catalog::fold_search(&title));
        results(cx, &["replace_target", "another_step"]);
        // An exact stable node ID remains more specific than a similar ID.
        query(cx, "replace_target");
        results(cx, &["replace_target"]);
        let stale = studio.read_with(cx, |s, _| {
            s.debugger.as_ref().unwrap().draft_search().unwrap().pin()
        });
        query(cx, "text.replac");
        results(cx, &[]);
        query(cx, "system.log");
        results(cx, &["replace_target_copy"]);
        query(cx, "  TEXT.REPLACE  ");
        results(cx, &["replace_target", "another_step"]);

        studio.update_in(cx, |s, w, c| {
            let search = s.debugger.as_ref().unwrap().draft_search().unwrap();
            let id = Id::new("replace_target").unwrap();
            let fresh = search.pin();
            let input = search.input.clone();
            let committed = search.query.clone();
            assert!(s.debug_search_target(&stale, &id, c).is_none());
            assert!(s.debug_search_target(&fresh, &id, c).is_some());
            // A synthetic uncommitted input contrast, not native IME evidence.
            input.update(c, |state, c| state.set_value("text.replac", w, c));
            assert!(s.debug_search_target(&fresh, &id, c).is_none());
            assert!(input.focus_handle(c).is_focused(w));
            input.update(c, |state, c| state.set_value(committed, w, c));
        });
        repaint(cx);
        cx.simulate_keystrokes("tab home b");
        repaint(cx);
        let toggle = cx.debug_bounds("debugger-mark-filter").unwrap();
        cx.simulate_click(toggle.center(), Modifiers::default());
        repaint(cx);
        results(cx, &["replace_target"]);

        let location = cx.debug_bounds("debugger-step-location").unwrap();
        cx.simulate_click(location.center(), Modifiers::default());
        repaint(cx);
        let dialog = cx.debug_bounds("debugger-location").unwrap();
        let id = cx.debug_bounds("debugger-location-action-id").unwrap();
        assert!(id.size.width > px(0.) && id.size.height > px(0.) && dialog.contains(&id.center()));
        cx.update(|w, c| {
            let s = studio.read(c);
            let page = s.debugger.as_ref().unwrap().location.as_ref().unwrap();
            assert!(page.body.is_focused(w) && page.body.is_rendered(w));
            let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let text = format!(
                "{}: text.replace",
                locale.label(Msg::Source("Action ID", "ID hành động"))
            );
            assert!(
                tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|n| n["aria"]["role"] == "Group" && n["aria"]["label"] == text)
            );
            assert!(!tree.to_string().contains("Đơn-2026-08"));
        });
        cx.simulate_keystrokes("escape");
        repaint(cx);
        results(cx, &["replace_target"]);
        let toggle = cx.debug_bounds("debugger-mark-filter").unwrap();
        cx.simulate_click(toggle.center(), Modifiers::default());
        repaint(cx);
        results(cx, &["replace_target", "another_step"]);
        cx.update(|w, c| {
            let panel = studio.read(c).debugger.as_ref().unwrap();
            assert!(panel.mark_filter.is_focused(w) && panel.mark_filter.is_rendered(w));
        });
        cx.simulate_keystrokes("tab");
        repaint(cx);
        cx.update(|w, c| {
            let panel = studio.read(c).debugger.as_ref().unwrap();
            let search = panel.draft_search().unwrap();
            let handle = search.input.focus_handle(c);
            assert!(
                handle.is_focused(w) && handle.is_rendered(w),
                "REVIEW_SEARCH_FOCUS: clear focused={}, notes focused={}",
                panel.clear_search.is_focused(w),
                panel.review_notes.is_focused(w)
            );
            assert_eq!(search.input.read(c).value(), "  TEXT.REPLACE  ");
            assert_eq!(search.query, "  TEXT.REPLACE  ");
        });
        query(cx, "condition_step");
        results(cx, &["condition_step"]);
        cx.simulate_keystrokes("tab home");
        repaint(cx);
        let location = cx.debug_bounds("debugger-step-location").unwrap();
        cx.simulate_click(location.center(), Modifiers::default());
        repaint(cx);
        assert!(cx.debug_bounds("debugger-location").is_some());
        assert!(cx.debug_bounds("debugger-location-action-id").is_none());
        cx.simulate_keystrokes("escape");
        repaint(cx);
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone()
                ),
                before
            );
            assert_eq!(d.debugger_marks.1.len(), 1);
            assert!(
                s.property.is_none() && s.test_panel.is_none() && s.live_presentation.is_none()
            );
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_exact_action_id_search_and_inspection_en_wide(cx: &mut TestAppContext) {
        action_id_review_journey(cx, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_exact_action_id_search_and_inspection_vi_compact(cx: &mut TestAppContext) {
        action_id_review_journey(cx, true);
    }
    #[cfg(debug_assertions)]
    fn filter_to_designer_journey(cx: &mut TestAppContext, compact: bool) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::Value;

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let OpenedWorkflow::Editable(workflow) =
            decode(include_bytes!("../samples/route-request.lwflow")).unwrap()
        else {
            panic!("SETUP: editable canonical memory fixture");
        };
        let locale = if compact { Locale::Vi } else { Locale::En };
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = locale;
            s.apply_theme(compact, c);
            c.notify();
        });
        repaint(cx);
        // The actual list of steps locates and selects this exact step.
        cx.simulate_keystrokes("alt-3 end");
        repaint(cx);
        let before = cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "missing_attachment");
            assert!(
                s.canvas_controls.borrow()["node-missing_attachment"]
                    .focus
                    .is_focused(w)
            );
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected.clone(),
            )
        });
        open_review(cx);
        cx.simulate_accessibility_activation();
        assert!(cx.debug_bounds("debugger-filter-designer").is_none());
        cx.simulate_keystrokes("shift-tab");
        query(cx, "ready_for_review");
        let old = studio.read_with(cx, |s, c| {
            let p = s.debugger.as_ref().unwrap();
            assert!(
                p.visible_steps()
                    .map(|(_, step)| step.id.as_str())
                    .eq(["ready_for_review"])
            );
            let d = s.document.editable().unwrap();
            assert_eq!(
                p.designer_filter_target(d, c).unwrap().1.as_str(),
                "missing_attachment"
            );
            p.draft_search().unwrap().pin()
        });
        cx.simulate_keystrokes("tab home b");
        repaint(cx);
        let mark = cx.debug_bounds("debugger-mark-filter").unwrap();
        cx.simulate_click(mark.center(), Modifiers::default());
        repaint(cx);
        assert!(cx.debug_bounds("debugger-filter-designer").is_none());
        studio.read_with(cx, |s, _| {
            assert!(
                s.debugger
                    .as_ref()
                    .unwrap()
                    .draft_search()
                    .unwrap()
                    .marked_rows
                    .is_some()
            );
        });

        let mark = cx.debug_bounds("debugger-mark-filter").unwrap();
        cx.simulate_click(mark.center(), Modifiers::default());
        repaint(cx);
        let wanted = Id::new("missing_attachment").unwrap();
        studio.update_in(cx, |s, w, c| {
            let review = s.debugger.as_ref().unwrap();
            let search = review.draft_search().unwrap();
            let fresh = search.pin();
            let input = search.input.clone();
            let committed = search.query.clone();
            // Synthetic stale generation, changed underlying selection and
            // uncommitted input receipts; not a native IME or event race.
            assert!(s.designer_filter_current(&old, &wanted, w, c).is_none());
            let original = s
                .document
                .editable_mut()
                .unwrap()
                .selected
                .replace(Id::new("ready_for_review").unwrap());
            s.filter_to_designer_step(&fresh, &wanted, w, c);
            s.document.editable_mut().unwrap().selected = original;
            input.update(c, |state, c| state.set_value("uncommitted query", w, c));
            assert!(s.designer_filter_current(&fresh, &wanted, w, c).is_none());
            input.update(c, |state, c| state.set_value(committed, w, c));
            assert!(s.designer_filter_current(&fresh, &wanted, w, c).is_some());
        });
        let button = cx.debug_bounds("debugger-filter-designer").unwrap();
        let dialog = cx.debug_bounds("debugger-review").unwrap();
        assert!(
            button.size.width > px(0.)
                && button.size.height > px(0.)
                && dialog.contains(&button.center())
        );
        cx.update(|w, _| {
            let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let caption = locale.label(Msg::Source(
                "Filter to Designer step",
                "Lọc theo bước trong Thiết kế",
            ));
            let exact = format!("{caption} · missing_attachment");
            assert!(
                tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|n| n["aria"]["role"] == "Button" && n["aria"]["label"] == exact)
            );
        });
        if compact {
            // The marker owns focus after toggling off. Traverse to the exact
            // deliberate search action without assuming adjacent controls.
            tab_to_review_control(&studio, cx, "shift-tab", "Filter to Designer", |p, _| {
                p.designer_filter_button.clone()
            });
            repaint(cx);
            cx.update(|w, c| {
                assert!(
                    studio
                        .read(c)
                        .debugger
                        .as_ref()
                        .unwrap()
                        .designer_filter_button
                        .is_focused(w)
                )
            });
            let enter = Keystroke::parse("enter").unwrap();
            cx.simulate_event(KeyDownEvent {
                keystroke: enter.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            assert!(studio.read_with(cx, |s, _| {
                s.debugger.as_ref().unwrap().search.as_ref().unwrap().query == "ready_for_review"
            }));
            cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
        } else {
            cx.simulate_click(button.center(), Modifiers::default());
        }
        repaint(cx);
        let expect = |cx: &mut VisualTestContext, marked_only| {
            cx.update(|w, c| {
                let s = studio.read(c);
                let review = s.debugger.as_ref().unwrap();
                let search = review.draft_search().unwrap();
                let draft = s.document.editable().unwrap();
                assert!(review.list.is_focused(w) && review.list.is_rendered(w));
                assert_eq!(search.input.entity_id(), old.input);
                assert_eq!(search.input.read(c).value(), "missing_attachment");
                assert_eq!(search.query, "missing_attachment");
                assert_eq!(search.marked_rows.is_some(), marked_only);
                assert_eq!(review.row().unwrap().id, wanted);
                assert!(
                    review
                        .visible_steps()
                        .map(|(_, step)| step.id.as_str())
                        .eq(["missing_attachment"])
                );
                let mut row = review.scroll.bounds_for_item(0).unwrap();
                row.origin += review.scroll.offset();
                assert!(row.intersects(&review.scroll.bounds()));
                assert_eq!(
                    (
                        draft.workflow_bytes(),
                        draft.editor().history_state(),
                        draft.selected.clone()
                    ),
                    before
                );
                assert!(
                    s.property.is_none()
                        && s.no_open_form()
                        && s.test_panel.is_none()
                        && s.live_presentation.is_none()
                );
            });
            assert!(cx.debug_bounds("debugger-filter-designer").is_none());
        };
        expect(cx, false);

        // If the Designer step belongs to the explicit mark scope, the same
        // operation reveals it without turning Marked-only off.
        cx.simulate_keystrokes("b");
        repaint(cx);
        let mark = cx.debug_bounds("debugger-mark-filter").unwrap();
        cx.simulate_click(mark.center(), Modifiers::default());
        repaint(cx);
        cx.simulate_keystrokes("tab");
        query(cx, "ready_for_review");
        let button = cx.debug_bounds("debugger-filter-designer").unwrap();
        cx.simulate_click(button.center(), Modifiers::default());
        repaint(cx);
        expect(cx, true);
        studio.read_with(cx, |s, _| {
            assert_eq!(s.document.editable().unwrap().debugger_marks.1.len(), 2)
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_filter_to_existing_designer_step_en_wide(cx: &mut TestAppContext) {
        filter_to_designer_journey(cx, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_filter_to_existing_designer_step_vi_compact(cx: &mut TestAppContext) {
        filter_to_designer_journey(cx, true);
    }
    #[cfg(debug_assertions)]
    fn previous_search_journey(cx: &mut TestAppContext, compact: bool) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::Value;

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let OpenedWorkflow::Editable(workflow) =
            decode(include_bytes!("../samples/route-request.lwflow")).unwrap()
        else {
            panic!("SETUP: editable memory-only fixture");
        };
        let locale = if compact { Locale::Vi } else { Locale::En };
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = locale;
            s.apply_theme(compact, c);
            c.notify();
        });
        repaint(cx);
        cx.simulate_keystrokes("alt-3 end");
        repaint(cx);
        let before = studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "missing_attachment");
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected.clone(),
            )
        });

        open_review(cx);
        cx.simulate_accessibility_activation();
        cx.simulate_keystrokes("home down b down b");
        repaint(cx);
        let click = |cx: &mut VisualTestContext, name: &'static str| {
            let bounds = cx.debug_bounds(name).unwrap();
            let dialog = cx.debug_bounds("debugger-review").unwrap();
            assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
            assert!(dialog.contains(&bounds.center()));
            cx.simulate_click(bounds.center(), Modifiers::default());
            repaint(cx);
        };
        click(cx, "debugger-mark-filter");
        tab_to_review_control(&studio, cx, "tab", "Draft search", |p, c| {
            p.draft_search().unwrap().input.focus_handle(c)
        });
        query(cx, "  ready_for_review ");
        tab_to_review_control(&studio, cx, "tab", "Review results", |p, _| p.list.clone());
        cx.simulate_keystrokes("home");
        repaint(cx);
        let (entity, marks, cursor) = studio.read_with(cx, |s, _| {
            let p = s.debugger.as_ref().unwrap();
            let search = p.draft_search().unwrap();
            assert_eq!(search.query, "  ready_for_review ");
            assert_eq!(p.row().unwrap().id.as_str(), "ready_for_review");
            (
                search.input.entity_id(),
                search.marked_rows.clone().unwrap(),
                p.selected,
            )
        });
        click(cx, "debugger-filter-designer");
        let wanted = Id::new("missing_attachment").unwrap();
        let retired = studio.read_with(cx, |s, c| {
            let p = s.debugger.as_ref().unwrap();
            let receipt = p
                .designer_search_return(s.document.editable().unwrap(), c)
                .unwrap();
            assert_eq!(p.row().unwrap().id, wanted);
            receipt.post.clone()
        });
        studio.update_in(cx, |s, w, c| {
            let input = s
                .debugger
                .as_ref()
                .unwrap()
                .draft_search()
                .unwrap()
                .input
                .clone();
            // Synthetic pending text: never spend the return while the input is
            // ahead of its committed query. This is not a native IME test.
            input.update(c, |value, c| value.set_value("pending text", w, c));
            s.back_to_designer_search(&retired, &wanted, w, c);
            input.update(c, |value, c| value.set_value("missing_attachment", w, c));
            assert!(s.designer_back_current(&retired, &wanted, w, c));
        });
        cx.update(|w, _| {
            let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let caption = locale.label(Msg::Source(
                "Back to previous search",
                "Quay lại tìm kiếm trước",
            ));
            assert!(
                tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|n| n["aria"]["role"] == "Button" && n["aria"]["label"] == caption)
            );
        });
        if compact {
            tab_to_review_control(
                &studio,
                cx,
                "shift-tab",
                "Back to previous search",
                |p, _| p.designer_back_button.clone(),
            );
            repaint(cx);
            cx.update(|w, c| {
                assert!(
                    studio
                        .read(c)
                        .debugger
                        .as_ref()
                        .unwrap()
                        .designer_back_button
                        .is_focused(w)
                )
            });
            let enter = Keystroke::parse("enter").unwrap();
            cx.simulate_event(KeyDownEvent {
                keystroke: enter.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            assert!(studio.read_with(cx, |s, _| {
                s.debugger
                    .as_ref()
                    .unwrap()
                    .designer_search_return
                    .is_some()
            }));
            cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
            repaint(cx);
        } else {
            click(cx, "debugger-back-designer-search");
        }
        cx.update(|w, c| {
            let p = studio.read(c).debugger.as_ref().unwrap();
            let search = p.draft_search().unwrap();
            assert_eq!(search.input.entity_id(), entity);
            assert_eq!(search.input.read(c).value(), "  ready_for_review ");
            assert_eq!(search.query, "  ready_for_review ");
            assert_eq!(search.marked_rows.as_ref(), Some(&marks));
            assert_eq!(p.selected, cursor);
            assert_eq!(p.row().unwrap().id.as_str(), "ready_for_review");
            assert!(p.list.is_focused(w) && p.list.is_rendered(w));
            assert!(p.designer_search_return.is_none());
        });
        assert!(cx.debug_bounds("debugger-back-designer-search").is_none());

        // Nonmatching prior query returns to Search, not a substitute row.
        cx.simulate_keystrokes("shift-tab");
        query(cx, "not-a-draft-step");
        click(cx, "debugger-filter-designer");
        click(cx, "debugger-back-designer-search");
        cx.update(|w, c| {
            let p = studio.read(c).debugger.as_ref().unwrap();
            let search = p.draft_search().unwrap();
            assert_eq!(search.query, "not-a-draft-step");
            assert_eq!(p.selected, cursor);
            assert!(p.row().is_none() && p.visible_steps().next().is_none());
            assert!(search.input.focus_handle(c).is_focused(w));
        });

        query(cx, "ready_for_review");
        click(cx, "debugger-filter-designer");
        cx.simulate_keystrokes("shift-tab");
        query(cx, "ready_for_review");
        query(cx, "missing_attachment");
        assert!(cx.debug_bounds("debugger-back-designer-search").is_none());
        studio.update_in(cx, |s, w, c| {
            // A same-text A→B→A journey and a retained prior visit cannot
            // resurrect the one-shot receipt.
            assert!(!s.designer_back_current(&retired, &wanted, w, c));
            s.back_to_designer_search(&retired, &wanted, w, c);
            assert_eq!(
                s.debugger.as_ref().unwrap().draft_search().unwrap().query,
                "missing_attachment"
            );
        });

        query(cx, "ready_for_review");
        click(cx, "debugger-filter-designer");
        click(cx, "debugger-mark-filter");
        click(cx, "debugger-mark-filter");
        assert!(cx.debug_bounds("debugger-back-designer-search").is_none());
        studio.read_with(cx, |s, _| {
            let p = s.debugger.as_ref().unwrap();
            let search = p.draft_search().unwrap();
            assert_eq!(search.input.entity_id(), entity);
            assert_eq!(search.marked_rows.as_ref(), Some(&marks));
            assert_eq!(search.query, "missing_attachment");
            let d = s.document.editable().unwrap();
            assert_eq!(
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone()
                ),
                before
            );
            assert_eq!(d.debugger_marks.1.len(), 2);
            assert!(
                s.no_open_form()
                    && s.property.is_none()
                    && s.test_panel.is_none()
                    && s.live_presentation.is_none()
            );
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_back_to_previous_search_en_wide(cx: &mut TestAppContext) {
        previous_search_journey(cx, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_back_to_previous_search_vi_compact(cx: &mut TestAppContext) {
        previous_search_journey(cx, true);
    }

    #[cfg(debug_assertions)]
    #[derive(Debug, PartialEq, Eq)]
    struct AuthoredReviewDraftState {
        revision: u64,
        wire: Vec<u8>,
        history: lensweft_editor::HistoryStateId,
        undo_depth: usize,
        selection: Option<Id>,
        marks: (Option<u64>, std::collections::HashSet<Id>),
    }

    #[cfg(debug_assertions)]
    fn authored_review_draft_state(studio: &Studio, _: &App) -> AuthoredReviewDraftState {
        let draft = studio.document.editable().unwrap();
        AuthoredReviewDraftState {
            revision: draft.document().revision(),
            wire: draft.workflow_bytes(),
            history: draft.editor().history_state(),
            undo_depth: draft.editor().undo_depth(),
            selection: draft.selected.clone(),
            marks: draft.debugger_marks.clone(),
        }
    }

    #[cfg(debug_assertions)]
    fn open_fresh_authored_review(
        studio: &Entity<Studio>,
        cx: &mut VisualTestContext,
    ) -> AuthoredReviewDraftState {
        let mut expected = studio.read_with(cx, authored_review_draft_state);
        assert_eq!(expected.marks.0, None);
        assert!(expected.marks.1.is_empty());
        open_review(cx);
        // Opening initializes the empty, session-only mark set for this revision.
        expected.marks.0 = Some(expected.revision);
        assert_eq!(studio.read_with(cx, authored_review_draft_state), expected);
        expected
    }

    #[cfg(debug_assertions)]
    fn text_setup_guidance_journey(cx: &mut TestAppContext, compact: bool) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut wire: Value =
            serde_json::from_str(include_str!("../samples/test-portable-text.lwflow")).unwrap();
        wire["variables"].as_array_mut().unwrap().extend([
            json!({"id":"completed_result","name":"Second result","type":"Text","scope":"local"}),
            json!({"id":"author_input","name":"Author input","type":"Text","scope":"input"}),
        ]);
        wire["body"][0]["id"] = json!("needs_setup");
        let complete = {
            let mut row = wire["body"][0].clone();
            row["id"] = json!("configured");
            row["inputs"]["text"] = json!({"kind":"variable","id":"author_input"});
            row["inputs"]["from"]["value"]["value"] = json!(" ");
            row["inputs"]["to"]["value"]["value"] = json!("private_replacement_sentinel");
            row["outputs"]["text"] = json!("completed_result");
            row
        };
        wire["body"][0]["inputs"]["text"]["value"]["value"] = json!("  ");
        wire["body"][0]["inputs"]["from"]["value"]["value"] = json!("");
        // The existing empty Replacement value is permitted and never flagged.
        wire["body"].as_array_mut().unwrap().push(complete);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("SETUP: actual Replace v1 inputs with two authoring blanks");
        };
        let locale = if compact { Locale::Vi } else { Locale::En };
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = locale;
            s.apply_theme(compact, c);
            c.notify();
        });
        repaint(cx);
        let opened = open_fresh_authored_review(&studio, cx);
        cx.simulate_accessibility_activation();
        cx.simulate_keystrokes("shift-tab");

        query(cx, "needs_setup");
        cx.simulate_keystrokes("tab home");
        repaint(cx);
        let click = |cx: &mut VisualTestContext, name: &'static str| {
            let bounds = cx.debug_bounds(name).expect("visible mounted control");
            assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
            cx.simulate_click(bounds.center(), Modifiers::default());
            repaint(cx);
        };
        click(cx, "debugger-step-location");
        let modal = cx.debug_bounds("debugger-location").unwrap();
        let guidance = cx.debug_bounds("debugger-location-text-guidance").unwrap();
        let back = cx.debug_bounds("debugger-location-back").unwrap();
        assert!(guidance.size.height > px(0.) && guidance.size.width > px(0.));
        assert!(back.size.height > px(0.) && modal.contains(&back.center()));
        for id in [
            "debugger-location-text-field-text",
            "debugger-location-text-field-from",
        ] {
            assert!(cx.debug_bounds(id).is_some());
        }
        assert!(cx.debug_bounds("debugger-location-text-field-to").is_none());
        cx.update(|w, c| {
            let s = studio.read(c);
            let panel = s.debugger.as_ref().unwrap();
            assert_eq!(
                panel.row().unwrap().blank_text_inputs,
                [TextField::Source, TextField::Find]
            );
            assert!(panel.location.as_ref().unwrap().body.is_focused(w));
            assert!(
                s.test_panel.is_none() && s.property.is_none() && s.live_presentation.is_none()
            );
            let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let nodes = tree["nodes"].as_object().unwrap();
            let labels = if compact {
                [
                    "Thiết lập văn bản còn thiếu",
                    "Nhập văn bản gốc hoặc chọn đầu vào Text.",
                    "Nhập chuỗi cần tìm hoặc chọn đầu vào Text.",
                ]
            } else {
                [
                    "Incomplete text setup",
                    "Enter source text or select a Text input.",
                    "Enter text to find or select a Text input.",
                ]
            };
            for label in labels {
                assert!(
                    nodes
                        .values()
                        .any(|n| n["aria"]["role"] == "Group" && n["aria"]["label"] == label)
                );
            }
            assert!(!tree.to_string().contains("private_replacement_sentinel"));
        });

        if compact {
            cx.simulate_keystrokes("escape");
            repaint(cx);
        } else {
            click(cx, "debugger-location-back");
        }
        assert!(cx.debug_bounds("debugger-location").is_none());
        cx.update(|w, c| {
            let panel = studio.read(c).debugger.as_ref().unwrap();
            assert!(panel.location_button.is_focused(w));
            assert_eq!(panel.draft_search().unwrap().query, "needs_setup");
        });

        click(cx, "debugger-search");
        query(cx, "configured");
        cx.simulate_keystrokes("tab home");
        repaint(cx);
        click(cx, "debugger-step-location");
        assert!(cx.debug_bounds("debugger-location-action-id").is_some());
        assert!(cx.debug_bounds("debugger-location-text-guidance").is_none());
        cx.update(|w, c| {
            let s = studio.read(c);
            let panel = s.debugger.as_ref().unwrap();
            assert_eq!(panel.row().unwrap().id.as_str(), "configured");
            let tree = w.debug_a11y_tree_json().unwrap();
            assert!(!tree.contains("private_replacement_sentinel"));
            // The pre-existing passive projection retains no authored inputs.
            let passive = steps(s.document.editable().unwrap(), locale, false);
            assert!(
                passive
                    .visible
                    .iter()
                    .all(|step| step.blank_text_inputs.is_empty())
            );
            assert!(
                s.test_panel.is_none() && s.property.is_none() && s.live_presentation.is_none()
            );
        });
        assert_eq!(studio.read_with(cx, authored_review_draft_state), opened);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_step_location_reports_actual_blank_text_inputs_en_wide(
        cx: &mut TestAppContext,
    ) {
        text_setup_guidance_journey(cx, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_step_location_reports_actual_blank_text_inputs_vi_compact(
        cx: &mut TestAppContext,
    ) {
        text_setup_guidance_journey(cx, true);
    }

    #[cfg(debug_assertions)]
    fn authored_if_location_journey(cx: &mut TestAppContext, compact: bool) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut wire: Value =
            serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
        let mut nested_child = wire["body"][0]["then"][0].clone();
        nested_child["id"] = json!("authored_inner_log");
        nested_child["inputs"]["message"]["value"]["value"] = json!("private_if_fixture_marker");
        wire["body"][0]["then"].as_array_mut().unwrap().push(json!({
            "id":"authored_inner", "kind":"if",
            "condition":{"kind":"literal","value":{"type":"Boolean","value":true}},
            "then":[], "else":[nested_child]
        }));
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("SETUP: canonical authored If with differently populated direct arms");
        };
        let locale = if compact { Locale::Vi } else { Locale::En };
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = locale;
            s.apply_theme(compact, c);
            c.notify();
        });
        repaint(cx);
        let click = |cx: &mut VisualTestContext, name: &'static str| {
            let bounds = cx.debug_bounds(name).expect("real rendered control");
            assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
            cx.simulate_click(bounds.center(), Modifiers::default());
            repaint(cx);
        };
        let opened = open_fresh_authored_review(&studio, cx);
        cx.simulate_accessibility_activation();

        for (id, condition, then_count, else_count) in [
            ("has_attachment", false, 2, 1),
            ("authored_inner", true, 0, 1),
        ] {
            click(cx, "debugger-search");
            query(cx, id);
            cx.simulate_keystrokes("tab home");
            repaint(cx);
            click(cx, "debugger-step-location");
            let modal = cx.debug_bounds("debugger-location").unwrap();
            let back = cx.debug_bounds("debugger-location-back").unwrap();
            assert!(back.size.height > px(0.) && modal.contains(&back.center()));
            for name in [
                "debugger-location-if",
                "debugger-location-if-then",
                "debugger-location-if-else",
            ] {
                let bounds = cx.debug_bounds(name).unwrap();
                assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
            }
            cx.update(|w, c| {
                let s = studio.read(c);
                let panel = s.debugger.as_ref().unwrap();
                assert!(panel.location.as_ref().unwrap().body.is_focused(w));
                assert_eq!(panel.row().unwrap().id.as_str(), id);
                assert_eq!(
                    panel.row().unwrap().authored_if,
                    Some(AuthoredIf {
                        condition,
                        then_count,
                        else_count
                    }),
                );
                assert!(
                    s.property.is_none() && s.test_panel.is_none() && s.live_presentation.is_none()
                );
                let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = tree["nodes"].as_object().unwrap();
                let expected = match (compact, condition) {
                    (false, false) => [
                        "Condition in the draft: False",
                        "Yes branch · Direct steps: 2",
                        "No branch · Direct steps: 1 · Matches the condition",
                    ],
                    (false, true) => [
                        "Condition in the draft: True",
                        "Yes branch · Direct steps: 0 · Matches the condition",
                        "No branch · Direct steps: 1",
                    ],
                    (true, false) => [
                        "Điều kiện trong bản nháp: Sai",
                        "Nhánh Có · Bước trực tiếp: 2",
                        "Nhánh Không · Bước trực tiếp: 1 · Khớp điều kiện",
                    ],
                    (true, true) => [
                        "Điều kiện trong bản nháp: Đúng",
                        "Nhánh Có · Bước trực tiếp: 0 · Khớp điều kiện",
                        "Nhánh Không · Bước trực tiếp: 1",
                    ],
                };
                for label in expected {
                    assert!(
                        nodes
                            .values()
                            .any(|n| n["aria"]["role"] == "Group" && n["aria"]["label"] == label)
                    );
                }
                assert!(!tree.to_string().contains("private_if_fixture_marker"));
            });
            if compact {
                cx.simulate_keystrokes("escape");
                repaint(cx);
            } else {
                click(cx, "debugger-location-back");
            }
            assert!(cx.debug_bounds("debugger-location-if").is_none());
            cx.update(|w, c| {
                let panel = studio.read(c).debugger.as_ref().unwrap();
                assert!(panel.location_button.is_focused(w));
                assert_eq!(panel.draft_search().unwrap().query, id);
                assert_eq!(panel.row().unwrap().id.as_str(), id);
            });
        }

        click(cx, "debugger-search");
        query(cx, "authored_inner_log");
        cx.simulate_keystrokes("tab home");
        repaint(cx);
        click(cx, "debugger-step-location");
        assert!(cx.debug_bounds("debugger-location-action-id").is_some());
        assert!(cx.debug_bounds("debugger-location-if").is_none());
        studio.read_with(cx, |s, _| {
            assert!(
                steps(s.document.editable().unwrap(), locale, false)
                    .visible
                    .iter()
                    .all(|step| step.authored_if.is_none())
            );
        });
        assert_eq!(studio.read_with(cx, authored_review_draft_state), opened);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_step_location_inspects_authored_if_en_wide(cx: &mut TestAppContext) {
        authored_if_location_journey(cx, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_step_location_inspects_authored_if_vi_compact(cx: &mut TestAppContext) {
        authored_if_location_journey(cx, true);
    }

    #[cfg(debug_assertions)]
    fn authored_binding_shape_journey(cx: &mut TestAppContext, compact: bool) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut wire: Value =
            serde_json::from_str(include_str!("../samples/read-csv.lwflow")).unwrap();
        let mut replace: Value =
            serde_json::from_str(include_str!("../samples/test-portable-text.lwflow")).unwrap();
        wire["variables"].as_array_mut().unwrap().extend([
            json!({"id":"private_text_input","name":"Private text input marker","type":"Text","scope":"input"}),
            replace["variables"][0].clone(),
        ]);
        let csv = &mut wire["body"][0];
        csv["inputs"]["path"] = json!({
            "kind":"literal","value":{"type":"FilePath","value":"private_witness_name.csv"}
        });
        csv["inputs"]
            .as_object_mut()
            .unwrap()
            .remove("delimiter")
            .unwrap();
        let replace = &mut replace["body"][0];
        replace["inputs"]["text"] = json!({"kind":"variable","id":"private_text_input"});
        replace["inputs"]["from"]["value"]["value"] = json!("private_find_marker");
        wire["body"].as_array_mut().unwrap().extend([
            replace.clone(),
            json!({
                "id":"authored_log", "kind":"action", "action":"system.log", "version":1,
                "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":"never shown"}}},
                "outputs":{}
            }),
        ]);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("SETUP: genuine editable CSV and Replace contracts, no filesystem access");
        };
        let locale = if compact { Locale::Vi } else { Locale::En };
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = locale;
            s.apply_theme(compact, c);
            c.notify();
        });
        repaint(cx);
        let click = |cx: &mut VisualTestContext, name: &'static str| {
            let bounds = cx.debug_bounds(name).expect("real rendered control");
            assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
            cx.simulate_click(bounds.center(), Modifiers::default());
            repaint(cx);
        };
        let opened = open_fresh_authored_review(&studio, cx);
        cx.simulate_accessibility_activation();

        for (id, controls, expected) in [
            (
                "read",
                [
                    "debugger-location-binding-input-path",
                    "debugger-location-binding-input-delimiter",
                    "debugger-location-binding-output-table",
                ],
                if compact {
                    [
                        "Đầu vào · Đường dẫn tệp: Giá trị trực tiếp",
                        "Đầu vào · Dấu phân cách: Chưa đặt",
                        "Đầu ra · Bảng kết quả: Mục dữ liệu đích",
                    ]
                } else {
                    [
                        "Input · File path: Literal",
                        "Input · Separator: Not set",
                        "Output · Table result: Data item destination",
                    ]
                },
            ),
            (
                "remove_separators",
                [
                    "debugger-location-binding-input-text",
                    "debugger-location-binding-input-to",
                    "debugger-location-binding-output-text",
                ],
                if compact {
                    [
                        "Đầu vào · Văn bản gốc: Tham chiếu mục dữ liệu",
                        "Đầu vào · Thay bằng: Giá trị trực tiếp",
                        "Đầu ra · Văn bản kết quả: Mục dữ liệu đích",
                    ]
                } else {
                    [
                        "Input · Source text: Data item reference",
                        "Input · Replace with: Literal",
                        "Output · Text result: Data item destination",
                    ]
                },
            ),
        ] {
            click(cx, "debugger-search");
            query(cx, id);
            cx.simulate_keystrokes("tab home");
            repaint(cx);
            click(cx, "debugger-step-location");
            assert!(cx.debug_bounds("debugger-location-bindings").is_some());
            assert!(
                cx.debug_bounds("debugger-location-binding-input-schema")
                    .is_none()
            );
            cx.simulate_keystrokes("end");
            repaint(cx);
            let body = cx.debug_bounds("debugger-location-body").unwrap();
            let dst = cx.debug_bounds(controls[2]).unwrap();
            assert!(body.contains(&dst.center()));
            for name in controls {
                let bounds = cx.debug_bounds(name).unwrap();
                assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
            }
            cx.update(|w, c| {
                let s = studio.read(c);
                let panel = s.debugger.as_ref().unwrap();
                assert!(panel.location.as_ref().unwrap().body.is_focused(w));
                assert_eq!(panel.row().unwrap().id.as_str(), id);
                assert!(
                    s.property.is_none() && s.test_panel.is_none() && s.live_presentation.is_none()
                );
                let raw = w.debug_a11y_tree_json().unwrap();
                let tree: Value = serde_json::from_str(&raw).unwrap();
                let nodes = tree["nodes"].as_object().unwrap();
                for label in expected {
                    assert!(
                        nodes
                            .values()
                            .any(|n| n["aria"]["role"] == "Group" && n["aria"]["label"] == label)
                    );
                }
                for secret in [
                    "private_witness_name.csv",
                    "private_text_input",
                    "Private text input marker",
                    "private_find_marker",
                    "clean_code",
                ] {
                    assert!(!raw.contains(secret));
                }
            });
            if compact {
                cx.simulate_keystrokes("escape");
                repaint(cx);
            } else {
                click(cx, "debugger-location-back");
            }
            cx.update(|w, c| {
                let panel = studio.read(c).debugger.as_ref().unwrap();
                assert!(panel.location_button.is_focused(w));
                assert_eq!(panel.draft_search().unwrap().query, id);
            });
        }

        click(cx, "debugger-search");
        query(cx, "authored_log");
        cx.simulate_keystrokes("tab home");
        repaint(cx);
        click(cx, "debugger-step-location");
        assert!(cx.debug_bounds("debugger-location-action-id").is_some());
        assert!(cx.debug_bounds("debugger-location-bindings").is_none());
        studio.read_with(cx, |s, _| {
            assert!(
                steps(s.document.editable().unwrap(), locale, false)
                    .visible
                    .iter()
                    .all(|step| step.bindings.is_empty())
            );
        });
        assert_eq!(studio.read_with(cx, authored_review_draft_state), opened);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_step_location_shows_binding_modes_without_values_en_wide(
        cx: &mut TestAppContext,
    ) {
        authored_binding_shape_journey(cx, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_step_location_shows_binding_modes_without_values_vi_compact(
        cx: &mut TestAppContext,
    ) {
        authored_binding_shape_journey(cx, true);
    }

    #[cfg(debug_assertions)]
    fn browse_step_location_results(cx: &mut TestAppContext, compact: bool, arrows: bool) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut wire: Value =
            serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
        wire["body"][0]["then"][0]["id"] = json!("inspect_a");
        wire["body"][0]["else"][0]["id"] = json!("inspect_unmarked");
        let mut last = wire["body"][0]["else"][0].clone();
        last["id"] = json!("inspect_z");
        wire["body"][0]["else"].as_array_mut().unwrap().push(last);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("SETUP: two authored arms and a sparse set of marked results");
        };
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = if compact { Locale::Vi } else { Locale::En };
            s.apply_theme(compact, c);
            c.notify();
        });
        repaint(cx);
        let click = |cx: &mut VisualTestContext, name: &'static str| {
            let bounds = cx.debug_bounds(name).expect("actual rendered click target");
            assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
            cx.simulate_click(bounds.center(), Modifiers::default());
            repaint(cx);
        };
        open_review(cx);
        cx.simulate_accessibility_activation();
        click(cx, "debugger-search");
        query(cx, "  inspect_ ");
        cx.simulate_keystrokes("tab home b end b home");
        repaint(cx);
        click(cx, "debugger-mark-filter");
        cx.simulate_keystrokes("tab tab home");
        repaint(cx);
        let snapshot = |s: &Studio, _: &App| {
            let panel = s.debugger.as_ref().unwrap();
            let search = panel.draft_search().unwrap();
            let draft = s.document.editable().unwrap();
            (
                panel.selected,
                panel.scroll.offset(),
                search.input.entity_id(),
                search.query.clone(),
                search.marked_rows.clone(),
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
                draft.debugger_marks.clone(),
            )
        };
        let before = studio.read_with(cx, snapshot);
        assert_eq!(before.3, "  inspect_ ");
        studio.read_with(cx, |s, _| {
            let panel = s.debugger.as_ref().unwrap();
            assert_eq!(panel.row().unwrap().id.as_str(), "inspect_a");
            assert!(
                panel
                    .visible_steps()
                    .map(|(_, row)| row.id.as_str())
                    .eq(["inspect_a", "inspect_z"])
            );
        });
        click(cx, "debugger-step-location");
        let previous = "debugger-location-previous-result";
        let next = "debugger-location-next-result";
        assert!(cx.debug_bounds(previous).is_none());
        let retired = studio.read_with(cx, |s, c| {
            let panel = s.debugger.as_ref().unwrap();
            s.location_nav_paint(
                panel,
                panel.location.as_ref().unwrap(),
                LocationDirection::Next,
                c,
            )
            .unwrap()
        });
        assert_eq!(retired.target.as_str(), "inspect_z");
        if arrows {
            cx.update(|w, _| w.activate_window());
            cx.simulate_keystrokes("tab right shift-tab ctrl-right");
            cx.simulate_event(KeyDownEvent {
                keystroke: Keystroke::parse("right").unwrap(),
                is_held: true,
                prefer_character_input: false,
            });
            repaint(cx);
            assert!(cx.debug_bounds(next).is_some());
            cx.simulate_keystrokes("right");
            repaint(cx);
        } else if compact {
            // Back remains the first stop, then Next. Physical key release
            // owns this local button; initial/repeated KeyDown cannot move.
            cx.simulate_keystrokes("tab tab");
            repaint(cx);
            let enter = Keystroke::parse("enter").unwrap();
            for held in [false, true] {
                cx.simulate_event(KeyDownEvent {
                    keystroke: enter.clone(),
                    is_held: held,
                    prefer_character_input: false,
                });
            }
            cx.update(|w, c| {
                let location = studio
                    .read(c)
                    .debugger
                    .as_ref()
                    .unwrap()
                    .location
                    .as_ref()
                    .unwrap();
                assert!(location.next.is_focused(w) && location.next.is_rendered(w));
                assert_eq!(location.result.as_str(), "inspect_a");
            });
            cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
            repaint(cx);
        } else {
            click(cx, next);
        }
        assert!(
            cx.debug_bounds(next).is_none(),
            "DRAFT_REVIEW_RESULT_ARROW_DID_NOT_MOVE"
        );
        let details = cx.debug_bounds("debugger-location").unwrap();
        let previous_button = cx.debug_bounds(previous).unwrap();
        let back = cx.debug_bounds("debugger-location-back").unwrap();
        assert!(details.contains(&previous_button.center()) && details.contains(&back.center()));
        cx.update(|w, c| {
            let s = studio.read(c);
            let panel = s.debugger.as_ref().unwrap();
            let location = panel.location.as_ref().unwrap();
            assert!(location.body.is_focused(w));
            assert_eq!(location.result.as_str(), "inspect_z");
            assert_eq!(panel.row().unwrap().id.as_str(), "inspect_a");
            let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let nodes = tree["nodes"].as_object().unwrap();
            let previous_text = if compact {
                "Kết quả trước"
            } else {
                "Previous result"
            };
            let branch = if compact {
                "Nhánh Không"
            } else {
                "No branch"
            };
            assert!(
                nodes
                    .values()
                    .any(|n| n["aria"]["role"] == "Button" && n["aria"]["label"] == previous_text)
            );
            assert!(nodes.values().any(|n| {
                n["aria"]["role"] == "Group"
                    && n["aria"]["label"].as_str().is_some_and(|text| {
                        text.contains("has_attachment") && text.ends_with(branch)
                    })
            }));
        });
        if arrows {
            cx.simulate_keystrokes("right left");
            repaint(cx);
        } else {
            click(cx, previous);
        }
        assert!(cx.debug_bounds(previous).is_none());
        assert!(cx.debug_bounds(next).is_some());
        studio.update_in(cx, |s, w, c| {
            // Same origin, target and exact query after A→B→A, but retired paint.
            assert!(!s.location_nav_current(&retired, w, c));
            s.navigate_location(&retired, w, c);
            assert_eq!(
                s.debugger
                    .as_ref()
                    .unwrap()
                    .location
                    .as_ref()
                    .unwrap()
                    .result
                    .as_str(),
                "inspect_a"
            );
        });
        click(cx, next);
        if compact {
            cx.simulate_keystrokes("escape");
            repaint(cx);
        } else {
            click(cx, "debugger-location-back");
        }
        assert!(cx.debug_bounds("debugger-location").is_none());
        assert_eq!(studio.read_with(cx, snapshot), before);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.debugger.as_ref().unwrap().location_button.is_focused(w));
            assert!(
                s.property.is_none() && s.test_panel.is_none() && s.live_presentation.is_none()
            );
        });

        click(cx, "debugger-search");
        query(cx, "inspect_z");
        cx.simulate_keystrokes("tab home");
        repaint(cx);
        click(cx, "debugger-step-location");
        assert!(cx.debug_bounds(previous).is_none() && cx.debug_bounds(next).is_none());
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_browses_step_details_without_moving_results_cursor_en_wide(
        cx: &mut TestAppContext,
    ) {
        browse_step_location_results(cx, false, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_browses_step_details_without_moving_results_cursor_vi_compact(
        cx: &mut TestAppContext,
    ) {
        browse_step_location_results(cx, true, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_step_location_arrows_browse_only_painted_details(cx: &mut TestAppContext) {
        browse_step_location_results(cx, false, true);
        browse_step_location_results(cx, true, true);
    }

    #[cfg(debug_assertions)]
    fn authored_ancestor_context(cx: &mut TestAppContext, compact_off_cap: bool) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut wire: Value =
            serde_json::from_str(include_str!("../samples/route-request.lwflow")).unwrap();
        let template = wire["body"][0]["else"][0].clone();
        let log = |id: String| {
            let mut step = template.clone();
            step["id"] = json!(id);
            step["inputs"]["message"]["value"]["value"] = json!("opaque_arm_context_value");
            step
        };
        let outer = &mut wire["body"][0];
        outer["id"] = json!("authored_outer");
        // Actual persisted false conditions: outer Then disagrees, inner Else
        // agrees. Neither branch is run, and the annotation stays per edge.
        outer["then"] = json!([{
            "id":"authored_inner", "kind":"if",
            "condition":{"kind":"literal","value":{"type":"Boolean","value":false}},
            "then":[],
            "else":[log("review_authored_child".into())]
        }]);
        outer["else"] = json!([]);
        if compact_off_cap {
            drop(
                wire["body"]
                    .as_array_mut()
                    .unwrap()
                    .splice(0..0, (0..ROW_LIMIT).map(|n| log(format!("prefix_{n:03}")))),
            );
        }
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("SETUP: canonical authored nested branch path");
        };
        cx.simulate_resize(if compact_off_cap {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = if compact_off_cap {
                Locale::Vi
            } else {
                Locale::En
            };
            s.apply_theme(compact_off_cap, c);
            c.notify();
        });
        repaint(cx);
        if compact_off_cap {
            cx.simulate_keystrokes("alt-3 end");
            repaint(cx);
            studio.read_with(cx, |s, _| {
                assert_eq!(
                    s.document
                        .editable()
                        .unwrap()
                        .selected
                        .as_ref()
                        .unwrap()
                        .as_str(),
                    "review_authored_child"
                );
            });
        }

        let opened = open_fresh_authored_review(&studio, cx);
        cx.simulate_accessibility_activation();
        let click = |cx: &mut VisualTestContext, name: &'static str| {
            let bounds = cx.debug_bounds(name).expect("actual rendered control");
            assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
            cx.simulate_click(bounds.center(), Modifiers::default());
            repaint(cx);
        };
        let invoker = if compact_off_cap {
            "debugger-designer-location"
        } else {
            click(cx, "debugger-search");
            query(cx, "review_authored_child");
            cx.simulate_keystrokes("tab home");
            repaint(cx);
            studio.read_with(cx, |s, _| {
                let p = s.debugger.as_ref().unwrap();
                assert!(
                    p.visible_steps()
                        .map(|(_, row)| row.id.as_str())
                        .eq(["review_authored_child"])
                );
            });
            "debugger-step-location"
        };
        click(cx, invoker);
        assert!(cx.debug_bounds("debugger-location").is_some());
        cx.simulate_keystrokes("end");
        repaint(cx);
        let body = cx.debug_bounds("debugger-location-body").unwrap();
        let second = cx
            .debug_bounds("debugger-location-arm-condition-1")
            .unwrap();
        assert!(
            second.size.width > px(0.)
                && second.size.height > px(0.)
                && body.contains(&second.center())
        );
        assert!(
            cx.debug_bounds("debugger-location-arm-condition-0")
                .is_some()
        );
        assert!(
            cx.debug_bounds("debugger-location-arm-condition-2")
                .is_none()
        );
        let expected = if compact_off_cap {
            [
                "Điều kiện trong bản nháp: Sai · Không khớp nhánh này",
                "Điều kiện trong bản nháp: Sai · Khớp nhánh này",
            ]
        } else {
            [
                "Condition in the draft: False · Does not match this arm",
                "Condition in the draft: False · Matches this arm",
            ]
        };
        cx.update(|w, c| {
            let s = studio.read(c);
            let panel = s.debugger.as_ref().unwrap();
            let page = panel.location.as_ref().unwrap();
            assert_eq!(page.result.as_str(), "review_authored_child");
            assert!(page.body.is_focused(w));
            assert!(
                s.property.is_none() && s.test_panel.is_none() && s.live_presentation.is_none()
            );
            let raw = w.debug_a11y_tree_json().unwrap();
            let tree: Value = serde_json::from_str(&raw).unwrap();
            for label in expected {
                assert!(
                    tree["nodes"]
                        .as_object()
                        .unwrap()
                        .values()
                        .any(|n| n["aria"]["role"] == "Group" && n["aria"]["label"] == label)
                );
            }
            assert!(!raw.contains("opaque_arm_context_value"));
            assert!(raw.contains("authored_outer") && raw.contains("authored_inner"));
        });
        cx.simulate_keystrokes("escape");
        repaint(cx);
        assert!(cx.debug_bounds("debugger-location").is_none());
        cx.update(|w, c| {
            let s = studio.read(c);
            let panel = s.debugger.as_ref().unwrap();
            assert!(
                panel
                    .handle(if compact_off_cap {
                        Pick::DesignerLocation
                    } else {
                        Pick::Location
                    })
                    .is_focused(w)
            );
        });
        assert_eq!(studio.read_with(cx, authored_review_draft_state), opened);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_shows_authored_context_for_filtered_ancestors_en_wide(cx: &mut TestAppContext) {
        authored_ancestor_context(cx, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_shows_authored_context_for_designer_beyond_cap_vi_compact(
        cx: &mut TestAppContext,
    ) {
        authored_ancestor_context(cx, true);
    }

    #[cfg(debug_assertions)]
    fn exact_finding_journey(cx: &mut TestAppContext, compact: bool) {
        let (studio, cx) = blocked_review_fixture(cx, compact);
        let click = |cx: &mut VisualTestContext, name: &'static str| {
            let bounds = cx.debug_bounds(name).expect("mounted control");
            assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
            cx.simulate_click(bounds.center(), Modifiers::default());
            repaint(cx);
        };
        let stroke = |cx: &mut VisualTestContext, name: &'static str| {
            let keystroke = Keystroke::parse(name).unwrap();
            cx.simulate_event(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.simulate_event(gpui::KeyUpEvent { keystroke });
            repaint(cx);
        };
        open_review(cx);
        cx.simulate_accessibility_activation();
        click(cx, "debugger-search");
        query(cx, "review_row");
        cx.simulate_keystrokes("tab home b end b home");
        repaint(cx);
        click(cx, "debugger-mark-filter");
        let snapshot = |s: &Studio, c: &App| {
            let panel = s.debugger.as_ref().unwrap();
            let search = panel.draft_search().unwrap();
            let draft = s.document.editable().unwrap();
            (
                search.input.entity_id(),
                search.input.read(c).value().to_owned(),
                search.marked_rows.clone(),
                panel.row().map(|row| row.id.clone()),
                panel.scroll.offset(),
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
                draft.debugger_marks.clone(),
            )
        };
        let before = studio.read_with(cx, snapshot);
        assert_eq!(before.1, "review_row");
        assert_eq!(before.2.as_ref().unwrap().len(), 2);
        assert_eq!(before.3.as_ref().unwrap().as_str(), "review_row_00");

        click(cx, "debugger-check");
        let old = cx.debug_bounds("test-review-finding").unwrap();
        let rows = cx.debug_bounds("test-results").unwrap();
        assert!(old.top() >= px(0.) && old.bottom() <= rows.top());
        if compact {
            assert!(old.right() <= px(352.) && old.bottom() <= px(320.));
        }

        // A real pointer press in the old Problems visit cannot dismiss a new,
        // same-finding/same-position visit. Neither release should activate repair.
        cx.simulate_mouse_down(old.center(), MouseButton::Left, Modifiers::default());
        stroke(cx, "escape");
        assert_eq!(studio.read_with(cx, snapshot), before);
        stroke(cx, "enter");
        let reissued = cx.debug_bounds("test-review-finding").unwrap();
        assert_eq!(reissued, old);
        cx.simulate_mouse_up(reissued.center(), MouseButton::Left, Modifiers::default());
        repaint(cx);
        assert!(cx.debug_bounds("test-results").is_some());
        assert!(cx.debug_bounds("debugger-location").is_none());

        // The current Guide remains independent of the finding link.
        stroke(cx, "f1");
        assert!(cx.debug_bounds("test-help-body").is_some());
        assert!(cx.debug_bounds("test-review-finding").is_none());
        stroke(cx, "escape");
        assert!(cx.debug_bounds("test-results").is_some());

        if compact {
            stroke(cx, "shift-tab"); // Primary wraps to the last, rendered local action.
            let enter = Keystroke::parse("enter").unwrap();
            for is_held in [false, true] {
                cx.simulate_event(KeyDownEvent {
                    keystroke: enter.clone(),
                    is_held,
                    prefer_character_input: false,
                });
                assert!(
                    studio.read_with(cx, |s, _| s.test_panel.is_some() && s.debugger.is_none())
                );
            }
            cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
            repaint(cx);
        } else {
            click(cx, "test-review-finding");
        }
        let finding = cx.debug_bounds("debugger-location-finding").unwrap();
        let detail = cx.debug_bounds("debugger-location-body").unwrap();
        assert!(detail.contains(&finding.center()));
        assert!(cx.debug_bounds("test-results").is_none());
        assert!(
            cx.debug_bounds("debugger-location-previous-result")
                .is_none()
        );
        assert!(cx.debug_bounds("debugger-location-next-result").is_none());
        cx.update(|w, c| {
            let s = studio.read(c);
            let panel = s.debugger.as_ref().unwrap();
            let page = panel.location.as_ref().unwrap();
            assert!(page.source == LocationSource::Finding && page.body.is_focused(w));
            assert_eq!(page.result.as_str(), "review_row_26");
            assert_eq!(panel.row().unwrap().id.as_str(), "review_row_00");
            assert!(
                s.property.is_none() && s.test_panel.is_none() && s.live_presentation.is_none()
            );
            let heading = s
                .locale
                .label(Msg::Source("Selected finding", "Vấn đề đã chọn"));
            let message = s.locale.label(Msg::DraftMissingMessage);
            let expected = format!("{heading}: {message}");
            let json: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            assert!(
                json["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|n| { n["aria"]["role"] == "Group" && n["aria"]["label"] == expected })
            );
        });
        if compact {
            stroke(cx, "escape");
            cx.simulate_event(KeyDownEvent {
                keystroke: Keystroke::parse("escape").unwrap(),
                is_held: true,
                prefer_character_input: false,
            });
            repaint(cx);
        } else {
            click(cx, "debugger-location-back");
        }
        assert_eq!(studio.read_with(cx, snapshot), before);
        cx.update(|w, c| {
            let panel = studio.read(c).debugger.as_ref().unwrap();
            assert!(
                panel.location.is_none() && panel.check.is_rendered(w) && panel.check.is_focused(w)
            );
        });

        // The same authored blocker remains, but exact Search hides its node.
        // The new presentation must not clear the user's Search/Marked scope.
        click(cx, "debugger-search");
        query(cx, "review_row_00");
        click(cx, "debugger-check");
        assert!(cx.debug_bounds("test-results").is_some());
        assert!(cx.debug_bounds("test-review-finding").is_none());
        stroke(cx, "escape");
        let after = studio.read_with(cx, snapshot);
        assert_eq!(after.1, "review_row_00");
        assert_eq!(
            (&after.2, &after.5, &after.6, &after.7, &after.8),
            (&before.2, &before.5, &before.6, &before.7, &before.8)
        );
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_marks_the_browsed_authored_step_without_moving_the_results_cursor(
        cx: &mut TestAppContext,
    ) {
        const MARK: &str = "debugger-location-mark-result";
        for compact in [false, true] {
            let (studio, cx) = blocked_review_fixture(cx, compact);
            // TestWindow starts inactive. The production mark control only
            // accepts input on an active surface, like the Designer reveal.
            cx.update(|w, _| w.activate_window());
            repaint(cx);
            cx.update(|w, _| assert!(w.is_window_active(), "mounted Review window is active"));
            let click = |cx: &mut VisualTestContext, name: &'static str| {
                let bounds = cx.debug_bounds(name).expect("mounted action");
                assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
                cx.simulate_click(bounds.center(), Modifiers::default());
                repaint(cx);
            };
            open_review(cx);
            cx.simulate_accessibility_activation();
            click(cx, "debugger-search");
            query(cx, "review_row");
            cx.simulate_keystrokes("tab home");
            repaint(cx);
            let snapshot = |s: &Studio, _: &App| {
                let p = s.debugger.as_ref().unwrap();
                let search = p.draft_search().unwrap();
                let d = s.document.editable().unwrap();
                (
                    p.row().unwrap().id.clone(),
                    p.scroll.offset(),
                    search.input.entity_id(),
                    search.query.clone(),
                    search.generation,
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone(),
                )
            };
            let original = studio.read_with(cx, snapshot);
            let first = Id::new("review_row_00").unwrap();
            let next = Id::new("review_row_01").unwrap();
            assert_eq!(original.0, first);
            click(cx, "debugger-step-location");
            assert!(
                cx.debug_bounds(MARK).is_none(),
                "selected result already has the list Mark command"
            );
            click(cx, "debugger-location-next-result");
            let mark = cx
                .debug_bounds(MARK)
                .expect("DRAFT_REVIEW_BROWSED_STEP_CANNOT_MARK_IN_PLACE");
            let window =
                cx.update(|w, _| gpui::Bounds::new(gpui::point(px(0.), px(0.)), w.viewport_size()));
            assert!(window.contains(&mark.center()) && mark.bottom() <= window.bottom());
            if compact {
                // Body → Back → Previous → Next → Mark. Existing Select is still last.
                for _ in 0..4 {
                    cx.simulate_keystrokes("tab");
                    repaint(cx);
                }
                cx.update(|w, _| {
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    let focus = tree["gpui_focus"]
                        .as_str()
                        .expect("real focused mark button");
                    let aria = &tree["nodes"][focus]["aria"];
                    assert_eq!(aria["role"], "Button");
                    assert!(
                        aria["label"]
                            .as_str()
                            .unwrap()
                            .ends_with(" · review_row_01")
                    );
                });
                let enter = Keystroke::parse("enter").unwrap();
                for is_held in [false, true] {
                    cx.simulate_event(KeyDownEvent {
                        keystroke: enter.clone(),
                        is_held,
                        prefer_character_input: false,
                    });
                    assert!(studio.read_with(cx, |s, _| {
                        s.document.editable().unwrap().debugger_marks.1.is_empty()
                    }));
                }
                cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
                repaint(cx);
            } else {
                click(cx, MARK);
            }
            let assert_marks = |cx: &mut VisualTestContext, marked: bool| {
                studio.read_with(cx, |s, c| {
                    let set = &s.document.editable().unwrap().debugger_marks.1;
                    assert_eq!(
                        set.len(),
                        usize::from(marked),
                        "only the inspected action may be marked, compact={compact}"
                    );
                    assert_eq!(set.contains(&next), marked);
                    assert!(!set.contains(&first));
                    let location = s.debugger.as_ref().unwrap().location.as_ref().unwrap();
                    assert_eq!(location.result, next);
                    assert_eq!(snapshot(s, c), original);
                    assert!(s.property.is_none() && s.no_open_form() && s.test_panel.is_none());
                });
            };
            assert_marks(cx, true);
            click(cx, MARK);
            assert_marks(cx, false);
            click(cx, MARK);
            assert_marks(cx, true);
            click(cx, "debugger-location-back");
            assert_eq!(studio.read_with(cx, snapshot), original);
            click(cx, "debugger-mark"); // Mark the originally selected first result.
            click(cx, "debugger-mark-filter");
            studio.read_with(cx, |s, _| {
                let panel = s.debugger.as_ref().unwrap();
                assert!(
                    panel
                        .visible_steps()
                        .map(|(_, row)| &row.id)
                        .eq([&first, &next])
                );
            });
            click(cx, "debugger-step-location");
            click(cx, "debugger-location-next-result");
            studio.read_with(cx, |s, _| {
                let panel = s.debugger.as_ref().unwrap();
                assert_eq!(panel.location.as_ref().unwrap().result, next);
                assert_eq!(
                    panel
                        .draft_search()
                        .unwrap()
                        .marked_rows
                        .as_ref()
                        .unwrap()
                        .len(),
                    2
                );
            });
            assert!(
                cx.debug_bounds(MARK).is_none(),
                "Marked-only remains owned by the existing list command"
            );
            assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn review_finding_inspects_the_controlling_if_then_returns_to_same_problem(
        cx: &mut TestAppContext,
    ) {
        for compact in [false, true] {
            let (studio, cx) = blocked_review_fixture(cx, compact);
            cx.update(|w, _| w.activate_window());
            let click = |cx: &mut VisualTestContext, name: &'static str| {
                let bounds = cx.debug_bounds(name).expect("mounted precise control");
                assert!(bounds.size.height > px(0.) && bounds.size.width > px(0.));
                cx.simulate_click(bounds.center(), Modifiers::default());
                repaint(cx);
            };
            open_review(cx);
            click(cx, "debugger-search");
            query(cx, "review_row_00");
            cx.simulate_keystrokes("tab home");
            repaint(cx);
            let snapshot = |s: &Studio, c: &App| {
                let panel = s.debugger.as_ref().unwrap();
                let search = panel.draft_search().unwrap();
                let draft = s.document.editable().unwrap();
                (
                    search.input.entity_id(),
                    search.input.read(c).value().to_owned(),
                    search.marked_rows.clone(),
                    panel.row().unwrap().id.clone(),
                    panel.scroll.offset(),
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                    draft.debugger_marks.clone(),
                )
            };
            let original = studio.read_with(cx, snapshot);
            click(cx, "debugger-check");
            click(cx, "test-review-finding-filtered");
            assert!(cx.debug_bounds("debugger-location-finding").is_some());
            let control = cx
                .debug_bounds("debugger-location-finding-context")
                .expect("REVIEW_FINDING_HAS_NO_LINK_TO_ITS_AUTHORED_IF");
            if compact {
                assert!(control.right() <= px(352.) && control.bottom() <= px(320.));
                cx.simulate_keystrokes("tab tab");
                repaint(cx);
                let enter = Keystroke::parse("enter").unwrap();
                for is_held in [false, true] {
                    cx.simulate_event(KeyDownEvent {
                        keystroke: enter.clone(),
                        is_held,
                        prefer_character_input: false,
                    });
                    studio.read_with(cx, |s, _| {
                        let page = s.debugger.as_ref().unwrap().location.as_ref().unwrap();
                        assert_eq!(page.result.as_str(), "review_row_26");
                    });
                }
                cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
                repaint(cx);
            } else {
                click(cx, "debugger-location-finding-context");
            }
            assert!(cx.debug_bounds("debugger-location-if").is_some());
            assert!(cx.debug_bounds("debugger-location-finding").is_none());
            assert!(cx.debug_bounds("debugger-location-show-designer").is_none());
            cx.update(|w, c| {
                let s = studio.read(c);
                let page = s.debugger.as_ref().unwrap().location.as_ref().unwrap();
                assert_eq!(page.id.as_str(), "review_row_26");
                assert_eq!(page.result.as_str(), "control_boundary");
                assert!(page.body.is_focused(w));
                assert!(s.test_panel.is_none() && s.property.is_none() && s.no_open_form());
                assert_eq!(snapshot(s, c), original);
            });
            if compact {
                cx.simulate_keystrokes("escape");
                repaint(cx);
            } else {
                click(cx, "debugger-location-finding-context");
            }
            assert!(cx.debug_bounds("debugger-location-finding").is_some());
            assert!(cx.debug_bounds("debugger-location-if").is_none());
            click(cx, "debugger-location-problems-back");
            assert!(cx.debug_bounds("test-results").is_some());
            assert!(cx.debug_bounds("test-review-finding-filtered").is_some());
            click(cx, "test-back");
            assert_eq!(studio.read_with(cx, snapshot), original);
            assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn review_inspects_filtered_finding_without_changing_search_or_selection(
        cx: &mut TestAppContext,
    ) {
        for compact in [false, true] {
            let (studio, cx) = blocked_review_fixture(cx, compact);
            let click = |cx: &mut VisualTestContext, name: &'static str| {
                let bounds = cx.debug_bounds(name).expect("mounted exact control");
                assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
                cx.simulate_click(bounds.center(), Modifiers::default());
                repaint(cx);
            };
            open_review(cx);
            cx.simulate_accessibility_activation();
            click(cx, "debugger-search");
            query(cx, "review_row_00");
            cx.simulate_keystrokes("tab home b");
            repaint(cx);
            click(cx, "debugger-mark-filter");
            let snapshot = |s: &Studio, c: &App| {
                let panel = s.debugger.as_ref().unwrap();
                let search = panel.draft_search().unwrap();
                let draft = s.document.editable().unwrap();
                (
                    search.input.entity_id(),
                    search.input.read(c).value().to_owned(),
                    search.marked_rows.clone(),
                    panel.row().map(|row| row.id.clone()),
                    panel.scroll.offset(),
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                    draft.debugger_marks.clone(),
                )
            };
            let original = studio.read_with(cx, snapshot);
            assert_eq!(original.1, "review_row_00");
            assert_eq!(original.2.as_ref().unwrap().len(), 1);
            assert_eq!(original.3.as_ref().unwrap().as_str(), "review_row_00");
            click(cx, "debugger-check");
            assert!(cx.debug_bounds("test-review-finding").is_none());
            let inspect = cx
                .debug_bounds("test-review-finding-filtered")
                .expect("REVIEW_FILTERED_FINDING_HAS_NO_EXACT_AUTHORING_INSPECT");
            if compact {
                assert!(inspect.right() <= px(352.) && inspect.bottom() <= px(320.));
                cx.simulate_keystrokes("shift-tab");
                repaint(cx);
                cx.update(|w, _| {
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    let focus = tree["gpui_focus"].as_str().expect("real focused button");
                    let aria = &tree["nodes"][focus]["aria"];
                    assert_eq!(aria["role"], "Button");
                    assert_eq!(aria["label"], "Xem bước ngoài bộ lọc");
                });
                let enter = Keystroke::parse("enter").unwrap();
                for is_held in [false, true] {
                    cx.simulate_event(KeyDownEvent {
                        keystroke: enter.clone(),
                        is_held,
                        prefer_character_input: false,
                    });
                    assert!(studio.read_with(cx, |s, _| {
                        s.test_panel.is_some() && s.debugger.is_none() && s.property.is_none()
                    }));
                }
                cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
                repaint(cx);
            } else {
                click(cx, "test-review-finding-filtered");
            }
            let detail = cx
                .debug_bounds("debugger-location-finding")
                .unwrap_or_else(|| {
                    panic!("existing finding detail after activation, compact={compact}")
                });
            assert!(
                cx.debug_bounds("debugger-location-body")
                    .unwrap()
                    .contains(&detail.center())
            );
            assert!(cx.debug_bounds("debugger-location-show-designer").is_none());
            assert!(cx.debug_bounds("debugger-location-next-result").is_none());
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.debugger.as_ref().unwrap();
                let page = p.location.as_ref().unwrap();
                assert!(page.source == LocationSource::Finding && page.body.is_focused(w));
                assert_eq!(page.result.as_str(), "review_row_26");
                assert_eq!(snapshot(s, c), original);
                assert!(s.test_panel.is_none() && s.property.is_none() && s.no_open_form());
            });
            click(cx, "debugger-location-problems-back");
            assert!(cx.debug_bounds("test-results").is_some());
            click(cx, "test-back");
            assert_eq!(studio.read_with(cx, snapshot), original);
            assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn blocked_finding_reopens_exact_review_detail_without_moving_results_en_wide(
        cx: &mut TestAppContext,
    ) {
        exact_finding_journey(cx, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn blocked_finding_reopens_exact_review_detail_without_moving_results_vi_compact(
        cx: &mut TestAppContext,
    ) {
        exact_finding_journey(cx, true);
    }

    #[cfg(debug_assertions)]
    fn select_inspected_result_journey(cx: &mut TestAppContext, compact: bool) {
        let (studio, cx) = blocked_review_fixture(cx, compact);
        let click = |cx: &mut VisualTestContext, name: &'static str| {
            let Some(bounds) = cx.debug_bounds(name) else {
                panic!(
                    "actual rendered control {name} absent; compact={compact}; review={} location={} search={} marks={} select={}",
                    cx.debug_bounds("debugger-review").is_some(),
                    cx.debug_bounds("debugger-location").is_some(),
                    cx.debug_bounds("debugger-search").is_some(),
                    cx.debug_bounds("debugger-mark-filter").is_some(),
                    cx.debug_bounds("debugger-location-select-result").is_some()
                );
            };
            assert!(
                bounds.size.width > px(0.) && bounds.size.height > px(0.),
                "{name}: {bounds:?}"
            );
            eprintln!("actual {name} at {bounds:?}; compact={compact}");
            cx.simulate_click(bounds.center(), Modifiers::default());
            repaint(cx);
        };
        const SELECT: &str = "debugger-location-select-result";
        const PREVIOUS: &str = "debugger-location-previous-result";
        const NEXT: &str = "debugger-location-next-result";
        open_review(cx);
        cx.simulate_accessibility_activation();
        click(cx, "debugger-search");
        query(cx, "  review_row  ");
        cx.simulate_keystrokes("tab home b end b home");
        repaint(cx);
        click(cx, "debugger-mark-filter");
        cx.simulate_keystrokes("tab tab home");
        repaint(cx);
        let unchanged = |s: &Studio, c: &App| {
            let panel = s.debugger.as_ref().unwrap();
            let search = panel.draft_search().unwrap();
            let draft = s.document.editable().unwrap();
            (
                search.input.entity_id(),
                search.input.read(c).value().to_owned(),
                search.generation,
                search.marked_rows.clone(),
                draft.debugger_marks.clone(),
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
            )
        };
        let before = studio.read_with(cx, unchanged);
        assert_eq!(before.1, "  review_row  ");
        studio.read_with(cx, |s, _| {
            let panel = s.debugger.as_ref().unwrap();
            assert_eq!(panel.row().unwrap().id.as_str(), "review_row_00");
            assert!(
                panel
                    .visible_steps()
                    .map(|(_, r)| r.id.as_str())
                    .eq(["review_row_00", "review_row_26"])
            );
        });

        let review = cx.debug_bounds("debugger-review").unwrap();
        let opener = cx.debug_bounds("debugger-step-location").unwrap();
        let viewport =
            cx.update(|w, _| gpui::Bounds::new(gpui::point(px(0.), px(0.)), w.viewport_size()));
        assert!(
            review.contains(&opener.center())
                && viewport.contains(&opener.center())
                && opener.bottom() <= viewport.bottom(),
            "the same public pointer center must be reachable, opener={opener:?}, review={review:?}, viewport={viewport:?}",
        );
        if compact {
            let list = cx.debug_bounds("debugger-steps").unwrap();
            assert!(list.size.height > px(0.) && list.bottom() <= opener.top());
        }
        click(cx, "debugger-step-location");
        assert!(
            cx.debug_bounds("debugger-location").is_some(),
            "the measured public pointer opens ordinary Step Location"
        );
        assert!(cx.debug_bounds(SELECT).is_none());
        click(cx, NEXT);
        let retired = studio.read_with(cx, |s, c| {
            let location = s.debugger.as_ref().unwrap().location.as_ref().unwrap();
            s.select_location_paint(location, c).unwrap()
        });
        assert_eq!(retired.target.as_str(), "review_row_26");
        click(cx, PREVIOUS);
        assert!(cx.debug_bounds(SELECT).is_none());
        click(cx, NEXT);
        studio.update_in(cx, |s, w, c| {
            // Simulate stale delivery after the actual A→B→A→B detail path,
            // not native focus/IME automation.
            assert!(s.select_location_current(&retired, w, c).is_none());
            s.select_inspected_result(&retired, w, c);
            let panel = s.debugger.as_ref().unwrap();
            assert_eq!(panel.row().unwrap().id.as_str(), "review_row_00");
            assert_eq!(
                panel.location.as_ref().unwrap().result.as_str(),
                "review_row_26"
            );
        });
        let selector = cx.debug_bounds(SELECT).unwrap();
        let dialog = cx.debug_bounds("debugger-location").unwrap();
        assert!(dialog.contains(&selector.center()));
        if compact {
            assert!(selector.right() <= px(352.) && selector.bottom() <= px(320.));
        }
        cx.update(|w, c| {
            let s = studio.read(c);
            let text = s
                .locale
                .label(Msg::Source("Select this result", "Chọn kết quả này"));
            let expected = format!("{text} · review_row_26");
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            assert!(
                tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|n| { n["aria"]["role"] == "Button" && n["aria"]["label"] == expected })
            );
        });

        if compact {
            cx.simulate_keystrokes("shift-tab"); // Body → last rendered button.
            repaint(cx);
            let key = Keystroke::parse("enter").unwrap();
            for is_held in [false, true] {
                cx.simulate_event(KeyDownEvent {
                    keystroke: key.clone(),
                    is_held,
                    prefer_character_input: false,
                });
                studio.read_with(cx, |s, _| {
                    let panel = s.debugger.as_ref().unwrap();
                    assert!(panel.location.is_some());
                    assert_eq!(panel.row().unwrap().id.as_str(), "review_row_00");
                });
            }
            cx.simulate_event(gpui::KeyUpEvent { keystroke: key });
            repaint(cx);
        } else {
            click(cx, SELECT);
        }
        assert!(cx.debug_bounds("debugger-location").is_none());
        assert_eq!(studio.read_with(cx, unchanged), before);
        cx.update(|w, c| {
            let s = studio.read(c);
            let panel = s.debugger.as_ref().unwrap();
            assert!(panel.list.is_rendered(w) && panel.list.is_focused(w));
            assert_eq!(panel.row().unwrap().id.as_str(), "review_row_26");
            let bounds = panel
                .scroll
                .bounds_for_item(panel.display_index(panel.selected).unwrap())
                .unwrap();
            assert!(
                panel
                    .scroll
                    .bounds()
                    .contains(&(bounds.center() + panel.scroll.offset()))
            );
            assert!(
                s.no_open_form()
                    && s.property.is_none()
                    && s.test_panel.is_none()
                    && s.live_presentation.is_none()
            );
        });

        // Browsing back then taking the original Back path is still a
        // no-selection return (it leaves cursor on the newly chosen row).
        click(cx, "debugger-step-location");
        click(cx, PREVIOUS);
        click(cx, "debugger-location-back");
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.debugger.as_ref().unwrap().row().unwrap().id.as_str(),
                "review_row_26"
            );
        });
        assert_eq!(studio.read_with(cx, unchanged), before);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_shows_browsed_result_in_designer_without_editing(cx: &mut TestAppContext) {
        for (locale, compact) in [(Locale::En, false), (Locale::Vi, true)] {
            let (studio, cx) = route_request(cx);
            cx.simulate_resize(if compact {
                size(px(640.), px(430.))
            } else {
                size(px(1320.), px(820.))
            });
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(compact, c);
                w.activate_window();
                c.notify();
            });
            let click = |cx: &mut VisualTestContext, selector: &'static str| {
                let bounds = cx.debug_bounds(selector).expect("rendered Review control");
                cx.simulate_click(bounds.center(), Modifiers::default());
                repaint(cx);
            };
            open_review(cx);
            cx.simulate_keystrokes("shift-tab");
            query(cx, "system.log");
            cx.simulate_keystrokes("tab home");
            repaint(cx);
            let before = studio.read_with(cx, |s, _| {
                let p = s.debugger.as_ref().unwrap();
                assert_eq!(p.row().unwrap().id.as_str(), "ready_for_review");
                let d = s.document.editable().unwrap();
                (d.workflow_bytes(), d.editor().history_state(), d.view)
            });
            click(cx, "debugger-step-location");
            assert!(cx.debug_bounds("debugger-location-show-designer").is_none());
            click(cx, "debugger-location-next-result");
            studio.read_with(cx, |s, _| {
                let p = s.debugger.as_ref().unwrap();
                assert_eq!(p.row().unwrap().id.as_str(), "ready_for_review");
                assert_eq!(
                    p.location.as_ref().unwrap().result.as_str(),
                    "missing_attachment"
                );
            });
            let show = cx
                .debug_bounds("debugger-location-show-designer")
                .expect("browsed result has a direct Designer route");
            assert!(
                cx.debug_bounds("debugger-location")
                    .unwrap()
                    .contains(&show.center())
            );
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.debugger.as_ref().unwrap();
                let location = p.location.as_ref().unwrap();
                let paint = s.select_location_paint(location, c).unwrap();
                let control = location.show_result.as_ref().unwrap();
                assert!(w.is_window_active() && control.is_rendered(w));
                assert!(s.show_location_current(&paint, w, c).is_some());
                eprintln!("Review Show preflight: locale={locale:?} active={} rendered={} select_current={:?} show_current={:?}",
                    w.is_window_active(), control.is_rendered(w), s.select_location_current(&paint, w, c), s.show_location_current(&paint, w, c));
            });
            if compact {
                cx.simulate_keystrokes("shift-tab shift-tab");
                repaint(cx);
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let loc = s.debugger.as_ref().unwrap().location.as_ref().unwrap();
                    eprintln!(
                        "Review Show keyboard focus: body={} show={} select={}",
                        loc.body.is_focused(w),
                        loc.show_result.as_ref().unwrap().is_focused(w),
                        loc.select_result.as_ref().unwrap().is_focused(w)
                    );
                });
                cx.simulate_keystrokes("enter");
                repaint(cx);
            } else {
                click(cx, "debugger-location-show-designer");
            }
            repaint(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                eprintln!(
                    "Review Show effect: locale={locale:?} review={} loc={} selected={:?}",
                    s.debugger.is_some(),
                    s.debugger.as_ref().is_some_and(|p| p.location.is_some()),
                    d.selected.as_ref().map(Id::as_str)
                );
                assert_eq!(d.selected.as_ref().unwrap().as_str(), "missing_attachment");
                assert!(s.message_focus.is_focused(w) || s.at_field(0, w, c));
                assert!(s.debugger.is_none() && s.test_panel.is_none() && s.property.is_none());
                assert_eq!(d.workflow_bytes(), before.0);
                assert_eq!(d.editor().history_state(), before.1);
                assert!(d.view == before.2);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_selects_the_inspected_filtered_result_without_activation_en_wide(
        cx: &mut TestAppContext,
    ) {
        select_inspected_result_journey(cx, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_review_selects_the_inspected_filtered_result_without_activation_vi_compact(
        cx: &mut TestAppContext,
    ) {
        select_inspected_result_journey(cx, true);
    }
}
