//! Strict DOS drive paths only. Never follow a reparse point to verify a name.
use super::{File, ReadError, Stamp};
use std::{
    fs::OpenOptions,
    os::windows::{
        fs::{FileExt, MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::PathBuf,
};
use windows_sys::Win32::{Storage::FileSystem::*, System::WindowsProgramming::DRIVE_FIXED};

const DENY: ReadError = ReadError::UnverifiedPath;

fn identity(file: &File) -> Result<[u8; 24], ReadError> {
    let mut info = FILE_ID_INFO::default();
    // SAFETY: the live File owns the handle and FileIdInfo writes exactly this type.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&mut info as *mut FILE_ID_INFO).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if ok == 0 || info.FileId.Identifier == [0; 16] {
        return Err(DENY);
    }
    let mut id = [0; 24];
    id[..8].copy_from_slice(&info.VolumeSerialNumber.to_le_bytes());
    id[8..].copy_from_slice(&info.FileId.Identifier);
    Ok(id)
}

fn final_name(file: &File, flags: u32) -> Result<Vec<u16>, ReadError> {
    let mut buf = vec![0; 32768];
    // SAFETY: the handle remains live and the buffer has the given WCHAR capacity.
    let n = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            flags,
        )
    } as usize;
    if n == 0 || n >= buf.len() {
        return Err(DENY);
    }
    buf.truncate(n);
    Ok(buf)
}

fn ordinary(part: &str) -> bool {
    let stem = part
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    !part.is_empty()
        && !part.ends_with(['.', ' '])
        && !part.contains(['/', ':', '\0'])
        && !matches!(
            stem.as_str(),
            "CON" | "AUX" | "PRN" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|n| {
                matches!(
                    n,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
}

pub(crate) fn verify(file: &File, scope: &str, len: usize) -> Result<Stamp, ReadError> {
    if scope.encode_utf16().count() >= 260
        || !matches!(scope.as_bytes(), [b'A'..=b'Z', b':', b'\\', ..])
        || !scope[3..].split('\\').all(ordinary)
    {
        return Err(DENY);
    }
    let root = [scope.as_bytes()[0] as u16, b':' as u16, b'\\' as u16, 0];
    // SAFETY: root is NUL-terminated and the borrowed handle remains valid.
    if unsafe {
        GetDriveTypeW(root.as_ptr()) != DRIVE_FIXED
            || GetFileType(file.as_raw_handle()) != FILE_TYPE_DISK
    } {
        return Err(DENY);
    }
    let expected = format!("\\\\?\\{scope}");
    if !final_name(file, VOLUME_NAME_DOS)?
        .into_iter()
        .eq(expected.encode_utf16())
        || !final_name(file, VOLUME_NAME_GUID)?
            .starts_with(&r"\\?\Volume{".encode_utf16().collect::<Vec<_>>())
    {
        return Err(DENY);
    }

    // Keep each non-following parent open without delete sharing during the walk.
    // Only metadata is requested here. All content comes from the supplied handle.
    let mut guards = Vec::new();
    let mut path = PathBuf::from(&scope[..3]);
    let mut parts = scope[3..].split('\\').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        let parent = parts.peek().is_some();
        let guard = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(if parent {
                FILE_SHARE_READ | FILE_SHARE_WRITE
            } else {
                FILE_SHARE_READ
            })
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(&path)
            .map_err(|_| DENY)?;
        let metadata = guard.metadata().map_err(|_| DENY)?;
        if metadata.is_dir() != parent
            || metadata.file_attributes()
                & (FILE_ATTRIBUTE_REPARSE_POINT
                    | FILE_ATTRIBUTE_OFFLINE
                    | FILE_ATTRIBUTE_RECALL_ON_OPEN
                    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
                != 0
        {
            return Err(DENY);
        }
        guards.push(guard);
    }
    let id = identity(file)?;
    if identity(guards.last().ok_or(DENY)?)? != id {
        return Err(DENY);
    }
    let mut info = FILE_STANDARD_INFO::default();
    // SAFETY: the buffer type and size correspond to FileStandardInfo.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStandardInfo,
            (&mut info as *mut FILE_STANDARD_INFO).cast(),
            size_of::<FILE_STANDARD_INFO>() as u32,
        )
    };
    if ok == 0 || info.NumberOfLinks != 1 || info.DeletePending || info.Directory {
        return Err(DENY);
    }
    if info.EndOfFile != len as i64 {
        return Err(ReadError::Changed);
    }
    let mut basic = FILE_BASIC_INFO::default();
    // SAFETY: FileBasicInfo writes a FILE_BASIC_INFO into the live local buffer.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileBasicInfo,
            (&mut basic as *mut FILE_BASIC_INFO).cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(DENY);
    }
    Ok(Stamp {
        change: (basic.CreationTime, basic.ChangeTime),
        identity: id,
        modified: file
            .metadata()
            .and_then(|m| m.modified())
            .map_err(|_| DENY)?,
    })
}

pub(crate) fn read(file: &File, buf: &mut [u8], offset: u64) -> Result<usize, ReadError> {
    file.seek_read(buf, offset).map_err(|_| ReadError::Changed)
}
