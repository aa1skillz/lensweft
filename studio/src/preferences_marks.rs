//! Where a run stops, kept for each workflow file on this computer. It holds
//! only the place of the file and the ids of its steps, never a name or a value.
use super::*;
use std::collections::HashMap;

const FILE: &str = "stop-marks.json";
const LOCK: &str = "stop-marks.lock";
const LIMIT: u64 = 1024 * 1024;
/// The files that were marked last.
const FILES: usize = 100;
const STEPS: usize = 500;

/// The file, and its marked steps.
type Entries = Vec<(PathBuf, Vec<String>)>;

#[derive(Clone)]
pub(in crate::studio) struct MarkStore {
    dir: PathBuf,
}

fn read(dir: &Path) -> Result<(Entries, Option<Vec<u8>>), Access> {
    let (bytes, readonly) =
        read_bounded(&dir.join(FILE), LIMIT).map_err(|()| Access::Unavailable)?;
    if readonly {
        return Err(Access::ReadOnly);
    }
    let Some(known) = &bytes else {
        return Ok((Vec::new(), None));
    };
    let data: Value = serde_json::from_slice(known).map_err(|_| Access::Corrupt)?;
    if data["version"] != 1 {
        return Err(Access::Unsupported);
    }
    let entries = serde_json::from_value(data["files"].clone()).map_err(|_| Access::Corrupt)?;
    Ok((entries, bytes))
}

impl MarkStore {
    pub(in crate::studio) fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// The marked steps of each file. A store that cannot be read has no marks:
    /// a run then goes through.
    pub(in crate::studio) fn all(&self) -> HashMap<PathBuf, Vec<String>> {
        let entries = read(&self.dir).map(|(entries, _)| entries);
        entries.unwrap_or_default().into_iter().collect()
    }

    #[cfg(test)]
    fn of(&self, file: &Path) -> Vec<String> {
        self.all().remove(file).unwrap_or_default()
    }

    pub(in crate::studio) fn keep(&self, file: &Path, steps: Vec<String>) -> Result<(), Access> {
        use Access::Failed;
        if !file.is_absolute() || file.to_str().is_none() {
            return Err(Failed);
        }
        let _lock = writer_lock(&self.dir, LOCK)?;
        let (mut entries, before) = read(&self.dir)?;
        entries.retain(|(path, _)| path != file);
        if !steps.is_empty() {
            let steps = steps.into_iter().take(STEPS).collect();
            entries.insert(0, (file.to_path_buf(), steps));
        }
        entries.truncate(FILES);
        let data = json!({"version": 1, "files": entries});
        let bytes = serde_json::to_vec(&data).map_err(|_| Failed)?;
        if bytes.len() as u64 > LIMIT {
            return Err(Failed);
        }
        let mut stage = NamedTempFile::new_in(&self.dir).map_err(|_| Failed)?;
        stage.write_all(&bytes).map_err(|_| Failed)?;
        let mode = match before {
            Some(_) => Mode::Replace,
            None => Mode::CreateNew,
        };
        publish(stage, &self.dir.join(FILE), mode).map_err(|_| Failed)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_kept_for_each_file_and_a_broken_store_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let store = MarkStore::new(dir.path().to_path_buf());
        let [one, two] = ["one.lwflow", "two.lwflow"].map(|name| dir.path().join(name));
        assert!(store.of(&one).is_empty());
        store.keep(&one, vec!["a".into(), "b".into()]).unwrap();
        store.keep(&two, vec!["c".into()]).unwrap();
        assert_eq!(store.of(&one), ["a", "b"]);
        assert_eq!(store.of(&two), ["c"]);
        store.keep(&one, Vec::new()).unwrap();
        assert!(store.of(&one).is_empty());
        assert_eq!(store.of(&two), ["c"]);

        let file = dir.path().join(FILE);
        for bytes in [&b"{"[..], br#"{"version":2,"files":[]}"#] {
            fs::write(&file, bytes).unwrap();
            assert!(store.of(&two).is_empty());
            assert!(store.keep(&two, vec!["d".into()]).is_err());
            assert_eq!(fs::read(&file).unwrap(), bytes);
        }
    }
}
