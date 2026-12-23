use super::ReadError;
use std::fs::File;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub identity: [u8; 24],
    modified: std::time::SystemTime,
    pub change: (i64, i64),
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::{acquire, open_content, read, verify, verify_selection};
#[cfg(not(target_os = "linux"))]
pub(crate) use verify as verify_selection;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{acquire, open_content, read, verify};

#[cfg(not(any(target_os = "linux", windows)))]
pub(crate) fn verify(
    _: &File,
    _: &str,
    _: usize,
    _: &crate::Check<'_>,
) -> Result<Stamp, ReadError> {
    Err(ReadError::UnverifiedPath)
}
#[cfg(not(any(target_os = "linux", windows)))]
pub(crate) fn read(_: &File, _: &mut [u8], _: u64) -> Result<usize, ReadError> {
    Err(ReadError::UnverifiedPath)
}

#[cfg(not(any(target_os = "linux", windows)))]
pub(crate) fn acquire(_: &str, _: &crate::Check<'_>) -> Result<File, ReadError> {
    Err(ReadError::UnverifiedPath)
}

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
