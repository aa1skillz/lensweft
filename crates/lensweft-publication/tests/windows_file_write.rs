//! What Windows does when one new file is made under a temporary name and then
//! gets its final name by handle, in a throwaway folder. These are measurements
//! to design file writes with. No product code writes in this way, and a
//! pass says nothing about power loss, a synchronized folder, a network drive
//! or an interactive Windows 11.
#![cfg(windows)]

use std::{
    ffi::c_void,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, Write},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle},
    },
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Barrier,
    },
    time::{Duration, Instant},
};
use windows_sys::{
    Wdk::{
        Foundation::OBJECT_ATTRIBUTES,
        Storage::FileSystem::{
            FileRenameInformation, NtCreateFile, NtSetInformationFile, FILE_CREATE,
            FILE_NON_DIRECTORY_FILE, FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT,
        },
    },
    Win32::{
        Foundation::{
            ERROR_SHARING_VIOLATION, OBJ_CASE_INSENSITIVE, STATUS_OBJECT_NAME_COLLISION,
            UNICODE_STRING,
        },
        Storage::FileSystem::{
            FileIdInfo, FileRenameInfo, GetFileInformationByHandleEx, SetFileInformationByHandle,
            DELETE, FILE_ADD_FILE, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_BACKUP_SEMANTICS,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_ID_INFO,
            FILE_LIST_DIRECTORY, FILE_RENAME_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ,
            FILE_SHARE_WRITE, FILE_TRAVERSE, SYNCHRONIZE,
        },
        System::IO::IO_STATUS_BLOCK,
    },
};

const STAGE: &str = ".lensweft-stage.tmp";
const NAME: &str = "Đơn hàng.txt";
const TEXT: &[u8] = "Xin chào\r\n🐦\n".as_bytes();

/// Holds the folder in place: nobody can rename or delete it meanwhile.
fn hold(folder: &Path) -> File {
    OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_ADD_FILE | SYNCHRONIZE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(folder)
        .unwrap()
}

/// A new file of this name in the held folder, or the NTSTATUS. Others may only
/// read it while the handle lives.
fn create(folder: &File, name: &str) -> Result<File, i32> {
    let mut units: Vec<u16> = name.encode_utf16().collect();
    let bytes = (units.len() * 2) as u16;
    let name = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: units.as_mut_ptr(),
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: folder.as_raw_handle(),
        ObjectName: &name,
        Attributes: OBJ_CASE_INSENSITIVE,
        ..Default::default()
    };
    let mut raw = std::ptr::null_mut();
    let mut io = IO_STATUS_BLOCK::default();
    // SAFETY: the folder and the counted name outlive this synchronous call, and
    // both outputs are local.
    let status = unsafe {
        NtCreateFile(
            &mut raw,
            FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE,
            &attributes,
            &mut io,
            std::ptr::null(),
            FILE_ATTRIBUTE_NORMAL,
            FILE_SHARE_READ,
            FILE_CREATE,
            FILE_NON_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            std::ptr::null(),
            0,
        )
    };
    if status < 0 {
        return Err(status);
    }
    // SAFETY: the call succeeded and gave a new handle that nobody else owns.
    Ok(unsafe { File::from_raw_handle(raw) })
}

/// The rename request for one name in `folder` that must not replace a file.
fn request(folder: &File, name: &str) -> (Vec<u64>, u32) {
    let units: Vec<u16> = name.encode_utf16().collect();
    let start = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
    let bytes = (start + (units.len() + 1) * 2).max(size_of::<FILE_RENAME_INFO>());
    let mut buffer = vec![0u64; bytes.div_ceil(8)];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: the buffer is aligned for the struct and has room for the struct
    // and the whole name. It is zero, which means: do not replace.
    unsafe {
        (*info).RootDirectory = folder.as_raw_handle();
        (*info).FileNameLength = (units.len() * 2) as u32;
        let name = info.cast::<u8>().add(start).cast::<u16>();
        std::ptr::copy_nonoverlapping(units.as_ptr(), name, units.len());
    }
    (buffer, bytes as u32)
}

/// Give the open file its final name, or the NTSTATUS.
fn rename(file: &File, folder: &File, name: &str) -> Result<(), i32> {
    let (buffer, bytes) = request(folder, name);
    let mut io = IO_STATUS_BLOCK::default();
    // SAFETY: both handles and the filled buffer outlive this synchronous call.
    // The native struct has the layout of FILE_RENAME_INFO.
    let status = unsafe {
        NtSetInformationFile(
            file.as_raw_handle(),
            &mut io,
            buffer.as_ptr().cast::<c_void>(),
            bytes,
            FileRenameInformation,
        )
    };
    if status < 0 {
        Err(status)
    } else {
        Ok(())
    }
}

fn identity(file: &File) -> (u64, [u8; 16]) {
    let mut info = FILE_ID_INFO::default();
    // SAFETY: the handle lives and FileIdInfo writes exactly this struct.
    let good = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&mut info as *mut FILE_ID_INFO).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    };
    assert_ne!(good, 0);
    (info.VolumeSerialNumber, info.FileId.Identifier)
}

/// A reader that has nothing from the writer but the path.
fn read(path: &Path) -> (Vec<u8>, (u64, [u8; 16])) {
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(path)
        .unwrap();
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).unwrap();
    (bytes, identity(&file))
}

fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    let mut names: Vec<_> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// The temporary file with its whole content, flushed.
fn staged(folder: &File, name: &str, text: &[u8]) -> File {
    let mut stage = create(folder, name).unwrap();
    stage.write_all(text).unwrap();
    stage.sync_all().unwrap();
    stage
}

#[test]
fn the_file_gets_its_final_name_whole_and_stays_the_same_file() {
    let temp = tempfile::tempdir().unwrap();
    let folder = hold(temp.path());
    let mut stage = staged(&folder, STAGE, TEXT);
    let id = identity(&stage);
    assert_eq!(names(temp.path()), [STAGE]);
    rename(&stage, &folder, NAME).unwrap();
    stage.sync_all().unwrap();
    assert_eq!(names(temp.path()), [NAME]);
    assert_eq!(read(&temp.path().join(NAME)), (TEXT.to_vec(), id));
    // The handle still leads to it after the rename.
    stage.rewind().unwrap();
    let mut held = Vec::new();
    stage.read_to_end(&mut held).unwrap();
    assert_eq!((held.as_slice(), identity(&stage)), (TEXT, id));
}

/// Also under another spelling, and while another program holds the file.
#[test]
fn a_taken_name_is_refused_and_both_files_stay() {
    for (taken, locked) in [(NAME, false), ("ĐƠN HÀNG.TXT", false), (NAME, true)] {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join(taken);
        fs::write(&path, "theirs").unwrap();
        let theirs = read(&path);
        let lock = locked.then(|| {
            let mut open = OpenOptions::new();
            open.read(true).write(true).share_mode(0);
            open.open(&path).unwrap()
        });
        let folder = hold(temp.path());
        let stage = staged(&folder, STAGE, TEXT);
        let id = identity(&stage);
        let refused = rename(&stage, &folder, NAME);
        assert_eq!(refused, Err(STATUS_OBJECT_NAME_COLLISION), "{taken}");
        drop((lock, stage));
        assert_eq!(read(&path), theirs);
        assert_eq!(read(&temp.path().join(STAGE)), (TEXT.to_vec(), id));
        assert_eq!(names(temp.path()).len(), 2);
    }
}

#[test]
fn a_taken_temporary_name_is_never_opened() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(STAGE);
    fs::write(&path, "theirs").unwrap();
    let theirs = read(&path);
    let folder = hold(temp.path());
    let refused = create(&folder, STAGE).err();
    assert_eq!(refused, Some(STATUS_OBJECT_NAME_COLLISION));
    assert_eq!(read(&path), theirs);
}

#[test]
fn of_two_writers_one_wins_and_nothing_is_mixed() {
    for _ in 0..50 {
        let temp = tempfile::tempdir().unwrap();
        let start = Barrier::new(2);
        // All that can fail comes before the threads: a missing one would leave
        // the other at the barrier.
        let ready = |own: u8| {
            let folder = hold(temp.path());
            let stage = staged(&folder, &format!("stage-{own}"), &[own; 4096]);
            (folder, stage)
        };
        let (one, two) = (ready(b'a'), ready(b'b'));
        let finish = |(folder, stage): &(File, File)| {
            start.wait();
            rename(stage, folder, NAME)
        };
        let results = std::thread::scope(|scope| {
            let other = scope.spawn(|| finish(&two));
            [finish(&one), other.join().unwrap()]
        });
        drop((one, two));
        let winner = match results {
            [Ok(()), Err(STATUS_OBJECT_NAME_COLLISION)] => b'a',
            [Err(STATUS_OBJECT_NAME_COLLISION), Ok(())] => b'b',
            other => panic!("one must win and one must be refused: {other:?}"),
        };
        assert_eq!(read(&temp.path().join(NAME)).0, [winner; 4096]);
        assert_eq!(names(temp.path()).len(), 2);
    }
}

/// Ends the watcher also when the writer fails.
struct SetOnDrop<'a>(&'a AtomicBool);

impl Drop for SetOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Someone who looks at the final name all the time sees nothing or everything.
#[test]
fn a_part_never_has_the_final_name() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(NAME);
    let whole = vec![b'x'; 1024 * 1024];
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let watcher = scope.spawn(|| {
            let mut found = 0;
            while !done.load(Ordering::Acquire) {
                let mut open = OpenOptions::new();
                open.read(true)
                    .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE);
                if let Ok(file) = open.open(&path) {
                    assert_eq!(file.metadata().unwrap().len(), whole.len() as u64);
                    found += 1;
                }
            }
            found
        });
        let writing = SetOnDrop(&done);
        let folder = hold(temp.path());
        for round in 0..20 {
            // A new name each time, and the old file moves out of the way.
            let mut stage = create(&folder, STAGE).unwrap();
            for part in whole.chunks(64 * 1024) {
                stage.write_all(part).unwrap();
            }
            stage.sync_all().unwrap();
            rename(&stage, &folder, NAME).unwrap();
            std::thread::sleep(Duration::from_millis(5));
            rename(&stage, &folder, &format!("old-{round}")).unwrap();
        }
        drop(writing);
        assert!(watcher.join().unwrap() > 0);
    });
}

#[test]
fn while_the_handles_live_others_can_only_read() {
    let temp = tempfile::tempdir().unwrap();
    let inner = temp.path().join("inner");
    fs::create_dir(&inner).unwrap();
    let folder = hold(&inner);
    let stage = staged(&folder, STAGE, TEXT);
    let blocked = |path: &Path| {
        let sharing = |error: std::io::Error| {
            assert_eq!(error.raw_os_error(), Some(ERROR_SHARING_VIOLATION as i32));
        };
        sharing(OpenOptions::new().write(true).open(path).unwrap_err());
        sharing(fs::remove_file(path).unwrap_err());
        sharing(fs::rename(path, inner.join("other")).unwrap_err());
        assert_eq!(read(path).0, TEXT);
    };
    blocked(&inner.join(STAGE));
    rename(&stage, &folder, NAME).unwrap();
    blocked(&inner.join(NAME));
    // The handle of the folder alone keeps it from being moved away, so the name
    // keeps its meaning.
    drop(stage);
    let moved = fs::rename(&inner, temp.path().join("moved")).unwrap_err();
    assert_eq!(moved.raw_os_error(), Some(ERROR_SHARING_VIOLATION as i32));
    drop(folder);
    fs::rename(&inner, temp.path().join("moved")).unwrap();
}

/// The documented Win32 call with a held folder and one relative name. It may
/// work or fail here, but it must never put the file anywhere else or replace
/// one. The result is printed, because the choice of the call depends on it.
#[test]
fn the_win32_rename_does_the_same_or_nothing() {
    // Where the file would go if the call ignored the folder.
    let stray = Path::new(NAME);
    assert!(!stray.exists());
    for taken in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join(NAME);
        if taken {
            fs::write(&path, "theirs").unwrap();
        }
        let folder = hold(temp.path());
        let stage = staged(&folder, STAGE, TEXT);
        let (buffer, bytes) = request(&folder, NAME);
        // SAFETY: both handles and the filled buffer outlive this call.
        let good = unsafe {
            SetFileInformationByHandle(
                stage.as_raw_handle(),
                FileRenameInfo,
                buffer.as_ptr().cast(),
                bytes,
            )
        } != 0;
        let error = std::io::Error::last_os_error();
        drop(stage);
        // Past the capture of the test runner, which hides what a pass prints.
        writeln!(
            std::io::stderr(),
            "FileRenameInfo, taken={taken}: good={good}, last error {error}"
        )
        .unwrap();
        if stray.exists() {
            fs::remove_file(stray).unwrap();
            panic!("the file went to the current folder");
        }
        assert!(!(good && taken));
        if good {
            assert_eq!(names(temp.path()), [NAME]);
            assert_eq!(read(&path).0, TEXT);
        } else {
            assert_eq!(read(&temp.path().join(STAGE)).0, TEXT);
            assert_eq!(path.exists(), taken);
            assert!(!taken || read(&path).0 == b"theirs");
        }
    }
}

const ENDS: [&str; 5] = [
    "created",
    "part",
    "flushed",
    "renamed",
    "renamed and flushed",
];

/// The parent starts the child in a throwaway folder that has these two.
const TASK: &str = "end-at.txt";
const MADE: &str = "made";
const ENDED: i32 = 77;

/// Not a test of its own: the process that ends itself in the middle. Its parent
/// asks for it by name, in a folder with a task. Without one it does nothing.
#[test]
fn child_that_ends_in_the_middle() {
    let Ok(end) = fs::read_to_string(TASK) else {
        return;
    };
    let at = |point: &str| {
        if point == end {
            // No destructor of this test runs, and nothing is cleaned up.
            std::process::exit(ENDED);
        }
    };
    let folder = hold(Path::new(MADE));
    let mut stage = create(&folder, STAGE).unwrap();
    at("created");
    stage.write_all(&TEXT[..5]).unwrap();
    at("part");
    stage.write_all(&TEXT[5..]).unwrap();
    stage.sync_all().unwrap();
    at("flushed");
    rename(&stage, &folder, NAME).unwrap();
    at("renamed");
    stage.sync_all().unwrap();
    at("renamed and flushed");
}

/// The exit code, or a failure after a minute.
fn wait(mut child: Child) -> Option<i32> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        if let Some(status) = child.try_wait().unwrap() {
            return status.code();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    panic!("the child did not end");
}

/// The end of a process, not of the computer: the system still finishes what it
/// was given, so this proves nothing about a loss of power.
#[test]
fn a_writer_that_ends_leaves_a_temporary_file_or_the_whole_file() {
    for (index, end) in ENDS.into_iter().enumerate() {
        let temp = tempfile::tempdir().unwrap();
        let made = temp.path().join(MADE);
        fs::create_dir(&made).unwrap();
        fs::write(temp.path().join(TASK), end).unwrap();
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "child_that_ends_in_the_middle"])
            .current_dir(temp.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        assert_eq!(wait(child), Some(ENDED), "{end}");
        let expected: &[u8] = [&b""[..], &TEXT[..5], TEXT, TEXT, TEXT][index];
        let name = if index < 3 { STAGE } else { NAME };
        assert_eq!(names(&made), [name], "{end}");
        assert_eq!(read(&made.join(name)).0, expected, "{end}");
        // A later try does not touch what was left.
        let folder = hold(&made);
        let again = staged(&folder, "stage-2", b"again");
        let refused = STATUS_OBJECT_NAME_COLLISION;
        if index < 3 {
            assert_eq!(create(&folder, STAGE).err(), Some(refused));
        } else {
            assert_eq!(rename(&again, &folder, NAME), Err(refused));
        }
        assert_eq!(read(&made.join(name)).0, expected, "{end}");
    }
}
