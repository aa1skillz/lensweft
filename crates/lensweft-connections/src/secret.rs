use crate::{Connection, ConnectionId, SavedConnection};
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

/// A list contains metadata only. A save without a new key is a checked rename.
pub trait ConnectionStore: SecretStore + Send + Sync {
    fn list(&self) -> Result<Vec<SavedConnection>, StoreError>;
    fn save(&self, saved: &SavedConnection, secret: Option<&Secret>) -> Result<(), StoreError>;
    fn remove_saved(&self, saved: &SavedConnection) -> Result<(), StoreError>;
}

pub(super) struct Entry {
    pub connection: Connection,
    pub name: Option<String>,
    pub secret: Secret,
}

impl Entry {
    pub fn new(connection: &Connection, secret: &Secret) -> Self {
        Self {
            connection: connection.renewed(),
            name: None,
            secret: Secret(secret.0.clone()),
        }
    }

    pub fn checked(&self, expected: &Connection) -> Result<(), StoreError> {
        // Unnamed entries are for the low-level SecretStore API only.
        let same = self.connection.versioned()
            && self.connection.id() == expected.id()
            && self.connection.binding() == expected.binding()
            && (self.connection.version == expected.version
                || (self.name.is_none() && !expected.versioned()));
        same.then_some(()).ok_or(StoreError::OtherConnection)
    }

    pub fn matches(&self, saved: &SavedConnection) -> Result<(), StoreError> {
        (self.connection == *saved.connection() && self.name.is_some())
            .then_some(())
            .ok_or(StoreError::OtherConnection)
    }

    // Called with the writer lock held. Reuse only the exact blob just read and
    // checked. A blind preserve-on-write could attach a different host's key.
    pub fn save(
        current: Option<&Self>,
        saved: &SavedConnection,
        secret: Option<&Secret>,
    ) -> Result<Self, StoreError> {
        let connection = saved.connection();
        if let Some(entry) = current {
            entry.matches(saved)?;
        } else if connection.versioned() {
            return Err(StoreError::OtherConnection);
        }
        let mut entry = match secret {
            Some(secret) => Self::new(connection, secret),
            None => {
                let old = current.ok_or(StoreError::OtherConnection)?;
                old.checked(connection)?;
                Self {
                    connection: old.connection.clone(),
                    name: None,
                    secret: Secret(old.secret.0.clone()),
                }
            }
        };
        entry.name = Some(saved.name().into());
        Ok(entry)
    }
}

type Kept = HashMap<ConnectionId, Entry>;

/// For tests. It forgets everything with the program.
#[derive(Default)]
pub struct MemoryStore(Mutex<Kept>);

impl MemoryStore {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ConnectionStore for MemoryStore {
    fn list(&self) -> Result<Vec<SavedConnection>, StoreError> {
        Ok(self
            .kept()
            .values()
            .filter_map(|entry| SavedConnection::new(entry.connection.clone(), entry.name.clone()?))
            .collect())
    }

    fn save(&self, saved: &SavedConnection, secret: Option<&Secret>) -> Result<(), StoreError> {
        let mut kept = self.kept();
        let id = saved.connection().id();
        let entry = Entry::save(kept.get(id), saved, secret)?;
        kept.insert(id.clone(), entry);
        Ok(())
    }

    fn remove_saved(&self, saved: &SavedConnection) -> Result<(), StoreError> {
        let mut kept = self.kept();
        let id = saved.connection().id();
        kept.get(id).ok_or(StoreError::Missing)?.matches(saved)?;
        kept.remove(id);
        Ok(())
    }
}

impl SecretStore for MemoryStore {
    fn read(&self, connection: &Connection) -> Result<Secret, StoreError> {
        let kept = self.kept();
        let entry = kept.get(connection.id()).ok_or(StoreError::Missing)?;
        entry.checked(connection)?;
        Ok(Secret(entry.secret.0.clone()))
    }

    fn write(&self, connection: &Connection, secret: &Secret) -> Result<(), StoreError> {
        self.kept()
            .insert(connection.id().clone(), Entry::new(connection, secret));
        Ok(())
    }

    fn remove(&self, id: &ConnectionId) -> Result<(), StoreError> {
        self.kept().remove(id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_entries_require_reentry_and_new_bindings_round_trip() {
        let store = MemoryStore::default();
        let id = ConnectionId::new("fixture").unwrap();
        let connection =
            Connection::from_binding(id.clone(), "orders.example.invalid bearer").unwrap();
        assert!(!connection.versioned());
        store.kept().insert(
            id.clone(),
            Entry {
                connection,
                name: Some("Orders".into()),
                secret: Secret::new("fixture".to_string().into()).unwrap(),
            },
        );
        let old = store.list().unwrap().pop().unwrap();
        assert!(store.read(old.connection()).is_err());
        assert_eq!(store.save(&old, None), Err(StoreError::OtherConnection));
        store
            .save(
                &old,
                Some(&Secret::new("replacement".to_string().into()).unwrap()),
            )
            .unwrap();
        let new = store.list().unwrap().pop().unwrap();
        assert!(new.connection().versioned());
        let binding = new.connection().stored_binding();
        assert_eq!(
            Connection::from_binding(id, &binding).as_ref(),
            Some(new.connection())
        );
        assert!(store.read(new.connection()).is_ok());
        assert!(store.read(old.connection()).is_err());
    }
}
