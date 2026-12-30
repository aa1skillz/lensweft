use super::ReadError;
use std::{fs::File, time::SystemTime};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub identity: [u8; 24],
    pub modified: SystemTime,
    pub change: (i64, i64),
}

/// `identity` names the folder. `modified` moves when a name in it changes.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct FolderStamp {
    pub identity: [u8; 24],
    modified: SystemTime,
}

/// The open handles that keep a verified folder in place.
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
pub(crate) struct Folder {
    guards: Vec<File>,
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::{
    acquire, acquire_folder, acquire_in, folder_path, open_content, ordinary, presence, read,
    verify, verify_folder, verify_selection,
};
#[cfg(not(target_os = "linux"))]
pub(crate) use verify as verify_selection;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{
    acquire, acquire_folder, acquire_in, folder_path, open_content, ordinary, presence, read,
    verify, verify_folder, verify_rememberable,
};
#[cfg(not(any(target_os = "linux", windows)))]
mod other;
#[cfg(not(any(target_os = "linux", windows)))]
pub(crate) use other::*;

#[cfg(all(test, any(target_os = "linux", windows)))]
#[test]
fn stop_during_metadata_walk_prevents_content_open() {
    use std::cell::Cell;
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("input.csv");
    std::fs::write(&path, "id\n007").unwrap();
    let path = path.canonicalize().unwrap();
    let scope = path.to_str().unwrap().trim_start_matches(r"\\?\");
    let calls = Cell::new(0);
    let result = acquire(scope, &|| {
        calls.set(calls.get() + 1);
        if calls.get() == 3 {
            return Err(ReadError::Wait(lensweft_wait::WaitError::Stopped));
        }
        Ok(())
    });
    assert!(matches!(
        result,
        Err(ReadError::Wait(lensweft_wait::WaitError::Stopped))
    ));
    assert_eq!(calls.get(), 3);
}
