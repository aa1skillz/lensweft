//! Device-local history has independent validation, capacity and publication.
use super::*;
use std::time::{Duration, Instant};

const FILE: &str = "recent-workflows.json";
const LOCK: &str = "recent-workflows.lock";
const PATH_UNITS: usize = 32_767;
/// The other writer holds the lock while it flushes one small file twice.
/// That took longer than 40 ms on a hosted Windows disk and lost a visit.
const LOCK_WAIT: Duration = Duration::from_millis(500);
// JSON escapes need at most six bytes per UTF-16 unit (e.g. \u0001).
// Allow another KiB for six timestamps, delimiters and version metadata.
const LIMIT: u64 = (workflow_manager::RECENT_LIMIT * PATH_UNITS * 6 + 1024) as u64;

pub(in crate::studio) type Recents = Vec<(PathBuf, u64)>;

pub(in crate::studio) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros() as u64
}

fn storable(path: &Path) -> bool {
    path.is_absolute()
        && path.file_name().is_some()
        && path
            .to_str()
            .is_some_and(|s| !s.contains('\0') && s.encode_utf16().count() <= PATH_UNITS)
}

fn decode(bytes: &[u8]) -> Result<Recents, Access> {
    let data: Value = serde_json::from_slice(bytes).map_err(|_| Access::Corrupt)?;
    if data["version"] != 1 {
        return Err(Access::Unsupported);
    }
    if members(bytes) != 2 {
        return Err(Access::Unsupported);
    }
    let entries: Recents =
        serde_json::from_value(data["recents"].clone()).map_err(|_| Access::Corrupt)?;
    if entries.len() > workflow_manager::RECENT_LIMIT
        || entries.iter().enumerate().any(|(i, (path, time))| {
            !storable(path)
                || *time >= 253_402_300_800_000_000
                || entries[..i]
                    .iter()
                    .any(|(other, stamp)| other == path || stamp < time)
        })
    {
        return Err(Access::Corrupt);
    }
    Ok(entries)
}

pub(in crate::studio) enum RecentEdit<'a> {
    Visit(&'a Path, u64, Option<&'a Path>),
    Forget(&'a [PathBuf]),
}

pub(in crate::studio) enum PendingEdit {
    Visit(PathBuf, u64, Option<PathBuf>),
    Forget(Vec<PathBuf>),
}

impl From<RecentEdit<'_>> for PendingEdit {
    fn from(edit: RecentEdit<'_>) -> Self {
        match edit {
            RecentEdit::Visit(path, time, old) => {
                Self::Visit(path.into(), time, old.map(Path::to_owned))
            }
            RecentEdit::Forget(paths) => Self::Forget(paths.into()),
        }
    }
}

impl PendingEdit {
    pub(in crate::studio) fn borrow(&self) -> RecentEdit<'_> {
        match self {
            Self::Visit(path, time, old) => RecentEdit::Visit(path, *time, old.as_deref()),
            Self::Forget(paths) => RecentEdit::Forget(paths),
        }
    }
}

impl RecentEdit<'_> {
    pub(in crate::studio) fn apply(&self, entries: &mut Recents) {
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

pub(in crate::studio) struct RecentStore {
    dir: PathBuf,
    pub(in crate::studio) entries: Recents,
    pub(in crate::studio) access: Access,
    session_only: Recents,
    /// Removals not yet on disk, with the time of the removal. A visit
    /// another window records after that is newer and stays.
    unsaved_removals: Recents,
}

fn history_lock(
    dir: &Path,
    mut elapsed: impl FnMut() -> Duration,
    mut pause: impl FnMut(),
) -> Result<File, Access> {
    loop {
        match writer_lock(dir, LOCK) {
            Err(Access::Conflict) if elapsed() < LOCK_WAIT => pause(),
            result => return result,
        }
    }
}

impl RecentStore {
    pub(in crate::studio) fn load(dir: PathBuf) -> Self {
        let (entries, access) = match Self::snapshot(&dir) {
            Ok((entries, _, access)) => (entries, access),
            Err(reason) => (Vec::new(), reason),
        };
        Self {
            dir,
            entries,
            access,
            session_only: Vec::new(),
            unsaved_removals: Vec::new(),
        }
    }

    fn snapshot(dir: &Path) -> Result<(Recents, Option<Vec<u8>>, Access), Access> {
        match dir.symlink_metadata() {
            Ok(meta) if meta.is_dir() => (),
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            _ => return Err(Access::Unavailable),
        }
        let (bytes, readonly) =
            read_bounded(&dir.join(FILE), LIMIT).map_err(|_| Access::Unavailable)?;
        let entries = bytes
            .as_deref()
            .map(decode)
            .transpose()?
            .unwrap_or_default();
        Ok((
            entries,
            bytes,
            if readonly {
                Access::ReadOnly
            } else {
                Access::Writable
            },
        ))
    }

    pub(in crate::studio) fn edit(&mut self, edit: &RecentEdit<'_>) -> Result<(), Access> {
        self.edit_with_lock(edit, |dir| {
            let start = Instant::now();
            history_lock(
                dir,
                || start.elapsed(),
                || std::thread::sleep(Duration::from_millis(2)),
            )
        })
    }

    fn edit_with_lock(
        &mut self,
        edit: &RecentEdit<'_>,
        acquire: impl FnOnce(&Path) -> Result<File, Access>,
    ) -> Result<(), Access> {
        let result = match edit {
            RecentEdit::Visit(path, ..) if !storable(path) => Err(Access::Failed),
            _ => self.publish_edit(edit, acquire),
        };
        match result {
            Ok(mut latest) => {
                self.unsaved_removals.clear();
                match edit {
                    RecentEdit::Forget(_) => edit.apply(&mut self.session_only),
                    RecentEdit::Visit(path, _, old) => self
                        .session_only
                        .retain(|(p, _)| p != path && Some(p.as_path()) != *old),
                }
                // Merge only local, unsaved visits for display. Never replay
                // an old disk snapshot into another window's newer history.
                for (path, time) in &self.session_only {
                    RecentEdit::Visit(path, *time, None).apply(&mut latest);
                }
                self.entries = latest;
                Ok(())
            }
            Err(reason) => {
                let now = now();
                match edit {
                    RecentEdit::Forget(paths) => self
                        .unsaved_removals
                        .extend(paths.iter().map(|path| (path.clone(), now))),
                    RecentEdit::Visit(path, _, old) => {
                        // Opened again: the user wants this entry back.
                        self.unsaved_removals.retain(|(removed, _)| removed != path);
                        if let Some(old) = old {
                            self.unsaved_removals.push((old.to_path_buf(), now));
                        }
                    }
                }
                edit.apply(&mut self.session_only);
                edit.apply(&mut self.entries);
                Err(reason)
            }
        }
    }

    fn publish_edit(
        &self,
        edit: &RecentEdit<'_>,
        acquire: impl FnOnce(&Path) -> Result<File, Access>,
    ) -> Result<Recents, Access> {
        use Access::{Conflict, Failed};
        if self.access != Access::Writable {
            return Err(self.access);
        }
        let _lock = acquire(&self.dir)?;
        let (mut entries, baseline, access) = Self::snapshot(&self.dir)?;
        if access != Access::Writable {
            return Err(access);
        }
        entries.retain(|(path, time)| {
            !self
                .unsaved_removals
                .iter()
                .any(|(removed, seen)| removed == path && time <= seen)
        });
        edit.apply(&mut entries);
        let bytes =
            serde_json::to_vec(&json!({"version":1,"recents":entries})).map_err(|_| Failed)?;
        if bytes.len() as u64 > LIMIT {
            return Err(Failed);
        }
        let mut stage = NamedTempFile::new_in(&self.dir).map_err(|_| Failed)?;
        stage.write_all(&bytes).map_err(|_| Failed)?;
        let path = self.dir.join(FILE);
        let (current, readonly) = read_bounded(&path, LIMIT).map_err(|_| Failed)?;
        if current != baseline || readonly {
            return Err(Conflict);
        }
        let mode = if baseline.is_some() {
            Mode::Replace
        } else {
            Mode::CreateNew
        };
        publish(stage, &path, mode).map_err(|err| match err {
            PublicationError::VisibleDurabilityUncertain(_) => Access::Uncertain,
            PublicationError::BeforePublication(_) => Failed,
        })?;
        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_store_refuses_invalid_future_oversized_and_unreadable_snapshots() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        let visit = dir.path().join("visit.lwflow");
        for (bytes, expected) in [
            (
                br#"{"version":1,"recents":[["relative",-1]]}"#.to_vec(),
                Access::Corrupt,
            ),
            (
                br#"{"version":2,"recents":[]}"#.to_vec(),
                Access::Unsupported,
            ),
            (
                br#"{"version":1,"version":1,"recents":[]}"#.to_vec(),
                Access::Unsupported,
            ),
            (vec![0; LIMIT as usize + 1], Access::Unavailable),
        ] {
            fs::write(&file, &bytes).unwrap();
            let mut store = RecentStore::load(dir.path().into());
            assert_eq!(store.access, expected);
            assert_eq!(
                store.edit(&RecentEdit::Visit(&visit, 1, None)),
                Err(expected)
            );
            assert_eq!(fs::read(&file).unwrap(), bytes);
        }
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        let mut store = RecentStore::load(dir.path().into());
        assert_eq!(
            store.edit(&RecentEdit::Visit(&visit, 2, None)),
            Err(Access::Unavailable)
        );
        assert!(file.is_dir());
    }

    /// The list has a file of its own, so what is wrong with it costs nothing
    /// else.
    #[gpui::test]
    fn a_damaged_or_long_list_leaves_the_other_preferences(app: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let long = (0..=workflow_manager::RECENT_LIMIT)
            .map(|at| (dir.path().join(format!("{at}.lwflow")), 100 - at as u64));
        let long = serde_json::json!({"version": 1, "recents": long.collect::<Recents>()});
        for list in [
            serde_json::to_vec(&long).unwrap(),
            b"{\"version\":1,".to_vec(),
        ] {
            fs::write(dir.path().join(FILE), list).unwrap();
            for numbers in [false, true] {
                let open = || Store::load(dir.path().into());
                let (studio, cx) =
                    app.add_window_view(|w, c| Studio::with_preferences(w, c, open()));
                studio.update(cx, |s, _| {
                    assert_eq!(s.preference_access(), Access::Writable);
                    assert!(s.recent_workflows.is_empty());
                    s.choose(|choices| choices.numbers = numbers);
                });
                let (again, cx) =
                    app.add_window_view(|w, c| Studio::with_preferences(w, c, open()));
                again.read_with(cx, |s, _| assert_eq!(s.choices.numbers, numbers));
            }
        }
    }

    #[test]
    fn concurrent_recent_writers_merge_latest_time_and_do_not_resurrect_removed_paths() {
        let dir = tempfile::tempdir().unwrap();
        let open = || RecentStore::load(dir.path().into());
        let north = dir.path().join("north/same.lwflow");
        let south = dir.path().join("south/same.lwflow");
        let mut a = open();
        let mut b = open();
        // Hold the first lock until the other writer actually contends.
        // Keep disk flush latency out of the simulated retry clock.
        const SYNC_TIMEOUT: Duration = Duration::from_secs(30);
        let (locked, ready) = std::sync::mpsc::channel();
        let (busy, contended) = std::sync::mpsc::channel();
        let (published, done) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let first = &mut a;
            let visit = RecentEdit::Visit(&north, 30, None);
            scope.spawn(move || {
                first
                    .edit_with_lock(&visit, |dir| {
                        let lock = writer_lock(dir, LOCK)?;
                        locked.send(()).unwrap();
                        contended.recv_timeout(SYNC_TIMEOUT).unwrap();
                        Ok(lock)
                    })
                    .unwrap();
                published.send(()).unwrap();
            });
            ready.recv_timeout(SYNC_TIMEOUT).unwrap();
            b.edit_with_lock(&RecentEdit::Visit(&south, 20, None), |dir| {
                history_lock(
                    dir,
                    || Duration::ZERO,
                    || {
                        busy.send(()).unwrap();
                        done.recv_timeout(SYNC_TIMEOUT).unwrap();
                    },
                )
            })
            .unwrap();
        });
        let both = vec![(north.clone(), 30), (south.clone(), 20)];
        assert_eq!(open().entries, both);
        b.edit(&RecentEdit::Visit(&north, 10, None)).unwrap();
        assert_eq!(b.entries, both);
        a.edit(&RecentEdit::Forget(std::slice::from_ref(&north)))
            .unwrap();
        b.edit(&RecentEdit::Visit(&south, 40, None)).unwrap();
        assert_eq!(open().entries, [(south, 40)]);
    }

    #[test]
    fn six_maximum_paths_round_trip_and_an_unstorable_path_stays_local() {
        let dir = tempfile::tempdir().unwrap();
        let open = || RecentStore::load(dir.path().into());
        let mut store = open();
        let mut expected = Vec::new();
        for i in 0..6 {
            let prefix = dir.path().join(format!("{i}-Đơn-hàng-📁"));
            let n = prefix.to_str().unwrap().encode_utf16().count();
            let mut path = prefix.into_os_string();
            path.push("\u{1}".repeat(PATH_UNITS - n));
            let path = PathBuf::from(path);
            assert_eq!(path.to_str().unwrap().encode_utf16().count(), PATH_UNITS);
            store.edit(&RecentEdit::Visit(&path, i, None)).unwrap();
            expected.insert(0, (path, i));
        }
        assert_eq!(open().entries, expected);
        let mut too_long = expected[0].0.clone().into_os_string();
        too_long.push("x");
        let too_long = PathBuf::from(too_long);
        assert_eq!(
            store.edit(&RecentEdit::Visit(&too_long, 7, None)),
            Err(Access::Failed)
        );
        assert_eq!(open().entries, expected);
        store
            .edit(&RecentEdit::Visit(&expected[0].0, 8, None))
            .unwrap();
        assert_eq!(store.entries[1].0, too_long);
        expected[0].1 = 8;
        assert_eq!(open().entries, expected);
        let mut layout = Store::load(dir.path().into()).unwrap();
        layout.save(&State::default()).unwrap();
        assert_eq!(open().entries, expected);
    }

    #[test]
    fn history_lock_retries_before_the_deadline_and_stops_at_it() {
        let dir = tempfile::tempdir().unwrap();
        let _held = writer_lock(dir.path(), LOCK).unwrap();
        let mut times = [Duration::from_millis(499), Duration::from_millis(500)].into_iter();
        let mut pauses = 0;
        let result = history_lock(dir.path(), || times.next().unwrap(), || pauses += 1);
        assert_eq!(result.unwrap_err(), Access::Conflict);
        assert_eq!(pauses, 1);
        assert_eq!(times.next(), None);
    }

    #[test]
    fn busy_history_lock_keeps_the_visit_local_without_locking_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = RecentStore::load(dir.path().into());
        let local = dir.path().join("local.lwflow");
        let saved = dir.path().join("saved.lwflow");
        let lock = writer_lock(dir.path(), LOCK).unwrap();
        assert_eq!(
            store.edit(&RecentEdit::Visit(&local, 1, None)),
            Err(Access::Conflict)
        );
        assert!(!dir.path().join(FILE).exists());
        Store::load(dir.path().into())
            .unwrap()
            .save(&State::default())
            .unwrap();
        drop(lock);
        store.edit(&RecentEdit::Visit(&saved, 2, None)).unwrap();
        assert_eq!(store.entries, [(saved.clone(), 2), (local, 1)]);
        assert_eq!(RecentStore::load(dir.path().into()).entries, [(saved, 2)]);
    }

    #[test]
    fn layout_and_history_writers_preserve_each_others_fields() {
        let dir = tempfile::tempdir().unwrap();
        let prefs = dir.path().join(super::super::FILE);
        let history = dir.path().join(FILE);
        let path = dir.path().join("prior.lwflow");
        let mut layout = Store::load(dir.path().into()).unwrap();
        let mut store = RecentStore::load(dir.path().into());
        store.edit(&RecentEdit::Visit(&path, 1, None)).unwrap();
        layout.save(&State::default()).unwrap();
        let before = fs::read(&prefs).unwrap();
        store.edit(&RecentEdit::Visit(&path, 2, None)).unwrap();
        assert_eq!(fs::read(&prefs).unwrap(), before);
        fs::write(&prefs, b"{").unwrap();
        let mut corrupt = Store::load(dir.path().into()).unwrap();
        assert_eq!(corrupt.access, Access::Corrupt);
        store.edit(&RecentEdit::Visit(&path, 3, None)).unwrap();
        assert_eq!(fs::read(&prefs).unwrap(), b"{");
        let before = fs::read(&history).unwrap();
        corrupt.reset().unwrap();
        assert_eq!(fs::read(&history).unwrap(), before);
        assert_eq!(RecentStore::load(dir.path().into()).entries, [(path, 3)]);
    }

    fn while_locked(dir: &Path, edit: impl FnOnce()) {
        let lock = fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(LOCK))
            .unwrap();
        lock.lock().unwrap();
        edit();
    }

    #[test]
    fn a_path_opened_again_after_an_unsaved_removal_stays_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let [a, b] = ["a.lwflow", "b.lwflow"].map(|name| dir.path().join(name));
        let mut store = RecentStore::load(dir.path().into());
        store.edit(&RecentEdit::Visit(&a, 10, None)).unwrap();
        while_locked(dir.path(), || {
            let forget = RecentEdit::Forget(std::slice::from_ref(&a));
            assert_eq!(store.edit(&forget), Err(Access::Conflict));
            assert!(store.edit(&RecentEdit::Visit(&a, 20, None)).is_err());
        });
        store.edit(&RecentEdit::Visit(&b, 30, None)).unwrap();
        let saved = RecentStore::load(dir.path().into()).entries;
        assert!(saved.iter().any(|(path, _)| path == &a), "{saved:?}");
    }

    #[test]
    fn an_unsaved_removal_also_covers_a_visit_this_window_had_not_seen() {
        let dir = tempfile::tempdir().unwrap();
        let [a, b] = ["a.lwflow", "b.lwflow"].map(|name| dir.path().join(name));
        let mut store = RecentStore::load(dir.path().into());
        store.edit(&RecentEdit::Visit(&a, 10, None)).unwrap();
        let mut other = RecentStore::load(dir.path().into());
        other.edit(&RecentEdit::Visit(&a, 50, None)).unwrap();
        while_locked(dir.path(), || {
            let forget = RecentEdit::Forget(std::slice::from_ref(&a));
            assert!(store.edit(&forget).is_err());
        });
        store.edit(&RecentEdit::Visit(&b, 60, None)).unwrap();
        assert_eq!(RecentStore::load(dir.path().into()).entries, [(b, 60)]);
    }
}
