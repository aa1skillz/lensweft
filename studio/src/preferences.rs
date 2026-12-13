//! Per-user presentation, outside the workflow. Only a compatible snapshot
//! may be edited. A stable sibling lock serializes cooperating Studio writers.
use super::*;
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
    pub(super) fn notice(self, locale: Locale) -> &'static str {
        locale.label(match self {
            Self::Writable => [
                "Changes are saved on this device.",
                "Thay đổi được lưu trên máy này.",
            ],
            Self::ReadOnly => [
                "Preferences are read-only. Changes apply to this session only.",
                "Tùy chọn chỉ đọc. Thay đổi chỉ áp dụng cho phiên này.",
            ],
            Self::Unsupported => [
                "Unsupported preferences version. Using session defaults.",
                "Phiên bản tùy chọn chưa hỗ trợ. Dùng mặc định cho phiên này.",
            ],
            Self::Corrupt => [
                "Invalid preferences. Using defaults. Original file preserved.",
                "Tùy chọn không hợp lệ. Dùng mặc định và giữ nguyên tệp gốc.",
            ],
            Self::Unavailable => [
                "Cannot read preferences. Local saving disabled.",
                "Không thể đọc tùy chọn. Đã tắt lưu cục bộ.",
            ],
            Self::Conflict => [
                "Preferences changed or locked. No further saves this session.",
                "Tùy chọn đã thay đổi hoặc bị khóa. Dừng lưu trong phiên này.",
            ],
            Self::Failed => [
                "Could not save preferences. No further saves this session.",
                "Không thể lưu tùy chọn. Dừng lưu trong phiên này.",
            ],
            Self::Uncertain => [
                "Preferences published but disk flush unconfirmed. Saving disabled.",
                "Đã ghi tùy chọn nhưng chưa xác nhận lưu bền vững. Đã tắt lưu.",
            ],
            Self::BackupFailed => [
                "Backup unavailable or already exists. Original file preserved.",
                "Không tạo được bản sao hoặc bản sao đã tồn tại. Giữ nguyên tệp gốc.",
            ],
        })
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
    for (key, allowed) in [
        ("locale", ["en", "vi"]),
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
    if data.get("window").is_some() && placement::saved(&data).is_none() {
        return Err(Corrupt);
    }
    Ok(data)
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

    fn load(dir: PathBuf) -> Result<Self, ()> {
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
        for (side, key) in DOCKS {
            let pref = &mut studio.workbench.prefs[side as usize];
            if let Some(value) = self.data["docks"][key]["open"].as_bool() {
                pref.open = value;
            }
            if let Some(value) = self.data["docks"][key]["size"].as_i64() {
                pref.size = value as i32;
            }
        }
        if self.data["locale"] == "vi" {
            studio.locale = Locale::Vi;
        }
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

    fn reset(&mut self) -> Result<(), Access> {
        if self.access != Access::Corrupt {
            return Err(self.access);
        }
        self.commit(json!({"version":1}), |stage, bytes| stage.write_all(bytes))
    }

    fn commit(
        &mut self,
        data: Value,
        write: impl FnOnce(&mut NamedTempFile, &[u8]) -> std::io::Result<()>,
    ) -> Result<(), Access> {
        use Access::{BackupFailed, Conflict, Failed};
        let bytes = serde_json::to_vec(&data).map_err(|_| Failed)?;
        if bytes.len() as u64 > LIMIT {
            return Err(Failed);
        }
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
    pub(super) fn preference_access(&self) -> Access {
        self.preferences
            .as_ref()
            .map_or(Access::Unavailable, |s| s.access)
    }

    pub(super) fn attach_preferences(&mut self, source: Result<Store, ()>, cx: &mut App) {
        self.preferences = source.ok().inspect(|store| store.restore(self, cx));
        let access = self.preference_access();
        if access != Access::Writable {
            self.set_status(access.notice(self.locale), true);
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
            store.data["locale"] = self.locale.label(["en", "vi"]).into();
            set_appearance(&mut store.data, self.dark, self.comfortable);
        }
        if let Err(reason) = store.save(&self.workbench) {
            store.access = reason;
            self.set_status(reason.notice(self.locale), true);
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
            self.set_status(reason.notice(self.locale), true);
            return;
        }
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
        self.set_status(
            "Preferences reset. Original saved as ui-prefs.invalid.bak.",
            false,
        );
    }
}

#[cfg(test)]
#[path = "preferences_test.rs"]
mod tests;
