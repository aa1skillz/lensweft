//! Days of the calendar.
use super::{Answer, Given, Needs, Problem, Recipe, Sample};
use lensweft_catalog::{DATE_NOW_ID, DATE_TODAY_VERSION};

pub(super) const RECIPES: &[Recipe] = &[Recipe {
    id: DATE_NOW_ID,
    version: DATE_TODAY_VERSION,
    needs: Needs::Today,
    limits: &[],
    early: None,
    work: |given| given.today.map(Answer::Date).ok_or(Problem::Invalid),
    samples: &[Sample {
        inputs: &[],
        gives: Ok(Given::Date(2026, 12, 24)),
    }],
}];
