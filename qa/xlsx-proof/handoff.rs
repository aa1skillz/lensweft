//! Private O1 consumer seam. No runtime grant, path, workflow decoder or
//! writable artifact. Synthetic authority is supplied separately from the
//! request. A catalog entry, CSV grant or selected filename is not consent.
use super::snapshot::{Pack, Permit, Reject, Request, Snapshot, Source, PACK_SHA};
use lensweft_catalog::{resolve, Choices, Effect, FieldType, Kind, Role};
use lensweft_editor::{Id, Scalar, Variable};
use lensweft_runtime::{csv::Column, Bound, GrantKey};
use lensweft_wait::{Deadline, WaitControl, WaitError};
use sha2::{Digest, Sha256};
use std::time::Duration;

const ACTION: (&str, u32) = ("excel.read_file", 1);

// This profile is a proper subset of R3 file.read, not a new capability.
// Request identity is supplied by the test host, never parsed from cells.
#[derive(Clone, Copy)]
struct Read<'a> {
    operation: (&'a str, u32),
    revision: [u8; 32],
    profile: &'a str,
    node: &'a Id,
    output: &'a Variable,
    ledger: Request<'a>,
}

struct Authorization<'a> {
    key: GrantKey,
    exact_range: Option<&'a str>,
    operation: (&'a str, u32),
    node: Id,
    destination: Id,
    published: bool,
    snapshot_consent: bool,
    current: &'a dyn Fn() -> bool,
    control: &'a WaitControl,
    deadline: Deadline,
}

// Domain separation prevents reinterpreting a csv.read resource binding.
// Only the pinned archive + member + member digest identify this synthetic
// resource. A real local file would additionally require handle identity.
fn resource(source: Source<'_>, exact_range: Option<&str>) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"lensweft/o1/synthetic/excel.read_file@1/Ledger\0");
    hash.update(PACK_SHA);
    hash.update(source.member.as_bytes());
    hash.update([0]);
    hash.update(source.digest.as_bytes());
    if let Some(span) = exact_range {
        hash.update(b"\0full-span\0");
        hash.update(span.as_bytes());
    }
    hash.finalize().into()
}

fn descriptor(operation: (&str, u32)) -> Result<&'static lensweft_catalog::Field, Reject> {
    if operation != ACTION {
        return Err(Reject::Scope);
    }
    let entry = resolve(operation.0, Some(operation.1)).map_err(|_| Reject::Scope)?;
    let Kind::Action(action) = &entry.kind else {
        return Err(Reject::Scope);
    };
    let expected = [
        ("path", Role::Input, FieldType::FilePath, true),
        ("sheet", Role::Input, FieldType::Text, true),
        ("range", Role::Input, FieldType::Text, false),
        ("table", Role::Output, FieldType::DataTable, true),
    ];
    if entry.id != ACTION.0
        || action.version != ACTION.1
        || action.effect != Effect::Read
        || action.capabilities != ["file.read"]
        || action.fields.len() != expected.len()
        || !action
            .fields
            .iter()
            .zip(expected)
            .all(|(f, (key, role, ty, required))| {
                f.key == key
                    && f.role == role
                    && f.ty == ty
                    && f.required == required
                    && f.choices == Choices::Unspecified
            })
    {
        return Err(Reject::Scope);
    }
    Ok(&action.fields[3])
}

impl<'a> Authorization<'a> {
    fn check(&self, read: Read<'a>) -> Result<Permit<'a>, Reject> {
        let cap = Deadline::after(Duration::from_secs(30))
            .map_err(|_| Reject::Interrupted(WaitError::TimedOut))?;
        let permit = Permit {
            source: read.ledger.source,
            exact_range: self.exact_range,
            deadline: if self.deadline.expires_at() < cap.expires_at() {
                self.deadline
            } else {
                cap
            },
            control: self.control,
            current: self.current,
        };
        permit.admit(read.ledger)?;
        let output = descriptor(read.operation)?;
        if !self.published
            || !self.snapshot_consent
            || read.operation != self.operation
            || read.revision != self.key.revision_hash
            || read.profile.trim().is_empty()
            || read.profile != self.key.profile_id
            || self.key.capability != "file.read"
            || read.node != &self.node
            || read.output.id != self.destination
            || read.output.validate_reference(output).is_err()
            || self.key.scope != read.ledger.source.member
            || self.key.resource_digest != resource(read.ledger.source, self.exact_range)
        {
            return Err(Reject::Scope);
        }
        Ok(permit)
    }
}

// DataTable-compatible short-lived borrow; no forged CSV Row::end_line,
// unchecked DataTable constructor, duplicate storage or serialization.
struct Table<'a> {
    header: &'a [String; 2],
    rows: &'a [[String; 2]],
    source: Source<'a>,
    sheet: &'a str,
    exact_range: Option<&'a str>,
}

impl Table<'_> {
    fn columns(&self) -> impl ExactSizeIterator<Item = Column<'_>> {
        self.header.iter().enumerate().map(|(index, name)| Column {
            index,
            name,
            ty: Scalar::Text,
            nullable: false,
        })
    }

    fn rows(&self) -> impl ExactSizeIterator<Item = &[String]> {
        self.rows.iter().map(|row| row.as_slice())
    }
}

struct Handoff<'a>(Snapshot<'a>);

impl Handoff<'_> {
    // The consumer can neither substitute controls nor borrow rows past the
    // final check. Return-only trusted code; display/export remain out of scope.
    fn inspect<T>(&self, consume: impl FnOnce(Table<'_>) -> T) -> Result<T, Reject> {
        self.0.project(|pairs| {
            let (header, rows) = pairs.split_first().ok_or(Reject::Shape)?;
            let (source, sheet, _, _) = self.0.origin(0, 0).ok_or(Reject::Shape)?;
            Ok(consume(Table {
                header,
                rows,
                source,
                sheet,
                exact_range: self.0.exact_range(),
            }))
        })?
    }
}

fn bind<'a>(
    pack: &mut Pack,
    read: Read<'a>,
    authority: Option<&Authorization<'a>>,
    slot: &mut Option<Bound<Handoff<'a>>>,
) -> Result<(), Reject> {
    bind_with(pack, read, authority, slot, |pack, request, permit| {
        pack.read(request, permit)
    })
}

// Admission and final assignment are shared across both paths. In particular,
// the worker never owns the lifetime, authority, destination or mutable slot.
fn bind_with<'a>(
    pack: &mut Pack,
    read: Read<'a>,
    authority: Option<&Authorization<'a>>,
    slot: &mut Option<Bound<Handoff<'a>>>,
    import: impl FnOnce(&mut Pack, Request<'a>, &Permit<'a>) -> Result<Snapshot<'a>, Reject>,
) -> Result<(), Reject> {
    let permit = authority.ok_or(Reject::Scope)?.check(read)?;
    if slot.is_some() {
        return Err(Reject::Occupied);
    }
    let node_id = read.node.clone();
    let destination = read.output.id.clone();
    let snapshot = import(pack, read.ledger, &permit)?;
    // Last synchronized check before assigning the exclusively borrowed slot.
    permit.check()?;
    *slot = Some(Bound {
        node_id,
        destination,
        value: Handoff(snapshot),
    });
    Ok(())
}

#[path = "handoff_tests.rs"]
mod tests;

#[cfg(target_os = "linux")]
#[path = "worker.rs"]
mod worker;
