//! Sort: the columns that give the order. Rows that agree in the first one are
//! put in order by the next.
use super::*;
use crate::ui::parts::Parts;
use lensweft_editor::workflow::{
    column_identity::{SortDirection, authoring_provider::TypedTableApplyIssue},
    sort_binding::saved_sort_keys,
    typed_table::{
        CellCompare, MAX_TYPED_RULES, TypedSortKey, TypedTableConfig, TypedTableIssue,
        saved_typed_table,
    },
};
use one_table::{Chosen, ItemField, OneTable};
use rules::readings;
use view::{Pick, item_card, problem_line};

/// The blocks of the settings above the first key.
const BEFORE_KEYS: usize = 2;

pub(super) const NAME: Msg = Msg::Source("Sort rows", "Sắp xếp hàng");
pub(super) const GIVES: [Gives; 1] = [Gives {
    label: Msg::Source("Name for the result", "Tên của kết quả"),
    name: Msg::Source("Sorted rows", "Hàng đã sắp xếp"),
}];

pub(super) struct KeyRow {
    /// Stays the same when keys go or change places, for the ids of the controls.
    key: usize,
    pub(super) chosen: Chosen,
    pub(super) compare: CellCompare,
    pub(super) direction: SortDirection,
    /// The column, the reading, Remove, the two directions and Move up.
    focus: [FocusHandle; 6],
}

pub(super) struct Sort {
    pub(super) table: OneTable,
    pub(super) keys: Vec<KeyRow>,
    next_key: usize,
    pub(super) add: FocusHandle,
}

/// The two ways of a key, the usual one first.
const WAYS: [SortDirection; 2] = [SortDirection::Asc, SortDirection::Desc];

pub(in crate::studio) fn way_words(
    compare: CellCompare,
    way: SortDirection,
    locale: Locale,
) -> &'static str {
    let first = way == SortDirection::Asc;
    locale.label(match compare {
        CellCompare::Text { .. } if first => Msg::Source("A to Z", "A đến Z"),
        CellCompare::Text { .. } => Msg::Source("Z to A", "Z đến A"),
        CellCompare::Number(_) if first => Msg::Source("Smallest first", "Nhỏ nhất trước"),
        CellCompare::Number(_) => Msg::Source("Largest first", "Lớn nhất trước"),
        CellCompare::Date(_) if first => Msg::Source("Oldest first", "Cũ nhất trước"),
        CellCompare::Date(_) => Msg::Source("Newest first", "Mới nhất trước"),
    })
}

impl KeyRow {
    fn new(key: usize, cx: &mut Context<Studio>) -> Self {
        Self {
            key,
            chosen: Chosen::default(),
            // "apple" stands before "Zebra", as "A to Z" says.
            compare: CellCompare::Text { ignore_case: true },
            direction: SortDirection::Asc,
            focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
        }
    }

    fn choose(&mut self, column: &Column) {
        self.chosen.set(column);
        let ways = readings(column.kind);
        if !ways.contains(&self.compare) {
            self.compare = ways[0];
        }
    }
}

impl Sort {
    fn new(table: OneTable, cx: &mut Context<Studio>) -> Self {
        Self {
            table,
            keys: Vec::new(),
            next_key: 0,
            add: cx.focus_handle().tab_stop(true),
        }
    }

    pub(super) fn take_table(&mut self, table: OneTable, locale: Locale) {
        let before = std::mem::replace(&mut self.table, table);
        for row in &mut self.keys {
            let kind = row.chosen.follow(&before, &self.table, locale);
            let ways = kind.map(readings).unwrap_or_default();
            if let Some(way) = ways.first().filter(|_| !ways.contains(&row.compare)) {
                row.compare = *way;
            }
        }
    }

    fn add_key(&mut self, cx: &mut Context<Studio>) -> &mut KeyRow {
        self.keys.push(KeyRow::new(self.next_key, cx));
        self.next_key += 1;
        self.keys.last_mut().expect("just added")
    }

    fn key_mut(&mut self, key: usize) -> Option<&mut KeyRow> {
        self.keys.iter_mut().find(|row| row.key == key)
    }

    /// The source, the heading, each key, one more key.
    pub(super) fn blocks(&self) -> Vec<Vec<FocusHandle>> {
        let keys = self.keys.iter().enumerate().map(|(at, row)| {
            let shown = row.focus.len() - usize::from(at == 0);
            row.focus[..shown].to_vec()
        });
        [Vec::new(), Vec::new()]
            .into_iter()
            .chain(keys)
            .chain([vec![self.add.clone()]])
            .collect()
    }

    pub(super) fn part_focus(&self, key: usize, part: Part) -> Option<FocusHandle> {
        let row = self.keys.iter().find(|row| row.key == key)?;
        match part {
            Part::Column => Some(row.focus[0].clone()),
            Part::Reading => Some(row.focus[1].clone()),
            Part::Operator | Part::Decimals | Part::Value(_) => None,
        }
    }

    pub(super) fn wrong_part(&self, at: usize) -> Option<FocusHandle> {
        Some(self.keys.get(at)?.focus[0].clone())
    }

    pub(super) fn config(&self, locale: Locale) -> Result<TypedTableConfig, Problem> {
        let mut keys = Vec::with_capacity(self.keys.len());
        for (at, row) in self.keys.iter().enumerate() {
            let column = row.chosen.live(&self.table).ok_or_else(|| Problem {
                at: Spot::Item(at),
                words: locale.label(CHOOSE_COLUMN),
            })?;
            keys.push(TypedSortKey {
                column,
                direction: row.direction,
                compare: row.compare,
            });
        }
        Ok(TypedTableConfig::Sort(keys))
    }

    pub(super) fn refused(&self, issue: TypedTableApplyIssue, locale: Locale) -> Problem {
        use TypedTableIssue as E;

        let TypedTableApplyIssue::Config(error) = issue else {
            return Problem::form(STALE, locale);
        };
        let at = error.at.map_or(Spot::Form, Spot::Item);
        let (at, words) = match error.issue {
            E::DuplicateKey => (
                at,
                Msg::Source(
                    "This column gives the order already. Choose another one.",
                    "Cột này đã được dùng để sắp xếp. Hãy chọn cột khác.",
                ),
            ),
            E::Column(_) | E::MixedSnapshot => (
                at,
                Msg::Source(
                    "This column cannot be read like that. Choose the column again.",
                    "Không đọc được cột theo cách này. Hãy chọn lại cột.",
                ),
            ),
            E::Count => (
                Spot::Form,
                Msg::Source(
                    "Choose at least one column for the order.",
                    "Chọn ít nhất một cột để sắp xếp.",
                ),
            ),
            E::TooLarge => (
                Spot::Form,
                Msg::Source(
                    "These settings are too long to save. Use fewer columns.",
                    "Các cài đặt quá dài để lưu. Hãy dùng ít cột hơn.",
                ),
            ),
            E::Destination => (Spot::Result(0), RESULT_GONE),
            _ => (Spot::Form, STALE),
        };
        Problem {
            at,
            words: locale.label(words),
        }
    }
}

/// The keys of the step. One of version 1 compares every text as it is.
fn saved_keys(node: &CatalogAction) -> Option<Vec<TypedSortKey>> {
    if let Some(TypedTableConfig::Sort(keys)) = saved_typed_table(node) {
        return Some(keys);
    }
    let keys = saved_sort_keys(node)?.into_iter().map(|key| TypedSortKey {
        column: key.column,
        direction: key.direction,
        compare: CellCompare::Text { ignore_case: false },
    });
    Some(keys.collect())
}

impl Studio {
    /// Open the form for a step at the place of the popup, or for the saved
    /// step that the popup was opened for.
    pub(in crate::studio) fn open_sort_form(
        &mut self,
        offer: &Rc<Offer>,
        saved: Option<&CatalogAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keys = saved.and_then(saved_keys);
        if saved.is_some() && keys.is_none() {
            return;
        }
        let locale = offer.locale;
        let Some(table) = self.offered_table(offer) else {
            self.table_form_refused(locale, cx);
            return;
        };
        let mut sort = Sort::new(table, cx);
        if let Some(keys) = keys {
            let columns = keys.iter().map(|key| key.column.clone()).collect();
            let columns = self.saved_choices(&sort.table, columns, locale);
            for (key, chosen) in keys.into_iter().zip(columns) {
                let row = sort.add_key(cx);
                row.chosen = chosen;
                row.compare = key.compare;
                row.direction = key.direction;
            }
        } else {
            sort.add_key(cx);
        }
        self.show_table_form(
            Place::of(offer),
            Kind::Sort(Box::new(sort)),
            saved,
            window,
            cx,
        );
    }

    /// The blocks of the settings, one for each of `Sort::blocks`.
    pub(super) fn sort_settings(
        &self,
        form: &TableForm,
        sort: &Sort,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let say = |en, vi| form.place.locale.label(Msg::Source(en, vi));
        let source = self.source_block(form, &sort.table.source, parts, cx);
        let heading = div()
            .flex_none()
            .font_weight(FontWeight::SEMIBOLD)
            .child(say("Order the rows by", "Sắp xếp các hàng theo"));
        let keys = sort.keys.iter().enumerate();
        let keys = keys.map(|(at, row)| self.key_card(form, sort, at, row, parts, cx));
        let full = sort.keys.len() >= MAX_TYPED_RULES;
        let add = self.add_button(
            "sort-add-key",
            say("Then by another column", "Rồi theo một cột nữa"),
            full.then(|| {
                say(
                    "One step has at most 32 columns.",
                    "Một bước có tối đa 32 cột.",
                )
            }),
            &sort.add,
            |form, window, cx| {
                let Some(sort) = form.sort_mut() else { return };
                let first = sort.add_key(cx).focus[0].clone();
                let last = sort.keys.len() - 1;
                window.focus(&first, cx);
                form.scroll.scroll_to_item(BEFORE_KEYS + last);
            },
            cx,
        );
        let mut blocks = vec![source.into_any_element(), heading.into_any_element()];
        blocks.extend(keys.map(IntoElement::into_any_element));
        blocks.push(add.into_any_element());
        blocks
    }

    fn key_card(
        &self,
        form: &TableForm,
        sort: &Sort,
        at: usize,
        row: &KeyRow,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = form.place.locale;
        let theme = parts.theme;
        let key = row.key;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let name = format!("{} {}", say("Order", "Thứ tự"), at + 1);
        let problem = form.problem.as_ref().filter(|p| p.at == Spot::Item(at));
        let field = |part, id: &str, words: &str, focus| ItemField {
            place: Open::Rule(key, part),
            id: format!("sort-{key}-{id}").into(),
            label: format!("{name}, {words}").into(),
            focus,
        };
        let [column_focus, reading_focus, remove, first, second, up] = &row.focus;
        let choose: Pick = Rc::new(move |form, at, _, _| {
            let Some(Sort { table, keys, .. }) = form.sort_mut() else {
                return;
            };
            let row = keys.iter_mut().find(|row| row.key == key);
            if let Some((row, column)) = row.zip(table.columns.get(at)) {
                row.choose(column);
            }
        });
        let column = self.column_field(
            form,
            (&sort.table, &row.chosen, |_| true),
            field(Part::Column, "column", say("column", "cột"), column_focus),
            parts,
            choose,
            cx,
        );
        let kind = Column::find(&sort.table.columns, row.chosen.column.as_ref());
        let kind = kind.map_or(Scalar::Text, |at| sort.table.columns[at].kind);
        let reading = self.reading_field(
            form,
            (readings(kind), row.compare),
            field(
                Part::Reading,
                "reading",
                say("how to read the cells", "cách đọc ô"),
                reading_focus,
            ),
            parts,
            move |form, way, _| {
                if let Some(row) = form.sort_mut().and_then(|sort| sort.key_mut(key)) {
                    row.compare = way;
                }
            },
            cx,
        );
        let remove = self.item_button(
            format!("sort-{key}-remove"),
            format!("{} {name}", say("Remove", "Bỏ")),
            Icon::Close.glyph(theme.ink),
            remove,
            move |form, window, cx| {
                let Some(sort) = form.sort_mut() else { return };
                let Some(at) = sort.keys.iter().position(|row| row.key == key) else {
                    return;
                };
                sort.keys.remove(at);
                // To the key that took its place, or the one before.
                let next = sort.keys.get(at).or(sort.keys.last());
                let next = next.map_or(&sort.add, |row| &row.focus[2]);
                window.focus(next, cx);
            },
            cx,
        );
        let ways = WAYS.into_iter().zip([first, second]).map(|(way, focus)| {
            let id = match way {
                SortDirection::Asc => format!("sort-{key}-up"),
                SortDirection::Desc => format!("sort-{key}-down"),
            };
            let words = way_words(row.compare, way, locale);
            let on = row.direction == way;
            let set = move |form: &mut TableForm| {
                if let Some(row) = form.sort_mut().and_then(|sort| sort.key_mut(key)) {
                    row.direction = way;
                }
            };
            self.choice_segment(id, words, on, focus, set, cx)
        });
        let direction = format!("{name}, {}", say("direction", "chiều"));
        let ways = Parts::new(theme, ui::parts::Density::Compact)
            .segments(SharedString::from(format!("sort-{key}-ways")), direction)
            .flex_none()
            .children(ways);
        let earlier = (at > 0).then(|| {
            self.item_button(
                format!("sort-{key}-earlier"),
                format!("{} {name}", say("Move up", "Chuyển lên")),
                Icon::Down
                    .glyph(theme.ink)
                    .with_transformation(gpui::Transformation::rotate(gpui::percentage(0.5))),
                up,
                move |form, window, cx| {
                    let Some(sort) = form.sort_mut() else { return };
                    let at = sort.keys.iter().position(|row| row.key == key);
                    let Some(at) = at.filter(|at| *at > 0) else {
                        return;
                    };
                    sort.keys.swap(at, at - 1);
                    // The first key has no such button any more.
                    let row = &sort.keys[at - 1];
                    let next = if at == 1 {
                        &row.focus[0]
                    } else {
                        &row.focus[5]
                    };
                    window.focus(next, cx);
                    form.scroll.scroll_to_item(BEFORE_KEYS + at - 1);
                },
                cx,
            )
        });
        let line = || div().flex().items_center().gap_2();
        item_card(
            format!("sort-{key}"),
            name.clone(),
            problem.is_some(),
            theme,
        )
        .child(line().child(column).child(reading).child(remove))
        .child(line().child(ways).child(div().flex_1()).children(earlier))
        .children(problem.map(|problem| problem_line("sort-problem", problem.words, theme)))
    }
}
