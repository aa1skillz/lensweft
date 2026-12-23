//! Exact Owner V37 authoring metadata. Resolving a descriptor never grants execution.
use super::{resolve, Effect, Field, FieldType, Kind};

pub const TEXT_PAD_SIDES: &[&str] = &["left", "right"];
pub const V37_TEXT_IDS: &[&str] = &[
    "text.substring",
    "text.index_of",
    "text.repeat",
    "text.pad",
    "text.count",
];
pub const V37_SCALAR_IDS: &[&str] = &[
    "number.remainder",
    "number.abs",
    "number.min",
    "number.max",
    "number.negate",
    "number.clamp",
];
pub const V37_DATE_IDS: &[&str] = &[
    "date.difference",
    "date.compare",
    "date.weekday",
    "date.components",
];
pub const V37_LIST_IDS: &[&str] = &[
    "list.length",
    "list.get",
    "list.contains",
    "list.slice",
    "list.reverse",
];

fn pure_fields(id: &str, version: u32, approved: &[&str]) -> Option<&'static [Field]> {
    if version != 1 || !approved.contains(&id) {
        return None;
    }
    let Kind::Action(action) = &resolve(id, Some(version)).ok()?.kind else {
        return None;
    };
    (action.version == 1
        && action.effect == Effect::Pure
        && action.capabilities.is_empty()
        && action
            .fields
            .iter()
            .all(|field| field.required && field.ty != FieldType::Any))
    .then_some(action.fields)
}
pub fn v37_text_fields(id: &str, version: u32) -> Option<&'static [Field]> {
    pure_fields(id, version, V37_TEXT_IDS)
}
pub fn v37_scalar_fields(id: &str, version: u32) -> Option<&'static [Field]> {
    pure_fields(id, version, V37_SCALAR_IDS)
}
pub fn v37_date_fields(id: &str, version: u32) -> Option<&'static [Field]> {
    pure_fields(id, version, V37_DATE_IDS)
}
pub fn v37_list_fields(id: &str, version: u32) -> Option<&'static [Field]> {
    pure_fields(id, version, V37_LIST_IDS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{availability, Availability, Choices, Role};
    #[test]
    fn exact_v37_pure_profiles_are_directed_metadata_only() {
        for (ids, fields) in [
            (
                V37_TEXT_IDS,
                v37_text_fields as fn(&str, u32) -> Option<&'static [Field]>,
            ),
            (V37_SCALAR_IDS, v37_scalar_fields),
            (V37_DATE_IDS, v37_date_fields),
            (V37_LIST_IDS, v37_list_fields),
        ] {
            for id in ids {
                let expected = fields(id, 1).unwrap();
                let Kind::Action(action) = &resolve(id, Some(1)).unwrap().kind else {
                    panic!("Action")
                };
                assert!(std::ptr::eq(expected, action.fields));
                assert!(fields(id, 2).is_none());
                assert_eq!(availability(id, Some(1)), Availability::Unsupported);
            }
            assert!(fields("text.trim", 1).is_none());
        }
        let parts = v37_list_fields("list.slice", 1).unwrap();
        assert_eq!(parts[0].role, Role::VariableInput);
        assert_eq!(parts[3].role, Role::Output);
        let date = v37_date_fields("date.components", 1).unwrap();
        assert_eq!(date.len(), 4);
        let pad = v37_text_fields("text.pad", 1).unwrap();
        assert_eq!(pad[3].choices, Choices::Known(&["left", "right"]));
    }
}
