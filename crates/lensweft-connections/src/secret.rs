use crate::{Connection, ConnectionId};
use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
};
use zeroize::Zeroizing;

/// The most that the store of Windows takes for one entry (`CRED_MAX_CREDENTIAL_BLOB_SIZE`).
pub const MAX_SECRET_BYTES: usize = 5 * 512;

/// A password or key. It cannot be printed, copied or saved by accident, and its
/// memory is wiped when it is dropped.
pub struct Secret(Zeroizing<String>);

impl Secret {
    /// None when it is empty, longer than the store takes, or has a character that
    /// would end the header it is sent in.
    pub fn new(text: Zeroizing<String>) -> Option<Self> {
        let fits = (1..=MAX_SECRET_BYTES).contains(&text.len());
        (fits && !crate::has_control(&text)).then_some(Self(text))
    }

    pub(crate) fn reveal(&self) -> &str {
        &self.0
    }
}

/// Why the store did not do it. The number is the one of the system.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StoreError {
    /// Nothing is kept for this connection.
    Missing,
    /// What is kept was typed for another host or another way of sending. It has to
    /// be typed again.
    OtherConnection,
    /// What is kept is not a secret that this program wrote.
    Unreadable,
    System(u32),
}

/// Keeps one secret for each connection, and what it was typed for.
pub trait SecretStore {
    fn read(&self, connection: &Connection) -> Result<Secret, StoreError>;
    /// Takes the place of an older one.
    fn write(&self, connection: &Connection, secret: &Secret) -> Result<(), StoreError>;
    /// Taking away what is not there is no error.
    fn remove(&self, id: &ConnectionId) -> Result<(), StoreError>;
}

type Kept = HashMap<ConnectionId, (String, Zeroizing<String>)>;

/// For tests. It forgets everything with the program.
#[derive(Default)]
pub struct MemoryStore(Mutex<Kept>);

impl MemoryStore {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SecretStore for MemoryStore {
    fn read(&self, connection: &Connection) -> Result<Secret, StoreError> {
        let kept = self.kept();
        let (binding, secret) = kept.get(connection.id()).ok_or(StoreError::Missing)?;
        if *binding != connection.binding() {
            return Err(StoreError::OtherConnection);
        }
        Ok(Secret(secret.clone()))
    }

    fn write(&self, connection: &Connection, secret: &Secret) -> Result<(), StoreError> {
        let entry = (connection.binding(), secret.0.clone());
        self.kept().insert(connection.id().clone(), entry);
        Ok(())
    }

    fn remove(&self, id: &ConnectionId) -> Result<(), StoreError> {
        self.kept().remove(id);
        Ok(())
    }
}
