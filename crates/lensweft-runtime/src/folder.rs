//! A folder the user granted: its own files by name, and nothing outside it.
//! The folder is held open, so a later folder of the same name is not it.
use crate::{check_budget, local, Check, ReadError, SelectedFile};
use lensweft_wait::{Deadline, WaitControl};
use std::{path::MAIN_SEPARATOR, sync::Arc};

/// Entries looked at in one listing, before any name pattern applies.
pub const MAX_FOLDER_ENTRIES: usize = 10_000;

/// Selecting a folder reads nothing in it.
pub struct SelectedFolder {
    held: Arc<local::Folder>,
    scope: String,
    stamp: local::FolderStamp,
}

impl SelectedFolder {
    /// Only use the user's own choice or confirmation, never workflow data.
    pub fn hold(
        scope: String,
        control: &WaitControl,
        deadline: Deadline,
    ) -> Result<Self, ReadError> {
        let check = || check_budget(control, deadline);
        check()?;
        let held = local::acquire_folder(&scope, &check);
        check()?;
        let held = held?;
        let stamp = local::verify_folder(&held, &scope, &check);
        check()?;
        Ok(Self {
            held: Arc::new(held),
            stamp: stamp?,
            scope,
        })
    }

    /// The folder that holds the file at `path`, and the file's name in it.
    pub fn hold_parent<'p>(
        path: &'p str,
        control: &WaitControl,
        deadline: Deadline,
    ) -> Result<(Self, &'p str), ReadError> {
        let (folder, name) = path
            .rsplit_once(MAIN_SEPARATOR)
            .filter(|(_, name)| local::ordinary(name))
            .ok_or(ReadError::UnverifiedPath)?;
        Ok((Self::hold(folder.into(), control, deadline)?, name))
    }

    pub fn scope(&self) -> &str {
        &self.scope
    }

    /// The same open folder for another step that asks for it.
    pub fn share(&self) -> Self {
        Self {
            held: self.held.clone(),
            scope: self.scope.clone(),
            stamp: self.stamp.clone(),
        }
    }

    /// The part of `path` below this folder. A path that names anything else,
    /// or that steps up or sideways, is outside.
    pub(crate) fn inside<'p>(&self, path: &'p str) -> Result<&'p str, ReadError> {
        path.strip_prefix(&self.scope)
            .and_then(|rest| rest.strip_prefix(MAIN_SEPARATOR))
            .filter(|rest| rest.split(MAIN_SEPARATOR).all(local::ordinary))
            .ok_or(ReadError::OutsideFolder)
    }

    /// Still the folder that the user granted. New files in it are expected.
    fn verify(&self, check: &Check<'_>) -> Result<local::FolderStamp, ReadError> {
        check()?;
        let now = local::verify_folder(&self.held, &self.scope, check);
        check()?;
        let now = now?;
        if now.identity != self.stamp.identity {
            return Err(ReadError::Changed);
        }
        Ok(now)
    }

    /// Hold the file at `path`, which must be inside this folder.
    pub(crate) fn file(
        &self,
        path: &str,
        limit: u64,
        check: &Check<'_>,
    ) -> Result<SelectedFile, ReadError> {
        let rest = self.inside(path)?;
        self.verify(check)?;
        let file = local::acquire_in(&self.held, path, rest, check);
        check()?;
        let file = SelectedFile::held(file?, path.to_owned(), limit, check)?;
        self.verify(check)?;
        Ok(file)
    }

    /// `false` only when nothing has this name. A folder or a link there is
    /// refused: it is neither the file nor its absence.
    pub(crate) fn contains(&self, path: &str, check: &Check<'_>) -> Result<bool, ReadError> {
        let rest = self.inside(path)?;
        self.verify(check)?;
        let found = local::presence(&self.held, path, rest, check);
        check()?;
        let found = found?;
        self.verify(check)?;
        Ok(found)
    }

    /// Full paths of the ordinary files directly in this folder whose name
    /// `keep` accepts, sorted. Links and folders are not files here.
    pub(crate) fn files(
        &self,
        keep: &dyn Fn(&str) -> bool,
        check: &Check<'_>,
    ) -> Result<Vec<String>, ReadError> {
        let before = self.verify(check)?;
        let entries = std::fs::read_dir(local::folder_path(&self.held, &self.scope));
        check()?;
        let mut names = Vec::new();
        for (index, entry) in entries.map_err(|_| ReadError::UnverifiedPath)?.enumerate() {
            check()?;
            if index == MAX_FOLDER_ENTRIES {
                return Err(ReadError::TooLarge);
            }
            let entry = entry.map_err(|_| ReadError::Changed)?;
            let kind = entry.file_type().map_err(|_| ReadError::Changed)?;
            if !kind.is_file() {
                continue;
            }
            // Leaving an unreadable name out would be a wrong list.
            let name = entry.file_name();
            let name = name.to_str().ok_or(ReadError::InvalidUtf8)?;
            if keep(name) {
                names.push(format!("{}{MAIN_SEPARATOR}{name}", self.scope));
            }
        }
        if self.verify(check)? != before {
            return Err(ReadError::Changed);
        }
        names.sort_unstable();
        Ok(names)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use lensweft_wait::StopSignal;
    use std::{cell::Cell, time::Duration};

    #[test]
    fn a_folder_that_changes_while_it_is_listed_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        for name in ["a", "b", "c"] {
            std::fs::write(root.join(name), "").unwrap();
        }
        let control = StopSignal::default().control();
        let deadline = Deadline::after(Duration::from_secs(20)).unwrap();
        let folder =
            SelectedFolder::hold(root.to_str().unwrap().into(), &control, deadline).unwrap();
        let mut refused = 0;
        for at in 1.. {
            let seen = Cell::new(0);
            let result = folder.files(&|_| true, &|| {
                seen.set(seen.get() + 1);
                if seen.get() == at {
                    std::thread::sleep(Duration::from_millis(12));
                    std::fs::write(root.join(format!("new{at}")), "").unwrap();
                }
                Ok(())
            });
            if seen.get() < at {
                break;
            }
            // One entry more each time would never end.
            std::fs::remove_file(root.join(format!("new{at}"))).unwrap();
            match result {
                Err(ReadError::Changed) => refused += 1,
                // Changed before the first look or after the last one.
                Ok(names) => assert!(names.len() >= 3),
                Err(other) => panic!("{other:?}"),
            }
        }
        assert!(refused > 3, "too few changes were noticed: {refused}");
    }
}
