//! No scoped reads on this system: every name is refused.
use super::{File, Folder, FolderStamp, ReadError, Stamp};
use crate::Check;

const DENY: ReadError = ReadError::UnverifiedPath;

pub(crate) fn verify(_: &File, _: &str, _: usize, _: &Check<'_>) -> Result<Stamp, ReadError> {
    Err(DENY)
}

pub(crate) fn read(_: &File, _: &mut [u8], _: u64) -> Result<usize, ReadError> {
    Err(DENY)
}

pub(crate) fn acquire(_: &str, _: &Check<'_>) -> Result<File, ReadError> {
    Err(DENY)
}

pub(crate) fn acquire_folder(_: &str, _: &Check<'_>) -> Result<Folder, ReadError> {
    Err(DENY)
}

pub(crate) fn verify_folder(_: &Folder, _: &str, _: &Check<'_>) -> Result<FolderStamp, ReadError> {
    Err(DENY)
}

pub(crate) fn acquire_in(_: &Folder, _: &str, _: &str, _: &Check<'_>) -> Result<File, ReadError> {
    Err(DENY)
}

pub(crate) fn presence(_: &Folder, _: &str, _: &str, _: &Check<'_>) -> Result<bool, ReadError> {
    Err(DENY)
}

pub(crate) fn folder_path(_: &Folder, scope: &str) -> std::path::PathBuf {
    scope.into()
}

pub(crate) fn ordinary(_: &str) -> bool {
    false
}
