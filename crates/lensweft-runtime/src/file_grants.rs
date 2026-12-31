//! The files and folders a user confirmed for one run. Each belongs to one
//! step, called in one way, and to the exact file or folder that was open when the user chose it.
use crate::folder::SelectedFolder;
use crate::runtime_v1::{
    Access, FileClaim, FileHost, FileInfo, FileRead, FileVersion, ReadCheck, ReadPlace, RunKey,
};
use crate::{
    limits::{Excess, Quantity},
    PinnedFile, ReadError, SelectedFile,
};
use lensweft_editor::Id;
use std::{cell::RefCell, collections::HashMap};

enum State {
    /// Chosen, not read yet.
    Selected(SelectedFile),
    /// Read once in this run. A later read must find the same version.
    Read(PinnedFile),
    Refused(ReadError),
}

enum Held {
    /// Content or facts of one file.
    File(State),
    /// Whether the folder has a file of this name.
    Name(SelectedFolder, String),
    /// The names in the folder.
    Listing(SelectedFolder),
    /// Any file inside the folder, with the version of each one read so far.
    Inside(SelectedFolder, HashMap<String, [u8; 32]>),
}

struct FileGrant {
    /// The path the step asked for when the user confirmed it. None when the
    /// step computes its paths.
    requested: Option<String>,
    held: Held,
}

/// Lives as long as the run that it was made for.
pub struct FileGrants {
    run: RunKey,
    files: RefCell<HashMap<ReadPlace, FileGrant>>,
}

impl FileGrants {
    pub fn for_run(run: RunKey) -> Self {
        Self {
            run,
            files: RefCell::default(),
        }
    }

    /// The user's own decision for one step: the file may be the requested one
    /// or another they picked instead. Never call this from workflow data.
    pub fn grant(&mut self, place: impl Into<ReadPlace>, requested: String, file: SelectedFile) {
        self.insert(
            place.into(),
            Some(requested),
            Held::File(State::Selected(file)),
        );
    }

    /// Let one step ask whether `folder` has a file called `name`.
    pub fn grant_presence(
        &mut self,
        place: impl Into<ReadPlace>,
        requested: String,
        folder: SelectedFolder,
        name: String,
    ) {
        self.insert(place.into(), Some(requested), Held::Name(folder, name));
    }

    /// Let one step list the files directly in `folder`.
    pub fn grant_listing(
        &mut self,
        place: impl Into<ReadPlace>,
        requested: String,
        folder: SelectedFolder,
    ) {
        self.insert(place.into(), Some(requested), Held::Listing(folder));
    }

    /// Let one step that computes its paths read files inside `folder`.
    pub fn grant_inside(&mut self, place: impl Into<ReadPlace>, folder: SelectedFolder) {
        self.insert(place.into(), None, Held::Inside(folder, HashMap::new()));
    }

    fn insert(&mut self, place: ReadPlace, requested: Option<String>, held: Held) {
        let grant = FileGrant { requested, held };
        self.files.get_mut().insert(place, grant);
    }

    fn with<T>(
        &self,
        read: FileRead<'_>,
        act: impl FnOnce(&mut Held) -> Result<T, ReadError>,
    ) -> Result<T, ReadError> {
        let mut files = self.files.borrow_mut();
        let grant = files
            .get_mut(&place(read.calls, read.node))
            .filter(|grant| grant.requested.as_deref().is_none_or(|p| p == read.path))
            .ok_or(ReadError::Denied)?;
        act(&mut grant.held)
    }

    fn one_file(
        state: &mut State,
        limit: usize,
        check: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError> {
        // A refused or interrupted read never becomes readable again.
        let result = match std::mem::replace(state, State::Refused(ReadError::Denied)) {
            State::Selected(file) => match over(file.size(), limit) {
                Ok(()) => file.capture_with(check),
                Err(excess) => Err(excess.into()),
            },
            State::Read(held) => held.compare(check).map(|()| held),
            State::Refused(error) => Err(error),
        };
        match result {
            Ok(held) => {
                over(held.bytes.len(), limit)?;
                let bytes = held.bytes.to_vec();
                *state = State::Read(held);
                Ok(bytes)
            }
            Err(error) => {
                *state = State::Refused(error);
                Err(error)
            }
        }
    }
}

fn place(calls: &[Id], node: &Id) -> ReadPlace {
    ReadPlace {
        calls: calls.to_vec(),
        node: node.clone(),
    }
}

fn over(size: usize, limit: usize) -> Result<(), Excess> {
    Quantity::FileBytes.within(size as u64, limit)
}

fn info(file: &SelectedFile, check: &ReadCheck<'_>) -> Result<FileInfo, ReadError> {
    Ok(FileInfo {
        modified: file.modified(check)?,
        path: file.scope().to_owned(),
        size: file.size() as u64,
    })
}

impl FileHost for FileGrants {
    fn begin_preview_attempt(&self) {
        for grant in self.files.borrow_mut().values_mut() {
            if let Held::Inside(_, seen) = &mut grant.held {
                seen.clear();
            }
        }
    }

    fn grants(&self, run: &RunKey, claim: FileClaim<'_>) -> bool {
        run == &self.run
            && self
                .files
                .borrow()
                .get(&place(claim.calls, claim.node))
                .is_some_and(|grant| {
                    grant.requested.as_deref() == claim.path
                        && matches!(
                            (claim.access, &grant.held),
                            (Access::Content { .. } | Access::Facts, Held::File(_))
                                | (Access::Presence, Held::Name(..))
                                | (Access::Names, Held::Listing(_))
                                | (
                                    Access::Content { .. } | Access::Facts | Access::Presence,
                                    Held::Inside(..)
                                )
                        )
                })
    }

    fn content(
        &self,
        read: FileRead<'_>,
        limit: usize,
        check: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError> {
        self.with(read, |held| match held {
            Held::File(state) => Self::one_file(state, limit, check),
            Held::Inside(folder, seen) => {
                let file = folder.file(read.path, limit as u64, check)?;
                let held = file.capture_with(check)?;
                let version = held.digest(check)?;
                // A path that comes back in a later round is the same version.
                match seen.insert(read.path.to_owned(), version) {
                    Some(before) if before != version => Err(ReadError::Changed),
                    _ => Ok(held.bytes.into()),
                }
            }
            Held::Name(..) | Held::Listing(_) => Err(ReadError::Denied),
        })
    }

    fn version(&self, read: FileRead<'_>, check: &ReadCheck<'_>) -> Option<FileVersion> {
        let selected = |file: &SelectedFile| {
            file.verify(check)?;
            Ok(FileVersion {
                stamp: file.stamp.clone(),
                size: file.len,
                path: file.scope.clone(),
            })
        };
        self.with(read, |held| match held {
            Held::File(State::Selected(file)) => selected(file),
            Held::File(State::Read(file)) => {
                file.verify(check)?;
                Ok(FileVersion {
                    stamp: file.stamp.clone(),
                    size: file.source_len,
                    path: file.scope.clone(),
                })
            }
            Held::Inside(folder, _) => selected(&folder.file(read.path, u64::MAX, check)?),
            _ => Err(ReadError::Denied),
        })
        .ok()
    }

    fn info(&self, read: FileRead<'_>, check: &ReadCheck<'_>) -> Result<FileInfo, ReadError> {
        self.with(read, |held| match held {
            Held::File(State::Selected(file)) => info(file, check),
            Held::Inside(folder, _) => info(&folder.file(read.path, u64::MAX, check)?, check),
            _ => Err(ReadError::Denied),
        })
    }

    fn exists(&self, read: FileRead<'_>, check: &ReadCheck<'_>) -> Result<bool, ReadError> {
        self.with(read, |held| match held {
            Held::Name(folder, name) => {
                let path = format!("{}{}{name}", folder.scope(), std::path::MAIN_SEPARATOR);
                folder.contains(&path, check)
            }
            Held::Inside(folder, _) => folder.contains(read.path, check),
            _ => Err(ReadError::Denied),
        })
    }

    fn list(
        &self,
        read: FileRead<'_>,
        keep: &dyn Fn(&str) -> bool,
        check: &ReadCheck<'_>,
    ) -> Result<Vec<String>, ReadError> {
        self.with(read, |held| match held {
            Held::Listing(folder) => folder.files(keep, check),
            _ => Err(ReadError::Denied),
        })
    }
}
