//! A temporary folder of synthetic files, and the user's choices in it.
use lensweft_runtime::{
    folder::SelectedFolder, limits::MAX_TABLE_FILE_BYTES, ReadError, SelectedFile,
};
use lensweft_wait::{Deadline, StopSignal};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

pub struct Folder {
    _temp: tempfile::TempDir,
    pub root: PathBuf,
}

impl Folder {
    pub fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        Self { _temp: temp, root }
    }

    pub fn file(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.root.join(name);
        fs::write(&path, bytes).unwrap();
        plain(&path)
    }

    pub fn folder(&self, name: &str) -> String {
        let path = self.root.join(name);
        fs::create_dir(&path).unwrap();
        plain(&path)
    }

    pub fn path(&self, name: &str) -> String {
        plain(&self.root.join(name))
    }
}

pub fn plain(path: &Path) -> String {
    path.to_str().unwrap().trim_start_matches(r"\\?\").into()
}

fn soon() -> Deadline {
    Deadline::after(Duration::from_secs(20)).unwrap()
}

pub fn pick(path: &str) -> Result<SelectedFile, ReadError> {
    SelectedFile::hold_up_to(
        path.into(),
        MAX_TABLE_FILE_BYTES as u64,
        Arc::new(StopSignal::default().control()),
        soon(),
    )
}

pub fn pick_any_size(path: &str) -> SelectedFile {
    let control = Arc::new(StopSignal::default().control());
    SelectedFile::hold_up_to(path.into(), u64::MAX, control, soon()).unwrap()
}

pub fn pick_folder(path: &str) -> Result<SelectedFolder, ReadError> {
    SelectedFolder::hold(path.into(), &StopSignal::default().control(), soon())
}

pub fn pick_parent(path: &str) -> Result<(SelectedFolder, String), ReadError> {
    SelectedFolder::hold_parent(path, &StopSignal::default().control(), soon())
        .map(|(folder, name)| (folder, name.to_owned()))
}
