//! Per-user presentation and local workflow history, outside the workflow. Only a compatible snapshot
//! may be edited. A stable sibling lock serializes cooperating Studio writers.
use super::run_presentation::PresentationPreference;
use super::*;
use crate::catalog::Msg;
use lensweft_publication::{Mode, PublicationError, publish};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
};
use tempfile::NamedTempFile;

#[path = "placement.rs"]
pub(crate) mod placement;

const LIMIT: u64 = 4096;
const FILE: &str = "ui-prefs.json";
const RUN_PRESENTATION: &str = "run_presentation";
const BACKUP: &str = "ui-prefs.invalid.bak";
type Legacy = (u8, (bool, i32), (bool, i32), Option<(bool, bool)>);
const DOCKS: [(Side, &str); 2] = [(Side::Left, "left"), (Side::Right, "right")];

fn set_appearance(data: &mut Value, dark: bool, comfortable: bool) {
    data["theme"] = if dark { "dark" } else { "light" }.into();
    data["density"] = if comfortable {
        "comfortable"
    } else {
        "compact"
    }
    .into();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Access {
    Writable,
    ReadOnly,
    Unsupported,
    Corrupt,
    Unavailable,
    Conflict,
    Failed,
    Uncertain,
    BackupFailed,
}

impl Access {
    pub(super) fn notice(self) -> Msg {
        match self {
            Self::Writable => Msg::PrefsWritable,
            Self::ReadOnly => Msg::PrefsReadOnly,
            Self::Unsupported => Msg::PrefsUnsupported,
            Self::Corrupt => Msg::PrefsCorrupt,
            Self::Unavailable => Msg::PrefsUnavailable,
            Self::Conflict => Msg::PrefsConflict,
            Self::Failed => Msg::PrefsFailed,
            Self::Uncertain => Msg::PrefsUncertain,
            Self::BackupFailed => Msg::PrefsBackupFailed,
        }
    }
}

pub(crate) struct Store {
    dir: PathBuf,
    #[cfg(test)]
    _temp: Option<tempfile::TempDir>,
    #[cfg(test)]
    writes: usize,
    baseline: Option<Vec<u8>>,
    data: Value,
    access: Access,
    pub(super) initial: Option<gpui::WindowBounds>,
}

fn read(path: &Path) -> Result<(Option<Vec<u8>>, bool), ()> {
    let meta = match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok((None, false)),
        result => result.map_err(|_| ())?,
    };
    if !meta.is_file() || meta.len() > LIMIT {
        return Err(());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|_| ())?;
    if bytes.len() as u64 > LIMIT {
        return Err(());
    }
    Ok((Some(bytes), meta.permissions().readonly()))
}

// Value keeps the last occurrence of duplicate keys. Count member separators
// outside strings in already validated JSON to catch a lossy round trip,
// including an ambiguous version or duplicate keys inside extensions.
fn members(bytes: &[u8]) -> usize {
    let mut quoted = false;
    let mut count = 0;
    let mut iter = bytes.iter();
    while let Some(b) = iter.next() {
        match b {
            b'\\' if quoted => {
                iter.next();
            }
            b'"' => quoted = !quoted,
            b':' if !quoted => count += 1,
            _ => (),
        }
    }
    count
}

// Normalize the draft tuple in memory. Keep compatible extensions on every save.
fn decode(bytes: &[u8]) -> Result<Value, Access> {
    use Access::{Corrupt, Unsupported};
    let mut data: Value = serde_json::from_slice(bytes).map_err(|_| Corrupt)?;
    if members(bytes) != members(&serde_json::to_vec(&data).map_err(|_| Corrupt)?) {
        return Err(Unsupported);
    }
    if data.is_array() {
        if data[0] != 1 || data.get(4).is_some() {
            return Err(Unsupported);
        }
        let (_, left, right, appearance): Legacy =
            serde_json::from_value(data).map_err(|_| Corrupt)?;
        data = json!({"version":1, "docks": {
            "left":{"open":left.0,"size":left.1},
            "right":{"open":right.0,"size":right.1}
        }});
        if let Some((dark, comfortable)) = appearance {
            set_appearance(&mut data, dark, comfortable);
        }
    }
    if data["version"] != 1 {
        return Err(Unsupported);
    }
    if data.get("docks").is_some_and(|d| !d.is_object()) {
        return Err(Corrupt);
    }
    for (side, key) in DOCKS {
        let Some(dock) = data["docks"].get(key) else {
            continue;
        };
        let (min, max, _) = side.range();
        if !dock.is_object()
            || dock.get("open").is_some_and(|v| !v.is_boolean())
            || dock.get("size").is_some_and(|v| {
                !v.as_i64()
                    .is_some_and(|n| (i64::from(min)..=i64::from(max)).contains(&n))
            })
        {
            return Err(Corrupt);
        }
    }
    if data
        .get("locale")
        .is_some_and(|value| value.as_str().and_then(Locale::from_code).is_none())
    {
        return Err(Corrupt);
    }
    for (key, allowed) in [
        ("theme", ["dark", "light"]),
        ("density", ["compact", "comfortable"]),
    ] {
        if data
            .get(key)
            .is_some_and(|v| !v.as_str().is_some_and(|s| allowed.contains(&s)))
        {
            return Err(Corrupt);
        }
    }
    if data.get(RUN_PRESENTATION).is_some_and(|v| {
        v.as_str()
            .and_then(PresentationPreference::from_key)
            .is_none()
    }) {
        // Preserve a newer executable's extension instead of erasing it
        // on an unrelated appearance or layout save.
        return Err(Unsupported);
    }
    if data.get("window").is_some() && placement::saved(&data).is_none() {
        return Err(Corrupt);
    }
    recents(&data)?;
    Ok(data)
}

pub(super) type Recents = Vec<(PathBuf, u64)>;

fn recents(data: &Value) -> Result<Recents, Access> {
    let Some(value) = data.get("recents") else {
        return Ok(Vec::new());
    };
    let entries: Recents = serde_json::from_value(value.clone()).map_err(|_| Access::Corrupt)?;
    if entries.len() > workflow_manager::RECENT_LIMIT
        || entries.iter().enumerate().any(|(i, (path, time))| {
            !path.is_absolute() || path.file_name().is_none()
                || path.to_string_lossy().contains('\0')
                || *time >= 253_402_300_800_000_000 // year 10000 in Unix microseconds
                || entries[..i].iter().any(|(other, stamp)| other == path || stamp < time)
        })
    {
        return Err(Access::Corrupt);
    }
    Ok(entries)
}

pub(super) enum RecentEdit<'a> {
    Visit(&'a Path, u64, Option<&'a Path>),
    Forget(&'a [PathBuf]),
}

impl RecentEdit<'_> {
    pub(super) fn apply(&self, entries: &mut Recents) {
        match self {
            Self::Visit(path, time, relocated_from) => {
                let newest = entries
                    .iter()
                    .find(|(p, _)| p == path)
                    .map_or(*time, |(_, old)| (*old).max(*time));
                entries.retain(|(p, _)| p != path && Some(p.as_path()) != *relocated_from);
                entries.insert(0, (path.to_path_buf(), newest));
                entries.sort_by_key(|(_, t)| std::cmp::Reverse(*t));
                entries.truncate(workflow_manager::RECENT_LIMIT);
            }
            Self::Forget(paths) => entries.retain(|(p, _)| !paths.contains(p)),
        }
    }
}

impl Store {
    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn read_step_dir(&self) -> PathBuf {
        self.dir.join("read-steps")
    }

    #[cfg(not(test))]
    pub(crate) fn local() -> Result<Self, ()> {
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

    #[cfg(test)]
    pub(crate) fn local() -> Result<Self, ()> {
        let mut builder = tempfile::Builder::new();
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let temp = builder.prefix("lensweft-test-").tempdir().unwrap();
        let mut store = Self::load(temp.path().join("Lensweft"))?;
        store._temp = Some(temp);
        Ok(store)
    }

    pub(super) fn load(dir: PathBuf) -> Result<Self, ()> {
        match dir.symlink_metadata() {
            Ok(meta) if meta.is_dir() => (),
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            _ => return Err(()),
        }
        let (baseline, readonly) = read(&dir.join(FILE))?;
        let (data, access) = match baseline.as_deref().map(decode).transpose() {
            Ok(data) => (
                data.unwrap_or_else(|| json!({"version":1})),
                if readonly {
                    Access::ReadOnly
                } else {
                    Access::Writable
                },
            ),
            Err(Access::Corrupt) if readonly => (Value::Null, Access::Unavailable),
            Err(reason) => (Value::Null, reason),
        };
        Ok(Self {
            dir,
            baseline,
            data,
            access,
            initial: None,
            #[cfg(test)]
            _temp: None,
            #[cfg(test)]
            writes: 0,
        })
    }

    fn restore(&self, studio: &mut Studio, cx: &mut App) {
        if let Ok(entries) = recents(&self.data) {
            studio.install_recents(entries);
        }
        for (side, key) in DOCKS {
            let pref = &mut studio.workbench.prefs[side as usize];
            if let Some(value) = self.data["docks"][key]["open"].as_bool() {
                pref.open = value;
            }
            if let Some(value) = self.data["docks"][key]["size"].as_i64() {
                pref.size = value as i32;
            }
        }
        studio.locale = self.data["locale"]
            .as_str()
            .and_then(Locale::from_code)
            .unwrap_or_default();
        if let Some(density) = self.data["density"].as_str() {
            studio.comfortable = density == "comfortable";
        }
        if let Some(theme) = self.data["theme"].as_str() {
            studio.apply_theme(theme == "dark", cx);
        }
    }

    fn save(&mut self, state: &State) -> Result<(), Access> {
        self.save_with(state, |stage, bytes| stage.write_all(bytes))
    }

    fn save_with(
        &mut self,
        state: &State,
        write: impl FnOnce(&mut NamedTempFile, &[u8]) -> std::io::Result<()>,
    ) -> Result<(), Access> {
        if self.access != Access::Writable {
            return Err(self.access);
        }
        for (side, key) in DOCKS {
            self.data["docks"][key]["open"] = state.pref(side).open.into();
            self.data["docks"][key]["size"] = state.pref(side).size.into();
        }
        self.commit(self.data.clone(), write)
    }

    fn run_presentation(&self) -> PresentationPreference {
        if !matches!(self.access, Access::Writable | Access::ReadOnly) {
            return PresentationPreference::Ask;
        }
        self.data[RUN_PRESENTATION]
            .as_str()
            .and_then(PresentationPreference::from_key)
            .unwrap_or_default()
    }

    fn save_run_presentation(&mut self, value: PresentationPreference) -> Result<(), Access> {
        if self.access != Access::Writable {
            return Err(self.access);
        }
        let mut next = self.data.clone();
        next[RUN_PRESENTATION] = value.key().into();
        self.commit(next, |stage, bytes| stage.write_all(bytes))
    }

    fn saved_float(&self) -> Option<crate::floating_controller::Remembered> {
        if !matches!(self.access, Access::Writable | Access::ReadOnly) {
            return None;
        }
        let value = &self.data["floating_controller"];
        let monitor = value["monitor"].as_str()?;
        if monitor.len() != 36
            || !monitor.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            })
        {
            return None;
        }
        let relative = [value["x"].as_f64()? as f32, value["y"].as_f64()? as f32];
        relative.iter().all(|r| (0. ..=1.).contains(r)).then(|| {
            crate::floating_controller::Remembered {
                monitor: monitor.into(),
                relative,
            }
        })
    }

    fn save_float(
        &mut self,
        position: crate::floating_controller::Remembered,
    ) -> Result<(), Access> {
        if self.access != Access::Writable {
            return Err(self.access);
        }
        if self.saved_float().as_ref() == Some(&position) {
            return Ok(());
        }
        let mut next = self.data.clone();
        next["floating_controller"] = json!({
            "monitor": position.monitor, "x": position.relative[0], "y": position.relative[1],
        });
        self.commit(next, |stage, bytes| stage.write_all(bytes))
    }

    fn reset(&mut self) -> Result<(), Access> {
        if self.access != Access::Corrupt {
            return Err(self.access);
        }
        self.commit(json!({"version":1}), |stage, bytes| stage.write_all(bytes))
    }

    fn commit(
        &mut self,
        mut data: Value,
        write: impl FnOnce(&mut NamedTempFile, &[u8]) -> std::io::Result<()>,
    ) -> Result<(), Access> {
        let _lock = self.writer_lock()?;
        // A visit from another window must not disable layout persistence.
        // Rebase only the recents field, never a conflicting preference.
        if self.access == Access::Writable
            && let Ok(latest) = Self::load(self.dir.clone())
            && latest.access == Access::Writable
            && latest.baseline != self.baseline
            && let Some(history) = latest.data.get("recents")
        {
            let mut previous = self
                .baseline
                .as_deref()
                .map(decode)
                .transpose()?
                .unwrap_or_else(|| json!({"version":1}));
            if previous.get("recents") != Some(history) {
                previous["recents"] = history.clone();
                if previous == latest.data {
                    data["recents"] = history.clone();
                    self.baseline = latest.baseline;
                    self.data["recents"] = history.clone();
                }
            }
        }
        self.commit_locked(data, write)
    }

    fn writer_lock(&self) -> Result<File, Access> {
        use Access::{Conflict, Failed};
        fs::create_dir_all(&self.dir).map_err(|_| Failed)?;
        if !self.dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err(Failed);
        }
        let lock_path = self.dir.join("ui-prefs.lock");
        if lock_path.symlink_metadata().is_ok_and(|m| !m.is_file()) {
            return Err(Failed);
        }
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)
            .map_err(|_| Failed)?;
        lock.try_lock().map_err(|_| Conflict)?;
        Ok(lock)
    }

    // Apply only the user's operation to the latest snapshot while holding
    // the same lock as layout saves. Never replay a stale window's list.
    pub(super) fn edit_recents(&mut self, edit: &RecentEdit<'_>) -> Result<Recents, Access> {
        if self.access != Access::Writable {
            return Err(self.access);
        }
        // A competing publication holds the lock through file and directory
        // sync. Back off between attempts and report persistent contention.
        let mut lock = self.writer_lock();
        for delay in [1, 2, 4, 8, 16, 32, 64, 128] {
            if !matches!(lock, Err(Access::Conflict)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(delay));
            lock = self.writer_lock();
        }
        let _lock = lock?;
        let mut latest = Self::load(self.dir.clone()).map_err(|_| Access::Unavailable)?;
        if latest.access != Access::Writable {
            return Err(latest.access);
        }
        let mut entries = recents(&latest.data)?;
        edit.apply(&mut entries);
        let mut data = latest.data.clone();
        data["recents"] = serde_json::to_value(&entries).map_err(|_| Access::Failed)?;
        recents(&data).map_err(|_| Access::Failed)?;
        let mut comparable = self.data.clone();
        if let Some(history) = latest.data.get("recents") {
            comparable["recents"] = history.clone();
        }
        let unchanged = comparable == latest.data;
        latest.commit_locked(data, |stage, bytes| stage.write_all(bytes))?;
        // Keep optimistic conflict detection for unrelated preference edits.
        if unchanged {
            self.baseline = latest.baseline;
            self.data = latest.data;
        }
        Ok(entries)
    }

    fn commit_locked(
        &mut self,
        data: Value,
        write: impl FnOnce(&mut NamedTempFile, &[u8]) -> std::io::Result<()>,
    ) -> Result<(), Access> {
        use Access::{BackupFailed, Conflict, Failed};
        let bytes = serde_json::to_vec(&data).map_err(|_| Failed)?;
        if bytes.len() as u64 > LIMIT {
            return Err(Failed);
        }
        let path = self.dir.join(FILE);
        let check = || {
            let (current, readonly) = read(&path).map_err(|_| Failed)?;
            if current != self.baseline {
                return Err(Conflict);
            }
            if readonly {
                return Err(Access::ReadOnly);
            }
            Ok(())
        };
        check()?;
        if self.access == Access::Corrupt {
            let original = self.baseline.as_deref().ok_or(BackupFailed)?;
            let mut backup = NamedTempFile::new_in(&self.dir).map_err(|_| BackupFailed)?;
            backup.write_all(original).map_err(|_| BackupFailed)?;
            publish(backup, &self.dir.join(BACKUP), Mode::CreateNew).map_err(|_| BackupFailed)?;
        }
        let mode = if self.baseline.is_some() {
            Mode::Replace
        } else {
            Mode::CreateNew
        };
        let mut stage = NamedTempFile::new_in(&self.dir).map_err(|_| Failed)?;
        write(&mut stage, &bytes).map_err(|_| Failed)?;
        check()?;
        publish(stage, &path, mode).map_err(|err| match err {
            PublicationError::VisibleDurabilityUncertain(_) => Access::Uncertain,
            PublicationError::BeforePublication(_) => Failed,
        })?;
        #[cfg(test)]
        {
            self.writes += 1;
        }
        self.baseline = Some(bytes);
        self.data = data;
        self.access = Access::Writable;
        Ok(())
    }
}

impl Studio {
    pub(super) fn run_presentation_preference(&self) -> PresentationPreference {
        self.preferences
            .as_ref()
            .map(Store::run_presentation)
            .unwrap_or_default()
    }

    pub(super) fn save_run_presentation(&mut self, value: PresentationPreference) {
        if self.run_presentation_preference() == value {
            return;
        }
        let result = self
            .preferences
            .as_mut()
            .ok_or(Access::Unavailable)
            .and_then(|s| {
                s.save_run_presentation(value).inspect_err(|reason| {
                    s.access = *reason;
                })
            });
        if let Err(reason) = result {
            self.set_notice(reason.notice(), true);
        }
    }

    pub(super) fn preference_access(&self) -> Access {
        self.preferences
            .as_ref()
            .map_or(Access::Unavailable, |s| s.access)
    }

    pub(super) fn attach_preferences(&mut self, source: Result<Store, ()>, cx: &mut App) {
        self.preferences = source.ok().inspect(|store| store.restore(self, cx));
        let access = self.preference_access();
        if access != Access::Writable {
            self.set_notice(access.notice(), true);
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
        let Some(store) = &mut self.preferences else {
            return;
        };
        if store.access != Access::Writable {
            return;
        }
        if appearance {
            store.data["locale"] = self.locale.code().into();
            set_appearance(&mut store.data, self.dark, self.comfortable);
        }
        if let Err(reason) = store.save(&self.workbench) {
            store.access = reason;
            self.set_notice(reason.notice(), true);
        }
    }

    pub(super) fn floating_placement(&self) -> Option<crate::floating_controller::Remembered> {
        self.preferences.as_ref()?.saved_float()
    }

    pub(super) fn save_floating_placement(
        &mut self,
        position: crate::floating_controller::Remembered,
    ) {
        let Some(store) = &mut self.preferences else {
            return;
        };
        if let Err(reason) = store.save_float(position) {
            store.access = reason;
            self.set_notice(reason.notice(), true);
        }
    }

    pub(super) fn reset_preferences(&mut self, window: &Window, cx: &mut App) {
        let Some(store) = &mut self.preferences else {
            return;
        };
        if store.access != Access::Corrupt {
            return;
        }
        if let Err(reason) = store.reset() {
            store.access = reason;
            self.set_notice(reason.notice(), true);
            return;
        }
        self.install_recents(Vec::new());
        self.workbench.prefs = State::default().prefs;
        self.comfortable = false;
        self.locale = Locale::En;
        self.apply_theme(
            matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
            cx,
        );
        self.set_notice(Msg::PrefsReset, false);
    }
}

#[cfg(test)]
#[path = "preferences_test.rs"]
mod tests;
