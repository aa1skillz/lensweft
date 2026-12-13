use super::{File, ReadError, Stamp};
use rustix::fs::{fcntl_getfl, fstatfs, openat2, Mode, OFlags, ResolveFlags, CWD};
use std::os::unix::fs::{FileExt, MetadataExt};

fn lookup(scope: &str) -> Result<File, ReadError> {
    if !scope.starts_with('/') || scope[1..].split('/').any(|s| matches!(s, "" | "." | "..")) {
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
            ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
        )
        .map_err(|_| ReadError::UnverifiedPath)?,
    );
    Ok(named)
}

pub(crate) fn acquire(scope: &str, check: &crate::Check<'_>) -> Result<File, ReadError> {
    check()?;
    let named = lookup(scope)?;
    check()?;
    let meta = named.metadata().map_err(|_| ReadError::UnverifiedPath)?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(ReadError::UnverifiedPath);
    }
    check()?;
    Ok(named)
}

// Reopen only the exact metadata handle after consent. Never resolve the
// picker name for content. NONBLOCK refuses conflicting leases but does
// not bound arbitrary filesystem stalls.
pub(crate) fn open_content(named: &File) -> Result<File, ReadError> {
    use std::os::fd::AsRawFd;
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

pub(crate) fn verify_selection(
    file: &File,
    scope: &str,
    len: usize,
    check: &crate::Check<'_>,
) -> Result<Stamp, ReadError> {
    let denied = ReadError::UnverifiedPath;
    // Conservative local filesystem subset: ext2/3/4, XFS, tmpfs.
    let fs = fstatfs(file).map_err(|_| ReadError::UnverifiedPath)?;
    if !matches!(fs.f_type, 0xef53 | 0x58465342 | 0x01021994) {
        return Err(denied);
    }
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
    let mut identity = [0; 24];
    identity[..8].copy_from_slice(&held.dev().to_le_bytes());
    identity[8..16].copy_from_slice(&held.ino().to_le_bytes());
    Ok(Stamp {
        identity,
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
