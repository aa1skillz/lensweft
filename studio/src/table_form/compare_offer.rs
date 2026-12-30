//! Suggestions are local to the draft. Resolve names again against the live
//! two-table lease before creating any PairRow.
use super::*;
use matching::{Advice, Choice, value_rule_words};

#[derive(Clone, Copy, PartialEq)]
enum Edit {
    Key,
    Rule,
    Values,
}

impl Edit {
    fn id(self) -> &'static str {
        match self {
            Self::Key => "match-use-key",
            Self::Rule => "match-use-rule",
            Self::Values => "match-use-values",
        }
    }

    fn choices(self, advice: &Advice) -> &[Choice] {
        match self {
            Self::Key => &advice.keys,
            Self::Rule => advice
                .rule
                .as_ref()
                .map_or(&[], |(_, pairs)| pairs.as_slice()),
            Self::Values => &advice.values,
        }
    }
}

impl Join {
    pub(in crate::studio::table_form) fn current_match_rules(&self) -> Vec<Choice> {
        self.pairs
            .iter()
            .map(|pair| {
                (
                    [0, 1].map(|side| column_name(pair, &self.sides, side).to_owned()),
                    pair.compare,
                )
            })
            .collect()
    }

    fn rule_offer_applies(&self, advice: &Advice) -> bool {
        let exact = |rule| {
            matches!(
                rule,
                JoinCompare::Text {
                    ignore_case: false,
                    ignore_spaces: false
                }
            )
        };
        self.same_keys(&advice.rule_base, true)
            || !self.pair_edited
                && self
                    .pairs
                    .iter()
                    .all(|pair| pair.columns.iter().any(Option::is_none))
                && advice.rule_base.iter().all(|(_, rule)| exact(*rule))
    }

    fn resolve_match(&self, ([first, second], how): &Choice) -> Option<[usize; 2]> {
        let find = |side: usize, name: &String| {
            let mut columns = self.sides[side]
                .columns
                .iter()
                .enumerate()
                .filter(|(_, column)| &column.caption == name);
            let (at, column) = columns.next()?;
            (columns.next().is_none() && readings(column.kind).contains(&how.sides()[side]))
                .then_some(at)
        };
        Some([find(0, first)?, find(1, second)?])
    }

    fn same_keys(&self, choices: &[Choice], rules: bool) -> bool {
        self.pairs.len() == choices.len()
            && self.pairs.iter().zip(choices).all(|(pair, (names, how))| {
                (!rules || pair.compare == *how)
                    && (0..2).all(|s| column_name(pair, &self.sides, s) == names[s])
            })
    }

    fn offers(&self, compare: &CompareForm) -> Vec<Edit> {
        let Some(advice) = &compare.advice else {
            return Vec::new();
        };
        let same = self.same_keys(&advice.keys, false);
        let applied = self.same_keys(Edit::Rule.choices(advice), true);
        let mut edits = Vec::new();
        for edit in [Edit::Key, Edit::Rule, Edit::Values] {
            let choices = edit.choices(advice);
            let show = match edit {
                Edit::Key => !same && !applied,
                Edit::Rule => !applied && self.rule_offer_applies(advice),
                Edit::Values => compare.values.is_empty() && (same || applied),
            };
            if show
                && !choices.is_empty()
                && choices
                    .iter()
                    .all(|pair| self.resolve_match(pair).is_some())
            {
                edits.push(edit);
            }
        }
        edits
    }

    fn use_match(
        &mut self,
        advice: &Rc<Advice>,
        edit: Edit,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Option<FocusHandle> {
        let compare = self.comparison.as_ref()?;
        if !Rc::ptr_eq(compare.advice.as_ref()?, advice) || !self.offers(compare).contains(&edit) {
            return None;
        }
        let values = edit == Edit::Values;
        let mut pairs = Vec::new();
        for choice in edit.choices(advice) {
            let columns = self.resolve_match(choice)?;
            let mut pair = self.comparison_pair(values, Some(columns), cx);
            pair.compare = choice.1;
            pair.enable_details(cx);
            pairs.push(pair);
        }
        let focus = pairs.first()?.focus[0].clone();
        if values {
            let compare = self.comparison.as_mut()?;
            for pair in pairs {
                compare.add_value(pair, None, locale, cx);
            }
        } else {
            self.pairs = pairs;
        }
        self.pair_edited = true;
        self.suggest_names(locale, cx);
        Some(focus)
    }
}

impl CompareForm {
    pub(super) fn match_stops(&self, join: &Join) -> Vec<FocusHandle> {
        join.offers(self)
            .iter()
            .map(|&edit| self.match_focus[edit as usize].clone())
            .collect()
    }
}

impl Studio {
    pub(super) fn match_heading(
        &self,
        join: &Join,
        compare: &CompareForm,
        locale: Locale,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Div {
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let mut group = div().flex().flex_col().flex_none().child(parts.section(
            "compare-key-heading",
            say("Match rows by", "Ghép hàng theo"),
        ));
        let Some(advice) = &compare.advice else {
            return group;
        };
        let label = |id: &'static str, words: &String| {
            div()
                .id(id)
                .role(Role::Label)
                .aria_label(words.clone())
                .text_color(rgb(parts.theme.muted))
                .text_size(px(metrics::CAPTION))
                .line_height(px(metrics::CAPTION_LINE))
                .whitespace_normal()
                .child(words.clone())
        };
        let applied = join.same_keys(Edit::Rule.choices(advice), true);
        let line = if applied {
            advice.after.as_ref().unwrap_or(&advice.line)
        } else {
            &advice.line
        };
        group = group
            .child(label("match-summary", line))
            .children(advice.info.as_ref().map(|info| label("match-info", info)));
        let mut actions = div().flex().flex_wrap().items_center().gap_1();
        let offers = join.offers(compare);
        if offers.contains(&Edit::Values) {
            let rules = advice
                .values
                .iter()
                .filter_map(|([left, right], rule)| {
                    let how = value_rule_words(*rule, locale)?;
                    let name = if left == right {
                        run_results::readable(left)
                    } else {
                        run_results::readable(&format!("{left} = {right}"))
                    };
                    Some(format!("{name}, {how}"))
                })
                .collect::<Vec<_>>();
            if !rules.is_empty() {
                group = group.child(label("match-value-rules", &rules.join("\n")));
            }
        }
        for edit in offers {
            let advice = advice.clone();
            let n = advice.values.len();
            let words = match edit {
                Edit::Key => say("Use this key", "Dùng cột ghép này").to_owned(),
                Edit::Rule => advice.rule.as_ref().unwrap().0.clone(),
                Edit::Values => match locale {
                    Locale::En if n == 1 => "Compare 1 column".into(),
                    Locale::En => format!("Compare {n} columns"),
                    Locale::Vi => format!("So sánh {n} cột"),
                },
            };
            let id = edit.id();
            let button = Parts::new(parts.theme, Density::Compact)
                .button(id, Button::Quiet, words, None)
                .debug_selector(move || id.into())
                .track_focus(&compare.match_focus[edit as usize])
                .on_click(cx.listener(move |studio, _, window, cx| {
                    studio.change_table_form(window, cx, |form, window, cx| {
                        let Some(join) = form.join_mut() else { return };
                        if let Some(focus) = join.use_match(&advice, edit, locale, cx) {
                            window.focus(&focus, cx);
                            form.reveal_focus(window, cx);
                        }
                    });
                }));
            actions = actions.child(button);
        }
        group.child(actions)
    }
}
