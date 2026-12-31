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

// Serialize only directory scans and the final marker/root removal across
// owners. A scan pins directories against deletion, so dropping the lease
// before taking this lock would race a new owner's recovery.
pub(super) fn directory_lock(root: &Path) -> std::io::Result<File> {
    let end = Instant::now() + Duration::from_secs(2);
    loop {
        match File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(0)
            .open(root.join("lensweft-b1.lock"))
        {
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
