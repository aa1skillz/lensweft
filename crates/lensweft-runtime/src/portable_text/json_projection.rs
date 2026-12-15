//! Host-only typed projection from the existing revision-pinned JSON parser.
//! No workflow path syntax, action activation, or external-effect authority.
use super::{parse_json, Error as ParseError, Request};
use lensweft_editor::{
    workflow::selection::{BatchError, Field, PlanError, Segment},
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
