//! What a drop shows: while the files hang over the window, while they are
//! read, and what was found between them. The two files are the two edges of
//! the same cloth that Results draw after the run, and the column that ties
//! their rows stands right below it.
use super::*;
use crate::style::DIALOG_SCRIM;
use crate::ui::{
    dialog,
    parts::{Button, Density, Parts, Surface},
};
use author::{Plan, value_plan};
use gpui::{Animation, AnimationExt as _, canvas, relative};
use lensweft_editor::workflow::{
    column_identity::authoring_provider::MAX_SESSION_SCHEMA_COLUMNS, typed_join::MAX_COMPARE_VALUES,
};
use lensweft_runtime::{csv::Delimiter, runtime_v1::suggest::ColumnMatches, table_intake::Format};
use results_compare::RowState;
use results_weave::{EDGE, HEIGHT, Shown, Weave};
use std::time::Duration;
use table_form::matching::{reads_words, rule_words};

/// The files find each other in front of the user.
const FOUND: Duration = Duration::from_millis(520);
const WIDE: f32 = 720.;
const NARROW: f32 = 440.;
/// The names of the files, before their threads.
const NAMES: f32 = 176.;
/// A pair of columns, two beside each other.
const PAIR: f32 = 30.;
/// So many names of one file are listed. The others are counted.
const LISTED: usize = 60;

/// What the files over the window would do, and where.
#[derive(Clone, PartialEq)]
pub(in crate::studio) struct Hint {
    home: bool,
    files: Vec<String>,
    words: Msg,
    wrong: bool,
}

/// One pair of columns whose values are compared.
struct Pair {
    names: [String; 2],
    /// Their names differ, so their values brought them together.
    by_values: bool,
    /// Read as a number or a day, or it was. The button that changes it.
    reads: Option<(usize, bool)>,
}

/// What was found between two files.
struct Found {
    names: [String; 2],
    /// How each one was read, for the one who wonders.
    formats: [String; 2],
    weave: Option<Rc<Weave>>,
    /// The cloth of a key that the user chose is made anew.
    dyed: usize,
    /// The columns that tie the rows, with a rule that is on.
    key: Vec<([String; 2], Option<String>)>,
    line: Option<String>,
    facts: Option<String>,
    wrong: bool,
    info: Option<String>,
    notes: String,
    /// The rule that ties more rows, and whether it is on.
    rule: Option<(usize, bool)>,
    pairs: Vec<Pair>,
    left_out: [Vec<String>; 2],
    /// More pairs than Compare takes.
    over: usize,
    /// The button of the columns that are left out, and whether they show.
    more: Option<(usize, bool)>,
}

enum Body {
    /// The names of the files that are read now.
    Reading(Vec<String>),
    /// What stands in the way.
    Notice(Vec<String>, String),
    /// One of a few, or of many.
    Choice {
        name: String,
        error: Option<String>,
        /// Which file it is about, when it is about a column of two files.
        side: Option<([String; 2], usize, Option<String>)>,
    },
    Found(Box<Found>),
}

pub(super) struct Page {
    title: String,
    /// All of it in words, for a screen reader.
    detail: String,
    body: Body,
    /// The first one is the main one, the last one cancels.
    buttons: Vec<(String, Pick, FocusHandle)>,
    begin: usize,
    scroll: ScrollHandle,
}

impl Page {
    fn new(
        title: impl Into<String>,
        body: Body,
        options: impl IntoIterator<Item = (String, Pick)>,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let buttons = options
            .into_iter()
            .chain([(locale.label(Msg::Cancel).into(), Pick::Cancel)])
            .map(|(label, pick)| (label, pick, cx.focus_handle().tab_stop(true)))
            .collect();
        Self {
            title: title.into(),
            detail: String::new(),
            body,
            buttons,
            begin: 0,
            scroll: ScrollHandle::new(),
        }
    }

    pub(super) fn reading(sources: &[Source], locale: Locale, cx: &mut Context<Studio>) -> Self {
        let names = sources.iter().map(|source| source.name.clone()).collect();
        Self::new(
            locale.label(Msg::Source("Reading the files…", "Đang đọc tệp…")),
            Body::Reading(names),
            [],
            locale,
            cx,
        )
    }

    pub(super) fn checking_values(
        sources: &[Source],
        line: String,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let names = sources.iter().map(|source| source.name.clone()).collect();
        let mut page = Self::new(
            locale.label(Msg::Source(
                "Checking comparison columns…",
                "Đang kiểm tra các cột so sánh…",
            )),
            Body::Notice(names, line.clone()),
            [],
            locale,
            cx,
        );
        page.detail = line;
        page
    }

    pub(super) fn question(
        question: Question,
        sources: &[Source],
        locale: Locale,
        error: Option<Msg>,
        cx: &mut Context<Studio>,
    ) -> Self {
        let body = |at: usize| Body::Choice {
            name: sources[at].name.clone(),
            error: error.map(|words| locale.label(words).into()),
            side: None,
        };
        match question {
            Question::Separator(at) => {
                let choices = Delimiter::ALL
                    .map(|d| (separator(d, locale).to_owned(), Pick::Separator(at, d)));
                Self::new(
                    locale.label(Msg::Source("Choose the separator", "Chọn dấu phân cách")),
                    body(at),
                    choices,
                    locale,
                    cx,
                )
            }
            Question::Sheet(at, sheets) => {
                let choices = sheets
                    .into_iter()
                    .map(|name| (run_results::readable(&name), Pick::Sheet(at, name)));
                Self::new(
                    locale.label(Msg::Source("Choose the sheet", "Chọn trang tính")),
                    body(at),
                    choices,
                    locale,
                    cx,
                )
            }
        }
    }

    /// A file with more columns than a step can hold.
    fn too_wide(visit: &Visit, locale: Locale, cx: &mut Context<Studio>) -> Self {
        let limit = locale.quantity(MAX_SESSION_SCHEMA_COLUMNS);
        let words = { visit.sources.iter().zip(&visit.tables) }
            .filter(|(_, table)| table.above_schema_limit())
            .map(|(source, table)| {
                let name = &source.name;
                let count = locale.quantity(table.columns.len());
                match locale {
                    Locale::En => format!(
                        "{name} has {count} columns. Compare takes up to {limit} from each file."
                    ),
                    Locale::Vi => {
                        format!("{name} có {count} cột. So sánh nhận tối đa {limit} cột mỗi tệp.")
                    }
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let names = visit.sources.iter().map(|s| s.name.clone()).collect();
        let body = Body::Notice(names, words.clone());
        let mut page = Self::new(locale.label(COMPARE), body, [], locale, cx);
        page.detail = words;
        page
    }

    pub(super) fn review(visit: &Visit, locale: Locale, cx: &mut Context<Studio>) -> Self {
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        if visit.tables.iter().any(Table::above_schema_limit) {
            return Self::too_wide(visit, locale, cx);
        }
        let [left, right] = visit.tables.as_slice() else {
            return Self::reading(&visit.sources, locale, cx);
        };
        let format = |at: usize| match &visit.tables[at].format {
            Format::Csv {
                delimiter,
                encoding,
            } => format!("{} · {}", separator(*delimiter, locale), encoding.id()),
            Format::Excel { sheet } => run_results::readable(sheet),
        };
        let names = [0, 1].map(|at| visit.sources[at].name.clone());
        let mut found = Found {
            formats: [0, 1].map(format),
            weave: None,
            dyed: 0,
            key: Vec::new(),
            line: None,
            facts: None,
            wrong: false,
            info: None,
            notes: String::new(),
            rule: None,
            pairs: Vec::new(),
            left_out: [Vec::new(), Vec::new()],
            over: 0,
            more: None,
            names,
        };
        // Which key is it now, and what does it find?
        let mut keys: Vec<Choice> = Vec::new();
        let mut cloth = None;
        let mut rule = None;
        let mut proven = true;
        if let Some((key, counted)) = &visit.manual {
            keys.push(key.clone());
            cloth.clone_from(counted);
            found.dyed = 2;
        } else if let Some(advice) = &visit.advice {
            // Without the rule nothing would match: then it is no question.
            let on = advice.rule.is_some() && (visit.ruled || advice.keys.is_empty());
            keys.clone_from(match &advice.rule {
                Some((_, keys)) if on => keys,
                _ => &advice.keys,
            });
            cloth.clone_from(&visit.cloths[usize::from(on)]);
            found.dyed = usize::from(on);
            found.info.clone_from(&advice.info);
            if keys.is_empty() {
                found.line = Some(advice.line.clone());
            } else if cloth.is_none() {
                found.facts = Some(advice.line.clone());
            }
            rule = { advice.rule.as_ref() }
                .filter(|_| !advice.keys.is_empty())
                .map(|(name, _)| (name.clone(), on));
        }
        if keys.is_empty()
            && let Some(key) = inspect::guess([left, right])
        {
            // The same name, and no row that proves it.
            proven = false;
            keys.push(key);
        }
        let mut refused = false;
        if let Some(cloth) = &cloth {
            refused = cloth.duplicates != [0, 0];
            found.wrong = refused;
            found.facts = Some(match refused {
                true => twice(cloth, &keys, &found.names, locale),
                false => counted(cloth, &found.names, locale),
            });
            if !refused {
                found.weave = Some(Rc::new(Weave::new(cloth.strands.clone(), false)));
            }
        } else if visit.manual.is_some() {
            found.facts = Some(say("Looking for the rows…", "Đang ghép các hàng…").into());
        }
        // The box that turns the rule on and off already says its name.
        let boxed = rule.is_some();
        found.key = { keys.iter() }
            .map(|(names, how)| {
                let rule = (*how != inspect::EXACT && !boxed).then(|| reads_words(*how, locale));
                (
                    names.each_ref().map(|name| run_results::readable(name)),
                    rule,
                )
            })
            .collect();
        let mut options = Vec::new();
        if !keys.is_empty() && !refused {
            let words = match (&visit.destination, proven) {
                (_, false) => say("Use this column", "Dùng cột này"),
                (Destination::Home { .. }, _) => say("Compare", "So sánh"),
                (Destination::Canvas { .. }, _) => say("Add the comparison", "Thêm bước so sánh"),
            };
            options.push((words.to_owned(), Pick::Apply(keys.clone())));
        }
        if visit.manual.is_some() {
            options.extend(suggestion_button(visit, locale));
        }
        if let Some((name, on)) = rule {
            found.rule = Some((options.len(), on));
            options.push((name, Pick::Rule));
        }
        let change = match options.is_empty() {
            true => say("Choose a column", "Chọn cột ghép"),
            false => say("Choose another column", "Chọn cột ghép khác"),
        };
        options.push((change.into(), Pick::ReviewKey));
        if !keys.is_empty() {
            let suggested = visit.suggested_values();
            let plan = value_plan([left, right], &keys, &suggested);
            found.compared(visit, &plan, &mut options, locale);
        }
        found.notes = notes([left, right], locale).join("\n");
        let detail = spoken(visit, &found, &keys, proven, locale);
        let title = locale.label(COMPARE);
        let mut page = Self::new(title, Body::Found(Box::new(found)), options, locale, cx);
        page.detail = detail;
        page
    }

    #[cfg(test)]
    pub(super) fn detail(&self) -> &str {
        &self.detail
    }

    pub(super) fn key(
        visit: &Visit,
        side: usize,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let choices = visit.tables[side].columns.iter().map(|name| {
            (
                run_results::readable(name),
                Pick::KeyColumn(side, name.clone()),
            )
        });
        let names = [0, 1].map(|at| visit.sources[at].name.clone());
        let first = visit.manual_left.as_ref();
        let body = Body::Choice {
            name: names[side].clone(),
            error: None,
            side: Some((names, side, first.map(|name| run_results::readable(name)))),
        };
        let mut page = Self::new(
            locale.label(Msg::Source(
                "Which column names each row?",
                "Cột nào cho biết mỗi hàng là gì?",
            )),
            body,
            choices.chain(suggestion_button(visit, locale)),
            locale,
            cx,
        );
        // The column with the same name is most likely the one.
        if let ([left, right], Some(first)) = (visit.tables.as_slice(), first) {
            let [a, b] = [left, right].map(|t| t.columns.iter().map(String::as_str).collect());
            let columns: [Vec<&str>; 2] = [a, b];
            let mut named = ColumnMatches::new(columns.each_ref().map(Vec::as_slice))
                .named_pairs()
                .collect::<Vec<_>>()
                .into_iter();
            page.begin = named
                .find(|[l, _]| left.columns[*l] == *first)
                .map_or(0, |[_, r]| r);
            page.scroll.scroll_to_item(page.begin);
        }
        page
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.buttons[self.begin].2, cx);
    }

    /// The button stays under the finger that pressed it.
    pub(super) fn focus_same(&self, pick: &Pick, window: &mut Window, cx: &mut App) {
        let same = { self.buttons.iter() }.position(|(_, one, _)| match (one, pick) {
            (Pick::AsText(one), Pick::AsText(other)) => one == other,
            (one, other) => std::mem::discriminant(one) == std::mem::discriminant(other),
        });
        match same {
            Some(at) => window.focus(&self.buttons[at].2, cx),
            None => self.focus(window, cx),
        }
    }

    pub(super) fn focused(&self, window: &Window) -> Option<Pick> {
        let button = self
            .buttons
            .iter()
            .find(|(.., focus)| focus.is_focused(window));
        button.map(|(_, pick, _)| pick.clone())
    }

    pub(super) fn is_review(&self) -> bool {
        matches!(self.body, Body::Found(_))
    }

    pub(super) fn shows_left_out(&self) -> bool {
        matches!(&self.body, Body::Found(found) if found.more.is_some_and(|(_, open)| open))
    }

    pub(super) fn pick(&self, index: usize) -> Option<Pick> {
        self.buttons.get(index).map(|(_, pick, _)| pick.clone())
    }

    /// The buttons as they are read: what stands at its place first, then the
    /// footer from Cancel to the main one.
    fn order(&self) -> Vec<usize> {
        let count = self.buttons.len();
        match self.body {
            Body::Found(_) => {
                let place = |at: &usize| match self.buttons[*at].1 {
                    Pick::Cancel => 3,
                    _ if *at == 0 => 4,
                    Pick::UseSuggestion | Pick::ReviewKey => 0,
                    Pick::Rule => 1,
                    _ => 2,
                };
                let mut order: Vec<_> = (0..count).collect();
                order.sort_by_key(place);
                order
            }
            _ => (0..count).collect(),
        }
    }

    /// Where a button stands in the part that scrolls.
    fn row_of(&self, at: usize) -> Option<usize> {
        let Body::Found(found) = &self.body else {
            return Some(at);
        };
        let of_pair = |pair: &Pair| pair.reads.is_some_and(|(button, _)| button == at);
        if let Some(pair) = found.pairs.iter().position(of_pair) {
            return Some(pair + 1);
        }
        let more = found.more.is_some_and(|(button, _)| button == at);
        more.then_some(found.pairs.len() + 1)
    }
}

impl Found {
    /// The pairs that are compared and what is left out, with their buttons.
    fn compared(
        &mut self,
        visit: &Visit,
        plan: &Plan,
        options: &mut Vec<(String, Pick)>,
        locale: Locale,
    ) {
        let proposed = visit.advice.iter().flat_map(|advice| &advice.values);
        let columns = [0, 1].map(|side| {
            let names = visit.tables[side].columns.iter();
            names.map(String::as_str).collect::<Vec<_>>()
        });
        let matches = ColumnMatches::new(columns.each_ref().map(Vec::as_slice));
        let named: Vec<_> = matches.named_pairs().collect();
        for (names, how) in &plan.values {
            // What it would be if the user had not said "as text".
            let first = proposed.clone().find(|(one, _)| one == names);
            let reads = first
                .filter(|(_, how)| *how != inspect::EXACT)
                .map(|(_, first)| {
                    let on = *how != inspect::EXACT;
                    options.push((reads_words(*first, locale), Pick::AsText(names.clone())));
                    (options.len() - 1, on)
                });
            let is_named = named
                .iter()
                .any(|[l, r]| [columns[0][*l], columns[1][*r]] == [&names[0], &names[1]]);
            self.pairs.push(Pair {
                names: names.each_ref().map(|name| run_results::readable(name)),
                by_values: !is_named,
                reads,
            });
        }
        self.left_out = [0, 1].map(|side| {
            let omitted = plan.coverage[side].omitted.iter();
            omitted
                .map(|&at| run_results::readable(columns[side][at]))
                .collect()
        });
        self.over = plan.over;
        let count = self.left_out.iter().map(Vec::len).sum::<usize>();
        if count > 0 {
            // What is cut off by a limit is not folded away.
            let open = visit.shows_left_out.unwrap_or(self.over > 0);
            self.more = Some((options.len(), open));
            let count_words = locale.quantity(count);
            let words = match locale {
                Locale::En if count == 1 => "1 column is left out".into(),
                Locale::En => format!("{count_words} columns are left out"),
                Locale::Vi => format!("Bỏ qua {count_words} cột"),
            };
            options.push((words, Pick::LeftOut));
        }
    }
}

fn suggestion_button(visit: &Visit, locale: Locale) -> Option<(String, Pick)> {
    visit.has_suggestion().then(|| {
        (
            locale
                .label(Msg::Source("Use the suggestion", "Dùng gợi ý"))
                .into(),
            Pick::UseSuggestion,
        )
    })
}

/// How many rows find a partner, and which do not, in the words of Results.
fn counted(cloth: &Cloth, names: &[String; 2], locale: Locale) -> String {
    let count = |state| {
        cloth
            .strands
            .iter()
            .filter(|one| one.state == state)
            .count()
    };
    let alone = [count(RowState::OnlyFirst), count(RowState::OnlySecond)];
    let (matched, all) = (
        locale.quantity(cloth.matched),
        locale.quantity(cloth.rows[0]),
    );
    let mut words = vec![match locale {
        Locale::En => format!("{matched} of {all} rows match"),
        Locale::Vi => format!("{matched}/{all} hàng khớp"),
    }];
    if !cloth.whole {
        let looked = locale.quantity(cloth.rows[0].max(cloth.rows[1]));
        words[0].push_str(&match locale {
            Locale::En => format!(" (in the first {looked} rows)"),
            Locale::Vi => format!(" (trong {looked} hàng đầu)"),
        });
    }
    for (count, name) in alone.into_iter().zip(names).filter(|(count, _)| *count > 0) {
        let count = locale.quantity(count);
        words.push(match locale {
            Locale::En => format!("{count} only in {name}"),
            Locale::Vi => format!("{count} chỉ có ở {name}"),
        });
    }
    words.join(" · ")
}

/// A name that several rows have is no name for one row.
fn twice(cloth: &Cloth, keys: &[Choice], names: &[String; 2], locale: Locale) -> String {
    let side = usize::from(cloth.duplicates[0] == 0);
    let columns = { keys.iter() }
        .map(|(names, _)| run_results::readable(&names[side]))
        .collect::<Vec<_>>()
        .join(" + ");
    let (name, count) = (&names[side], cloth.duplicates[side]);
    let number = locale.quantity(count);
    match locale {
        Locale::En if count == 1 => format!(
            "One value of {columns} stands in more than one row of {name}, so it cannot tell the rows apart."
        ),
        Locale::En => format!(
            "{number} values of {columns} stand in more than one row of {name}, so it cannot tell the rows apart."
        ),
        Locale::Vi => format!(
            "{number} giá trị của {columns} nằm ở nhiều hàng trong {name}, nên cột này không phân biệt được các hàng."
        ),
    }
}

/// How the rows are read. It is true of every comparison, so it waits behind
/// the mark beside the key.
fn notes(tables: [&Table; 2], locale: Locale) -> Vec<String> {
    let say = |en, vi| locale.label(Msg::Source(en, vi)).to_owned();
    let mut notes = vec![say(
        "Rows are matched by key regardless of order. Rows with a blank key are shown as present in one file only.",
        "Các hàng được ghép theo khóa, không phụ thuộc thứ tự. Hàng có khóa trống được báo là chỉ có trong một tệp.",
    )];
    let excel = |table: &&Table| matches!(table.format, Format::Excel { .. });
    if tables.iter().any(excel) {
        notes.push(say(
            "Excel comparison uses cell values. Absent cells read as blank.",
            "So sánh Excel dùng giá trị ô. Ô không có dữ liệu được đọc là ô trống.",
        ));
    }
    notes
}

fn pair_words(([left, right], rule): &Choice, locale: Locale) -> String {
    let left_readable = run_results::readable(left);
    let name = if left == right {
        left_readable
    } else {
        format!("{left_readable} = {}", run_results::readable(right))
    };
    format!("{name} · {}", rule_words(*rule, locale))
}

fn key_words(key: &[Choice], locale: Locale) -> String {
    let title = locale.label(Msg::Source("Key", "Khóa"));
    let names = key
        .iter()
        .map(|choice| pair_words(choice, locale))
        .collect::<Vec<_>>();
    format!("{title} · {}", names.join(" + "))
}

/// All that the page shows, and what it folds, in the order that it is read.
fn spoken(visit: &Visit, found: &Found, keys: &[Choice], proven: bool, locale: Locale) -> String {
    let say = |en, vi| locale.label(Msg::Source(en, vi)).to_owned();
    let mut lines = [0, 1]
        .map(|at| format!("{} · {}", found.names[at], found.formats[at]))
        .to_vec();
    lines.extend(found.line.clone());
    if !keys.is_empty() {
        if !proven {
            lines.push(say("Unverified key", "Cột ghép chưa xác minh"));
        }
        lines.push(key_words(keys, locale));
    }
    lines.extend(found.facts.clone());
    lines.extend(found.info.clone());
    if let ([left, right], false) = (visit.tables.as_slice(), keys.is_empty()) {
        let plan = value_plan([left, right], keys, &visit.suggested_values());
        if plan.values.is_empty() {
            lines.push(only_missing(locale));
        } else {
            lines.push(say("Columns compared", "Các cột được so sánh"));
            lines.extend(plan.values.iter().map(|choice| pair_words(choice, locale)));
        }
        let columns =
            [left, right].map(|table| table.columns.iter().map(String::as_str).collect::<Vec<_>>());
        lines.extend(matching::omitted_words(
            columns.each_ref().map(Vec::as_slice),
            &plan.coverage,
            locale,
        ));
    }
    lines.push(found.notes.clone());
    lines.join("\n")
}

fn only_missing(locale: Locale) -> String {
    let words = Msg::Source(
        "Only missing rows will be found.",
        "Chỉ phát hiện các hàng bị thiếu.",
    );
    locale.label(words).into()
}

fn separator(delimiter: Delimiter, locale: Locale) -> &'static str {
    locale.label(match delimiter {
        Delimiter::Comma => Msg::Source("Comma (,)", "Dấu phẩy (,)"),
        Delimiter::Semicolon => Msg::Source("Semicolon (;)", "Dấu chấm phẩy (;)"),
        Delimiter::Tab => Msg::Source("Tab", "Tab"),
        Delimiter::Pipe => Msg::Source("Pipe (|)", "Dấu gạch đứng (|)"),
    })
}

/// The names stand in the threads of their files.
fn names_of(names: &[String], notes: Option<&[String]>, theme: Theme) -> Div {
    let yarn = theme.yarn();
    let line = |(at, name): (usize, &String)| {
        div()
            .h(px(2. * EDGE))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .min_w_0()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_ellipsis_middle()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(yarn.tables[at]))
                    .child(name.clone()),
            )
            .children(notes.map(|notes| {
                div()
                    .flex_none()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(notes[at].clone())
            }))
            .child(
                div()
                    .flex_1()
                    .min_w(px(6.))
                    .h(px(2.))
                    .bg(rgb(yarn.tables[at])),
            )
    };
    div()
        .flex()
        .flex_none()
        .flex_col()
        .justify_between()
        .children(names.iter().take(2).enumerate().map(line))
}

/// Files whose rows nobody has read yet: loose ends, all alike.
fn loose_ends(names: &[String], theme: Theme) -> Div {
    let sides = names.len().min(2);
    let yarn = theme.yarn();
    let high = if sides == 1 { 2. * EDGE + 22. } else { HEIGHT };
    div()
        .w_full()
        .h(px(high))
        .flex()
        .child(names_of(names, None, theme).max_w(relative(0.45)))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    results_weave::paint_loose_ends(bounds, sides, 1., yarn, window);
                },
            )
            .flex_1()
            .h_full(),
        )
}

/// The same through the whole window, for the files that hang over it. The
/// words stand where the rows will meet.
fn across(names: &[String], says: Div, theme: Theme) -> Div {
    const SCALE: f32 = 3.2;
    let sides = names.len().min(2);
    let yarn = theme.yarn();
    let edge = EDGE * SCALE;
    let high = if sides == 1 { 2. * edge + 60. } else { 260. };
    let name = |(side, name): (usize, &String)| {
        div()
            .absolute()
            .left(px(32.))
            .right(px(32.))
            // Outside of the threads: above the first and below the second.
            .map(|place| match side {
                0 => place.top(px(edge - 46.)),
                _ => place.bottom(px(edge - 46.)),
            })
            .truncate()
            .text_ellipsis_middle()
            .text_size(px(24.))
            .line_height(px(36.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(yarn.tables[side]))
            .child(name.clone())
    };
    let threads = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            results_weave::paint_loose_ends(bounds, sides, SCALE, yarn, window);
        },
    );
    let cloth = div()
        .relative()
        .w_full()
        .h(px(high))
        .child(threads.absolute().size_full())
        .children(names.iter().take(2).enumerate().map(name));
    match sides {
        1 => div()
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(cloth)
            .child(says),
        _ => div().w_full().child(
            cloth.child(
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(says),
            ),
        ),
    }
}

impl Studio {
    pub(in crate::studio) fn compare_files_button(
        &self,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let label = self.locale.label(COMPARE);
        Parts::new(theme, Density::Compact)
            .action("home-compare-files", Button::Secondary, label)
            .debug_selector(|| "home-compare-files".into())
            .aria_keyshortcuts("Control+Shift+O")
            .track_focus(&self.compare_files_focus)
            .child(label)
            .on_click(cx.listener(|studio, _, window, cx| studio.choose_comparison(window, cx)))
    }

    pub(in crate::studio) fn with_home_drop(
        &self,
        screen: AnyElement,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.file_drop_zone(
            div().id("home-file-drop").size_full().relative(),
            None,
            true,
            cx,
        )
        .on_action(
            cx.listener(|studio, _: &CompareFiles, window, cx| {
                studio.choose_comparison(window, cx)
            }),
        )
        .child(screen)
        .children(self.drop_message(true))
        .into_any_element()
    }

    pub(in crate::studio) fn file_drop_zone(
        &self,
        target: Stateful<Div>,
        gap: Option<InsertionSlot>,
        home: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.theme();
        let precise = gap.is_some();
        target
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                if precise {
                    style.bg(rgb(theme.selection))
                } else {
                    style
                }
            })
            .on_drag_move(cx.listener(
                move |studio, event: &gpui::DragMoveEvent<ExternalPaths>, _, cx| {
                    if precise {
                        return;
                    }
                    let paths = event.drag(cx).paths();
                    let (words, wrong) = match kinds(paths, false) {
                        Ok(_) if paths.len() == 1 => (
                            Msg::Source("Drop to read this file", "Thả để đọc tệp này"),
                            false,
                        ),
                        Ok(_) => (
                            Msg::Source("Drop to compare both files", "Thả để so sánh hai tệp"),
                            false,
                        ),
                        Err(words) => (words, true),
                    };
                    let name = |path: &PathBuf| {
                        let name = path.file_name().map(|name| name.to_string_lossy());
                        run_results::readable(&name.unwrap_or_default())
                    };
                    let hint = Hint {
                        home,
                        files: paths.iter().take(2).map(name).collect(),
                        words,
                        wrong,
                    };
                    if event.bounds.contains(&event.event.position)
                        && studio.drop_hint.as_ref() != Some(&hint)
                        && studio.intake_destination(None, cx).is_some()
                    {
                        studio.drop_hint = Some(hint);
                        cx.notify();
                    } else if !event.bounds.contains(&event.event.position)
                        && studio.drop_hint.is_some()
                    {
                        studio.drop_hint = None;
                        cx.notify();
                    }
                },
            ))
            .on_drop(
                cx.listener(move |studio, paths: &ExternalPaths, window, cx| {
                    studio.drop_paths(paths, gap.clone(), window, cx);
                }),
            )
    }

    /// What the files over the window would become. On Home that is all there
    /// is to look at. The canvas stays in sight below it.
    pub(in crate::studio) fn drop_message(&self, home: bool) -> Option<Stateful<Div>> {
        let hint = self.drop_hint.as_ref().filter(|hint| hint.home == home)?;
        let words = self.locale.label(hint.words);
        let theme = self.theme();
        let color = if hint.wrong { theme.warning } else { theme.ink };
        let says = div()
            .text_center()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(color))
            .child(words);
        let place = div()
            .id("file-drop-message")
            .debug_selector(|| "file-drop-message".into())
            .role(Role::Status)
            .aria_label(words)
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .font_family(adaptive::FAMILY)
            .text_size(px(metrics::BODY))
            .line_height(px(metrics::BODY_LINE))
            .text_color(rgb(theme.ink));
        Some(if home {
            let says = says.text_size(px(20.)).line_height(px(28.));
            place
                .items_center()
                .bg(rgb(theme.canvas))
                .child(match hint.wrong {
                    true => says.p_4(),
                    false => across(&hint.files, says, theme),
                })
        } else {
            place.items_end().p_4().pb(px(56.)).child(
                div()
                    .w(px(420.))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .gap(px(metrics::SPACE_16))
                    .p(px(metrics::SPACE_16))
                    .rounded(px(metrics::CARD_RADIUS))
                    .bg(rgb(theme.workspace))
                    .shadow(theme.floats())
                    .when(!hint.wrong, |card| {
                        card.child(loose_ends(&hint.files, theme))
                    })
                    .child(says),
            )
        })
    }

    pub(in crate::studio) fn intake_overlay(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let visit = self.drop_visit.as_ref()?;
        let page = &visit.page;
        let theme = self.theme();
        let parts = Parts::new(theme, Density::Compact);
        let title = page.title.clone();
        let last = page.buttons.len() - 1;
        let listen = |at: usize, button: Stateful<Div>| {
            button
                .debug_selector(move || format!("intake-choice-{at}"))
                .track_focus(&page.buttons[at].2)
                .on_click(cx.listener(move |studio, _, window, cx| {
                    studio.intake_pick(at, window, cx);
                }))
        };
        let action = |at: usize, kind: Button| {
            let label = &page.buttons[at].0;
            let button = parts.action(("intake-choice", at), kind, label.clone());
            listen(at, button.child(label.clone()))
        };
        // One of a few: a list to choose from, and not a pile of buttons.
        let row = |at: usize| {
            let label = &page.buttons[at].0;
            let row = parts.row(("intake-choice", at), label.clone(), true);
            listen(
                at,
                row.px_2()
                    .child(div().min_w_0().truncate().child(label.clone())),
            )
        };
        let is_row = |at: &usize| {
            let pick = &page.buttons[*at].1;
            *at < last && !matches!(pick, Pick::UseSuggestion)
        };
        let (wide, body) = match &page.body {
            Body::Reading(names) => (
                WIDE,
                div()
                    .pt_1()
                    .child(loose_ends(names, theme))
                    .into_any_element(),
            ),
            Body::Notice(names, words) => (
                WIDE,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(metrics::SPACE_16))
                    .child(loose_ends(names, theme))
                    .child(
                        div()
                            .id("intake-notice")
                            .role(Role::Label)
                            .aria_label(words.clone())
                            .whitespace_normal()
                            .child(words.clone()),
                    )
                    .into_any_element(),
            ),
            Body::Choice { name, error, side } => (
                if side.is_some() { WIDE } else { NARROW },
                div()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .gap_2()
                    .child(match side {
                        // The two threads stay in sight, and the one asked for
                        // has its place in the sentence.
                        Some((names, side, first)) => div()
                            .flex()
                            .flex_none()
                            .flex_col()
                            .gap(px(metrics::SPACE_12))
                            .child(loose_ends(names, theme))
                            .child(self.asked(names, *side, first.as_deref())),
                        None => div()
                            .flex_none()
                            .truncate()
                            .text_color(rgb(theme.muted))
                            .child(name.clone()),
                    })
                    .children(error.clone().map(|words| {
                        div()
                            .flex_none()
                            .text_color(rgb(theme.warning))
                            .child(words)
                    }))
                    .child(
                        div()
                            .id("file-intake-scroll")
                            .overflow_y_scroll()
                            .track_scroll(&page.scroll)
                            .min_h_0()
                            // Room for the focus ring of a row.
                            .mx(px(-10.))
                            .p(px(2.))
                            .flex()
                            .flex_col()
                            .children((0..last).filter(is_row).map(row)),
                    )
                    .into_any_element(),
            ),
            Body::Found(found) => (WIDE, self.found(found, page, &listen).into_any_element()),
        };
        // From Cancel to the main one. What has its place above is not here.
        let footer = { (0..=last).rev() }.filter(|at| match page.body {
            Body::Found(_) => *at == 0 || *at == last,
            _ => !is_row(at),
        });
        let footer = footer.map(|at| {
            let kind = match at {
                at if at == last && last > 0 => Button::Quiet,
                0 if last > 0 => Button::Primary,
                _ => Button::Secondary,
            };
            action(at, kind)
        });
        let footer = dialog::footer().children(footer);
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui::rgba(DIALOG_SCRIM))
                .font_family(adaptive::FAMILY)
                .text_size(px(metrics::BODY))
                .line_height(px(metrics::BODY_LINE))
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .child(
                    parts
                        .surface("file-intake", Surface::Dialog, title.clone())
                        .role(Role::Dialog)
                        .aria_label(title.clone())
                        .aria_description(page.detail.clone())
                        .w_full()
                        .max_w(px(wide))
                        .max_h_full()
                        .gap(px(metrics::SPACE_16))
                        .p(px(24.))
                        .capture_key_down(cx.listener(Self::intake_key))
                        .child(parts.dialog_header(title, div()))
                        .child(body)
                        .child(footer),
                )
                .into_any_element(),
        )
    }

    /// "Order no. = the column in invoices.csv", while it is chosen.
    fn asked(&self, names: &[String; 2], side: usize, first: Option<&str>) -> Div {
        let theme = self.theme();
        let yarn = theme.yarn();
        let open = match self.locale {
            Locale::En => format!("a column of {}", names[side]),
            Locale::Vi => format!("một cột của {}", names[side]),
        };
        let word = |at: usize, words: String| {
            div()
                .min_w_0()
                .truncate()
                .text_color(rgb(yarn.tables[at]))
                .child(words)
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .font_weight(FontWeight::SEMIBOLD)
            .child(Icon::Key.glyph(theme.muted).flex_none())
            .children(first.map(|name| word(0, name.to_owned())))
            .children(first.map(|_| div().flex_none().child("=")))
            .child(word(side, open))
    }

    /// The rows of both files, each one tied to its partner or loose, and what
    /// ties them.
    fn found(
        &self,
        found: &Found,
        page: &Page,
        listen: &dyn Fn(usize, Stateful<Div>) -> Stateful<Div>,
    ) -> Div {
        let theme = self.theme();
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Compact);
        let yarn = theme.yarn();
        let quiet = |at: usize| {
            let label = &page.buttons[at].0;
            let button = parts.action(("intake-choice", at), Button::Quiet, label.clone());
            listen(at, button.flex_none().child(label.clone()))
        };
        // One name when both files say the same, both in their colours if not.
        let both = |[left, right]: &[String; 2]| {
            let one = |at: usize, name: &String| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(yarn.tables[at]))
                    .child(name.clone())
            };
            let names = div().flex().min_w_0().items_center().gap(px(6.));
            match left == right {
                true => names.child(div().min_w_0().truncate().child(left.clone())),
                false => names
                    .child(one(0, left))
                    .child(div().flex_none().text_color(rgb(theme.muted)).child("="))
                    .child(one(1, right)),
            }
        };
        let picks = |wanted: fn(&Pick) -> bool| {
            { page.buttons.iter() }
                .position(|(_, pick, _)| wanted(pick))
                .filter(|at| *at > 0)
        };
        let suggestion = picks(|pick| matches!(pick, Pick::UseSuggestion));
        let change = picks(|pick| matches!(pick, Pick::ReviewKey));
        let mut names = div().flex().flex_1().min_w_0().items_center().gap_2();
        for (at, (columns, rule)) in found.key.iter().enumerate() {
            if at > 0 {
                names = names.child(div().flex_none().text_color(rgb(theme.muted)).child("+"));
            }
            names = names.child(both(columns)).children(
                rule.clone()
                    .map(|words| parts.caption(words).font_weight(FontWeight::NORMAL)),
            );
        }
        let by = say("Rows match by", "Ghép hàng theo");
        let key = (!found.key.is_empty()).then(|| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .font_weight(FontWeight::SEMIBOLD)
                .child(
                    div()
                        .id("intake-key")
                        .debug_selector(|| "intake-key".into())
                        .role(Role::Image)
                        .aria_label(found.notes.clone())
                        .flex_none()
                        .tooltip(rail::status_tip(theme, &found.notes))
                        .child(Icon::Key.glyph(theme.muted)),
                )
                .child(div().flex_none().font_weight(FontWeight::NORMAL).child(by))
                .child(names)
                .children(suggestion.map(quiet))
                .children(change.map(quiet))
        });
        let facts = found.facts.clone().map(|words| {
            let color = if found.wrong {
                theme.warning
            } else {
                theme.muted
            };
            div()
                .id("intake-facts")
                .debug_selector(|| "intake-facts".into())
                .role(Role::Status)
                .aria_label(words.clone())
                .whitespace_normal()
                .text_color(rgb(color))
                .child(words)
        });
        let info = found.info.clone().map(|words| parts.note(words));
        let rule = found.rule.map(|(at, on)| {
            let label = page.buttons[at].0.clone();
            let check = parts.check(("intake-choice", at), label, on);
            div().flex().ml(px(-4.)).child(listen(at, check))
        });
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .gap(px(metrics::SPACE_16))
            .child(self.cloth(found).flex_none())
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_col()
                    .gap(px(2.))
                    .children(found.line.clone().map(|line| {
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_normal()
                            .child(line)
                    }))
                    .children(key)
                    .children(facts)
                    .children(info)
                    .children(rule),
            )
            .when(!found.key.is_empty() && !found.wrong, |body| {
                let count = found.pairs.len();
                let heading = match (locale, count) {
                    (_, 0) => only_missing(locale),
                    (Locale::En, 1) => "1 column is compared".into(),
                    (Locale::En, _) => format!("{count} columns are compared"),
                    (Locale::Vi, _) => format!("So sánh {count} cột"),
                };
                let pair = |pair: &Pair| {
                    let reads = pair.reads.map(|(at, on)| {
                        let label = match on {
                            true => page.buttons[at].0.clone(),
                            false => say("as text", "theo văn bản").into(),
                        };
                        let tip = match on {
                            true => say(
                                "1,000 and 1000 are the same. Press to compare as text.",
                                "1,000 và 1000 là một. Bấm để so sánh như văn bản.",
                            ),
                            false => say(
                                "Every character counts. Press to compare what it means.",
                                "Từng ký tự đều được tính. Bấm để so sánh theo giá trị.",
                            ),
                        };
                        // Words after the name, and no pill. A press changes it.
                        let words = parts
                            .action(("intake-choice", at), Button::Quiet, label.clone())
                            .aria_toggled(toggled(on))
                            .aria_description(tip)
                            .tooltip(commands::tip(theme, tip))
                            .flex_none()
                            .min_h(px(22.))
                            .h(px(22.))
                            .px(px(4.))
                            .mx(px(-4.))
                            .text_size(px(metrics::CAPTION))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(rgb(theme.muted))
                            .child(label);
                        listen(at, words)
                    });
                    let found = pair.by_values.then(|| {
                        parts
                            .caption(say("found by its values", "tìm theo giá trị"))
                            .flex_none()
                    });
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_2()
                        .w(relative(0.5))
                        .h(px(PAIR))
                        .pr_4()
                        .child(thread(theme))
                        .child(both(&pair.names))
                        .children(found)
                        .children(reads)
                };
                let more = found.more.map(|(at, open)| {
                    let label = page.buttons[at].0.clone();
                    let icon = if open {
                        Icon::Expanded
                    } else {
                        Icon::Collapsed
                    };
                    let button = parts
                        .action(("intake-choice", at), Button::Quiet, label.clone())
                        .aria_expanded(open)
                        .px(px(4.))
                        .child(icon.glyph(theme.muted))
                        .child(label);
                    div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .w_full()
                        .pt_1()
                        .ml(px(-4.))
                        .child(div().flex().child(listen(at, button)))
                        .when(open, |more| more.child(self.left_out(found)))
                });
                body.child(
                    div()
                        .id("file-intake-scroll")
                        .debug_selector(|| "file-intake-scroll".into())
                        .overflow_y_scroll()
                        .track_scroll(&page.scroll)
                        .min_h_0()
                        // Room for the focus ring.
                        .mx(px(-4.))
                        .px(px(4.))
                        .pb(px(2.))
                        .flex()
                        .flex_wrap()
                        .child(
                            div()
                                .flex_none()
                                .w_full()
                                .pb_1()
                                .when(count > 0, |words| words.font_weight(FontWeight::SEMIBOLD))
                                .when(count == 0, |words| words.text_color(rgb(theme.muted)))
                                .child(heading),
                        )
                        .children(found.pairs.iter().map(pair))
                        .children(more),
                )
            })
    }

    /// What Compare does not look at, by file.
    fn left_out(&self, found: &Found) -> Div {
        let theme = self.theme();
        let locale = self.locale;
        let parts = Parts::new(theme, Density::Compact);
        let over = (found.over > 0).then(|| {
            let (most, over) = (MAX_COMPARE_VALUES, found.over);
            let words = match locale {
                Locale::En if over == 1 => {
                    format!("Compare takes up to {most} columns. 1 more has a partner and is not compared.")
                }
                Locale::En => format!(
                    "Compare takes up to {most} columns. {over} more have a partner and are not compared."
                ),
                Locale::Vi => format!(
                    "So sánh nhận tối đa {most} cột. Còn {over} cột có cặp mà không được so sánh."
                ),
            };
            div()
                .debug_selector(|| "intake-over".into())
                .whitespace_normal()
                .text_color(rgb(theme.warning))
                .child(words)
        });
        let sides = { found.left_out.iter().enumerate() }.filter(|(_, names)| !names.is_empty());
        let sides = sides.map(|(side, columns)| {
            let mut words = columns[..columns.len().min(LISTED)].join(", ");
            if let Some(more) = columns.len().checked_sub(LISTED).filter(|more| *more > 0) {
                let more = locale.quantity(more);
                words.push_str(&match locale {
                    Locale::En => format!(" and {more} more"),
                    Locale::Vi => format!(" và {more} cột nữa"),
                });
            }
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .truncate()
                        .text_color(rgb(theme.yarn().tables[side]))
                        .child(found.names[side].clone()),
                )
                .child(parts.note(words))
        });
        div()
            .debug_selector(|| "intake-left-out".into())
            .flex()
            .flex_col()
            .gap_2()
            .pl(px(28.))
            .pb_1()
            .children(over)
            .children(sides)
    }

    fn cloth(&self, found: &Found) -> Stateful<Div> {
        let theme = self.theme();
        let sizes = found
            .weave
            .as_ref()
            .map(|weave| { weave.sizes }.map(|rows| results::row_words(rows, self.locale)));
        let tip = [0, 1].map(|at| format!("{}: {}", found.names[at], found.formats[at]));
        let Some(weave) = found.weave.clone() else {
            return loose_ends(&found.names, theme)
                .id("intake-weave")
                .tooltip(rail::status_tip(theme, &tip.join("\n")));
        };
        let (yarn, ground, veil) = (theme.yarn(), theme.workspace, theme.hover);
        let cloth = move |part: f32| {
            let weave = Rc::clone(&weave);
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    let shown = Shown {
                        window: None,
                        only: None,
                        chosen: None,
                        yarn,
                        ground,
                        veil,
                        part,
                        whole: false,
                    };
                    weave.paint(bounds, &shown, window);
                },
            )
            .size_full()
        };
        let motion = Animation::new(FOUND).with_easing(gpui::ease_in_out);
        let cloth = div()
            .flex_1()
            .min_w_0()
            .h_full()
            // Another key makes another cloth.
            .with_animation(("intake-cloth", found.dyed), motion, move |el, part| {
                el.child(cloth(part))
            });
        div()
            .id("intake-weave")
            .debug_selector(|| "intake-weave".into())
            .role(Role::Image)
            .aria_label(found.facts.clone().unwrap_or_default())
            .tooltip(rail::status_tip(theme, &tip.join("\n")))
            .w_full()
            .h(px(HEIGHT))
            .flex()
            .child(
                names_of(&found.names, sizes.as_ref().map(|sizes| &sizes[..]), theme).w(px(NAMES)),
            )
            .child(cloth)
    }

    pub(super) fn intake_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(visit) = self.drop_visit.as_ref() else {
            return;
        };
        let page = &visit.page;
        let buttons = &page.buttons;
        let order = page.order();
        let last = buttons.len() - 1;
        let current = buttons
            .iter()
            .position(|(_, _, focus)| focus.is_focused(window))
            .unwrap_or(0);
        let place = order.iter().position(|at| *at == current).unwrap_or(0);
        let next = match event.keystroke.key.as_str() {
            "escape" => {
                cx.stop_propagation();
                window.prevent_default();
                self.intake_pick(last, window, cx);
                return;
            }
            "enter" | "space" => {
                cx.stop_propagation();
                window.prevent_default();
                if !event.is_held {
                    self.intake_pick(current, window, cx);
                }
                return;
            }
            "tab" if event.keystroke.modifiers.shift => place + last,
            "up" => place + last,
            "tab" | "down" => place + 1,
            _ => return,
        };
        let next = order[next % order.len()];
        cx.stop_propagation();
        window.prevent_default();
        window.focus(&buttons[next].2, cx);
        if let Some(row) = page.row_of(next) {
            page.scroll.scroll_to_item(row);
        }
        cx.notify();
    }
}

/// The two threads of a pair, where they meet.
fn thread(theme: Theme) -> Div {
    let yarn = theme.yarn();
    div()
        .flex()
        .flex_none()
        .flex_col()
        .w(px(2.))
        .h(px(16.))
        .rounded_full()
        .overflow_hidden()
        .children(yarn.tables.map(|color| div().flex_1().bg(rgb(color))))
}
