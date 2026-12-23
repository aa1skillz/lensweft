use super::{File, Folder, FolderStamp, ReadError, Stamp};
use rustix::{
    fs::{fcntl_getfl, fstatfs, openat2, Mode, OFlags, ResolveFlags, CWD},
    io::Errno,
};
use std::os::{
    fd::{AsFd, AsRawFd},
    unix::fs::{FileExt, MetadataExt},
};

const LINKS: ResolveFlags = ResolveFlags::NO_SYMLINKS.union(ResolveFlags::NO_XDEV);

/// One name in a folder, never a step up or sideways.
pub(crate) fn ordinary(part: &str) -> bool {
    !matches!(part, "" | "." | "..") && !part.contains(['/', '\0'])
}

fn lookup(scope: &str) -> Result<File, ReadError> {
    if !scope.starts_with('/') || !scope[1..].split('/').all(ordinary) {
        return Err(ReadError::UnverifiedPath);
    }
    // Metadata-only lookup of the trusted scope. Reject all links and mount
    // transitions, including bind mounts. No fallback on older kernels.
    let named = File::from(
        openat2(
            CWD,
            scope,
            OFlags::PATH | OFlags::CLOEXEC,
            Mode::empty(),
            LINKS,
        )
        .map_err(|_| ReadError::UnverifiedPath)?,
    );
    Ok(named)
}

pub(crate) fn acquire(scope: &str, check: &crate::Check<'_>) -> Result<File, ReadError> {
    check()?;
    single_file(lookup(scope)?, check)
}

fn single_file(named: File, check: &crate::Check<'_>) -> Result<File, ReadError> {
    check()?;
    let meta = named.metadata().map_err(|_| ReadError::UnverifiedPath)?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(ReadError::UnverifiedPath);
    }
    check()?;
    Ok(named)
}

/// Resolve `rest` from the held folder itself, never from its name.
fn below(folder: &Folder, rest: &str) -> Result<File, Errno> {
    openat2(
        folder.guards[0].as_fd(),
        rest,
        OFlags::PATH | OFlags::CLOEXEC,
        Mode::empty(),
        LINKS | ResolveFlags::BENEATH,
    )
    .map(File::from)
}

pub(crate) fn acquire_folder(scope: &str, check: &crate::Check<'_>) -> Result<Folder, ReadError> {
    check()?;
    let named = lookup(scope)?;
    Ok(Folder {
        guards: vec![named],
    })
}

pub(crate) fn verify_folder(
    folder: &Folder,
    scope: &str,
    check: &crate::Check<'_>,
) -> Result<FolderStamp, ReadError> {
    let denied = |_| ReadError::UnverifiedPath;
    let held = &folder.guards[0];
    local_filesystem(held)?;
    check()?;
    let named = lookup(scope)?;
    check()?;
    let named = named.metadata().map_err(denied)?;
    let held = held.metadata().map_err(denied)?;
    if !held.is_dir() || (held.dev(), held.ino()) != (named.dev(), named.ino()) {
        return Err(ReadError::UnverifiedPath);
    }
    Ok(FolderStamp {
        identity: identity(&held),
        modified: held.modified().map_err(denied)?,
    })
}

pub(crate) fn acquire_in(
    folder: &Folder,
    _: &str,
    rest: &str,
    check: &crate::Check<'_>,
) -> Result<File, ReadError> {
    check()?;
    let named = below(folder, rest).map_err(|_| ReadError::UnverifiedPath)?;
    single_file(named, check)
}

pub(crate) fn presence(
    folder: &Folder,
    _: &str,
    rest: &str,
    check: &crate::Check<'_>,
) -> Result<bool, ReadError> {
    check()?;
    match below(folder, rest) {
        Err(Errno::NOENT) => Ok(false),
        Ok(file) if file.metadata().is_ok_and(|meta| meta.is_file()) => Ok(true),
        _ => Err(ReadError::UnverifiedPath),
    }
}

/// The held folder itself, whatever its name points to now.
pub(crate) fn folder_path(folder: &Folder, _: &str) -> std::path::PathBuf {
    format!("/proc/self/fd/{}", folder.guards[0].as_raw_fd()).into()
}

// Reopen only the exact metadata handle after consent. Never resolve the
// picker name for content. NONBLOCK refuses conflicting leases but does
// not bound arbitrary filesystem stalls.
pub(crate) fn open_content(named: &File) -> Result<File, ReadError> {
    let path = format!("/proc/self/fd/{}", named.as_raw_fd());
    rustix::fs::open(
        path,
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .map(File::from)
    .map_err(|_| ReadError::UnverifiedPath)
}

pub(crate) fn verify(
    file: &File,
    scope: &str,
    len: usize,
    check: &crate::Check<'_>,
) -> Result<Stamp, ReadError> {
    let denied = ReadError::UnverifiedPath;
    let flags = fcntl_getfl(file).map_err(|_| ReadError::UnverifiedPath)?;
    if flags.intersects(OFlags::PATH | OFlags::RWMODE) {
        return Err(denied);
    }
    verify_selection(file, scope, len, check)
}

/// Conservative local filesystem subset: ext2/3/4, XFS, tmpfs.
fn local_filesystem(file: &File) -> Result<(), ReadError> {
    match fstatfs(file) {
        Ok(fs) if matches!(fs.f_type, 0xef53 | 0x58465342 | 0x01021994) => Ok(()),
        _ => Err(ReadError::UnverifiedPath),
    }
}

fn identity(meta: &std::fs::Metadata) -> [u8; 24] {
    let mut identity = [0; 24];
    identity[..8].copy_from_slice(&meta.dev().to_le_bytes());
    identity[8..16].copy_from_slice(&meta.ino().to_le_bytes());
    identity
}

pub(crate) fn verify_selection(
    file: &File,
    scope: &str,
    len: usize,
    check: &crate::Check<'_>,
) -> Result<Stamp, ReadError> {
    let denied = ReadError::UnverifiedPath;
    local_filesystem(file)?;
    check()?;
    let named = lookup(scope)?;
    check()?;
    let named = named.metadata().map_err(|_| ReadError::UnverifiedPath)?;
    let held = file.metadata().map_err(|_| ReadError::UnverifiedPath)?;
    if !held.is_file()
        || held.nlink() != 1
        || (held.dev(), held.ino()) != (named.dev(), named.ino())
    {
        return Err(denied);
    }
    if held.len() != len as u64 {
        return Err(ReadError::Changed);
    }
    Ok(Stamp {
        identity: identity(&held),
        modified: held.modified().map_err(|_| ReadError::UnverifiedPath)?,
        change: (held.ctime(), held.ctime_nsec()),
    })
}

pub(crate) fn read(file: &File, buf: &mut [u8], offset: u64) -> Result<usize, ReadError> {
    file.read_at(buf, offset).map_err(|_| ReadError::Changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn selection_has_no_read_access_until_capture() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.csv");
        std::fs::write(&path, b"id\n007").unwrap();
        let scope = path.to_str().unwrap();
        let mut held = acquire(scope, &|| Ok(())).unwrap();
        assert!(fcntl_getfl(&held).unwrap().contains(OFlags::PATH));
        assert!(held.read(&mut [0]).is_err());
        assert!(verify(&held, scope, 6, &|| Ok(())).is_err());
        let stamp = verify_selection(&held, scope, 6, &|| Ok(())).unwrap();
        let content = open_content(&held).unwrap();
        assert!(fcntl_getfl(&content).unwrap().contains(OFlags::NONBLOCK));
        assert!(stamp == verify(&content, scope, 6, &|| Ok(())).unwrap());
    }
}
