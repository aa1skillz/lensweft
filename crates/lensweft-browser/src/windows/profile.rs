use super::*;
use std::{
    fs,
    io::{Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_SHARE_READ, FILE_SHARE_WRITE,
};

const PREFIX: &str = "lensweft-b1-";
const MARKER: &str = ".lensweft-owner";
pub(super) struct Profile {
    pub _lease: File,
    pub dir: tempfile::TempDir,
}

fn pin_directory(path: &Path) -> std::io::Result<File> {
    let handle = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let info = handle.metadata()?;
    if !info.is_dir() || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    Ok(handle)
}

fn recover_one(path: &Path, name: &str) -> std::io::Result<()> {
    let directory = match pin_directory(path) {
        Ok(dir) => dir,
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData
            ) =>
        {
            return Ok(())
        }
        Err(e) => return Err(e),
    };
    let marker = path.join(MARKER);
    // Only a crashed owner releases this exclusive lease without removing the marker.
    let lease = match File::options()
        .read(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&marker)
    {
        Ok(lease) => lease,
        Err(e)
            if e.kind() == std::io::ErrorKind::NotFound
                || e.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) =>
        {
            return Ok(())
        }
        Err(e) => return Err(e),
    };
    if lease.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Ok(());
    }
    let mut bytes = Vec::new();
    (&lease).take(128).read_to_end(&mut bytes)?;
    if bytes != name.as_bytes() {
        return Ok(());
    }
    let data = path.join("data");
    match fs::symlink_metadata(&data) {
        Ok(m) if m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 => {
            fs::remove_dir_all(data)?
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        _ => return Err(std::io::ErrorKind::InvalidData.into()),
    }
    // Preserve the marker if there are unexpected siblings.
    for entry in fs::read_dir(path)? {
        if entry?.file_name() != MARKER {
            return Err(std::io::ErrorKind::DirectoryNotEmpty.into());
        }
    }
    drop(lease);
    fs::remove_file(marker)?;
    drop(directory);
    // Unknown siblings must survive.
    fs::remove_dir(path)
}

fn recover(root: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name
            .strip_prefix(PREFIX)
            .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
        {
            // Locked leftovers retain their marker for a later start.
            recover_one(&path, name)?;
        }
    }
    Ok(())
}

// Never log a path or render the OS error string.
fn retry<T>(
    stage: &str,
    end: Instant,
    mut action: impl FnMut() -> std::io::Result<T>,
) -> Result<T> {
    let start = Instant::now();
    let mut retries = 0;
    loop {
        match action() {
            Ok(value) => {
                eprintln!(
                    "cleanup {stage} ok ms={} retries={retries}",
                    start.elapsed().as_millis()
                );
                return Ok(value);
            }
            Err(e) => {
                let expired = Instant::now() >= end;
                if retries == 0 || expired {
                    eprintln!(
                        "cleanup {stage} os error {} ms={} retries={retries}",
                        e.raw_os_error().unwrap_or(0),
                        start.elapsed().as_millis()
                    );
                }
                if expired {
                    return Err(Error::Cleanup);
                }
                retries += 1;
                thread::sleep(
                    Duration::from_millis(25).min(end.saturating_duration_since(Instant::now())),
                );
            }
        }
    }
}

pub(super) fn delete(path: &Path, lease: File, limit: Duration) -> Result<()> {
    let end = Instant::now() + limit;
    let data = path.join("data");
    retry("data delete", end, || match fs::remove_dir_all(&data) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !data.try_exists()? => Ok(()),
        result => result,
    })?;
    let root = path.parent().ok_or(Error::Cleanup)?;
    let _guard = retry("directory lock", end, || try_lock(root))?;
    drop(lease);
    let marker = path.join(MARKER);
    // Only remove an empty root. Keep the directory lock across marker
    // removal and restore the marker if the root cannot be removed.
    retry("profile delete", end, || {
        fs::remove_file(&marker)?;
        if let Err(error) = fs::remove_dir(path) {
            // Re-mark before waiting, including on the last attempt.
            let _pin = pin_directory(path)?;
            let mut file = File::options()
                .write(true)
                .create_new(true)
                .share_mode(0)
                .open(&marker)?;
            file.write_all(
                path.file_name()
                    .ok_or(std::io::ErrorKind::InvalidInput)?
                    .as_encoded_bytes(),
            )?;
            return Err(error);
        }
        Ok(())
    })
}

fn try_lock(root: &Path) -> std::io::Result<File> {
    File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(0)
        .open(root.join("lensweft-b1.lock"))
}

pub(super) fn directory_lock(root: &Path) -> std::io::Result<File> {
    let end = Instant::now() + Duration::from_secs(2);
    loop {
        match try_lock(root) {
            Err(e)
                if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32)
                    && Instant::now() < end =>
            {
                thread::sleep(Duration::from_millis(10))
            }
            result => return result,
        }
    }
}

pub(super) fn create(root: &Path) -> std::io::Result<Profile> {
    let _guard = directory_lock(root)?;
    recover(root)?;
    let dir = tempfile::Builder::new()
        .prefix(PREFIX)
        .rand_bytes(16)
        .tempdir_in(root)?;
    let mut lease = File::options()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(dir.path().join(MARKER))?;
    lease.write_all(dir.path().file_name().unwrap().as_encoded_bytes())?;
    fs::create_dir(dir.path().join("data"))?;
    Ok(Profile { dir, _lease: lease })
}

#[test]
fn only_abandoned_marked_profile_is_removed() {
    let root = tempfile::tempdir().unwrap();
    let live = create(root.path()).unwrap();
    let stale = create(root.path()).unwrap();
    let path = stale.dir.keep();
    drop(stale._lease);
    let other = root.path().join("lensweft-b1-0123456789abcdef");
    fs::create_dir(&other).unwrap();
    let _next = create(root.path()).unwrap();
    assert!(other.exists() && live.dir.path().join("data").exists() && !path.exists());
}

#[test]
fn locked_leftover_is_retried_independently() {
    let root = tempfile::tempdir().unwrap();
    let stale = create(root.path()).unwrap();
    let path = stale.dir.keep();
    let lock = File::options()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(path.join("data/locked"))
        .unwrap();
    drop(stale._lease);
    assert!(create(root.path()).is_err());
    assert!(path.join(MARKER).is_file());
    drop(lock);
    let _again = create(root.path()).unwrap();
    assert!(!path.exists());
}

#[test]
fn pinned_folder_cannot_be_swapped_and_a_link_is_never_followed() {
    let root = tempfile::tempdir().unwrap();
    let stale = create(root.path()).unwrap();
    let path = stale.dir.keep();
    drop(stale._lease);
    let moved = root.path().join("moved");
    let pin = pin_directory(&path).unwrap();
    assert!(fs::rename(&path, &moved).is_err());
    drop(pin);
    fs::rename(&path, &moved).unwrap();
    std::os::windows::fs::symlink_dir(&moved, &path).unwrap();
    let _next = create(root.path()).unwrap();
    assert!(moved.join("data").is_dir() && moved.join(MARKER).is_file());
}

#[test]
fn failed_root_delete_remains_recoverable() {
    let root = tempfile::tempdir().unwrap();
    let profile = create(root.path()).unwrap();
    let path = profile.dir.keep();
    let pin = pin_directory(&path).unwrap();
    assert_eq!(
        delete(&path, profile._lease, Duration::from_millis(80)),
        Err(Error::Cleanup)
    );
    assert!(path.join(MARKER).is_file());
    drop(pin);
    recover(root.path()).unwrap();
    assert!(!path.exists());
}

#[test]
fn transient_data_lock_does_not_require_a_restart() {
    let root = tempfile::tempdir().unwrap();
    let profile = create(root.path()).unwrap();
    let path = profile.dir.keep();
    let lock = File::options()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(path.join("data/locked"))
        .unwrap();
    let release = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        drop(lock);
    });
    delete(&path, profile._lease, Duration::from_secs(3)).unwrap();
    release.join().unwrap();
    assert!(!path.exists());
}
