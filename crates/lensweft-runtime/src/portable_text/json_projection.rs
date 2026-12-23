//! Host-only typed projection from the existing revision-pinned JSON parser.
//! No workflow path syntax, action activation, or external-effect authority.
use super::{parse_json, Error as ParseError, Request};
use lensweft_editor::{
    workflow::{
        selection::{BatchError, Field, PlanError, Segment, MAX_PROJECTION_FIELDS},
        JsonValue,
    },
    Id,
};
use std::fmt;

/// Identity of the sole admitted parse step. Its output remains immutable
/// and belongs to this request, not to an ambient workflow variable store.
pub struct Origin<'a> {
    pub revision_hash: &'a [u8; 32],
    pub node: &'a Id,
    pub destination: &'a Id,
}

#[derive(Eq, PartialEq)]
pub enum Error<E> {
    Source(ParseError),
    Plan(PlanError),
    Access(E),
}

impl<E> fmt::Debug for Error<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Source(reason) => f.debug_tuple("Source").field(reason).finish(),
            Self::Plan(reason) => f.debug_tuple("Plan").field(reason).finish(),
            Self::Access(_) => f.write_str("Access"),
        }
    }
}

/// Parse once using the existing data.parse_json@1 binding and pin checks,
/// then provide a short-lived view for a trusted, bounded, pure computation.
/// The caller chooses typed paths and proves access to the entire source;
/// this function checks neither field-level permissions nor any publication.
/// The inspector must not log, mutate state, call I/O, or retain/forward
/// data through side effects. It cannot return references to the view.
/// Any later presentation or commit needs its own authorization boundary.
///
/// Access is checked over the same request and original absolute deadline
/// before parsing, during selection, and immediately before handoff and
/// returning the computed result. Checks are cooperative, not preemption.
/// A late refusal discards results and withholds pending diagnostics.
pub fn with_projection<T, E>(
    request: Request<'_>,
    paths: &[&[Segment<'_>]],
    mut check_access: impl FnMut() -> Result<(), E>,
    inspect: impl FnOnce(Origin<'_>, &[Field<'_>]) -> T,
) -> Result<T, Error<E>> {
    let mut check = || {
        request.check().map_err(Error::Source)?;
        let permission = check_access();
        request.check().map_err(Error::Source)?;
        permission.map_err(Error::Access)
    };
    check()?;
    // Same pinned parser and binding gate as execute_json, without a slot.
    let parsed = parse_json(&request);
    check()?;
    let parsed = parsed.map_err(|refusal| Error::Source(refusal.reason))?;
    let fields = parsed
        .value
        .select_many(paths, &mut check)
        .map_err(|error| match error {
            BatchError::Plan(reason) => Error::Plan(reason),
            BatchError::Interrupted(reason) => reason,
        })?;
    check()?;
    let result = inspect(
        Origin {
            revision_hash: &request.revision_hash,
            node: &parsed.node_id,
            destination: &parsed.destination,
        },
        &fields,
    );
    check()?;
    Ok(result)
}

/// Requested preview disclosure. Masking has no selector: the corresponding
/// path is neither validated nor looked up, and its type is not disclosed.
pub enum PreviewColumn<'a> {
    Masked,
    Shape(&'a [Segment<'a>]),
    Scalar(&'a [Segment<'a>]),
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Shape {
    Text,
    Number,
    Boolean,
    Array,
    Object,
}

/// Exactly one cell per requested column. Values are data, not user-interface
/// markup. No Debug or serialization: callers must separately authorize any
/// actual display or publication. Containers never carry children or sizes.
#[derive(Eq, PartialEq)]
pub enum PreviewCell {
    Masked,
    Null,
    Missing(usize),
    WrongContainer(usize),
    Shape(Shape),
    Text(String),
    Number(String),
    Boolean(bool),
    /// Complete scalar exceeds the remaining preview copy budget.
    Omitted(Shape),
}

/// Provenance is sealed for private comparison, not an exposed content hash,
/// diagnostic or substitute for a current authorization check.
pub struct Preview {
    revision_hash: [u8; 32],
    node: Id,
    destination: Id,
    cells: Vec<PreviewCell>,
}

impl Preview {
    pub fn matches_origin(&self, revision: &[u8; 32], node: &Id, destination: &Id) -> bool {
        &self.revision_hash == revision && &self.node == node && &self.destination == destination
    }

    pub fn cells(&self) -> &[PreviewCell] {
        &self.cells
    }
}

#[derive(Eq, PartialEq)]
pub enum PreviewAccess<S, P> {
    Source(S),
    Disclosure(P),
}

/// Copy only a complete authorized scalar, never a prefix. Both text and
/// rendered number bytes count against the same budget. Not a display limit.
pub const MAX_PREVIEW_SCALAR_BYTES: usize = JsonValue::MAX_BYTES;

fn charge(remaining: &mut usize, bytes: usize) -> bool {
    let Some(rest) = remaining.checked_sub(bytes) else {
        return false;
    };
    *remaining = rest;
    true
}

fn preview_cell(field: &Field<'_>, scalar: bool, remaining: &mut usize) -> PreviewCell {
    let value = match field {
        Field::Present(value) => *value,
        Field::Missing(i) => return PreviewCell::Missing(*i),
        Field::WrongContainer(i) => return PreviewCell::WrongContainer(*i),
    };
    if value.is_null() {
        return PreviewCell::Null;
    }
    if let Some(text) = value.as_str() {
        return if !scalar {
            PreviewCell::Shape(Shape::Text)
        } else if charge(remaining, text.len()) {
            PreviewCell::Text(text.to_owned())
        } else {
            PreviewCell::Omitted(Shape::Text)
        };
    }
    if let Some(number) = value.as_number() {
        return if scalar {
            // The existing arbitrary-precision number. No f64 conversion.
            let decimal = number.to_string();
            if charge(remaining, decimal.len()) {
                PreviewCell::Number(decimal)
            } else {
                PreviewCell::Omitted(Shape::Number)
            }
        } else {
            PreviewCell::Shape(Shape::Number)
        };
    }
    if let Some(boolean) = value.as_bool() {
        if scalar {
            PreviewCell::Boolean(boolean)
        } else {
            PreviewCell::Shape(Shape::Boolean)
        }
    } else if value.is_array() {
        PreviewCell::Shape(Shape::Array)
    } else {
        PreviewCell::Shape(Shape::Object)
    }
}

/// A local read-only preview model, not an action, cache, UI or disclosure
/// grant. The trusted host must separately revalidate both full-source access
/// and disclosure of the exact pinned plan (including presence/type for
/// unmasked paths) on every check. Source approval never implies disclosure.
/// The two hooks are bounded, side-effect-free, and subordinate to the same
/// original action budget. A veto withholds the entire model. There must be
/// at least one unmasked field; an all-masked request never reads the source.
/// Subsequent presentation needs its own current permissions.
pub fn preview<S, P>(
    request: Request<'_>,
    columns: &[PreviewColumn<'_>],
    mut check_source: impl FnMut() -> Result<(), S>,
    mut check_disclosure: impl FnMut(&[u8; 32], &[PreviewColumn<'_>]) -> Result<(), P>,
) -> Result<Preview, Error<PreviewAccess<S, P>>> {
    request.check().map_err(Error::Source)?;
    if columns.is_empty() || columns.len() > MAX_PROJECTION_FIELDS {
        return Err(Error::Plan(PlanError::FieldCount));
    }
    let paths: Vec<_> = columns
        .iter()
        .filter_map(|column| match column {
            PreviewColumn::Masked => None,
            PreviewColumn::Shape(path) | PreviewColumn::Scalar(path) => Some(*path),
        })
        .collect();
    if paths.is_empty() {
        return Err(Error::Plan(PlanError::FieldCount));
    }
    let pin = request.revision_hash;
    with_projection(
        request,
        &paths,
        || {
            check_source().map_err(PreviewAccess::Source)?;
            check_disclosure(&pin, columns).map_err(PreviewAccess::Disclosure)
        },
        |origin, fields| {
            let mut fields = fields.iter();
            let mut remaining = MAX_PREVIEW_SCALAR_BYTES;
            let cells = columns
                .iter()
                .map(|column| match column {
                    PreviewColumn::Masked => Some(PreviewCell::Masked),
                    PreviewColumn::Shape(_) | PreviewColumn::Scalar(_) => {
                        fields.next().map(|field| {
                            preview_cell(
                                field,
                                matches!(column, PreviewColumn::Scalar(_)),
                                &mut remaining,
                            )
                        })
                    }
                })
                .collect::<Option<Vec<_>>>()
                .ok_or(PlanError::FieldCount)?;
            if fields.next().is_some() {
                return Err(PlanError::FieldCount);
            }
            Ok(Preview {
                revision_hash: *origin.revision_hash,
                node: origin.node.clone(),
                destination: origin.destination.clone(),
                cells,
            })
        },
    )?
    .map_err(Error::Plan)
}
