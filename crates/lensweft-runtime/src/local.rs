use super::ReadError;
use std::fs::File;

#[derive(PartialEq, Eq)]
pub(crate) struct Stamp {
    pub identity: [u8; 24],
    modified: std::time::SystemTime,
    pub change: (i64, i64),
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::{read, verify};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{read, verify};

#[cfg(not(any(target_os = "linux", windows)))]
pub(crate) fn verify(_: &File, _: &str, _: usize) -> Result<Stamp, ReadError> {
    Err(ReadError::UnverifiedPath)
}
#[cfg(not(any(target_os = "linux", windows)))]
pub(crate) fn read(_: &File, _: &mut [u8], _: u64) -> Result<usize, ReadError> {
    Err(ReadError::UnverifiedPath)
}
