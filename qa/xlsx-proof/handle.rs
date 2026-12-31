//! Linux x86_64 synthetic QA only. A test creates one private pinned file.
//! No request path, public opener, runtime grant, Office or CSV adapter.
use super::super::worker::{self, Mode, Report};
use super::*;
use crate::snapshot::MEMBER_BYTES;
use std::{
    fs::{self, File, Metadata},
    os::{
        fd::AsRawFd,
        unix::fs::{FileExt, MetadataExt, OpenOptionsExt},
    },
    path::PathBuf,
};

// Linux x86_64 UAPI fcntl.h. Keep this test adapter isolated to that ABI;
// do not add a production or QA dependency to use the private runtime shim.
const O_PATH: i32 = 0o10000000;
const O_NOFOLLOW: i32 = 0o400000;
const O_NONBLOCK: i32 = 0o4000;
const CHUNK: usize = 1024;

#[derive(PartialEq, Eq)]
struct Stamp {
    file: (u64, u64),
    len: usize,
    changed: (i64, i64),
    modified: (i64, i64),
}

impl Stamp {
    fn of(meta: Metadata) -> Option<Self> {
        if !meta.is_file() || meta.nlink() != 1 || !(1..=MEMBER_BYTES as u64).contains(&meta.len())
        {
            return None;
        }
        Some(Self {
            file: (meta.dev(), meta.ino()),
            len: meta.len() as usize,
            changed: (meta.ctime(), meta.ctime_nsec()),
            modified: (meta.mtime(), meta.mtime_nsec()),
        })
    }

    fn matches(&self, meta: std::io::Result<Metadata>) -> bool {
        meta.ok().and_then(Self::of).as_ref() == Some(self)
    }
}

struct Selection {
    private_dir: tempfile::TempDir,
    anchor: File,
    stamp: Stamp,
    source: Source<'static>,
    stale: Cell<bool>,
}

impl Selection {
    // Test setup, not a picker. Only the verified synthetic fixture is
    // materialized. The setup writer closes before retaining an O_PATH fd.
    fn fixture(pack: &mut Pack) -> Self {
        let request = crate::selection::select("b02-normal-invoices", "Ledger", None).unwrap();
        let control = StopSignal::default().control();
        let setup = crate::permit(request.source, &control, deadline());
        let bytes = pack.acquire(request, &setup).unwrap();
        let private_dir = tempfile::Builder::new()
            .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .tempdir()
            .unwrap();
        let name = private_dir.path().join("ledger.xlsx");
        let stamp = {
            use std::io::Write;
            let mut writer = File::options()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(&name)
                .unwrap();
            writer.write_all(&bytes).unwrap();
            Stamp::of(writer.metadata().unwrap()).unwrap()
        };
        let anchor = File::options()
            .read(true)
            .custom_flags(O_PATH | O_NOFOLLOW)
            .open(name)
            .unwrap();
        assert!(stamp.matches(anchor.metadata()));
        Self {
            private_dir,
            anchor,
            stamp,
            source: request.source,
            stale: Cell::new(false),
        }
    }

    fn name(&self) -> PathBuf {
        self.private_dir.path().join("ledger.xlsx")
    }

    fn current(&self) -> bool {
        // The name is a consistency check, never a source of bytes. Latch
        // any observed identity loss even if a path is subsequently restored.
        if self.stale.get()
            || !self.stamp.matches(self.anchor.metadata())
            || !self.stamp.matches(fs::symlink_metadata(self.name()))
        {
            self.stale.set(true);
            return false;
        }
        true
    }

    fn capture(
        &self,
        permit: &Permit<'_>,
        io: &mut Attempts,
        event: &impl Fn(Point),
    ) -> Result<Vec<u8>, Reject> {
        // Reopen our live metadata fd, never a name. Do not retain a
        // content-capable descriptor in the worker or across inspections.
        event(Point::BeforeOpen);
        permit.check()?;
        io.opens += 1;
        let content = File::options()
            .read(true)
            .custom_flags(O_NONBLOCK)
            .open(format!("/proc/self/fd/{}", self.anchor.as_raw_fd()))
            .map_err(|_| Reject::Stale)?;
        let mut bytes = vec![0; self.stamp.len];
        let mut offset = 0;
        while offset < bytes.len() {
            event(Point::BeforeChunk(offset));
            permit.check()?;
            if !self.stamp.matches(content.metadata()) {
                self.stale.set(true);
                return Err(Reject::Stale);
            }
            permit.check()?;
            let end = (offset + CHUNK).min(bytes.len());
            io.reads += 1;
            let n = content
                .read_at(&mut bytes[offset..end], offset as u64)
                .map_err(|_| Reject::Stale)?;
            if n == 0 {
                return Err(Reject::Stale);
            }
            offset += n;
            io.bytes += n;
            permit.check()?;
        }
        // import_with verifies every captured byte against the selected
        // manifest before launching; decode_worker checks again in the child.
        Ok(bytes)
    }
}

// A synthetic host decision owns the action facts and borrows this exact
// selection. Possessing an anchor, a name or a byte-identical copy alone is
// insufficient. The decision is consumed by the guarded operation.
struct Approval<'a> {
    selected: &'a Selection,
    action: Authorization<'a>,
}

#[derive(Default)]
struct Attempts {
    opens: usize,
    reads: usize,
    bytes: usize,
}

#[derive(Default)]
struct Trace {
    io: Attempts,
    child: Report,
    assigned: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Point {
    BeforeOpen,
    BeforeChunk(usize),
    Progress,
    Verified,
}

// Keep the guard alive through admission, capture, worker, verification,
// final binding AND the typed borrow. Return only the checked projection.
fn inspect<T>(
    selected: &Selection,
    read: Read<'_>,
    approval: Option<Approval<'_>>,
    mode: Mode,
    trace: &mut Trace,
    event: impl Fn(Point),
    consume: impl FnOnce(Table<'_>) -> T,
) -> Result<T, Reject> {
    let approved = approval.ok_or(Reject::Scope)?;
    if !std::ptr::eq(selected, approved.selected) || selected.source != read.ledger.source {
        return Err(Reject::Scope);
    }
    let original = approved.action.current;
    let current = || original() && selected.current();
    let authority = Authorization {
        current: &current,
        ..approved.action
    };
    let mut slot = None;
    bind_with(
        selected,
        read,
        Some(&authority),
        &mut slot,
        |file, request, permit| {
            let snapshot = worker::import_with(
                request,
                permit,
                mode,
                &mut trace.child,
                || event(Point::Progress),
                || file.capture(permit, &mut trace.io, &event),
            )?;
            event(Point::Verified);
            Ok(snapshot)
        },
    )?;
    let bound = slot.ok_or(Reject::Shape)?;
    trace.assigned = true;
    bound.value.inspect(consume)
}

#[path = "handle_tests.rs"]
mod cases;
