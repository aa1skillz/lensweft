//! Read-only diagnostics for editor-owned Business bindings. Nothing here
//! accesses supplied host input values, grants or run state.

use super::{bounded_text, business_bindings, nonblank_code, Refusal};
use lensweft_editor::{workflow::WorkflowDraft, Id, Input};

/// Fixed catalog fields, not labels or author-provided identifiers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Field {
    Code,
    Message,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Issue {
    UnsupportedShape,
    UnknownBindings,
    MissingCode,
    NotText(Field),
    TooLong(Field),
    BlankCode,
}

/// Which fields need a trusted typed value, without returning the reference.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostInputs {
    Code,
    Message,
    SharedCodeAndMessage,
    SeparateCodeAndMessage,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    /// All present literal bindings pass the local checks; not executable
    /// readiness, a valid revision pin, or a decision about effects.
    LiteralBindingsValid,
    NeedsHostInputs(HostInputs),
}

enum Source<'a> {
    Literal(&'a str),
    Host(&'a Id),
}

fn source(input: &Input, field: Field) -> Result<Source<'_>, Issue> {
    if let Input::Variable(id) = input {
        // Workflow input scope and Text type are enforced by the editor.
        return Ok(Source::Host(id));
    }
    bounded_text(input)
        .map(Source::Literal)
        .map_err(|why| match why {
            Refusal::TooLarge => Issue::TooLong(field),
            _ => Issue::NotText(field),
        })
}

/// Inspect only the existing standalone action and its editor bindings.
/// No bytes are loaded, no host inputs are resolved, and no terminal
/// signal, context, permission or retry decision is produced.
pub fn inspect(draft: &WorkflowDraft) -> Result<Status, Issue> {
    let fields = &business_bindings(draft)
        .map_err(|why| match why {
            Refusal::Unsupported => Issue::UnsupportedShape,
            _ => Issue::UnknownBindings,
        })?
        .inputs;
    let code = source(fields.get("code").ok_or(Issue::MissingCode)?, Field::Code)?;
    let message = fields
        .get("message")
        .map(|value| source(value, Field::Message))
        .transpose()?;
    if let Source::Literal(code) = code {
        nonblank_code(code).map_err(|_| Issue::BlankCode)?;
    }
    Ok(match (code, message) {
        (Source::Host(code), Some(Source::Host(message))) if code == message => {
            Status::NeedsHostInputs(HostInputs::SharedCodeAndMessage)
        }
        (Source::Host(_), Some(Source::Host(_))) => {
            Status::NeedsHostInputs(HostInputs::SeparateCodeAndMessage)
        }
        (Source::Host(_), _) => Status::NeedsHostInputs(HostInputs::Code),
        (_, Some(Source::Host(_))) => Status::NeedsHostInputs(HostInputs::Message),
        _ => Status::LiteralBindingsValid,
    })
}
