//! Private Linux test receipts. Trust the OS and current account, never a
//! workflow path or another user's directory. SQLite can resolve a name for
//! WAL even when given a descriptor path, so check every ancestor as well.
use super::Run;
use rustix::{
    fs::{Mode, OFlags, ResolveFlags, fstatfs, mkdirat, openat2},
    io::Errno,
    process::geteuid,
};
use std::{
    fs::{File, Permissions},
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, PermissionsExt},
    },
    path::PathBuf,
};

fn descriptor(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

fn directory(parent: &File, name: &str) -> rustix::io::Result<File> {
    openat2(
        parent,
        name,
        OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::RDONLY,
        Mode::empty(),
        ResolveFlags::NO_XDEV | ResolveFlags::NO_SYMLINKS | ResolveFlags::BENEATH,
    )
    .map(File::from)
}

pub(super) fn private_receipt(run: &Run) -> Option<(File, PathBuf)> {
    let scope = run.dir.to_str()?.strip_prefix('/')?;
    if scope.split('/').any(|s| matches!(s, "" | "." | "..")) {
        return None;
    }
    let uid = geteuid().as_raw();
    let mut parent = File::open("/").ok()?;
    // Only durable local ext or XFS on this root. No fallback to tmpfs.
    if !matches!(fstatfs(&parent).ok()?.f_type, 0xef53 | 0x58465342) {
        return None;
    }
    for name in scope.split('/') {
        let meta = parent.metadata().ok()?;
        let sticky_root = meta.uid() == 0 && meta.mode() & 0o1000 != 0;
        if !run.live()
            || (meta.uid() != uid && meta.uid() != 0)
            || (meta.mode() & 0o022 != 0 && !sticky_root)
        {
            return None;
        }
        parent = match directory(&parent, name) {
            Ok(dir) => dir,
            Err(Errno::NOENT) if meta.uid() == uid && !sticky_root && run.live() => {
                mkdirat(&parent, name, Mode::RWXU).ok()?;
                parent.sync_all().ok()?;
                directory(&parent, name).ok()?
            }
            _ => return None,
        };
    }
    let meta = parent.metadata().ok()?;
    if !run.live() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return None;
    }
    let fresh = tempfile::Builder::new()
        .prefix("csv-")
        .permissions(Permissions::from_mode(0o700))
        .tempdir_in(descriptor(&parent))
        .ok()?;
    let dir = directory(&parent, fresh.path().file_name()?.to_str()?).ok()?;
    let meta = dir.metadata().ok()?;
    if !run.live() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return None;
    }
    let path = descriptor(&dir).join("step.sqlite3");
    File::create_new(&path).ok()?.sync_all().ok()?;
    dir.sync_all().ok()?;
    parent.sync_all().ok()?;
    let _ = fresh.keep();
    Some((dir, path))
}
