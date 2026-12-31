//! The rule that ties more rows, offered where the rows are: in the head of
//! Results. It is the same rule as in the form of the step, and it goes through
//! that form, so that everything the form checks is checked here too.
use super::*;
use lensweft_editor::workflow::typed_join::saved_compare;
use matching::{Choice, Current, finished};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(in crate::studio) struct RuleOffer {
    /// The step that compared, with the key that it has.
    step: Id,
    base: Vec<Choice>,
    choices: Vec<Choice>,
    /// "Ignore leading zeros · 4 more"
    words: String,
    locale: Locale,
    focus: FocusHandle,
}

/// The search ends with the Results that asked for it.
#[derive(Default)]
pub(in crate::studio) struct Asked {
    stop: Arc<AtomicBool>,
    /// The comparison that it was for.
    step: Option<Id>,
}

impl Drop for Asked {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Studio {
    /// Another comparison of the same run is shown, with an offer of its own.
    pub(in crate::studio) fn rule_follows(&mut self, cx: &mut Context<Self>) {
        let other = self.results.as_ref().is_some_and(|results| {
            results.compared().map(|facts| &facts.step) != results.rule_asked.step.as_ref()
        });
        if other {
            self.look_for_rule(cx);
        }
    }

    /// Looks for a rule in the tables of this run, away from the window.
    pub(in crate::studio) fn look_for_rule(&mut self, cx: &mut Context<Self>) {
        let locale = self.locale;
        let Some(results) = &mut self.results else {
            return;
        };
        results.rule_asked = Asked {
            stop: Arc::default(),
            step: results.compared().map(|facts| facts.step.clone()),
        };
        results.rule_offer = None;
        let found = results.compared().map(|facts| {
            let alone = facts.only_first > 0 && facts.only_second > 0;
            (facts.step.clone(), alone)
        });
        let Some((step, true)) = found else { return };
        let cancel = results.rule_asked.stop.clone();
        let Some((report, _)) = self.last_run() else {
            return;
        };
        let read = { self.document.editable() }.and_then(|draft| {
            let Some(Node::Action {
                action: Action::Catalog(action),
                ..
            }) = draft.node(&step)
            else {
                return None;
            };
            let compare = saved_compare(action)?;
            let source = |side: &str| match action.bindings().inputs.get(side)? {
                lensweft_editor::Input::Variable(id) => Some(id.clone()),
                _ => None,
            };
            let keys = { compare.pairs.iter() }.map(|pair| {
                let names = [pair.left.saved_name()?, pair.right.saved_name()?];
                Some((names.map(str::to_owned), pair.compare))
            });
            let values = compare.values.iter().filter_map(|value| {
                let names = [value.left.saved_name()?, value.right.saved_name()?];
                Some((names.map(str::to_owned), value.compare))
            });
            let current = Current {
                keys: keys.collect::<Option<_>>()?,
                values: values.collect(),
            };
            Some(([source("left")?, source("right")?], current))
        });
        let Some((sources, current)) = read else {
            return;
        };
        let stopped = cancel.clone();
        let search = cx.background_spawn(async move {
            let advice = finished(&report, sources.each_ref(), &current, locale, &cancel)?;
            Some((advice.rule_base, advice.rule?))
        });
        cx.spawn(async move |studio, cx| {
            let Some((base, (words, choices))) = search.await else {
                return;
            };
            studio
                .update(cx, |studio, cx| {
                    if stopped.load(Ordering::Relaxed) {
                        return;
                    }
                    if let Some(results) = &mut studio.results {
                        results.rule_offer = Some(RuleOffer {
                            step,
                            base,
                            choices,
                            words,
                            locale,
                            focus: cx.focus_handle().tab_stop(true),
                        });
                        cx.notify();
                    }
                })
                .ok();
        })
        .detach();
    }

    /// One quiet action. The rule changes in the step and the tables are
    /// compared again, one Undo takes it back.
    pub(in crate::studio) fn rule_offer(
        &self,
        shown: &Id,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let offer = self.results.as_ref()?.rule_offer.as_ref()?;
        if &offer.step != shown {
            return None;
        }
        // In another language it comes with the next answer of the search.
        if offer.locale != self.locale || self.last_run_is_old() || self.in_memory.is_some() {
            return None;
        }
        let words = offer.words.clone();
        let button = Parts::new(theme, Density::Compact)
            .action("results-use-rule", Button::Quiet, words.clone())
            .debug_selector(|| "results-use-rule".into())
            .track_focus(&offer.focus)
            .flex_none()
            .text_color(rgb(theme.accent))
            .child(words);
        Some(in_memory_run::pressed(button, cx, Self::use_rule_offer))
    }

    fn use_rule_offer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Right after a run nothing starts again, so nothing is changed either.
        if self.blocked(cx) || self.last_run_is_old() || self.stop_was_just_here(cx) {
            return;
        }
        let Some(offer) = { self.results.as_mut() }.and_then(|r| r.rule_offer.take()) else {
            return;
        };
        // The files of the result that the rows are from.
        let files = { self.results.as_ref() }.map_or_else(Default::default, |r| r.files.clone());
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        if draft.node(&offer.step).is_none() {
            return;
        }
        draft.additional_steps.clear();
        draft.selected = Some(offer.step.clone());
        self.edit_step(window, cx);
        let form = { self.picker.as_mut() }.and_then(|picker| picker.table_form.as_mut());
        let changed = { form.and_then(TableForm::join_mut) }
            .is_some_and(|join| join.use_rule(&offer.base, &offer.choices));
        if !changed {
            // The form is open at the key, or says why it cannot be.
            return;
        }
        if let Err(problem) = self.edit_with_table_form(window, cx) {
            self.show_form_problem(problem, window, cx);
            return;
        }
        // Only a comparison of two files needs no question. Another workflow
        // asks as with its Run button, for these files.
        self.allow_one_run(files.clone(), window, cx);
        if self.unasked.is_none() {
            cx.on_next_frame(window, move |studio, window, cx| {
                studio.run_with(in_memory_run::Reach::All, None, Some(&files), window, cx);
            });
        }
    }
}

impl Join {
    /// The key stays, with other rules.
    fn use_rule(&mut self, base: &[Choice], choices: &[Choice]) -> bool {
        if !self.same_keys(base, true) || !self.same_keys(choices, false) {
            return false;
        }
        for (pair, (_, rule)) in self.pairs.iter_mut().zip(choices) {
            pair.compare = *rule;
        }
        self.pair_edited = true;
        true
    }
}
