//! Review: another program changes a file of several pieces of 64 KiB at every
//! point of its read. The run has the old content or a refusal, never a mix.
#![cfg(target_os = "linux")]
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/folder.rs"]
mod folder;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use folder::*;
use lensweft_runtime::{file_grants::FileGrants, runtime_v1::*, ReadError};
use std::{cell::Cell, fs, io::Write as _, time::Duration};
use tables::*;

const SIZE: usize = 200_000;

fn change(how: &str, path: &str) {
    // Past the clock step of the file system.
    std::thread::sleep(Duration::from_millis(5));
    let file = || fs::File::options().write(true).open(path).unwrap();
    match how {
        "append" => {
            let mut file = fs::File::options().append(true).open(path).unwrap();
            file.write_all(b"y").unwrap();
        }
        "truncate" => file().set_len(SIZE as u64 - 1).unwrap(),
        "rewrite" => {
            use std::os::unix::fs::FileExt;
            file().write_all_at(b"y", SIZE as u64 - 1).unwrap();
        }
        _ => {
            let other = format!("{path}.new");
            fs::write(&other, vec![b'y'; SIZE]).unwrap();
            fs::rename(other, path).unwrap();
        }
    }
}

#[test]
fn a_large_file_that_changes_at_any_point_of_its_read_is_never_mixed() {
    let old = vec![b'x'; SIZE];
    let wire = wire(
        &[("out", "DataTable", "output")],
        vec![read("read", "asked", "out")],
    );
    let node = id("read");
    let asked = FileRead {
        calls: &[],
        node: &node,
        path: "asked",
    };
    for how in ["append", "truncate", "rewrite", "replace"] {
        let (mut refused, mut points) = (0, 0);
        for at in 1.. {
            let folder = Folder::new();
            let path = folder.file("a.csv", &old);
            let mut grants = FileGrants::for_run(run_key(&wire));
            grants.grant(node.clone(), "asked".into(), pick(&path).unwrap());
            let seen = Cell::new(0);
            let result = grants.content(asked, SIZE * 2, &|| {
                seen.set(seen.get() + 1);
                if seen.get() == at {
                    change(how, &path);
                }
                Ok(())
            });
            if seen.get() < at {
                assert!(result.is_ok());
                break;
            }
            points += 1;
            match result {
                Ok(bytes) => assert!(bytes == old, "{how} at check {at}"),
                Err(error) => {
                    refused += 1;
                    // Another file under the same name fails the check of the path.
                    let named = [ReadError::Changed, ReadError::UnverifiedPath];
                    assert!(named.contains(&error), "{how} at check {at}: {error:?}");
                }
            }
            // Changed by now in any case: no later read of this run succeeds.
            let again = grants.content(asked, SIZE * 2, &|| Ok(()));
            assert!(again.is_err(), "{how} at check {at}");
        }
        println!("{how}: refused at {refused} of {points} points");
        assert!(refused > 10, "{how}");
    }
}
