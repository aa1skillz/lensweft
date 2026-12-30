//! Strict DOS drive paths only. Never follow a reparse point to verify a name.
use super::{File, Folder, FolderStamp, ReadError, Stamp};
use std::{
    fs::OpenOptions,
    os::windows::{
        fs::{FileExt, MetadataExt, OpenOptionsExt},
        io::{AsRawHandle, FromRawHandle},
    },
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

/// Only reuse a choice without its open handle when the local volume supplies
/// a full file ID and both creation and change times.
pub(crate) fn verify_rememberable(
    file: &File,
    stamp: &Stamp,
    check: &crate::Check<'_>,
) -> Result<(), ReadError> {
    check()?;
    if stamp.identity[..8] == [0; 8] || stamp.change.0 <= 0 || stamp.change.1 <= 0 {
        return Err(DENY);
    }
    let mut name = [0; 32];
    // SAFETY: the file owns the handle and the only requested output is the
    // filesystem name, written into the WCHAR buffer of the supplied length.
    let ok = unsafe {
        GetVolumeInformationByHandleW(
            file.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            name.as_mut_ptr(),
            name.len() as u32,
        )
    };
    check()?;
    let name = name.into_iter().take_while(|&unit| unit != 0);
    if ok == 0
        || !["NTFS", "ReFS"]
            .into_iter()
            .any(|kind| kind.encode_utf16().eq(name.clone()))
    {
        return Err(DENY);
    }
    Ok(())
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

pub(crate) fn ordinary(part: &str) -> bool {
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

enum RelativeOpen<'a> {
    Parent(&'a str),
    Leaf(&'a str),
    // Content access cannot carry a path or even a single component.
    HeldContent,
}

/// `None` when nothing has this name.
fn open_relative(root: &File, request: RelativeOpen<'_>) -> Result<Option<File>, ReadError> {
    use windows_sys::{
        Wdk::{
            Foundation::OBJECT_ATTRIBUTES,
            Storage::FileSystem::{
                NtCreateFile, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_NO_RECALL,
                FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT,
            },
        },
        Win32::{
            Foundation::{
                OBJ_DONT_REPARSE, STATUS_OBJECT_NAME_NOT_FOUND, STATUS_OBJECT_PATH_NOT_FOUND,
                STATUS_SHARING_VIOLATION, UNICODE_STRING,
            },
            System::IO::IO_STATUS_BLOCK,
        },
    };
    // NtCreateFile restricts which options can accompany FILE_DIRECTORY_FILE.
    // Preserve no-recall and no-follow. The walk checks each held directory
    // before it can become the next RootDirectory.
    let metadata = FILE_READ_ATTRIBUTES | SYNCHRONIZE;
    let (part, access, share, mode) = match request {
        // Windows compares sharing only for handles with read, write or delete
        // access. Without traverse, not sharing deletes would hold nothing.
        RelativeOpen::Parent(part) => (
            part,
            metadata | FILE_TRAVERSE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            0,
        ),
        RelativeOpen::Leaf(part) => (part, metadata, FILE_SHARE_READ, FILE_NON_DIRECTORY_FILE),
        RelativeOpen::HeldContent => (
            "",
            FILE_GENERIC_READ,
            FILE_SHARE_READ,
            FILE_NON_DIRECTORY_FILE,
        ),
    };
    let mut units: Vec<_> = part.encode_utf16().collect();
    let name = if units.is_empty() {
        UNICODE_STRING::default()
    } else {
        let bytes = u16::try_from(units.len() * 2).map_err(|_| DENY)?;
        UNICODE_STRING {
            Length: bytes,
            MaximumLength: bytes,
            Buffer: units.as_mut_ptr(),
        }
    };
    let attrs = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: root.as_raw_handle(),
        ObjectName: &name,
        Attributes: OBJ_DONT_REPARSE,
        ..Default::default()
    };
    let mut raw = std::ptr::null_mut();
    let mut status = IO_STATUS_BLOCK::default();
    // SAFETY: root and the counted name (empty for reopen) outlive the synchronous
    // open. Both writable outputs are local. No EA or allocation buffer.
    let result = unsafe {
        NtCreateFile(
            &mut raw,
            access,
            &attrs,
            &mut status,
            std::ptr::null(),
            0,
            share,
            FILE_OPEN,
            mode | FILE_OPEN_REPARSE_POINT | FILE_OPEN_NO_RECALL | FILE_SYNCHRONOUS_IO_NONALERT,
            std::ptr::null(),
            0,
        )
    };
    if result < 0 || raw.is_null() {
        #[cfg(test)]
        eprintln!("relative open failed (access={access:#x}, NTSTATUS={result:#x})");
        return match result {
            STATUS_OBJECT_NAME_NOT_FOUND | STATUS_OBJECT_PATH_NOT_FOUND => Ok(None),
            STATUS_SHARING_VIOLATION => Err(ReadError::InUse),
            _ => Err(DENY),
        };
    }
    // SAFETY: successful open returned a new owned file handle.
    Ok(Some(unsafe { File::from_raw_handle(raw) }))
}

#[derive(Clone, Copy, PartialEq)]
enum Last {
    File,
    Folder,
}

/// Handles of every part of `scope`, from the drive to the last one. Folders
/// are opened without sharing deletes, so none can be renamed or replaced
/// while its handle lives.
fn walk(scope: &str, last: Last, check: &crate::Check<'_>) -> Result<Vec<File>, ReadError> {
    walk_existing(scope, last, check)?.ok_or(DENY)
}

/// `walk`, or `None` when a part of `scope` does not exist.
fn walk_existing(
    scope: &str,
    last: Last,
    check: &crate::Check<'_>,
) -> Result<Option<Vec<File>>, ReadError> {
    if scope.encode_utf16().count() >= 260
        || !matches!(scope.as_bytes(), [b'A'..=b'Z', b':', b'\\', ..])
        || !scope[3..].split('\\').all(ordinary)
    {
        return Err(DENY);
    }
    let root = [scope.as_bytes()[0] as u16, b':' as u16, b'\\' as u16, 0];
    // SAFETY: root is NUL-terminated.
    if unsafe { GetDriveTypeW(root.as_ptr()) != DRIVE_FIXED } {
        return Err(DENY);
    }
    check()?;
    let directory = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_NO_RECALL,
        )
        .open(&scope[..3]);
    check()?;
    let directory = directory.map_err(|_| DENY)?;
    let volume =
        String::from_utf16(&final_name(&directory, VOLUME_NAME_GUID)?).map_err(|_| DENY)?;
    if !volume.starts_with(r"\\?\Volume{") || !volume.ends_with(r"}\") || volume.len() != 49 {
        return Err(DENY);
    }
    let mut guards = vec![directory];
    let mut parts = scope[3..].split('\\').peekable();
    while let Some(part) = parts.next() {
        check()?;
        let parent = parts.peek().is_some() || last == Last::Folder;
        let request = if parent {
            RelativeOpen::Parent(part)
        } else {
            RelativeOpen::Leaf(part)
        };
        let guard = open_relative(guards.last().ok_or(DENY)?, request);
        check()?;
        let Some(guard) = guard? else {
            return Ok(None);
        };
        let metadata = guard.metadata().map_err(|_| DENY)?;
        if metadata.is_dir() != parent
            || metadata.file_attributes()
                & (FILE_ATTRIBUTE_REPARSE_POINT
                    | FILE_ATTRIBUTE_OFFLINE
                    | FILE_ATTRIBUTE_UNPINNED
                    | FILE_ATTRIBUTE_VIRTUAL
                    | FILE_ATTRIBUTE_RECALL_ON_OPEN
                    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
                != 0
        {
            return Err(DENY);
        }
        guards.push(guard);
    }
    Ok(Some(guards))
}

pub(crate) fn acquire(scope: &str, check: &crate::Check<'_>) -> Result<File, ReadError> {
    walk(scope, Last::File, check)?.pop().ok_or(DENY)
}

pub(crate) fn acquire_folder(scope: &str, check: &crate::Check<'_>) -> Result<Folder, ReadError> {
    let guards = walk(scope, Last::Folder, check)?;
    let held = guards.last().ok_or(DENY)?;
    // Refuse another spelling of the name, such as a short 8.3 one.
    let expected = format!("\\\\?\\{scope}");
    if !final_name(held, VOLUME_NAME_DOS)?
        .into_iter()
        .eq(expected.encode_utf16())
    {
        return Err(DENY);
    }
    Ok(Folder { guards })
}

pub(crate) fn verify_folder(
    folder: &Folder,
    scope: &str,
    check: &crate::Check<'_>,
) -> Result<FolderStamp, ReadError> {
    let named = walk(scope, Last::Folder, check)?;
    let held = folder.guards.last().ok_or(DENY)?;
    let id = identity(held)?;
    if identity(named.last().ok_or(DENY)?)? != id {
        return Err(DENY);
    }
    Ok(FolderStamp {
        identity: id,
        modified: held
            .metadata()
            .and_then(|m| m.modified())
            .map_err(|_| DENY)?,
    })
}

// The guards of `folder` hold every part of its name in place, so the full
// path can only lead into it.
pub(crate) fn acquire_in(
    _: &Folder,
    path: &str,
    _: &str,
    check: &crate::Check<'_>,
) -> Result<File, ReadError> {
    acquire(path, check)
}

pub(crate) fn presence(
    _: &Folder,
    path: &str,
    _: &str,
    check: &crate::Check<'_>,
) -> Result<bool, ReadError> {
    let (parent, _) = path.rsplit_once('\\').ok_or(DENY)?;
    // Without a folder on the way there is no file. A link there is refused.
    let Some(_guards) = walk_existing(parent, Last::Folder, check)? else {
        return Ok(false);
    };
    check()?;
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Ok(meta)
            if meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 =>
        {
            Ok(true)
        }
        _ => Err(DENY),
    }
}

pub(crate) fn folder_path(_: &Folder, scope: &str) -> std::path::PathBuf {
    scope.into()
}

// Upgrade only the verified object after consent. Never reopen by path.
pub(crate) fn open_content(file: &File) -> Result<File, ReadError> {
    // Selection used NtCreateFile. Reopen with an empty relative name on
    // that same leaf, retaining the NT no-recall and no-reparse options.
    let opened = open_relative(file, RelativeOpen::HeldContent)?.ok_or(DENY)?;
    if identity(file)? != identity(&opened)? {
        return Err(DENY);
    }
    Ok(opened)
}

pub(crate) fn verify(
    file: &File,
    scope: &str,
    len: usize,
    check: &crate::Check<'_>,
) -> Result<Stamp, ReadError> {
    let guards = walk(scope, Last::File, check)?;
    // SAFETY: file owns the borrowed handle.
    if unsafe { GetFileType(file.as_raw_handle()) } != FILE_TYPE_DISK {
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

#[test]
fn a_remembered_file_allows_replacement_and_refuses_the_new_identity() {
    use crate::SelectedFile;
    use lensweft_wait::{Deadline, StopSignal};
    use std::{fs, path::Path, sync::Arc, time::Duration};

    const ORIGINAL: &[u8] = b"id\n007\n";
    const REPLACEMENT: &[u8] = b"id\n028\n";
    let overwrite = |path: &Path| fs::write(path, REPLACEMENT).unwrap();
    let rename_over = |path: &Path| {
        let replacement = path.with_extension("tmp");
        fs::write(&replacement, REPLACEMENT).unwrap();
        fs::rename(replacement, path).unwrap();
    };
    let recreate = |path: &Path| {
        fs::remove_file(path).unwrap();
        fs::write(path, REPLACEMENT).unwrap();
    };
    let remove = |path: &Path| fs::remove_file(path).unwrap();
    let changes: [fn(&Path); 4] = [overwrite, rename_over, recreate, remove];
    let control = Arc::new(StopSignal::default().control());
    let deadline = || Deadline::after(Duration::from_secs(5)).unwrap();
    for change in changes {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("chosen.csv");
        fs::write(&path, ORIGINAL).unwrap();
        let path = path.canonicalize().unwrap();
        let scope = path.to_str().unwrap().trim_start_matches(r"\\?\");
        let remembered = SelectedFile::hold(scope.to_owned(), Arc::clone(&control), deadline())
            .unwrap()
            .remember()
            .expect("a local Windows test volume with full file identity");
        assert!(remembered.reopen(Arc::clone(&control), deadline()).is_ok());

        // Wait for a distinct write time even on a coarse system clock.
        std::thread::sleep(Duration::from_millis(25));
        change(&path);
        assert!(remembered.reopen(Arc::clone(&control), deadline()).is_err());
    }
}

#[test]
fn metadata_walk_requires_directories_before_the_regular_leaf() {
    let temp = tempfile::tempdir().unwrap();
    let nested = temp.path().join("nested");
    std::fs::create_dir(&nested).unwrap();
    let path = nested.join("fixture.csv");
    std::fs::write(&path, b"id\n007").unwrap();
    let path = path.canonicalize().unwrap();
    let scope = path.to_str().unwrap().trim_start_matches(r"\\?\");
    let check = || Ok(());
    let guards = walk(scope, Last::File, &check).expect("nested metadata walk");
    let (leaf, parents) = guards.split_last().unwrap();
    assert!(leaf.metadata().unwrap().is_file());
    assert!(parents.iter().all(|f| f.metadata().unwrap().is_dir()));
    assert_eq!(
        identity(leaf).unwrap(),
        identity(&File::open(&path).unwrap()).unwrap()
    );
    assert!(matches!(
        walk(&format!(r"{scope}\child"), Last::File, &check),
        Err(DENY)
    ));
    assert!(matches!(
        walk(scope.rsplit_once('\\').unwrap().0, Last::File, &check),
        Err(DENY)
    ));
    let folder = scope.rsplit_once('\\').unwrap().0;
    let guards = walk(folder, Last::Folder, &check).expect("folder walk");
    assert!(guards.iter().all(|f| f.metadata().unwrap().is_dir()));
    assert!(matches!(walk(scope, Last::Folder, &check), Err(DENY)));
}

#[test]
fn held_leaf_gains_read_access_only_on_a_separate_verified_handle() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("snapshot.csv");
    let bytes = b"id\n007";
    std::fs::write(&path, bytes).unwrap();
    let path = path.canonicalize().unwrap();
    let scope = path.to_str().unwrap().trim_start_matches(r"\\?\");
    let check = || Ok(());
    let held = acquire(scope, &check).expect("metadata selection");
    let stamp = verify(&held, scope, bytes.len(), &check).expect("verify selection");
    let mut buf = [0; 6];
    assert!(held.seek_read(&mut buf, 0).is_err());
    let opened = open_content(&held).expect("reopen held leaf");
    assert!(stamp == verify(&opened, scope, bytes.len(), &check).expect("verify reopened leaf"));
    assert_eq!(read(&opened, &mut buf, 0).unwrap(), bytes.len());
    assert_eq!(&buf, bytes);
    assert!(held.seek_read(&mut buf, 0).is_err());
}
