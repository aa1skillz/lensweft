//! Per-user presentation, outside the workflow. Only a compatible snapshot
//! may be edited. A stable sibling lock serializes cooperating Studio writers.
use super::run_presentation::PresentationPreference;
use super::*;
use crate::{catalog::Msg, run_log::Keeper};
use gpui::FutureExt as _;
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

/// Present, with this one value, while the theme follows the system. `theme`
/// then has the colours at the last save, for a build that does not know this
/// key. A theme chosen in such a build does not remove it.
const THEME_SOURCE: &str = "theme_source";
const SYSTEM: &str = "system";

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

#[path = "preferences_recents.rs"]
mod history;
#[path = "preferences_marks.rs"]
mod marks;
pub(super) use history::{PendingEdit, RecentEdit, RecentStore, Recents, now};
pub(super) use marks::MarkStore;

fn lock_error(error: fs::TryLockError) -> Access {
    match error {
        fs::TryLockError::WouldBlock => Access::Conflict,
        fs::TryLockError::Error(_) => Access::Failed,
    }
}

#[test]
fn only_lock_contention_is_a_conflict() {
    assert_eq!(lock_error(fs::TryLockError::WouldBlock), Access::Conflict);
    let denied = std::io::Error::from(ErrorKind::PermissionDenied);
    assert_eq!(lock_error(fs::TryLockError::Error(denied)), Access::Failed);
}

fn writer_lock(dir: &Path, name: &str) -> Result<File, Access> {
    use Access::Failed;
    fs::create_dir_all(dir).map_err(|_| Failed)?;
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err(Failed);
    }
    let lock_path = dir.join(name);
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
    lock.try_lock().map_err(lock_error)?;
    Ok(lock)
}

fn read(path: &Path) -> Result<(Option<Vec<u8>>, bool), ()> {
    read_bounded(path, LIMIT)
}

fn read_bounded(path: &Path, limit: u64) -> Result<(Option<Vec<u8>>, bool), ()> {
    let meta = match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok((None, false)),
        result => result.map_err(|_| ())?,
    };
    if !meta.is_file() || meta.len() > limit {
        return Err(());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|_| ())?;
    if bytes.len() as u64 > limit {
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
    if data.get(THEME_SOURCE).is_some_and(|v| v != SYSTEM) {
        return Err(Unsupported);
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
    Ok(data)
}

impl Store {
    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn read_step_dir(&self) -> PathBuf {
        self.dir.join("read-steps")
    }

    fn local_dir() -> Result<PathBuf, ()> {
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
        Ok(base.join("Lensweft"))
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

    /// The file of a sample, in a folder of its own beside the preferences. One
    /// that somebody changed is theirs, so nothing is ever replaced: the sample
    /// then gets the next free name.
    pub(super) fn keep_sample(&self, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
        const NAMES: usize = 100;
        let taken = || std::io::Error::from(ErrorKind::AlreadyExists);
        let folder = self.dir.join("samples");
        fs::create_dir_all(&folder)?;
        if !folder.symlink_metadata()?.is_dir() {
            return Err(taken());
        }
        let (stem, end) = name.rsplit_once('.').unwrap_or((name, ""));
        for at in 1..=NAMES {
            let path = folder.join(match at {
                1 => name.to_owned(),
                _ => format!("{stem} {at}.{end}"),
            });
            if let Err(error) = path.symlink_metadata() {
                if error.kind() != ErrorKind::NotFound {
                    return Err(error);
                }
                let mut stage = NamedTempFile::new_in(&folder)?;
                stage.write_all(bytes)?;
                match publish(stage, &path, Mode::CreateNew) {
                    Ok(()) | Err(PublicationError::VisibleDurabilityUncertain(_)) => {
                        return Ok(path);
                    }
                    // Another window was faster. Its file may do.
                    Err(PublicationError::BeforePublication(error))
                        if error.kind() == ErrorKind::AlreadyExists => {}
                    Err(PublicationError::BeforePublication(error)) => return Err(error),
                }
            }
            let own = { path.symlink_metadata() }
                .is_ok_and(|file| file.is_file() && file.len() == bytes.len() as u64);
            let mut there = Vec::new();
            let most = bytes.len() as u64 + 1;
            let read = |file: fs::File| file.take(most).read_to_end(&mut there);
            if own && fs::File::open(&path).and_then(read).is_ok() && there == bytes {
                return Ok(path);
            }
        }
        Err(taken())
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

    fn restore(&self, studio: &mut Studio, changed: &Startup, cx: &mut App) {
        for (side, key) in DOCKS {
            let (open_changed, size_changed) = changed.docks[side as usize];
            let pref = &mut studio.workbench.prefs[side as usize];
            if !open_changed && let Some(value) = self.data["docks"][key]["open"].as_bool() {
                pref.open = value;
            }
            if !size_changed && let Some(value) = self.data["docks"][key]["size"].as_i64() {
                pref.size = value as i32;
            }
        }
        let mut view = json!({
            "view": self.data.get("view").cloned().unwrap_or(Value::Null)
        });
        if !changed.view.is_empty() {
            if !view["view"].is_object() {
                view["view"] = json!({});
            }
            for (key, value) in &changed.view {
                view["view"][key] = value.clone();
            }
        }
        studio.choices = choices::Choices::read(&view);
        if !changed.locale {
            studio.locale = self.data["locale"]
                .as_str()
                .and_then(Locale::from_code)
                .unwrap_or_default();
        }
        if !changed.density
            && let Some(density) = self.data["density"].as_str()
        {
            studio.comfortable = density == "comfortable";
        }
        if !changed.theme
            && let Some(theme) = self.data["theme"].as_str()
        {
            studio.follows_system_theme = self.data[THEME_SOURCE] == SYSTEM;
            if !studio.follows_system_theme {
                studio.apply_theme(theme == "dark", cx);
            }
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

    fn save_choices(&mut self, choices: &choices::Choices) -> Result<(), Access> {
        let mut next = self.data.clone();
        choices.write(&mut next);
        self.commit(next, |stage, bytes| stage.write_all(bytes))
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
        data: Value,
        write: impl FnOnce(&mut NamedTempFile, &[u8]) -> std::io::Result<()>,
    ) -> Result<(), Access> {
        use Access::{BackupFailed, Conflict, Failed};
        let bytes = serde_json::to_vec(&data).map_err(|_| Failed)?;
        if bytes.len() as u64 > LIMIT {
            return Err(Failed);
        }
        let _lock = writer_lock(&self.dir, "ui-prefs.lock")?;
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

#[derive(Clone, Default)]
pub(super) struct Startup {
    loading: bool,
    docks: [(bool, bool); 2],
    locale: bool,
    density: bool,
    theme: bool,
    view: serde_json::Map<String, Value>,
    run_presentation: Option<PresentationPreference>,
}

type Loaded = Result<Store, ()>;

pub(crate) struct StartupRead {
    dir: Result<PathBuf, ()>,
    source: PreferenceSource,
}

enum PreferenceSource {
    Ready(Loaded),
    Pending {
        answer: futures_channel::oneshot::Receiver<Loaded>,
        started: std::time::Instant,
    },
}

impl StartupRead {
    pub(crate) fn local(options: &mut gpui::WindowOptions, cx: &App) -> Self {
        Self::new(Store::local_dir(), options, cx)
    }

    fn new(dir: Result<PathBuf, ()>, options: &mut gpui::WindowOptions, cx: &App) -> Self {
        let source = match &dir {
            Ok(dir) => PreferenceSource::start(dir.clone()),
            Err(()) => PreferenceSource::Ready(Err(())),
        };
        if let PreferenceSource::Ready(store) = &source {
            placement::configure(options, store, cx);
        }
        Self { dir, source }
    }
}

impl PreferenceSource {
    fn start(dir: PathBuf) -> Self {
        use std::{
            sync::mpsc,
            time::{Duration, Instant},
        };
        let started = Instant::now();
        let (ready, wait) = mpsc::channel();
        let (send, mut answer) = futures_channel::oneshot::channel();
        let worker = std::thread::Builder::new()
            .name("studio-preference-read".into())
            .spawn(move || {
                let _ = send.send(Store::load(dir));
                let _ = ready.send(());
            });
        if worker.is_err() {
            return Self::Ready(Err(()));
        }
        let _ = wait.recv_timeout(Duration::from_millis(200).saturating_sub(started.elapsed()));
        match answer.try_recv() {
            Ok(Some(store)) => Self::Ready(store),
            Ok(None) => Self::Pending { answer, started },
            Err(_) => Self::Ready(Err(())),
        }
    }
}

impl Studio {
    pub(crate) fn start_preferences(
        &mut self,
        read: StartupRead,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match read.source {
            PreferenceSource::Ready(source) => {
                self.install_preferences(source.ok(), window, cx);
                let access = self.preference_access();
                if access != Access::Writable {
                    self.set_notice(access.notice(), true);
                }
            }
            PreferenceSource::Pending { answer, started } => {
                let executor = cx.background_executor().clone();
                let remaining =
                    std::time::Duration::from_secs(10).saturating_sub(started.elapsed());
                self.await_preferences(
                    async move {
                        answer
                            .with_timeout(remaining, &executor)
                            .await
                            .ok()?
                            .ok()?
                            .ok()
                    },
                    window,
                    cx,
                );
            }
        }
        if let Ok(dir) = read.dir {
            self.load_history_from(dir, window, cx);
        }
    }

    fn install_preferences(&mut self, source: Option<Store>, window: &Window, cx: &mut App) {
        self.startup_prefs.loading = false;
        if let Some(mut store) = source {
            store.initial = Some(window.window_bounds());
            store.restore(self, &self.startup_prefs.clone(), cx);
            self.preferences = Some(store);
        }
    }

    fn await_preferences(
        &mut self,
        answer: impl std::future::Future<Output = Option<Store>> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.startup_prefs.loading = true;
        let notice = self.notice_epoch;
        cx.spawn_in(window, async move |this, cx| {
            let result = answer.await;
            let _ = this.update_in(cx, |s, w, c| {
                let locale = s.locale;
                s.install_preferences(result, w, c);
                if s.locale != locale {
                    s.look_at_recents(w, c);
                    s.results_change_language(w, c);
                }
                let access = s.preference_access();
                if access != Access::Writable && notice == s.notice_epoch {
                    s.set_notice(access.notice(), true);
                }
                s.save_startup_edits(c);
                c.notify();
            });
        })
        .detach();
    }

    fn save_startup_edits(&mut self, cx: &mut Context<Self>) {
        let Some(store) = self
            .preferences
            .as_ref()
            .filter(|s| s.access == Access::Writable)
        else {
            return;
        };
        let changed = &self.startup_prefs;
        let mut next = store.data.clone();
        if changed.locale {
            next["locale"] = self.locale.code().into();
        }
        if changed.density {
            next["density"] = if self.comfortable {
                "comfortable"
            } else {
                "compact"
            }
            .into();
        }
        if changed.theme {
            next["theme"] = if self.dark { "dark" } else { "light" }.into();
            if self.follows_system_theme {
                next[THEME_SOURCE] = SYSTEM.into();
            } else if let Some(data) = next.as_object_mut() {
                data.remove(THEME_SOURCE);
            }
        }
        for (side, key) in DOCKS {
            let pref = self.workbench.pref(side);
            let (open, size) = changed.docks[side as usize];
            if open {
                next["docks"][key]["open"] = pref.open.into();
            }
            if size {
                next["docks"][key]["size"] = pref.size.into();
            }
        }
        if !changed.view.is_empty() && !next["view"].is_object() {
            next["view"] = json!({});
        }
        for (key, value) in &changed.view {
            next["view"][key] = value.clone();
        }
        if let Some(value) = changed.run_presentation {
            next[RUN_PRESENTATION] = value.key().into();
        }
        if next == store.data {
            return;
        }
        let mut store = self.preferences.take().expect("writable preferences");
        self.startup_prefs.loading = true;
        let save = cx.background_spawn(async move {
            if let Err(reason) = store.commit(next, |stage, bytes| stage.write_all(bytes)) {
                store.access = reason;
            }
            store
        });
        cx.spawn(async move |this, cx| {
            let store = save.await;
            let _ = this.update(cx, |s, c| {
                let access = store.access;
                s.preferences = Some(store);
                s.startup_prefs.loading = false;
                if access != Access::Writable {
                    s.set_notice(access.notice(), true);
                }
                // An edit made during publication is a later change and is
                // compared with the version just published.
                s.save_startup_edits(c);
                c.notify();
            });
        })
        .detach();
    }

    pub(super) fn load_local_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_notice(Access::Unavailable.notice(), true);
        if !cfg!(test)
            && let Ok(dir) = Store::local_dir()
        {
            self.load_history_from(dir, window, cx);
        }
    }

    fn load_history_from(&mut self, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.run_log = Some(Keeper::open(dir.clone()).into());
        self.load_marks(dir.clone(), cx);
        self.begin_recent_history_load();
        let history = self.read_disk(&self.disk_readers.startup, cx, move || {
            RecentStore::load(dir)
        });
        cx.spawn_in(window, async move |this, cx| {
            let history = history.await;
            let _ = this.update_in(cx, |s, w, c| {
                s.finish_recent_history_load(history, c);
                s.look_at_recents(w, c);
                s.refresh_loaded_recents(w, c);
                c.notify();
            });
        })
        .detach();
    }

    pub(super) fn run_presentation_preference(&self) -> PresentationPreference {
        self.startup_prefs.run_presentation.unwrap_or_else(|| {
            self.preferences
                .as_ref()
                .map(Store::run_presentation)
                .unwrap_or_default()
        })
    }

    pub(super) fn save_run_presentation(&mut self, value: PresentationPreference) {
        if self.run_presentation_preference() == value {
            return;
        }
        if self.startup_prefs.loading || self.preferences.is_none() {
            self.startup_prefs.run_presentation = Some(value);
            return;
        }
        self.startup_prefs.run_presentation = None;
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

    /// Changes how the workbench looks, now and in the next sessions.
    pub(super) fn choose(&mut self, change: impl FnOnce(&mut choices::Choices)) {
        let before = self.choices.clone();
        change(&mut self.choices);
        if self.startup_prefs.loading && self.choices != before {
            let (mut old, mut new) = (Value::Null, Value::Null);
            before.write(&mut old);
            self.choices.write(&mut new);
            if let Some(fields) = new["view"].as_object() {
                self.startup_prefs.view.extend(
                    fields
                        .iter()
                        .filter(|(key, value)| old["view"].get(key) != Some(*value))
                        .map(|(key, value)| (key.clone(), value.clone())),
                );
            }
        }
        let store = self.preferences.as_mut();
        // When nothing can be kept, the user was told so at the start.
        let store = store.filter(|store| store.access == Access::Writable);
        if let Some(store) = store
            && self.choices != before
            && let Err(reason) = store.save_choices(&self.choices)
        {
            store.access = reason;
            self.set_notice(reason.notice(), true);
        }
    }

    pub(super) fn preference_access(&self) -> Access {
        self.preferences
            .as_ref()
            .map_or(Access::Unavailable, |s| s.access)
    }

    #[cfg(test)]
    pub(super) fn attach_preferences(&mut self, source: Result<Store, ()>, cx: &mut App) {
        let directory = source.as_ref().ok().map(|store| store.dir.clone());
        if let Some(dir) = directory {
            self.run_log = Some(Keeper::open(dir.clone()).into());
            self.attach_marks(dir.clone());
            self.attach_recents(RecentStore::load(dir));
        }
        self.preferences = source
            .ok()
            .inspect(|store| store.restore(self, &Startup::default(), cx));
        let access = self.preference_access();
        if access != Access::Writable {
            self.set_notice(access.notice(), true);
        }
    }

    pub(crate) fn accept_layout(&mut self, next: State) {
        let changed = next.persisted != self.workbench.persisted;
        if changed && self.startup_prefs.loading {
            for (side, _) in DOCKS {
                let (old, new) = (self.workbench.pref(side), next.pref(side));
                let edits = &mut self.startup_prefs.docks[side as usize];
                edits.0 |= old.open != new.open;
                edits.1 |= old.size != new.size;
            }
        }
        self.workbench = next;
        if changed {
            self.save_preferences(false);
        }
    }

    pub(super) fn note_appearance_edit(&mut self, locale: bool, density: bool, theme: bool) {
        if self.startup_prefs.loading {
            self.startup_prefs.locale |= locale;
            self.startup_prefs.density |= density;
            self.startup_prefs.theme |= theme;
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
            if self.follows_system_theme {
                store.data[THEME_SOURCE] = SYSTEM.into();
            } else if let Some(data) = store.data.as_object_mut() {
                data.remove(THEME_SOURCE);
            }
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
        self.workbench.prefs = State::default().prefs;
        self.comfortable = false;
        self.locale = Locale::En;
        self.follows_system_theme = true;
        self.apply_theme(system_is_dark(window), cx);
        self.set_notice(Msg::PrefsReset, false);
    }
}

#[cfg(test)]
#[path = "preferences_test.rs"]
mod tests;
