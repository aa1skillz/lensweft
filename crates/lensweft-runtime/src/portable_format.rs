//! V35 closed Text Format adapter for an already typed, bounded Record.
//!
//! This is a pure helper and an exact action admission leaf. It does not
//! deserialize Records from JSON/Text, mint Record-provider authority, open
//! a workflow, admit arbitrary host Record inputs, or mutate a value store.
//! The coordinator must prove the original document, source ownership,
//! current value availability and budget before using it.
pub mod synthetic_ingress;

use crate::portable_text::{Error, MAX_TEXT_BYTES};
use lensweft_catalog::{resolve, Choices, Effect, FieldType, Kind, Role};
use lensweft_editor::{Action, Id, Input, Scalar, Scope, Variable};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A shape-checked Record containing only genuine Text values supplied by a
/// typed provider. No Null, Number, Boolean, JSON coercion, or raw string
/// parsing. This structure is not evidence of provider authorization.
pub struct TextRecord {
    fields: BTreeMap<String, String>,
    payload_bytes: usize,
}

impl TextRecord {
    /// Accept already typed Text pairs. Reject duplicate exact keys and
    /// excessive aggregate UTF-8 payload before making the Record usable.
    /// Empty/unreferenced keys remain opaque; the template grammar itself
    /// requires a nonempty key and cannot reference a brace-containing key.
    pub fn from_text_fields(
        fields: impl IntoIterator<Item = (String, String)>,
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<Self, Error> {
        check()?;
        let mut exact = BTreeMap::new();
        let mut payload_bytes = 0usize;
        for (key, text) in fields {
            check()?;
            payload_bytes = payload_bytes
                .checked_add(key.len())
                .and_then(|size| size.checked_add(text.len()))
                .ok_or(Error::TooLarge)?;
            if payload_bytes > MAX_TEXT_BYTES {
                return Err(Error::TooLarge);
            }
            if exact.insert(key, text).is_some() {
                return Err(Error::InvalidBinding);
            }
        }
        check()?;
        Ok(Self {
            fields: exact,
            payload_bytes,
        })
    }

    /// Charge this aggregate in the existing shared run budget; no provider
    /// or run authorization is implied by the measured byte count.
    pub fn payload_bytes(&self) -> usize {
        self.payload_bytes
    }

    fn get(&self, key: &str) -> Result<&str, Error> {
        self.fields
            .get(key)
            .map(String::as_str)
            .ok_or(Error::InvalidBinding)
    }
}

/// An exact authored template, not a host-side expression or format program.
#[derive(Clone, Copy)]
pub enum Template<'a> {
    Literal(&'a str),
    Reference(&'a Id),
}

/// Admitted shape of text.format@1. The owning coordinator proves that the
/// Record exists at this step and carries genuine typed values.
pub struct FormatTextV1<'a> {
    template: Template<'a>,
    record: &'a Id,
    destination: &'a Id,
}

impl<'a> FormatTextV1<'a> {
    pub fn admit(
        action: &'a Action,
        variables: &HashMap<&Id, &'a Variable>,
    ) -> Result<Self, Error> {
        let format = Self::admit_run(action, variables)?;
        if variables
            .get(format.record_input())
            .is_some_and(|source| source.scope == Scope::Input)
        {
            Ok(format)
        } else {
            Err(Error::InvalidBinding)
        }
    }

    /// The planner independently proves earlier production or a subflow input.
    pub(crate) fn admit_run(
        action: &'a Action,
        variables: &HashMap<&Id, &'a Variable>,
    ) -> Result<Self, Error> {
        if (action.id(), action.version()) != ("text.format", 1) {
            return Err(Error::Unsupported);
        }
        let entry = resolve("text.format", Some(1)).map_err(|_| Error::Unsupported)?;
        let Kind::Action(descriptor) = &entry.kind else {
            return Err(Error::Unsupported);
        };
        let exact = |role, key, ty| {
            descriptor.fields.iter().any(|field| {
                field.role == role
                    && field.key == key
                    && field.ty == ty
                    && field.required
                    && field.choices == Choices::Unspecified
            })
        };
        if descriptor.effect != Effect::Pure
            || !descriptor.capabilities.is_empty()
            || descriptor.fields.len() != 3
            || !exact(Role::Input, "template", FieldType::Text)
            || !exact(Role::Input, "values", FieldType::Record)
            || !exact(Role::Output, "text", FieldType::Text)
        {
            return Err(Error::Unsupported);
        }
        let Action::Catalog(node) = action else {
            return Err(Error::InvalidBinding);
        };
        let bindings = node.bindings();
        if bindings.inputs.len() != 2 || bindings.outputs.len() != 1 {
            return Err(Error::InvalidBinding);
        }
        let get = |id: &Id| {
            let variable = variables.get(id).ok_or(Error::InvalidBinding)?;
            if &variable.id != id {
                return Err(Error::InvalidBinding);
            }
            Ok(*variable)
        };
        let template = match bindings.inputs.get("template") {
            Some(Input::Text(text)) if text.len() <= MAX_TEXT_BYTES => Template::Literal(text),
            Some(Input::Text(_)) => return Err(Error::TooLarge),
            Some(Input::Variable(id)) => {
                let source = get(id)?;
                if source.scope != Scope::Input || source.ty != Scalar::Text {
                    return Err(Error::InvalidBinding);
                }
                Template::Reference(id)
            }
            _ => return Err(Error::InvalidBinding),
        };
        let Some(Input::Variable(record)) = bindings.inputs.get("values") else {
            return Err(Error::InvalidBinding);
        };
        let source = get(record)?;
        if source.ty != Scalar::Record {
            return Err(Error::InvalidBinding);
        }
        let destination = bindings.outputs.get("text").ok_or(Error::InvalidBinding)?;
        let output = get(destination)?;
        if output.ty != Scalar::Text || !matches!(output.scope, Scope::Local | Scope::Output) {
            return Err(Error::InvalidBinding);
        }
        Ok(Self {
            template,
            record,
            destination,
        })
    }

    pub fn template(&self) -> Template<'a> {
        self.template
    }

    pub fn record_input(&self) -> &'a Id {
        self.record
    }

    pub fn destination(&self) -> &'a Id {
        self.destination
    }

    /// Evaluate only using values from the caller's already admitted typed
    /// workflow context. The same run deadline/cancel check must be supplied.
    /// Return pending text so the coordinator can charge and commit at its
    /// existing atomic publication barrier. This method never publishes.
    pub fn evaluate<'v>(
        &self,
        read_template: impl FnOnce(&Id) -> Result<&'v str, Error>,
        record: &TextRecord,
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<String, Error> {
        check()?;
        match self.template {
            Template::Literal(text) => format_text(text, record, check),
            Template::Reference(id) => {
                let resolved = read_template(id)?;
                format_text(resolved, record, check)
            }
        }
    }
}

fn append(result: &mut String, value: &str) -> Result<(), Error> {
    let bytes = result
        .len()
        .checked_add(value.len())
        .ok_or(Error::TooLarge)?;
    if bytes > MAX_TEXT_BYTES {
        return Err(Error::TooLarge);
    }
    result.push_str(value);
    Ok(())
}

/// Authoring-only syntax diagnostics. Positions are exact zero-based UTF-8
/// byte offsets, not display columns. No Record field existence is inferred.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplateSyntaxError {
    TooLarge,
    EmptyKey { byte: usize },
    UnclosedKey { byte: usize },
    NestedOpen { byte: usize },
    UnescapedClose { byte: usize },
}

/// Required exact Record keys in first-occurrence order. Repeated placeholders
/// do not create extra fields; dotted, spaced, or otherwise opaque keys retain
/// their exact characters. This is syntax evidence only.
#[derive(Debug, PartialEq, Eq)]
pub struct TemplateAnalysis<'a> {
    pub keys: Vec<&'a str>,
    pub placeholders: usize,
}

enum Segment<'a> {
    Text(&'a str),
    Key(&'a str),
}

enum WalkError<E> {
    Syntax(TemplateSyntaxError),
    Runtime(E),
}

/// The same single bounded scanner serves advisory syntax analysis and actual
/// formatting. It preserves the previous check/append/lookup order.
fn walk_template<'a, E>(
    template: &'a str,
    mut check: impl FnMut() -> Result<(), E>,
    mut visit: impl FnMut(Segment<'a>) -> Result<(), E>,
) -> Result<(), WalkError<E>> {
    use TemplateSyntaxError::*;
    check().map_err(WalkError::Runtime)?;
    if template.len() > MAX_TEXT_BYTES {
        return Err(WalkError::Syntax(TooLarge));
    }
    let mut rest = template;
    while !rest.is_empty() {
        check().map_err(WalkError::Runtime)?;
        let Some(at) = rest.find(['{', '}']) else {
            visit(Segment::Text(rest)).map_err(WalkError::Runtime)?;
            break;
        };
        visit(Segment::Text(&rest[..at])).map_err(WalkError::Runtime)?;
        rest = &rest[at..];
        let byte = template.len() - rest.len();
        if rest.starts_with("{{") {
            visit(Segment::Text("{")).map_err(WalkError::Runtime)?;
            rest = &rest[2..];
        } else if rest.starts_with("}}") {
            visit(Segment::Text("}")).map_err(WalkError::Runtime)?;
            rest = &rest[2..];
        } else if let Some(after) = rest.strip_prefix('{') {
            let end = after
                .find(['{', '}'])
                .ok_or(WalkError::Syntax(UnclosedKey { byte }))?;
            if after.as_bytes()[end] != b'}' {
                return Err(WalkError::Syntax(NestedOpen {
                    byte: byte + 1 + end,
                }));
            }
            if end == 0 {
                return Err(WalkError::Syntax(EmptyKey { byte }));
            }
            visit(Segment::Key(&after[..end])).map_err(WalkError::Runtime)?;
            rest = &after[end + 1..];
        } else {
            return Err(WalkError::Syntax(UnescapedClose { byte }));
        }
    }
    check().map_err(WalkError::Runtime)?;
    Ok(())
}

/// Analyze literal grammar without resolving Record values or initiating a run.
/// Existing authoring/persistence may retain opaque invalid templates; this
/// function never mutates or admits those bytes.
pub fn analyze_template(template: &str) -> Result<TemplateAnalysis<'_>, TemplateSyntaxError> {
    let mut seen = BTreeSet::new();
    let mut analysis = TemplateAnalysis {
        keys: Vec::new(),
        placeholders: 0,
    };
    let walked = walk_template(
        template,
        || Ok::<(), std::convert::Infallible>(()),
        |segment| {
            if let Segment::Key(key) = segment {
                analysis.placeholders += 1;
                if seen.insert(key) {
                    analysis.keys.push(key);
                }
            }
            Ok(())
        },
    );
    match walked {
        Ok(()) => Ok(analysis),
        Err(WalkError::Syntax(error)) => Err(error),
        Err(WalkError::Runtime(impossible)) => match impossible {},
    }
}

/// Closed grammar: {key}, {{, }}; no expressions, paths, format specs,
/// fallback values, whitespace trimming, nested interpolation or recursion.
fn format_text(
    template: &str,
    record: &TextRecord,
    check: impl FnMut() -> Result<(), Error>,
) -> Result<String, Error> {
    let mut result = String::new();
    walk_template(template, check, |segment| match segment {
        Segment::Text(text) => append(&mut result, text),
        // Exact key and stored Text, never normalization or recursion.
        Segment::Key(key) => append(&mut result, record.get(key)?),
    })
    .map_err(|error| match error {
        WalkError::Runtime(error) => error,
        WalkError::Syntax(TemplateSyntaxError::TooLarge) => Error::TooLarge,
        WalkError::Syntax(_) => Error::InvalidBinding,
    })?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_wait::WaitError;

    #[test]
    fn template_guidance_reuses_exact_closed_parser_without_record_values() {
        let text = "{{{Tên}}} { key } {opaque.path} {Tên} {a:b} }}";
        let analysis = analyze_template(text).unwrap();
        assert_eq!(analysis.keys, ["Tên", " key ", "opaque.path", "a:b"]);
        assert_eq!(analysis.placeholders, 5);
        assert_eq!(analyze_template("{{}}").unwrap().placeholders, 0);
        for (text, error) in [
            ("é {}", TemplateSyntaxError::EmptyKey { byte: 3 }),
            ("é {key", TemplateSyntaxError::UnclosedKey { byte: 3 }),
            ("é {x{y}}", TemplateSyntaxError::NestedOpen { byte: 5 }),
            ("é }", TemplateSyntaxError::UnescapedClose { byte: 3 }),
        ] {
            assert_eq!(analyze_template(text), Err(error));
            assert_eq!(
                format_text(text, &record(&[]), || Ok(())),
                Err(Error::InvalidBinding)
            );
        }
        assert_eq!(
            analyze_template(&"x".repeat(MAX_TEXT_BYTES + 1)),
            Err(TemplateSyntaxError::TooLarge)
        );
        let exact = "é".repeat(MAX_TEXT_BYTES / 2);
        assert_eq!(analyze_template(&exact).unwrap().placeholders, 0);
        assert_eq!(format_text(&exact, &record(&[]), || Ok(())).unwrap(), exact);
        // Missing values do not imply malformed syntax, and no key is fabricated.
        assert_eq!(analyze_template("{missing}").unwrap().keys, ["missing"]);
        assert_eq!(
            format_text("{missing}", &record(&[]), || Ok(())),
            Err(Error::InvalidBinding)
        );
    }

    fn record(fields: &[(&str, &str)]) -> TextRecord {
        TextRecord::from_text_fields(
            fields
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string())),
            || Ok(()),
        )
        .unwrap()
    }

    #[test]
    fn closed_grammar_preserves_exact_keys_values_braces_and_unicode() {
        let values = record(&[
            ("Tên", "Đơn"),
            (" key ", " 007 "),
            ("opaque.path", "{Tên}"),
            ("empty", ""),
        ]);
        assert_eq!(
            format_text("{{{Tên}}} [{ key }] {opaque.path}{empty}", &values, || Ok(
                ()
            ))
            .unwrap(),
            "{Đơn} [ 007 ] {Tên}"
        );
        assert_eq!(format_text("}} {{", &values, || Ok(())).unwrap(), "} {");
        assert_eq!(format_text("", &values, || Ok(())).unwrap(), "");
        for invalid in [
            "{}",
            "{missing}",
            "{Tên",
            "Tên}",
            "a{bad{key}}",
            "{Tên:format}",
            "{tên}",
            "{key}",
        ] {
            assert_eq!(
                format_text(invalid, &values, || Ok(())),
                Err(Error::InvalidBinding)
            );
        }
    }

    #[test]
    fn aggregate_record_and_output_limits_and_duplicates_are_closed() {
        let duplicate = TextRecord::from_text_fields(
            [("x".into(), "a".into()), ("x".into(), "b".into())],
            || Ok(()),
        );
        assert!(matches!(duplicate, Err(Error::InvalidBinding)));
        let full = "x".repeat(MAX_TEXT_BYTES - 1);
        let values = record(&[("k", &full)]);
        assert_eq!(values.payload_bytes(), MAX_TEXT_BYTES);
        assert_eq!(
            format_text("{k}z", &values, || Ok(())).unwrap().len(),
            MAX_TEXT_BYTES
        );
        assert_eq!(
            format_text("{k}zz", &values, || Ok(())),
            Err(Error::TooLarge)
        );
        assert_eq!(
            format_text("{k}{k}", &values, || Ok(())),
            Err(Error::TooLarge)
        );
        assert_eq!(
            format_text(&"x".repeat(MAX_TEXT_BYTES + 1), &values, || Ok(())),
            Err(Error::TooLarge)
        );
        assert!(matches!(
            TextRecord::from_text_fields([("k".into(), "x".repeat(MAX_TEXT_BYTES))], || Ok(())),
            Err(Error::TooLarge)
        ));
    }

    #[test]
    fn original_budget_is_checked_during_record_construction_and_expansion() {
        let mut checks = 0;
        let refused = TextRecord::from_text_fields(
            [("a".into(), "x".into()), ("b".into(), "y".into())],
            || {
                checks += 1;
                if checks == 3 {
                    Err(Error::Wait(WaitError::Stopped))
                } else {
                    Ok(())
                }
            },
        );
        assert!(matches!(refused, Err(Error::Wait(WaitError::Stopped))));
        let values = record(&[("a", "x")]);
        let mut checks = 0;
        let refused = format_text("{a}{a}{a}", &values, || {
            checks += 1;
            if checks == 3 {
                Err(Error::Wait(WaitError::TimedOut))
            } else {
                Ok(())
            }
        });
        assert_eq!(refused, Err(Error::Wait(WaitError::TimedOut)));
    }
}
