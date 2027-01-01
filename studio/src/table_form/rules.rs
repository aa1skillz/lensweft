//! One rule of a table form: a column, how its cells are read, what is asked and
//! the values to ask with. The words here are the ones that Properties and the
//! step cards use too.
use super::*;
use lensweft_editor::workflow::column_identity::TextColumnChoice;
use lensweft_editor::workflow::typed_table::{
    CellCompare, DATE_PATTERNS, DatePattern, ExactNumber, NumberFormat, RuleOperator, RuleValue,
    Separator, TypedRule,
};
use one_table::Chosen;

/// The room for the small button in a field.
const BESIDE: f32 = 36.;

/// The ways to read a column of this kind, the usual one first.
pub(super) fn readings(kind: Scalar) -> Vec<CellCompare> {
    use Separator::{Comma, Dot};

    if kind == Scalar::Integer {
        return vec![CellCompare::Number(NumberFormat::PLAIN)];
    }
    let numbers = [
        (Dot, None),
        (Dot, Some(Comma)),
        (Comma, None),
        (Comma, Some(Dot)),
    ];
    let numbers = numbers
        .into_iter()
        .filter_map(|(decimal, group)| NumberFormat::new(decimal, group));
    let dates = DATE_PATTERNS.into_iter().filter_map(DatePattern::new);
    [false, true]
        .map(|ignore_case| CellCompare::Text { ignore_case })
        .into_iter()
        .chain(numbers.map(CellCompare::Number))
        .chain(dates.map(CellCompare::Date))
        .collect()
}

/// "as number, 1,234.5". The example shows the signs, so no word for them is
/// needed.
pub(in crate::studio) fn reading_words(compare: CellCompare, locale: Locale) -> String {
    let say = |en, vi| locale.label(Msg::Source(en, vi));
    match compare {
        CellCompare::Text { ignore_case: false } => say("as text", "dạng văn bản").into(),
        CellCompare::Text { ignore_case: true } => {
            say("as text, any case", "văn bản, không phân biệt hoa thường").into()
        }
        CellCompare::Number(format) => {
            format!(
                "{} {}",
                say("as number,", "dạng số,"),
                number_example(format)
            )
        }
        CellCompare::Date(pattern) => {
            let example = match pattern.as_str() {
                "dd/MM/yyyy" => "31/12/2026",
                "MM/dd/yyyy" => "12/31/2026",
                _ => "2026-12-31",
            };
            format!("{} {example}", say("as date,", "dạng ngày,"))
        }
    }
}

fn number_example(format: NumberFormat) -> String {
    let sign = |sign| match sign {
        Separator::Dot => ".",
        Separator::Comma => ",",
    };
    format!(
        "1{}234{}5",
        format.group().map_or("", sign),
        sign(format.decimal())
    )
}

/// A point where the column writes a comma. "1.234" is how many people write
/// 1234, so it is asked about and never read as 1.234.
pub(super) fn stray_point(compare: CellCompare, typed: &str) -> bool {
    let CellCompare::Number(format) = compare else {
        return false;
    };
    let typed = typed.trim();
    format.decimal() == Separator::Comma
        && typed.contains('.')
        && ExactNumber::parse(format, typed).is_none()
}

/// How to write a number beside a column that is read like this.
pub(super) fn point_words(compare: CellCompare) -> Option<Msg> {
    let CellCompare::Number(format) = compare else {
        return None;
    };
    Some(match format.group() {
        None => Msg::Source(
            "This column writes numbers like 1234,5. Write the value like that, without a point.",
            "Cột này viết số dạng 1234,5. Hãy viết giá trị như vậy, không dùng dấu chấm.",
        ),
        Some(_) => Msg::Source(
            "This column writes numbers like 1.234,5. Write the value like that.",
            "Cột này viết số dạng 1.234,5. Hãy viết giá trị như vậy.",
        ),
    })
}

/// The words in a value field are missing, or no number or day as the column
/// writes it.
pub(super) fn wrong_words(compare: CellCompare, typed: String) -> bool {
    if stray_point(compare, &typed) {
        return true;
    }
    let plain = plain_value(compare, typed);
    match compare {
        CellCompare::Text { .. } => plain.is_empty(),
        CellCompare::Number(_) => ExactNumber::parse(NumberFormat::PLAIN, &plain).is_none(),
        CellCompare::Date(_) => lensweft_editor::Date::from_wire(&plain).is_none(),
    }
}

/// What the user typed, in the plain form that a rule is saved with. A number or
/// a day can be typed as the column writes it.
pub(super) fn plain_value(compare: CellCompare, text: String) -> String {
    let typed = text.trim();
    match compare {
        CellCompare::Text { .. } => text,
        CellCompare::Number(format) if ExactNumber::parse(format, typed).is_some() => {
            let sign = |sign: Separator| match sign {
                Separator::Dot => '.',
                Separator::Comma => ',',
            };
            let group = format.group().map(sign);
            let decimal = sign(format.decimal());
            let digits = typed.chars().filter(|c| Some(*c) != group);
            digits.map(|c| if c == decimal { '.' } else { c }).collect()
        }
        CellCompare::Date(pattern) => {
            let parts = |text: &'static str| text.split(['-', '/']);
            let typed_parts: Vec<_> = typed.split(['-', '/']).collect();
            let part = |name: &str| {
                let at = parts(pattern.as_str()).position(|part| part == name)?;
                let digits = typed_parts.get(at)?;
                let fits = digits.len() == name.len() && digits.bytes().all(|b| b.is_ascii_digit());
                fits.then_some(*digits)
            };
            let day = part("yyyy").zip(part("MM")).zip(part("dd"));
            let day = day.filter(|_| typed_parts.len() == 3);
            day.map_or_else(
                || typed.to_owned(),
                |((year, month), day)| format!("{year}-{month}-{day}"),
            )
        }
        CellCompare::Number(_) => typed.to_owned(),
    }
}

/// A saved value as the user would type it here, so that it is read back as the
/// same one: 1.234 beside a column that writes 1,234 for it.
pub(super) fn shown_value(compare: CellCompare, value: RuleValue) -> RuleValue {
    match (compare, value) {
        (CellCompare::Number(format), RuleValue::Literal(plain))
            if format.decimal() == Separator::Comma =>
        {
            RuleValue::Literal(plain.replace('.', ","))
        }
        (_, value) => value,
    }
}

/// What can be asked of cells that are read like this. A text has an order as
/// well, but nobody looks for it here; a saved step that uses it still shows it.
pub(super) fn operators(compare: CellCompare, now: RuleOperator) -> Vec<RuleOperator> {
    use RuleOperator as O;

    let is_text = matches!(compare, CellCompare::Text { .. });
    let ordered = |operator| {
        matches!(
            operator,
            O::Less | O::AtMost | O::Greater | O::AtLeast | O::Between
        )
    };
    let fits = |operator: &O| {
        *operator == now && !(now.searches() && !is_text)
            || if is_text {
                !ordered(*operator)
            } else {
                !operator.searches()
            }
    };
    O::ALL.into_iter().filter(fits).collect()
}

/// Days come before and after each other, numbers are less and greater.
pub(in crate::studio) fn operator_words(
    operator: RuleOperator,
    compare: CellCompare,
    locale: Locale,
) -> &'static str {
    use RuleOperator as O;

    let date = matches!(compare, CellCompare::Date(_));
    locale.label(match operator {
        O::Is => Msg::Source("is", "là"),
        O::IsNot => Msg::Source("is not", "không là"),
        O::Less if date => Msg::Source("is before", "trước"),
        O::AtMost if date => Msg::Source("is on or before", "không sau"),
        O::Greater if date => Msg::Source("is after", "sau"),
        O::AtLeast if date => Msg::Source("is on or after", "không trước"),
        O::Less => Msg::Source("is less than", "nhỏ hơn"),
        O::AtMost => Msg::Source("is at most", "không quá"),
        O::Greater => Msg::Source("is greater than", "lớn hơn"),
        O::AtLeast => Msg::Source("is at least", "ít nhất là"),
        O::Between => Msg::Source("is between", "nằm trong khoảng"),
        O::Contains => Msg::Source("contains", "chứa"),
        O::StartsWith => Msg::Source("starts with", "bắt đầu bằng"),
        O::EndsWith => Msg::Source("ends with", "kết thúc bằng"),
        O::OneOf => Msg::Source("is one of", "là một trong"),
        O::IsEmpty => Msg::Source("is empty", "trống"),
        O::IsNotEmpty => Msg::Source("is not empty", "không trống"),
    })
}

/// A column that a form can offer.
pub(super) struct Column {
    pub(super) reference: ColumnRef,
    pub(super) caption: String,
    /// The caption, and the place of the column when another one has it too.
    pub(super) label: String,
    pub(super) kind: Scalar,
    /// Its cells can be compared and counted with. The others can only be
    /// passed on.
    pub(super) reads: bool,
}

impl Column {
    pub(super) fn all(choices: &[TextColumnChoice<'_>]) -> Vec<Self> {
        let all = choices.iter().enumerate().map(|(at, column)| {
            let caption = column.caption();
            let same = choices.iter().filter(|other| other.caption() == caption);
            Self {
                reference: column.reference().clone(),
                caption: caption.to_owned(),
                label: if same.count() > 1 {
                    format!("{} · {caption}", at + 1)
                } else {
                    caption.to_owned()
                },
                kind: column.kind(),
                reads: true,
            }
        });
        all.collect()
    }

    /// The place of a chosen column among those that are offered.
    pub(super) fn find(offered: &[Self], chosen: Option<&ColumnRef>) -> Option<usize> {
        let chosen = chosen?;
        let mut all = offered.iter();
        all.position(|column| column.reference.same_column(chosen))
    }
}

/// A value of a rule: typed here, or taken from a variable during the run.
pub(super) struct ValueField {
    pub(super) input: Entity<TextInput>,
    pub(super) variable: Option<Id>,
    pub(super) focus: FocusHandle,
    _watch: Subscription,
}

impl ValueField {
    pub(super) fn new(
        value: Option<RuleValue>,
        hint: &'static str,
        name: &'static str,
        cx: &mut Context<Studio>,
    ) -> Self {
        Self::with_room(value, hint, name, BESIDE, cx)
    }

    fn with_room(
        value: Option<RuleValue>,
        hint: &'static str,
        name: &'static str,
        room: f32,
        cx: &mut Context<Studio>,
    ) -> Self {
        let (text, variable) = match value {
            Some(RuleValue::Literal(text)) => (text, None),
            Some(RuleValue::Variable(id)) => (String::new(), Some(id)),
            None => (String::new(), None),
        };
        let theme = ui::shown_theme(cx).unwrap_or(Theme::LIGHT);
        let input = cx.new(|cx| {
            let input = TextInput::new(theme, hint, name, cx);
            input.with_value(&text).for_a_form(room)
        });
        let watch = TextInput::observe_committed_changes(&input, cx, |studio, cx| {
            studio.table_form_changed(cx);
        });
        Self {
            input,
            variable,
            focus: cx.focus_handle().tab_stop(true),
            _watch: watch,
        }
    }

    pub(super) fn value(&self, cx: &App) -> RuleValue {
        match &self.variable {
            Some(id) => RuleValue::Variable(id.clone()),
            None => RuleValue::Literal(self.input.read(cx).value().to_owned()),
        }
    }

    /// A file, with its name first.
    pub(super) fn file(
        value: Option<RuleValue>,
        hint: &'static str,
        name: &'static str,
        cx: &mut Context<Studio>,
    ) -> Self {
        let mut field = Self::new(value, hint, name, cx);
        let theme = ui::shown_theme(cx).unwrap_or(Theme::LIGHT);
        let text = field.input.read(cx).value().to_owned();
        field.input = cx.new(|cx| {
            let input = TextInput::new(theme, hint, name, cx).with_value(&text);
            input.for_a_form(BESIDE).for_a_file()
        });
        field._watch = TextInput::observe_committed_changes(&field.input, cx, |studio, cx| {
            studio.table_form_changed(cx);
        });
        field
    }

    /// The name for a new table, or one of the tables that are there.
    pub(super) fn result(
        table: Option<Id>,
        name: &str,
        label: &'static str,
        compact: bool,
        cx: &mut Context<Studio>,
    ) -> Self {
        let theme = ui::shown_theme(cx).unwrap_or(Theme::LIGHT);
        let input = cx.new(|cx| {
            let typed = TextInput::new(theme, "", label, cx)
                .with_value(if table.is_some() { "" } else { name })
                .for_a_form(if compact { 0. } else { BESIDE });
            if compact {
                typed.result_name(crate::style::Family::Table)
            } else {
                typed
            }
        });
        let watch = TextInput::observe_committed_changes(&input, cx, |studio, cx| {
            studio.table_form_settled(cx);
        });
        Self {
            input,
            variable: table,
            focus: cx.focus_handle().tab_stop(true),
            _watch: watch,
        }
    }

    /// Typed text of any number of lines, exactly as it is.
    pub(super) fn lines(
        text: &str,
        hint: &'static str,
        label: &'static str,
        cx: &mut Context<Studio>,
    ) -> Self {
        let mut field = Self::with_room(None, "", label, 0., cx);
        let theme = ui::shown_theme(cx).unwrap_or(Theme::LIGHT);
        field.input = cx.new(|cx| {
            let mut input = TextInput::multiline(theme, text, hint, label, cx).for_a_form(0.);
            input.fit_field_row(true, cx);
            input
        });
        field._watch = TextInput::observe_committed_changes(&field.input, cx, |studio, cx| {
            studio.table_form_changed(cx);
        });
        field
    }

    /// A name with nothing in the workflow to put in its place.
    pub(super) fn named(name: &str, label: &'static str, cx: &mut Context<Studio>) -> Self {
        let name = Some(RuleValue::Literal(name.to_owned()));
        Self::with_room(name, "", label, 0., cx)
    }

    pub(super) fn stops(&self, cx: &App) -> impl Iterator<Item = FocusHandle> + use<> {
        let typed = self.variable.is_none();
        let input = typed.then(|| self.input.focus_handle(cx));
        input.into_iter().chain([self.focus.clone()])
    }

    pub(super) fn is_untouched(&self, cx: &App) -> bool {
        self.variable.is_none() && self.input.read(cx).value().is_empty()
    }
}

/// The controls of a rule that open a list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::studio) enum Part {
    Column,
    Reading,
    /// What is asked, or what is worked out.
    Operator,
    /// How many of them an average has.
    Decimals,
    /// The variables for one value.
    Value(usize),
}

pub(super) struct RuleRow {
    /// Stays the same when other rules go, for the ids of the controls.
    pub(super) key: usize,
    pub(super) chosen: Chosen,
    pub(super) compare: CellCompare,
    pub(super) operator: RuleOperator,
    pub(super) values: Vec<ValueField>,
    /// The column, the reading, the operator, Remove and Add a value.
    pub(super) focus: [FocusHandle; 5],
    quiet_values: bool,
}

impl RuleRow {
    pub(super) fn new(key: usize, locale: Locale, cx: &mut Context<Studio>) -> Self {
        let mut row = Self {
            key,
            chosen: Chosen::default(),
            compare: CellCompare::Text { ignore_case: false },
            operator: RuleOperator::Is,
            values: Vec::new(),
            focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            quiet_values: false,
        };
        row.fit_values(Vec::new(), locale, cx);
        row
    }

    pub(super) fn saved(
        key: usize,
        rule: TypedRule,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let asked = (rule.compare, rule.operator, rule.values);
        let mut row = Self::asking(key, asked, locale, cx);
        row.chosen.column = Some(rule.column);
        row
    }

    /// The question of a saved rule, whatever it is about.
    pub(super) fn asking(
        key: usize,
        (compare, operator, values): (CellCompare, RuleOperator, Vec<RuleValue>),
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let mut row = Self::new(key, locale, cx);
        row.compare = compare;
        row.operator = operator;
        let values = values.into_iter();
        let values = values.map(|value| shown_value(compare, value));
        row.fit_values(values.collect(), locale, cx);
        row
    }

    /// As many fields as the question needs. What was typed stays.
    fn fit_values(&mut self, values: Vec<RuleValue>, locale: Locale, cx: &mut Context<Studio>) {
        let range = self.operator.values();
        let count = values.len().clamp(*range.start(), *range.end());
        let hint = self.hint(locale);
        let name = locale.label(Msg::Source("Value", "Giá trị"));
        let mut values = values.into_iter();
        self.values = (0..count)
            .map(|_| ValueField::new(values.next(), hint, name, cx))
            .collect();
        if self.quiet_values {
            self.quiet_values(cx);
        }
    }

    pub(super) fn quiet_values(&mut self, cx: &mut Context<Studio>) {
        self.quiet_values = true;
        for value in &self.values {
            value.input.update(cx, |input, _| {
                input.stage_ink(crate::input::StageInk::Plain);
                input.leave_room(0.);
            });
        }
    }

    /// How a value is typed, whatever the column looks like.
    fn hint(&self, locale: Locale) -> &'static str {
        match self.compare {
            CellCompare::Text { .. } => locale.label(Msg::Source("Text", "Văn bản")),
            CellCompare::Number(format) if format.decimal() == Separator::Comma => "1234,5",
            CellCompare::Number(_) => "1234.5",
            CellCompare::Date(_) => "2026-12-31",
        }
    }

    fn typed_values(&self, cx: &App) -> Vec<RuleValue> {
        let values = self.values.iter().filter(|value| !value.is_untouched(cx));
        values.map(|value| value.value(cx)).collect()
    }

    pub(super) fn ask(&mut self, operator: RuleOperator, locale: Locale, cx: &mut Context<Studio>) {
        if self.operator == operator {
            return;
        }
        let values = self.typed_values(cx);
        self.operator = operator;
        self.fit_values(values, locale, cx);
    }

    /// A variable has the type of what it is compared with, so it cannot stay
    /// when the reading changes its kind. What was typed can.
    pub(super) fn read(&mut self, compare: CellCompare, locale: Locale, cx: &mut Context<Studio>) {
        if self.compare == compare {
            return;
        }
        let same = self.compare.variable_type() == compare.variable_type();
        let mut values = self.typed_values(cx);
        values.retain(|value| same || matches!(value, RuleValue::Literal(_)));
        if same {
            // The same value, with the signs of the new reading.
            for value in &mut values {
                if let RuleValue::Literal(text) = value
                    && !stray_point(self.compare, text)
                {
                    let plain = plain_value(self.compare, std::mem::take(text));
                    *value = shown_value(compare, RuleValue::Literal(plain));
                }
            }
        }
        self.compare = compare;
        if !operators(compare, self.operator).contains(&self.operator) {
            self.operator = RuleOperator::Is;
        }
        self.fit_values(values, locale, cx);
    }

    pub(super) fn choose_column(
        &mut self,
        column: &Column,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) {
        self.chosen.set(column);
        let readings = readings(column.kind);
        if !readings.contains(&self.compare) {
            self.read(readings[0], locale, cx);
        }
    }

    /// One more value for "is one of".
    pub(super) fn add_value(&mut self, locale: Locale, cx: &mut Context<Studio>) -> bool {
        let more = self.values.len() < *self.operator.values().end();
        if more {
            let hint = self.hint(locale);
            let name = locale.label(Msg::Source("Value", "Giá trị"));
            self.values.push(ValueField::new(None, hint, name, cx));
            if self.quiet_values {
                self.quiet_values(cx);
            }
        }
        more
    }

    pub(super) fn takes_more_values(&self) -> bool {
        self.operator == RuleOperator::OneOf && self.values.len() < *self.operator.values().end()
    }

    pub(super) fn rule(&self, cx: &App) -> Option<TypedRule> {
        let column = self.chosen.column.clone()?;
        let (compare, operator, values) = self.asked(cx);
        Some(TypedRule {
            column,
            compare,
            operator,
            values,
        })
    }

    /// What is asked, whatever it is about.
    pub(super) fn asked(&self, cx: &App) -> (CellCompare, RuleOperator, Vec<RuleValue>) {
        // An empty line of a list is no value.
        let list = self.operator == RuleOperator::OneOf;
        let values = self.values.iter();
        let values = values.filter(|value| !list || !value.is_untouched(cx));
        let values = values.map(|value| self.typed(value, cx)).collect();
        (self.compare, self.operator, values)
    }

    pub(super) fn part_focus(&self, part: Part) -> Option<FocusHandle> {
        Some(match part {
            Part::Column => self.focus[0].clone(),
            Part::Reading => self.focus[1].clone(),
            Part::Operator => self.focus[2].clone(),
            Part::Decimals => return None,
            Part::Value(at) => self.values.get(at)?.focus.clone(),
        })
    }

    /// The first value that is missing or no such number or day.
    pub(super) fn wrong_value(&self, cx: &App) -> Option<FocusHandle> {
        let wrong = |value: &&ValueField| match value.value(cx) {
            RuleValue::Variable(_) => false,
            RuleValue::Literal(typed) => wrong_words(self.compare, typed),
        };
        let found = self.values.iter().find(wrong).or(self.values.first());
        found?.stops(cx).next()
    }

    /// How to write a number with a point in the wrong place.
    pub(super) fn point_problem(&self, cx: &App) -> Option<Msg> {
        let mut values = self.values.iter().map(|value| value.value(cx));
        let stray = values.any(
            |value| matches!(value, RuleValue::Literal(text) if stray_point(self.compare, &text)),
        );
        point_words(self.compare).filter(|_| stray)
    }

    fn typed(&self, value: &ValueField, cx: &App) -> RuleValue {
        match value.value(cx) {
            RuleValue::Literal(text) => RuleValue::Literal(plain_value(self.compare, text)),
            variable => variable,
        }
    }

    /// Everything of this rule that takes the keyboard, in the order it shows.
    pub(super) fn stops(&self, cx: &App) -> Vec<FocusHandle> {
        let values = self.values.iter().flat_map(|value| value.stops(cx));
        let [column, reading, operator, remove, add] = self.focus.clone();
        if self.quiet_values {
            return [column, operator]
                .into_iter()
                .chain(values)
                .chain([remove, reading])
                .chain(self.takes_more_values().then_some(add))
                .collect();
        }
        [column, reading, remove, operator]
            .into_iter()
            .chain(values)
            .chain(self.takes_more_values().then_some(add))
            .collect()
    }
}

#[cfg(test)]
mod typed_tests {
    use super::*;

    #[test]
    fn a_saved_value_is_shown_so_that_it_reads_back_as_the_same() {
        let (dot, comma) = (Separator::Dot, Separator::Comma);
        for (decimal, group) in [
            (dot, None),
            (dot, Some(comma)),
            (comma, None),
            (comma, Some(dot)),
        ] {
            let compare = CellCompare::Number(NumberFormat::new(decimal, group).unwrap());
            for plain in ["1.234", "-1.234", "1234", "1234.5", "0.125", "1000000"] {
                let shown = shown_value(compare, RuleValue::Literal(plain.into()));
                let RuleValue::Literal(shown) = shown else {
                    panic!("still typed")
                };
                assert_eq!(plain_value(compare, shown), plain, "{compare:?}");
            }
        }
    }

    #[test]
    fn a_point_is_asked_about_where_the_column_writes_a_comma() {
        let number =
            |decimal, group| CellCompare::Number(NumberFormat::new(decimal, group).unwrap());
        let (dot, comma) = (Separator::Dot, Separator::Comma);
        for (compare, typed, stray) in [
            (number(comma, None), "1.234", true),
            (number(comma, None), " 1234.5 ", true),
            (number(comma, None), "1234,5", false),
            (number(comma, None), "1234", false),
            (number(comma, Some(dot)), "1.234", false),
            (number(comma, Some(dot)), "1.234,5", false),
            (number(comma, Some(dot)), "1234.5", true),
            (number(comma, Some(dot)), "1.23", true),
            (number(dot, None), "1.234", false),
            (CellCompare::Text { ignore_case: false }, "1.234", false),
        ] {
            assert_eq!(stray_point(compare, typed), stray, "{compare:?} {typed}");
        }
    }

    #[test]
    fn a_value_can_be_typed_as_the_column_writes_it() {
        let number =
            |decimal, group| CellCompare::Number(NumberFormat::new(decimal, group).unwrap());
        let date = |pattern| CellCompare::Date(DatePattern::new(pattern).unwrap());
        let (dot, comma) = (Separator::Dot, Separator::Comma);
        for (compare, typed, saved) in [
            (number(dot, None), "1234.5", "1234.5"),
            (number(dot, Some(comma)), "1,000,000", "1000000"),
            (number(dot, Some(comma)), " -1,234.5 ", "-1234.5"),
            (number(comma, Some(dot)), "1.234,5", "1234.5"),
            (number(comma, None), "2,5", "2.5"),
            // No number stays as it is, for the program to refuse.
            (number(dot, Some(comma)), "1,00", "1,00"),
            (date("dd/MM/yyyy"), "31/12/2026", "2026-12-31"),
            (date("MM/dd/yyyy"), "12/31/2026", "2026-12-31"),
            (date("dd/MM/yyyy"), "2026-12-31", "2026-12-31"),
            (date("dd/MM/yyyy"), "31/12", "31/12"),
            (
                CellCompare::Text { ignore_case: false },
                " 1,000 ",
                " 1,000 ",
            ),
        ] {
            assert_eq!(plain_value(compare, typed.to_owned()), saved, "{typed}");
        }
    }
}
