//! Local presentation only. A stable sibling lock serializes cooperating Studio
//! writers across replacement. Compare the exact startup/last published bytes
//! under that lock, including absence, before publishing a new snapshot.
use super::*;
use crate::workbench::Pref;
use lensweft_publication::{Mode, publish};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
};
use tempfile::NamedTempFile;

const LIMIT: u64 = 1024;
const FILE: &str = "ui-prefs.json";

// Fixed arity also rejects extra fields and avoids duplicate JSON keys.
// [version, left, right, optional explicit appearance]
type Snapshot = (u8, (bool, i32), (bool, i32), Option<(bool, bool)>);

pub(super) struct Store {
    dir: PathBuf,
    #[cfg(test)]
    _temp: Option<tempfile::TempDir>,
    #[cfg(test)]
    writes: usize,
    baseline: Option<Vec<u8>>,
    appearance: Option<(bool, bool)>,
}

fn read(path: &Path) -> Result<Option<Vec<u8>>, ()> {
    let meta = match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        result => result.map_err(|_| ())?,
    };
    if !meta.is_file() || meta.len() > LIMIT || meta.permissions().readonly() {
        return Err(());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|_| ())?;
    if bytes.len() as u64 > LIMIT {
        return Err(());
    }
    Ok(Some(bytes))
}

impl Store {
    #[cfg(not(test))]
    fn local() -> Result<Self, ()> {
        #[cfg(windows)]
        let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        #[cfg(not(windows))]
        let base = std::env::var_os("XDG_DATA_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")));
        let base = base.filter(|p| p.is_absolute()).ok_or(())?;
        #[cfg(windows)]
        if !matches!(base.components().next(), Some(std::path::Component::Prefix(p))
            if matches!(p.kind(), std::path::Prefix::Disk(_)))
        {
            return Err(());
        }
        Self::load(base.join("Lensweft"))
    }

    fn load(dir: PathBuf) -> Result<Self, ()> {
        match dir.symlink_metadata() {
            Ok(meta) if meta.is_dir() => (),
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            _ => return Err(()),
        }
        let baseline = read(&dir.join(FILE))?;
        Ok(Self {
            dir,
            baseline,
            appearance: None,
            #[cfg(test)]
            _temp: None,
            #[cfg(test)]
            writes: 0,
        })
    }

    fn restore(&mut self, studio: &mut Studio, cx: &mut App) -> Result<(), ()> {
        let Some(bytes) = &self.baseline else {
            return Ok(());
        };
        let (1, left, right, appearance): Snapshot =
            serde_json::from_slice(bytes).map_err(|_| ())?
        else {
            return Err(());
        };
        for (side, (_, size)) in [(Side::Left, left), (Side::Right, right)] {
            let (min, max, _) = side.range();
            if !(min..=max).contains(&size) {
                return Err(());
            }
        }
        for (side, (open, size)) in [(Side::Left, left), (Side::Right, right)] {
            studio.workbench.prefs[side as usize] = Pref { open, size };
        }
        self.appearance = appearance;
        if let Some((dark, comfortable)) = appearance {
            studio.comfortable = comfortable;
            studio.apply_theme(dark, cx);
        }
        Ok(())
    }

    fn save(&mut self, state: &State) -> Result<(), ()> {
        self.save_with(state, |stage, bytes| stage.write_all(bytes))
    }

    fn save_with(
        &mut self,
        state: &State,
        write: impl FnOnce(&mut NamedTempFile, &[u8]) -> std::io::Result<()>,
    ) -> Result<(), ()> {
        let dock = |side| {
            let p = state.pref(side);
            (p.open, p.size)
        };
        let data: Snapshot = (1, dock(Side::Left), dock(Side::Right), self.appearance);
        let bytes = serde_json::to_vec(&data).map_err(|_| ())?;
        fs::create_dir_all(&self.dir).map_err(|_| ())?;
        if !self.dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err(());
        }
        let lock_path = self.dir.join("ui-prefs.lock");
        if lock_path.symlink_metadata().is_ok_and(|m| !m.is_file()) {
            return Err(());
        }
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)
            .map_err(|_| ())?;
        lock.try_lock().map_err(|_| ())?;
        let path = self.dir.join(FILE);
        if read(&path)? != self.baseline {
            return Err(());
        }
        let mode = if self.baseline.is_some() {
            Mode::Replace
        } else {
            Mode::CreateNew
        };
        let mut stage = NamedTempFile::new_in(&self.dir).map_err(|_| ())?;
        write(&mut stage, &bytes).map_err(|_| ())?;
        publish(stage, &path, mode).map_err(|_| ())?;
        #[cfg(test)]
        {
            self.writes += 1;
        }
        self.baseline = Some(bytes);
        Ok(())
    }
}

impl Studio {
    pub(super) fn restore_preferences(&mut self, cx: &mut App) {
        #[cfg(not(test))]
        let source = Store::local();
        #[cfg(test)]
        let source = {
            let temp = tempfile::tempdir().unwrap();
            Store::load(temp.path().join("Lensweft")).map(|mut store| {
                store._temp = Some(temp);
                store
            })
        };
        self.attach_preferences(source, cx);
    }

    fn attach_preferences(&mut self, source: Result<Store, ()>, cx: &mut App) {
        self.preferences = source
            .and_then(|mut store| {
                store.restore(self, cx)?;
                Ok(store)
            })
            .ok();
        if self.preferences.is_none() {
            self.set_status(
                self.locale.label([
                    "Cannot load local preferences. Using session defaults.",
                    "Không thể đọc tùy chọn cục bộ. Dùng mặc định cho phiên này.",
                ]),
                true,
            );
        }
    }

    pub(super) fn accept_layout(&mut self, next: State) {
        let changed = next.persisted != self.workbench.persisted;
        self.workbench = next;
        if changed {
            self.save_preferences(false);
        }
    }

    pub(super) fn save_preferences(&mut self, appearance: bool) {
        if let Some(store) = &mut self.preferences {
            if appearance {
                store.appearance = Some((self.dark, self.comfortable));
            }
            if store.save(&self.workbench).is_ok() {
                return;
            }
            // Even a post-publication flush failure needs a fresh read.
            self.preferences = None;
        }
        self.set_status(
            self.locale.label([
                "Local preferences save unconfirmed. Reopen Studio to reload.",
                "Chưa xác nhận lưu tùy chọn cục bộ. Mở lại Studio để tải lại.",
            ]),
            true,
        );
    }
}

#[cfg(test)]
#[path = "preferences_test.rs"]
mod tests;
