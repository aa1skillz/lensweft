//! If / Else: the rules that choose the way, each about a value of the workflow.
//! A yes or no value, or a fixed answer, is the whole condition.
use super::*;
use crate::ui::parts::Parts;
use filter::{RuleCard, config_problem};
use lensweft_editor::{
    Command, EditError, IfV2Condition, IfV2Target,
    workflow::{
        column_identity::authoring_provider::SavedTableTarget,
        if_rules::{IfRule, IfRules},
        typed_table::{
            CellCompare, DatePattern, MAX_TYPED_RULES, NumberFormat, RuleMatch, TypedTableIssue,
        },
    },
};
use rules::{RuleRow, readings};
use view::{Choices, Pick};

/// The blocks of the settings above the first rule.
const BEFORE_RULES: usize = 1;

pub(super) const ID: &str = "control.if";
pub(super) const NAME: Msg = Msg::Source("If / Else", "Nếu / Ngược lại");
const CHOOSE: Msg = Msg::Source("Choose a value", "Chọn một giá trị");
const GONE: Msg = Msg::Source("Value not found", "Không tìm thấy giá trị");
const ALWAYS: Msg = Msg::Source("Always yes", "Luôn đúng");
const NEVER: Msg = Msg::Source("Always no", "Luôn sai");

/// A value that has been made for certain when the run comes here.
struct Known {
    id: Id,
    ty: Scalar,
    label: String,
}

/// What a row asks about.
#[derive(Clone, Eq, PartialEq)]
pub(super) enum Source {
    Value(Id),
    /// The same answer in every run.
    Fixed(bool),
}

struct Row {
    source: Option<Source>,
    /// How the value is compared. Its first field is the source here.
    rule: RuleRow,
}

pub(super) struct Condition {
    known: Vec<Known>,
    rule_match: RuleMatch,
    /// Never empty.
    rows: Vec<Row>,
    next_key: usize,
    /// All, Any, Add a rule.
    focus: [FocusHandle; 3],
    branches: [FocusHandle; 2],
    visible_branches: std::cell::Cell<[bool; 2]>,
}

fn ways(ty: Scalar) -> Vec<CellCompare> {
    match ty {
        Scalar::Integer => vec![CellCompare::Number(NumberFormat::PLAIN)],
        Scalar::Date => DatePattern::new("yyyy-MM-dd")
            .map(CellCompare::Date)
            .into_iter()
            .collect(),
        _ => readings(Scalar::Text),
    }
}

impl Condition {
    fn new(
        known: Vec<Known>,
        saved: Option<IfV2Condition>,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let mut rule_match = RuleMatch::All;
        let mut whole = |source| {
            vec![Row {
                source,
                rule: RuleRow::new(0, locale, cx),
            }]
        };
        let rows = match saved {
            None => whole(None),
            Some(IfV2Condition::Literal(answer)) => whole(Some(Source::Fixed(answer))),
            Some(IfV2Condition::Variable(id)) => whole(Some(Source::Value(id))),
            Some(IfV2Condition::Rules(rules)) => {
                rule_match = rules.rule_match;
                let rules = rules.rules.into_iter().enumerate();
                rules
                    .map(|(at, one)| {
                        let asked = (one.compare, one.operator, one.values);
                        Row {
                            source: Some(Source::Value(one.source)),
                            rule: RuleRow::asking(at, asked, locale, cx),
                        }
                    })
                    .collect()
            }
        };
        Self {
            known,
            rule_match,
            next_key: rows.len(),
            rows,
            branches: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            visible_branches: Default::default(),
            focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
        }
    }

    fn find(&self, source: Option<&Source>) -> Option<&Known> {
        match source? {
            Source::Value(id) => self.known.iter().find(|one| one.id == *id),
            Source::Fixed(_) => None,
        }
    }

    /// A row that is the whole condition has nothing to compare.
    fn is_whole(&self, row: &Row) -> bool {
        let known = self.find(row.source.as_ref());
        matches!(row.source, Some(Source::Fixed(_)))
            || known.is_some_and(|one| one.ty == Scalar::Boolean)
    }

    /// Nothing to compare before a value is chosen, either.
    fn compares(&self, row: &Row) -> bool {
        row.source.is_some() && !self.is_whole(row)
    }

    fn ways(&self, row: &Row) -> Vec<CellCompare> {
        let known = self.find(row.source.as_ref());
        known.map_or_else(Vec::new, |one| ways(one.ty))
    }

    /// What a row can ask about, in the order of the list.
    fn offers(&self, locale: Locale) -> Vec<(Source, SharedString)> {
        let alone = self.rows.len() == 1;
        let known = self.known.iter();
        let known = known.filter(|one| alone || one.ty != Scalar::Boolean);
        let known = known.map(|one| (Source::Value(one.id.clone()), one.label.clone().into()));
        let fixed = [(true, ALWAYS), (false, NEVER)];
        let fixed =
            fixed.map(|(answer, words)| (Source::Fixed(answer), locale.label(words).into()));
        known.chain(fixed.into_iter().filter(|_| alone)).collect()
    }

    fn choose(&mut self, rule: usize, at: usize, locale: Locale, cx: &mut Context<Studio>) {
        let Some((source, _)) = self.offers(locale).into_iter().nth(at) else {
            return;
        };
        let ways = self.find(Some(&source)).map(|one| ways(one.ty));
        let Some(row) = self.rows.iter_mut().find(|row| row.rule.key == rule) else {
            return;
        };
        row.source = Some(source);
        let ways = ways.unwrap_or_default();
        if let Some(way) = ways.first().filter(|_| !ways.contains(&row.rule.compare)) {
            row.rule.read(*way, locale, cx);
        }
    }

    pub(super) fn is_composing(&self, cx: &App) -> bool {
        let mut values = self.rows.iter().flat_map(|row| &row.rule.values);
        values.any(|value| value.input.read(cx).is_composing())
    }

    /// All or Any, each rule, Add a rule.
    pub(super) fn blocks(&self, cx: &App) -> Vec<Vec<FocusHandle>> {
        let [all, any, add] = self.focus.clone();
        let several = self.rows.len() > 1;
        let rules = self.rows.iter().map(|row| {
            let [source, reading, _, remove, _] = &row.rule.focus;
            if !self.compares(row) {
                let more = several.then(|| remove.clone());
                return std::iter::once(source.clone()).chain(more).collect();
            }
            let mut stops = row.rule.stops(cx);
            let reads = self.ways(row).len() > 1;
            stops.retain(|stop| (stop != reading || reads) && (stop != remove || several));
            stops
        });
        let head = if several { vec![all, any] } else { Vec::new() };
        let mut tail = vec![add];
        for (button, visible) in self.branches.iter().zip(self.visible_branches.get()) {
            if visible {
                tail.push(button.clone());
            }
        }
        [head].into_iter().chain(rules).chain([tail]).collect()
    }

    #[cfg(test)]
    pub(super) fn rule_values(&self, at: usize) -> &[super::ValueField] {
        &self.rows[at].rule.values
    }

    pub(super) fn part_focus(&self, rule: usize, part: Part) -> Option<FocusHandle> {
        let row = self.rows.iter().find(|row| row.rule.key == rule)?;
        row.rule.part_focus(part)
    }

    /// The source when it is missing, else the value that is wrong.
    pub(super) fn wrong_part(&self, at: usize, cx: &App) -> Option<FocusHandle> {
        let row = self.rows.get(at)?;
        let [source, _, operator, ..] = &row.rule.focus;
        if self.compares(row) && self.find(row.source.as_ref()).is_some() {
            return row.rule.wrong_value(cx).or(Some(operator.clone()));
        }
        Some(source.clone())
    }

    pub(super) fn rule_mut(&mut self, rule: usize) -> Option<&mut RuleRow> {
        let mut rules = self.rows.iter_mut().map(|row| &mut row.rule);
        rules.find(|one| one.key == rule)
    }

    /// Take the rule out, and say where the keyboard goes.
    pub(super) fn remove_rule(&mut self, rule: usize) -> Option<FocusHandle> {
        if self.rows.len() < 2 {
            return None;
        }
        let at = self.rows.iter().position(|row| row.rule.key == rule)?;
        self.rows.remove(at);
        let next = self.rows.get(at).or(self.rows.last())?;
        // The last rule has no Remove button.
        let part = if self.rows.len() > 1 { 3 } else { 0 };
        Some(next.rule.focus[part].clone())
    }

    fn add_rule(&mut self, locale: Locale, cx: &mut Context<Studio>) -> FocusHandle {
        let rule = RuleRow::new(self.next_key, locale, cx);
        let first = rule.focus[0].clone();
        self.next_key += 1;
        self.rows.push(Row { source: None, rule });
        first
    }

    /// The values of this kind that a rule can compare with.
    /// What the rows hold, finished or not.
    pub(super) fn draft_inputs(
        &self,
    ) -> (RuleMatch, impl Iterator<Item = (&Option<Source>, &RuleRow)>) {
        let rows = self.rows.iter().map(|row| (&row.source, &row.rule));
        (self.rule_match, rows)
    }

    pub(super) fn values_of(&self, ty: Scalar) -> Vec<(Id, String)> {
        let fit = self.known.iter().filter(|one| one.ty == ty);
        fit.map(|one| (one.id.clone(), one.label.clone())).collect()
    }

    pub(super) fn config(&self, locale: Locale, cx: &App) -> Result<IfV2Condition, Problem> {
        let mut rules = Vec::with_capacity(self.rows.len());
        for (at, row) in self.rows.iter().enumerate() {
            let wrong = |words| Problem {
                at: Spot::Item(at),
                words,
            };
            if let Some(Source::Fixed(answer)) = row.source {
                return Ok(IfV2Condition::Literal(answer));
            }
            let known = self.find(row.source.as_ref());
            let known = known.ok_or_else(|| wrong(locale.label(CHOOSE)))?;
            if known.ty == Scalar::Boolean {
                return Ok(IfV2Condition::Variable(known.id.clone()));
            }
            if let Some(words) = row.rule.point_problem(cx) {
                return Err(wrong(locale.label(words)));
            }
            let (compare, operator, values) = row.rule.asked(cx);
            rules.push(IfRule {
                source: known.id.clone(),
                compare,
                operator,
                values,
            });
        }
        let rules = IfRules {
            rule_match: self.rule_match,
            rules,
        };
        match rules.check() {
            Ok(()) => Ok(IfV2Condition::Rules(rules)),
            Err(error) => {
                let rule = error.at.and_then(|at| rules.rules.get(at));
                let compare = rule.map(|rule| rule.compare);
                let mut problem = config_problem(error, compare, locale);
                // There is no column here that writes it in its own way.
                let words = match compare.filter(|_| error.issue == TypedTableIssue::Value) {
                    Some(CellCompare::Number(_)) => {
                        Msg::Source("Type a number, like 1200.", "Nhập một số, như 1200.")
                    }
                    Some(CellCompare::Date(_)) => Msg::Source(
                        "Type a day, like 2026-12-31.",
                        "Nhập một ngày, như 2026-12-31.",
                    ),
                    _ => return Err(problem),
                };
                problem.words = locale.label(words);
                Err(problem)
            }
        }
    }
}

impl TableForm {
    fn condition_mut(&mut self) -> Option<&mut Condition> {
        match &mut self.kind {
            Kind::If(condition) => Some(condition),
            _ => None,
        }
    }
}

/// The values that a condition can read at this place.
fn known(draft: &Draft, target: IfV2Target<'_>) -> Option<Vec<Known>> {
    let flags = draft.editor().if_v2_sources(target).ok()?;
    let values = draft.editor().if_rule_sources(target).ok()?;
    let variables = draft.document().variables();
    let names = file_form::name_counts(variables);
    let fit = variables.iter().filter(|one| match one.ty {
        Scalar::Boolean => flags.contains(&&one.id),
        Scalar::Text | Scalar::Integer | Scalar::Date => values.contains(&&one.id),
        _ => false,
    });
    let fit = fit.map(|one| Known {
        id: one.id.clone(),
        ty: one.ty,
        label: file_form::variable_label(one, &names),
    });
    Some(fit.collect())
}

impl Studio {
    /// Open the form for a new If at the place of the popup, or for the saved
    /// one that the popup was opened for.
    pub(in crate::studio) fn open_condition_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(pin), Some(picker)) = (DraftPin::current(self), &self.picker) else {
            return;
        };
        let place = Place {
            pin,
            slot: picker.target.slot.clone(),
            locale: picker.filter.locale,
            known: None,
        };
        let locale = place.locale;
        let Some(draft) = self.document.editable() else {
            return;
        };
        let (target, saved) = match &picker.saved_table {
            Some(step) => {
                let Some(Node::IfV2 { condition, .. }) = draft.selected_node() else {
                    return;
                };
                let target = IfV2Target::Saved {
                    workflow: &step.workflow,
                    revision: step.revision,
                    node: &step.node_id,
                };
                (target, Some(condition.clone()))
            }
            None => (IfV2Target::Insert(&place.slot), None),
        };
        let Some(known) = known(draft, target) else {
            return;
        };
        let kind = Kind::If(Box::new(Condition::new(known, saved, locale, cx)));
        self.show_table_form(place, kind, None, window, cx);
    }

    /// The saved If in a popup of its own.
    pub(in crate::studio) fn reopen_condition_form(
        &mut self,
        pin: &DraftPin,
        step: &Id,
        restore: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) || !self.may_open_form(window) || !pin.matches(self) {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        let selected = draft.selected.as_ref() == Some(step) && draft.additional_steps.is_empty();
        if !selected || !matches!(draft.selected_node(), Some(Node::IfV2 { .. })) {
            return;
        }
        let target = SavedTableTarget {
            workflow: draft.document().id().clone(),
            revision: draft.document().revision(),
            node_id: step.clone(),
        };
        let after = draft.target_after_selection();
        self.open_picker(after, Some(restore), true, window, cx);
        if let Some(picker) = self.picker.as_mut() {
            picker.saved_table = Some(target);
            self.open_condition_form(window, cx);
        }
    }

    pub(super) fn edit_with_condition_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), Problem> {
        let picker = self.picker.as_ref().expect("the form is open");
        let form = picker.table_form.as_ref().expect("the form is open");
        let locale = form.place.locale;
        let stale = || Problem::form(STALE, locale);
        let Config::Condition(condition) = form.kind.config(locale, cx)? else {
            return Err(stale());
        };
        let is_saved = picker.saved_table.is_some();
        let target = picker.target.clone();
        let anchor = if is_saved {
            None
        } else {
            self.capture_insert_edit_point(&target, window)
        };
        let draft = self.document.editable_mut().ok_or_else(stale)?;
        if is_saved {
            let place = draft.binding_target().ok_or_else(stale)?;
            let binding = lensweft_editor::Binding::ConditionV2(condition);
            let changed = draft.set_binding(&place, binding).map_err(|_| stale())?;
            if changed {
                self.set_heard(Msg::ConditionChanged);
            }
        } else {
            let node_id = draft.fresh_authored_id("if", target.slot.revision);
            let command = Command::InsertIfV2 {
                slot: target.slot,
                node_id: node_id.clone(),
                condition,
            };
            let inserted = draft.workflow_draft_mut().dispatch(command);
            inserted.map_err(|_: EditError| stale())?;
            draft.selected = Some(node_id);
            draft.additional_steps.clear();
            self.set_heard(crate::model::STEP_ADDED);
        }
        self.close_picker(window, cx);
        if let Some(anchor) = anchor {
            self.finish_insert_edit_point(anchor, window, cx);
        }
        Ok(())
    }

    /// The blocks of the settings, one for each of `Condition::blocks`.
    pub(super) fn condition_settings(
        &self,
        form: &TableForm,
        condition: &Condition,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let locale = form.place.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let [all, any, add] = &condition.focus;
        let every = condition.rule_match == RuleMatch::All;
        let matching = |rule_match| {
            move |form: &mut TableForm| {
                if let Some(condition) = form.condition_mut() {
                    condition.rule_match = rule_match;
                }
            }
        };
        // One rule has nothing to be combined with.
        let head = if condition.rows.len() > 1 {
            let words = say("All", "Tất cả");
            let set = matching(RuleMatch::All);
            let all = self.choice_segment("condition-all", words, every, all, set, cx);
            let words = say("Any", "Bất kỳ");
            let set = matching(RuleMatch::Any);
            let any = self.choice_segment("condition-any", words, !every, any, set, cx);
            let name = say("Yes when these are true", "Đúng khi các quy tắc này đúng");
            self.two_choices(name, [all, any], parts.theme)
                .into_any_element()
        } else {
            div().into_any_element()
        };
        let cards = condition.rows.iter().enumerate().map(|(at, row)| {
            self.condition_row(form, condition, at, row, parts, cx)
                .into_any_element()
        });
        let reason = if condition.rows.iter().any(|row| condition.is_whole(row)) {
            Some(say(
                "This answer needs no other rule. Choose another value to add rules.",
                "Câu trả lời này không cần thêm quy tắc. Chọn giá trị khác để thêm.",
            ))
        } else {
            (condition.rows.len() >= MAX_TYPED_RULES).then_some(say(
                "One step has at most 32 rules.",
                "Một bước có tối đa 32 quy tắc.",
            ))
        };
        let more = self.add_button(
            "condition-add-rule",
            say("Add a rule", "Thêm quy tắc"),
            reason,
            add,
            move |form, window, cx| {
                let Some(condition) = form.condition_mut() else {
                    return;
                };
                let first = condition.add_rule(locale, cx);
                let last = condition.rows.len() - 1;
                window.focus(&first, cx);
                form.scroll.scroll_to_item(BEFORE_RULES + last);
            },
            cx,
        );
        std::iter::once(head)
            .chain(cards)
            .chain([div()
                .flex()
                .flex_none()
                .flex_col()
                .gap_3()
                .child(more)
                .child(self.condition_side(form, condition, parts.theme, cx))
                .into_any_element()])
            .collect()
    }

    fn condition_row(
        &self,
        form: &TableForm,
        condition: &Condition,
        at: usize,
        row: &Row,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = form.place.locale;
        let RuleRow { key: rule, .. } = row.rule;
        let offers = condition.offers(locale);
        let mut sources = offers.iter().map(|(source, _)| Some(source));
        let chosen = sources.position(|source| source == row.source.as_ref());
        let missing = if row.source.is_some() { GONE } else { CHOOSE };
        let name = locale.label(Msg::Source("Rule", "Quy tắc"));
        let about = locale.label(Msg::Source("what it asks about", "hỏi về giá trị nào"));
        let choices = Choices {
            place: Open::Rule(rule, Part::Column),
            id: format!("rule-{rule}-source").into(),
            label: format!("{name} {}, {about}", at + 1).into(),
            words: chosen.map_or(locale.label(missing).into(), |at| offers[at].1.clone()),
            chosen,
            items: offers.into_iter().map(|(_, words)| words).collect(),
        };
        let pick: Pick = Rc::new(move |form, at, _, cx| {
            let locale = form.place.locale;
            if let Some(condition) = form.condition_mut() {
                condition.choose(rule, at, locale, cx);
            }
        });
        let chip_width = (choices.words.chars().count() as f32 * 8. + 46.).clamp(74., 155.);
        let list = self.choice(form, choices, &row.rule.focus[0], parts, pick, cx);
        let compares = condition.compares(row);
        // A yes or no answers by itself.
        let yes = !compares && matches!(row.source, Some(Source::Value(_)));
        if yes && condition.rows.len() == 1 {
            return div()
                .id(("condition-sentence", rule))
                .flex()
                .items_center()
                .gap_2()
                .child(locale.label(Msg::Source("If", "Nếu")))
                .child(div().w(px(chip_width)).min_w_0().child(list))
                .child(locale.label(Msg::Source("is", "là")))
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .child(locale.label(Msg::Source("Yes", "Có"))),
                );
        }
        let card = RuleCard {
            subject: div()
                .flex()
                .flex_1()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(div().flex_1().min_w_0().child(list))
                .children(yes.then(|| {
                    div()
                        .flex_none()
                        .child(locale.label(Msg::Source("is true", "là đúng")))
                })),
            readings: Some(condition.ways(row)).filter(|ways| compares && ways.len() > 1),
            compares,
            removes: condition.rows.len() > 1,
        };
        self.rule_card(form, at, &row.rule, card, parts, cx)
    }

    /// Apply the condition through its usual commit path before resolving a
    /// new slot. Neither a stale click nor a validation failure opens a picker.
    fn add_to_condition(
        &mut self,
        handle: &FocusHandle,
        yes: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !self.table_form_current(w, c)
            || !self
                .table_form()
                .is_some_and(|f| matches!(&f.kind,Kind::If(cond) if &cond.focus[2]==handle))
        {
            return;
        }
        self.apply_table_form(w, c);
        if self.picker.is_some() {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        let Some(selected) = draft.selected.as_ref() else {
            return;
        };
        let Some(Node::IfV2 {
            then_body,
            else_body,
            ..
        }) = draft.node(selected)
        else {
            return;
        };
        let Some((sequence, _)) = draft.root().locate(selected) else {
            return;
        };
        let (side, steps) = if yes {
            (Branch::Then, then_body)
        } else {
            (Branch::Else, else_body)
        };
        if !steps.is_empty() {
            return;
        }
        let target = sequence.branch(selected, side, steps).target(0);
        self.insert_at(target, w.focused(c), w, c);
    }

    /// The condition in words, and what each way is for.
    pub(super) fn condition_side(
        &self,
        form: &TableForm,
        condition: &Condition,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = form.place.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let draft = self.document.editable();
        let variables = draft.map_or(&[][..], |draft| draft.document().variables());
        let now = condition.config(locale, cx);
        let finished = now.is_ok();
        let single = matches!(&now, Ok(IfV2Condition::Variable(_)));
        let fixed = match now {
            Ok(IfV2Condition::Literal(value)) => Some(value),
            _ => None,
        };
        let lines: Vec<String> = match now {
            Ok(IfV2Condition::Rules(rules)) => {
                tabular_authoring::if_rules_lines(&rules, variables, locale)
            }
            Ok(IfV2Condition::Variable(id)) => {
                let one = condition.known.iter().find(|one| one.id == id);
                let name = one.map_or("", |one| &one.label);
                vec![format!("{name} {}", say("is Yes", "là Có"))]
            }
            Ok(IfV2Condition::Literal(true)) => {
                vec![say("The Yes steps always run.", "Các bước ở nhánh Có luôn chạy.").into()]
            }
            Ok(IfV2Condition::Literal(false)) => {
                vec![say("The No steps always run.", "Các bước ở nhánh Không luôn chạy.").into()]
            }
            Err(_) if condition.known.is_empty() => vec![
                say(
                    "No earlier step gives a text, number, date or yes/no value yet. Add one before this step, or choose “Always yes” for now.",
                    "Chưa có bước nào phía trước cho ra văn bản, số, ngày hoặc giá trị có/không. Hãy thêm một bước như vậy ở trước, hoặc tạm chọn “Luôn đúng”.",
                )
                .into(),
            ],
            Err(_) => vec![
                say(
                    "The condition in words shows here once it is finished.",
                    "Điều kiện bằng lời sẽ hiện ở đây khi đã đủ.",
                )
                .into(),
            ],
        };
        let spoken = SharedString::from(lines.join("\n"));
        let way = |id: &'static str,
                   name: &'static str,
                   words: Option<(Option<Icon>, String)>,
                   yes: bool| {
            let handle = condition.focus[2].clone();
            let action = say("Add a step", "Thêm bước");
            let content = if let Some((icon, title)) = words {
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .min_w_0()
                    .children(icon.map(|i| i.glyph(theme.ink)))
                    .child(div().min_w_0().truncate().child(title))
                    .into_any_element()
            } else if finished {
                let keyboard = handle.clone();
                button(theme, id)
                    .track_focus(&condition.branches[usize::from(!yes)])
                    .key_context("ActivateChoice")
                    .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                        s.add_to_condition(&keyboard, yes, w, c)
                    }))
                    .aria_label(format!("{name}, {action}"))
                    .debug_selector(move || format!("{id}-add"))
                    .px_1()
                    .border_0()
                    .text_color(rgb(theme.accent))
                    .child(action)
                    .on_click(cx.listener(move |s, _, w, c| s.add_to_condition(&handle, yes, w, c)))
                    .into_any_element()
            } else {
                div()
                    .child(say("Nothing yet", "Chưa có bước nào"))
                    .into_any_element()
            };
            div()
                .debug_selector(move || id.into())
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .rounded(px(metrics::CARD_RADIUS))
                .bg(rgb(theme.panel))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                .child(content)
        };
        let words = div()
            .id("condition-words")
            .debug_selector(|| "condition-words".into())
            .role(Role::Note)
            .aria_label(spoken)
            .flex()
            .flex_col()
            .gap_1()
            .when(!finished, |words| words.text_color(rgb(theme.muted)))
            .when(finished, |d| {
                d.text_size(px(metrics::HEADING))
                    .line_height(px(28.))
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .children(
                lines
                    .into_iter()
                    .map(|line| div().whitespace_normal().child(line)),
            );
        let first = |yes: bool| {
            let step = self.picker.as_ref()?.saved_table.as_ref()?;
            let draft = draft?;
            let Node::IfV2 {
                then_body,
                else_body,
                ..
            } = draft.node(&step.node_id)?
            else {
                return None;
            };
            let branch = if yes { then_body } else { else_body };
            let first = branch.first()?;
            Some((
                Some(node_icon(first)),
                draft.localized_title(first, locale).to_owned(),
            ))
        };
        let branch = |yes| {
            let title = first(yes);
            if fixed.is_some_and(|value| value != yes) {
                Some((None, say("Never runs", "Không chạy").to_owned()))
            } else {
                title
            }
        };
        let yes = branch(true);
        let no = branch(false);
        condition
            .visible_branches
            .set([finished && yes.is_none(), finished && no.is_none()]);
        div()
            .flex_none()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .when(finished && !single, |d| d.child(words))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        way("condition-yes", say("Yes", "Có"), yes, true)
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(
                        way("condition-no", say("No", "Không"), no, false)
                            .flex_1()
                            .min_w_0(),
                    ),
            )
    }
}
