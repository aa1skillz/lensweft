// Shared by the review tests of large files: a host that keeps what it gave,
// as the real grants do, and the memory of this process.
use lensweft_runtime::{runtime_v1::*, ReadError};
use std::cell::RefCell;

pub struct Keeping<'a> {
    files: Vec<(&'a str, &'a [u8])>,
    kept: RefCell<Vec<Vec<u8>>>,
}

impl<'a> Keeping<'a> {
    pub fn new(files: Vec<(&'a str, &'a [u8])>) -> Self {
        Self {
            files,
            kept: RefCell::default(),
        }
    }
}

impl FileHost for Keeping<'_> {
    fn grants(&self, _: &RunKey, claim: FileClaim<'_>) -> bool {
        self.files.iter().any(|(path, _)| Some(*path) == claim.path)
    }

    fn content(
        &self,
        read: FileRead<'_>,
        limit: usize,
        check: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError> {
        check()?;
        let file = self.files.iter().find(|(path, _)| *path == read.path);
        let bytes = file.ok_or(ReadError::Denied)?.1;
        if bytes.len() > limit {
            return Err(ReadError::TooLarge);
        }
        self.kept.borrow_mut().push(bytes.to_vec());
        Ok(bytes.to_vec())
    }
}

/// Resident memory of this process in MiB: now, or the most since `reset_peak`.
pub fn memory(field: &str) -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|line| line.starts_with(field)).unwrap();
    let kib: u64 = line.split_whitespace().nth(1).unwrap().parse().unwrap();
    kib / 1024
}

pub fn reset_peak() {
    std::fs::write("/proc/self/clear_refs", "5").unwrap();
}
