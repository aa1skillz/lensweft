//! Publish a fully written local file in its existing, stable parent directory.

use std::{io, path::Path};
use tempfile::NamedTempFile;

#[derive(Clone, Copy)]
pub enum Mode {
    CreateNew,
    Replace,
}

#[derive(Debug)]
pub enum PublicationError {
    BeforePublication(io::Error),
    VisibleDurabilityUncertain(io::Error),
}

use PublicationError::{BeforePublication, VisibleDurabilityUncertain};

pub fn publish(
    stage: NamedTempFile,
    destination: &Path,
    mode: Mode,
) -> Result<(), PublicationError> {
    if stage.path().parent() != destination.parent() {
        return Err(BeforePublication(io::Error::new(
            io::ErrorKind::InvalidInput,
            "publication requires same-directory staging",
        )));
    }
    publish_local(stage, destination, mode)
}

#[cfg(unix)]
fn publish_local(
    stage: NamedTempFile,
    destination: &Path,
    mode: Mode,
) -> Result<(), PublicationError> {
    let directory =
        std::fs::File::open(destination.parent().unwrap()).map_err(BeforePublication)?;
    stage.as_file().sync_all().map_err(BeforePublication)?;
    match mode {
        Mode::CreateNew => stage.persist_noclobber(destination),
        Mode::Replace => stage.persist(destination),
    }
    .map_err(|e| BeforePublication(e.error))?;
    directory.sync_all().map_err(VisibleDurabilityUncertain)
}

#[cfg(windows)]
fn publish_local(
    stage: NamedTempFile,
    destination: &Path,
    mode: Mode,
) -> Result<(), PublicationError> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, SetFileAttributesW, FILE_ATTRIBUTE_NORMAL, MOVEFILE_REPLACE_EXISTING,
        MOVEFILE_WRITE_THROUGH,
    };

    fn wide(path: &Path) -> io::Result<Vec<u16>> {
        let mut units: Vec<_> = path.as_os_str().encode_wide().collect();
        if units.contains(&0) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "embedded NUL"));
        }
        units.push(0);
        Ok(units)
    }
    let old = wide(stage.path()).map_err(BeforePublication)?;
    let new = wide(destination).map_err(BeforePublication)?;
    // NamedTempFile is created with FILE_ATTRIBUTE_TEMPORARY. Clear it before flushing.
    // SAFETY: both buffers remain live and NUL-terminated for their respective calls.
    if unsafe { SetFileAttributesW(old.as_ptr(), FILE_ATTRIBUTE_NORMAL) } == 0 {
        return Err(BeforePublication(io::Error::last_os_error()));
    }
    stage.as_file().sync_all().map_err(BeforePublication)?;
    let flags = MOVEFILE_WRITE_THROUGH
        | match mode {
            Mode::CreateNew => 0,
            Mode::Replace => MOVEFILE_REPLACE_EXISTING,
        };
    let (file, mut path) = stage.into_parts();
    // SAFETY: valid wide paths above. No copy fallback or cross-volume move.
    if unsafe { MoveFileExW(old.as_ptr(), new.as_ptr(), flags) } == 0 {
        return Err(BeforePublication(io::Error::last_os_error()));
    }
    path.disable_cleanup(true);
    file.sync_all().map_err(VisibleDurabilityUncertain)
}
