use super::*;
use std::{
    fs,
    io::{Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
};

const PREFIX: &str = "lensweft-b1-";
const MARKER: &str = ".lensweft-owner";
pub(super) struct Profile {
    pub _lease: File,
    pub dir: tempfile::TempDir,
}

fn plain(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
}

fn recover(root: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(root)?.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name
            .strip_prefix(PREFIX)
            .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
            || !plain(&path)
        {
            continue;
        }
        let marker = path.join(MARKER);
        if !plain(&marker) {
            continue;
        }
        // A live owner keeps this file exclusively open. A crash releases it.
        let Ok(lease) = File::options()
            .read(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&marker)
        else {
            continue;
        };
        let mut bytes = Vec::new();
        if (&lease).take(128).read_to_end(&mut bytes).is_err() || bytes != name.as_bytes() {
            continue;
        }
        let data = path.join("data");
        if data.try_exists()? {
            if !plain(&data) {
                continue;
            }
            fs::remove_dir_all(data)?;
        }
        drop(lease);
        // Never recursively remove the containing folder or unknown siblings.
        fs::remove_file(marker)?;
        fs::remove_dir(path)?;
    }
    Ok(())
}

pub(super) fn create(root: &Path) -> std::io::Result<Profile> {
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
