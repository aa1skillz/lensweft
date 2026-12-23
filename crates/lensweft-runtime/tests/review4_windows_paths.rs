//! Review of the Windows path rules. Only a real Windows system can answer
//! these: every other spelling of a name, links, and files held elsewhere.
#![cfg(windows)]
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/folder.rs"]
mod folder;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use folder::*;
use lensweft_runtime::{file_grants::FileGrants, runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use serde_json::json;
use std::{
    collections::HashMap,
    fs,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::OpenOptionsExt,
    },
    process::Command,
};
use tables::*;
use windows_sys::Win32::Storage::FileSystem::{GetShortPathNameW, FILE_SHARE_READ};

fn run(wire: &[u8], files: &dyn FileHost) -> RunReport {
    Run {
        wire,
        columns: &[],
        files,
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report()
}

fn read_text(path: &str) -> Vec<u8> {
    wire(
        &[("out", "Text", "output")],
        vec![read_from(
            "read",
            "file.read_text",
            literal("FilePath", json!(path)),
            "out",
        )],
    )
}

/// A step whose path the workflow computes, allowed only inside `folder`.
fn read_inside(folder: &str, path: &str) -> RunReport {
    let wire = wire(
        &[("path", "Text", "local"), ("out", "Text", "output")],
        vec![
            step(
                "set",
                // Passes the text on unchanged. Trim would repair a trailing space.
                "var.set",
                json!({"value":literal("Text", json!(path))}),
                json!({"value":"path"}),
            ),
            read_from("read", "file.read_text", from("path"), "out"),
        ],
    );
    let mut grants = FileGrants::for_run(run_key(&wire));
    grants.grant_inside(id("read"), pick_folder(folder).unwrap());
    run(&wire, &grants)
}

fn short(path: &str) -> String {
    let wide: Vec<u16> = std::ffi::OsStr::new(path)
        .encode_wide()
        .chain([0])
        .collect();
    let mut buffer = [0; 1024];
    // SAFETY: the name ends with NUL and the buffer has the given length.
    let n = unsafe { GetShortPathNameW(wide.as_ptr(), buffer.as_mut_ptr(), 1024) } as usize;
    std::ffi::OsString::from_wide(&buffer[..n])
        .into_string()
        .unwrap()
}

fn junction(link: &str, target: &str) {
    let made = Command::new("cmd")
        .args(["/C", "mklink", "/J", link, target])
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
}

/// Every other way to write the name of an existing file.
fn other_spellings(root: &str, name: &str) -> Vec<String> {
    let path = format!(r"{root}\{name}");
    let share = path.replacen(':', "$", 1);
    let mut all = vec![
        path.to_uppercase(),
        path.replace('\\', "/"),
        format!(r"\\?\{path}"),
        format!(r"\\.\{path}"),
        format!(r"\??\{path}"),
        format!(r"\\localhost\{share}"),
        format!(r"\\?\UNC\localhost\{share}"),
        format!("{path}::$DATA"),
        format!("{path}:hidden"),
        format!("{path}."),
        format!("{path} "),
        format!(r"{root}\.\{name}"),
        format!(r"{root}\\{name}"),
        format!(r"{root}\sub\..\{name}"),
        format!(r"{root}\{name}\"),
    ];
    let shorter = short(&path);
    if shorter == path {
        println!("no 8.3 names on this volume");
    } else {
        all.push(shorter);
    }
    all
}

#[test]
fn only_the_exact_name_of_a_file_can_be_chosen_or_computed() {
    let folder = Folder::new();
    folder.folder("sub");
    let name = "Quarterly results.txt";
    let path = folder.file(name, b"text");
    fs::write(format!("{path}:hidden"), b"hidden").unwrap();
    let root = plain(&folder.root);
    assert_eq!(read_inside(&root, &path).terminal, Terminal::Succeeded);
    for other in other_spellings(&root, name) {
        assert_eq!(
            pick(&other).err(),
            Some(ReadError::UnverifiedPath),
            "{other}"
        );
        let report = read_inside(&root, &other);
        assert!(
            matches!(report.terminal, Terminal::Failed(Failure::File(_))),
            "{other}: {:?}",
            report.terminal
        );
        assert!(report.outputs.is_empty(), "{other}");
    }
}

#[test]
fn a_device_name_is_never_opened() {
    let folder = Folder::new();
    let root = plain(&folder.root);
    for name in [
        "CON", "nul", "NUL.txt", "aux.csv", "PRN", "COM1", "com1.txt", "LPT9", "COM¹", "NUL .txt",
        "CONIN$", "CONOUT$",
    ] {
        let path = format!(r"{root}\{name}");
        assert_eq!(pick(&path).err(), Some(ReadError::UnverifiedPath), "{name}");
        let report = read_inside(&root, &path);
        assert!(
            matches!(report.terminal, Terminal::Failed(Failure::File(_))),
            "{name}: {:?}",
            report.terminal
        );
    }
}

#[test]
fn a_junction_or_hard_link_never_leads_out_of_the_folder() {
    let folder = Folder::new();
    let granted = folder.folder("granted");
    let private = folder.folder("private");
    let secret = folder.file("private/secret.txt", b"private");
    junction(&format!(r"{granted}\link"), &private);
    fs::hard_link(&secret, format!(r"{granted}\hard.txt")).unwrap();
    for path in [
        format!(r"{granted}\link\secret.txt"),
        format!(r"{granted}\hard.txt"),
    ] {
        assert_eq!(pick(&path).err(), Some(ReadError::UnverifiedPath), "{path}");
        let report = read_inside(&granted, &path);
        assert_eq!(
            report.terminal,
            Terminal::Failed(Failure::File(ReadError::UnverifiedPath)),
            "{path}"
        );
    }
    assert_eq!(
        pick_folder(&format!(r"{granted}\link")).err(),
        Some(ReadError::UnverifiedPath)
    );
}

#[test]
fn a_file_changed_or_replaced_after_the_choice_is_not_read() {
    let folder = Folder::new();
    for replace in [false, true] {
        let path = folder.file("chosen.txt", b"first");
        let wire = read_text(&path);
        let mut grants = FileGrants::for_run(run_key(&wire));
        grants.grant(id("read"), path.clone(), pick(&path).unwrap());
        std::thread::sleep(std::time::Duration::from_millis(30));
        if replace {
            fs::rename(&path, folder.path("aside.txt")).unwrap();
        }
        fs::write(&path, b"other").unwrap();
        let report = run(&wire, &grants);
        assert!(
            matches!(report.terminal, Terminal::Failed(Failure::File(_))),
            "replace={replace}: {:?}",
            report.terminal
        );
        assert!(report.outputs.is_empty());
    }
}

/// `walk` promises this for every folder whose handle a run holds, and
/// `acquire_in`, `presence` and `folder_path` go by name because of it.
#[test]
fn a_held_folder_cannot_be_renamed() {
    let folder = Folder::new();
    let granted = folder.folder("granted");
    let held = pick_folder(&granted).unwrap();
    let renamed = fs::rename(&granted, folder.path("aside"));
    assert!(
        renamed.is_err(),
        "another program renamed the folder that a run holds"
    );
    drop(held);
}

/// A workbook that is open in Excel is the most usual case. The user must not
/// be told that the path is a link or a network path.
#[test]
fn a_file_open_for_writing_elsewhere_has_its_own_reason() {
    let folder = Folder::new();
    let path = folder.file("open.txt", b"text");
    let _elsewhere = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(FILE_SHARE_READ)
        .open(&path)
        .unwrap();
    let wire = read_text(&path);
    let mut grants = FileGrants::for_run(run_key(&wire));
    grants.grant(id("read"), path.clone(), pick(&path).unwrap());
    let report = run(&wire, &grants);
    assert_ne!(
        report.terminal,
        Terminal::Failed(Failure::File(ReadError::UnverifiedPath))
    );
}
