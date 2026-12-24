//! The rules of an If: values of the workflow are compared like the cells of a
//! filter. Each rule says itself how it reads its value. This module holds the
//! saved form and its checks; it reads no value.
use super::typed_table::{
    check_comparison, closed, values_from_json, values_json, CellCompare, RuleMatch, RuleOperator,
    RuleValue, TypedTableError, TypedTableIssue, MAX_CONFIG_BYTES, MAX_TYPED_RULES,
};
use crate::{EditError, Id, Scalar, Variable, WorkflowDocument};
use serde_json::{json, Value};

/// One rule: a variable, how it is read and what it is compared with.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IfRule {
    pub source: Id,
    pub compare: CellCompare,
    pub operator: RuleOperator,
    pub values: Vec<RuleValue>,
}

/// The rules are looked at in their order, and only until the answer is clear.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IfRules {
    pub rule_match: RuleMatch,
    pub rules: Vec<IfRule>,
}

impl IfRule {
    /// Whether this rule can read a variable of this type. A whole number is
    /// only a number and a date only a date, both in the form of a rule value.
    pub fn reads(&self, ty: Scalar) -> bool {
        ty == Scalar::Text || ty == self.compare.variable_type()
    }
}

impl IfRules {
    /// Every variable these rules read, the compared ones and those that give
    /// a value.
    pub fn variables(&self) -> impl Iterator<Item = &Id> {
        self.rules.iter().flat_map(|rule| {
            let given = rule.values.iter().filter_map(|value| match value {
                RuleValue::Variable(id) => Some(id),
                RuleValue::Literal(_) => None,
            });
            std::iter::once(&rule.source).chain(given)
        })
    }

    pub(crate) fn rebind(&mut self, change: impl Fn(&mut Id)) {
        for rule in &mut self.rules {
            change(&mut rule.source);
            for value in &mut rule.values {
                if let RuleValue::Variable(id) = value {
                    change(id);
                }
            }
        }
    }

    /// Everything that can be told without the workflow.
    pub fn check(&self) -> Result<(), TypedTableError> {
        if !(1..=MAX_TYPED_RULES).contains(&self.rules.len()) {
            return Err(TypedTableIssue::Count.into());
        }
        for (index, rule) in self.rules.iter().enumerate() {
            check_comparison(rule.compare, rule.operator, &rule.values).map_err(|issue| {
                TypedTableError {
                    issue,
                    at: Some(index),
                }
            })?;
        }
        if self.wire_bytes() > MAX_CONFIG_BYTES {
            return Err(TypedTableIssue::TooLarge.into());
        }
        Ok(())
    }

    /// Whether the rules fit and read only declared variables of the right
    /// type. That a value is there at this place is proven elsewhere.
    pub(crate) fn check_in(&self, document: &WorkflowDocument) -> Result<(), EditError> {
        self.check().map_err(|_| EditError::InvalidBinding)?;
        let declared = |id: &Id| -> Option<&Variable> {
            document
                .variables()
                .iter()
                .find(|variable| &variable.id == id)
        };
        let fit = self.rules.iter().all(|rule| {
            declared(&rule.source).is_some_and(|source| rule.reads(source.ty))
                && rule.values.iter().all(|value| match value {
                    RuleValue::Literal(_) => true,
                    RuleValue::Variable(id) => {
                        declared(id).is_some_and(|given| given.ty == rule.compare.variable_type())
                    }
                })
        });
        fit.then_some(()).ok_or(EditError::InvalidBinding)
    }

    pub(super) fn wire_bytes(&self) -> usize {
        self.to_json().to_string().len()
    }

    pub(super) fn to_json(&self) -> Value {
        let rules = self.rules.iter().map(|rule| {
            json!({
                "source": rule.source.as_str(),
                "compare": rule.compare.to_json(),
                "op": rule.operator.tag(),
                "values": values_json(&rule.values),
            })
        });
        json!({
            "kind": "rules",
            "match": self.rule_match.tag(),
            "rules": rules.collect::<Vec<_>>(),
        })
    }

    /// Only what `to_json` can have written.
    pub(super) fn from_json(value: &Value) -> Option<Self> {
        let root = closed(value, &["kind", "match", "rules"])?;
        let rules = root["rules"].as_array()?.iter().map(|rule| {
            let rule = closed(rule, &["source", "compare", "op", "values"])?;
            Some(IfRule {
                source: Id::new(rule["source"].as_str()?).ok()?,
                compare: CellCompare::from_json(&rule["compare"])?,
                operator: RuleOperator::from_tag(rule["op"].as_str()?)?,
                values: values_from_json(&rule["values"])?,
            })
        });
        let rules = Self {
            rule_match: RuleMatch::from_tag(root["match"].as_str()?)?,
            rules: rules.collect::<Option<_>>()?,
        };
        rules.check().is_ok().then_some(rules)
    }
}
