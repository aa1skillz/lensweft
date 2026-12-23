//! The files a user confirmed for one run. Each belongs to one step and to
//! the exact file that was open when the user chose it.
use crate::runtime_v1::{FileHost, FileRead, ReadCheck, RunKey};
use crate::{GrantKey, ReadError, ReadGrant, SelectedFile};
use lensweft_editor::Id;
use std::{cell::RefCell, collections::HashMap};

enum State {
    /// Chosen, not read yet.
    Selected(SelectedFile),
    /// Read once in this run. A later read must find the same version.
    Read(ReadGrant),
    Refused(ReadError),
}

struct FileGrant {
    /// The path the step asked for when the user confirmed it.
    requested: String,
    state: State,
}

/// Lives as long as the run that it was made for.
pub struct FileGrants {
    run: RunKey,
    files: RefCell<HashMap<Id, FileGrant>>,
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
    pub fn grant(&mut self, node: Id, requested: String, file: SelectedFile) {
        self.files.get_mut().insert(
            node,
            FileGrant {
                requested,
                state: State::Selected(file),
            },
        );
    }

    fn capture(
        &self,
        node: &Id,
        file: SelectedFile,
        check: &ReadCheck<'_>,
    ) -> Result<ReadGrant, ReadError> {
        let pinned = file.capture_with(check)?;
        let key = GrantKey {
            revision_hash: self.run.revision_hash,
            profile_id: format!(
                "{}/{}/{}/{}",
                self.run.workflow_id.as_str(),
                self.run.revision,
                self.run.generation,
                node.as_str()
            ),
            capability: "file.read".into(),
            scope: pinned.scope.clone(),
            resource_digest: pinned.resource_digest(),
        };
        ReadGrant::from_authority(key, pinned)
    }
}

impl FileHost for FileGrants {
    fn grants(&self, run: &RunKey, read: FileRead<'_>) -> bool {
        run == &self.run
            && self
                .files
                .borrow()
                .get(read.node)
                .is_some_and(|grant| grant.requested == read.path)
    }

    fn content(
        &self,
        read: FileRead<'_>,
        limit: usize,
        check: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError> {
        let mut files = self.files.borrow_mut();
        let grant = files
            .get_mut(read.node)
            .filter(|grant| grant.requested == read.path)
            .ok_or(ReadError::Denied)?;
        // A refused or interrupted read never becomes readable again.
        let state = std::mem::replace(&mut grant.state, State::Refused(ReadError::Denied));
        let result = match state {
            State::Selected(file) if file.size() > limit => Err(ReadError::TooLarge),
            State::Selected(file) => self.capture(read.node, file, check),
            State::Read(held) => held.resource.compare(check).map(|()| held),
            State::Refused(error) => Err(error),
        };
        match result {
            Ok(held) if held.resource.bytes.len() <= limit => {
                let bytes = held.resource.bytes.to_vec();
                grant.state = State::Read(held);
                Ok(bytes)
            }
            Ok(_) => Err(ReadError::TooLarge),
            Err(error) => {
                grant.state = State::Refused(error);
                Err(error)
            }
        }
    }
}
