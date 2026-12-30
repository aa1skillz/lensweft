use crate::{
    secret::Entry, Connection, ConnectionId, ConnectionStore, SavedConnection, Secret, SecretStore,
    StoreError,
};
use std::ptr;
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, GetLastError, ERROR_NOT_FOUND, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0,
    },
    Security::Credentials::{
        CredDeleteW, CredEnumerateW, CredFree, CredReadW, CredWriteW, CREDENTIALW,
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
    },
    System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
};
use zeroize::{Zeroize, Zeroizing};

/// The Credential Manager of Windows: for this user on this computer. Other
/// programs of the same user can read it too.
pub struct WindowsStore;

const PREFIX: &str = "Lensweft/connection/";

fn target(id: &ConnectionId) -> Vec<u16> {
    wide(&format!("{PREFIX}{}", id.as_str()))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

// Serialize the read/check/write sequence between Studio processes. No UI
// thread takes this lock. Even an abandoned mutex requires a fresh read.
struct Writer(HANDLE);

impl Writer {
    fn acquire() -> Result<Self, StoreError> {
        let name = wide(r"Global\Lensweft.ConnectionWriter.v1");
        // SAFETY: name stays NUL-terminated, using default security attributes.
        let handle = unsafe { CreateMutexW(ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(last_error());
        }
        // SAFETY: the handle is live until the close below or Drop.
        match unsafe { WaitForSingleObject(handle, 5000) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(handle)),
            status => {
                // SAFETY: no ownership acquired. Close our only handle.
                unsafe { CloseHandle(handle) };
                Err(StoreError::System(status))
            }
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        // SAFETY: this thread owns the mutex and its only local handle.
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

/// Of the call just before.
fn last_error() -> StoreError {
    // SAFETY: it only reads the error of this thread.
    match unsafe { GetLastError() } {
        ERROR_NOT_FOUND => StoreError::Missing,
        code => StoreError::System(code),
    }
}

fn read(id: &ConnectionId) -> Result<Entry, StoreError> {
    let target = target(id);
    let mut found: *mut CREDENTIALW = ptr::null_mut();
    // SAFETY: `target` ends with zero and `found` takes one pointer.
    if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) } == 0 {
        return Err(last_error());
    }
    // SAFETY: the call gave one entry, which is ours until CredFree.
    let entry = unsafe { &*found };
    let info = metadata(entry);
    let (blob, length) = (entry.CredentialBlob, entry.CredentialBlobSize as usize);
    let bytes: &mut [u8] = if blob.is_null() {
        &mut []
    } else {
        // SAFETY: the blob has this many bytes, in the same block of memory.
        unsafe { std::slice::from_raw_parts_mut(blob, length) }
    };
    let text = std::str::from_utf8(bytes).map(|text| Zeroizing::new(text.to_owned()));
    let secret = text.ok().and_then(Secret::new);
    bytes.zeroize();
    // SAFETY: from CredReadW, freed once, and not used after this.
    unsafe { CredFree(found.cast()) };
    let (connection, name) = info.ok_or(StoreError::OtherConnection)?;
    Ok(Entry {
        connection,
        name,
        secret: secret.ok_or(StoreError::Unreadable)?,
    })
}

impl SecretStore for WindowsStore {
    fn read(&self, connection: &Connection) -> Result<Secret, StoreError> {
        let entry = read(connection.id())?;
        entry.checked(connection)?;
        Ok(entry.secret)
    }

    fn write(&self, connection: &Connection, secret: &Secret) -> Result<(), StoreError> {
        let _writer = Writer::acquire()?;
        write(&Entry::new(connection, secret))
    }

    fn remove(&self, id: &ConnectionId) -> Result<(), StoreError> {
        let _writer = Writer::acquire()?;
        remove(id)
    }
}

fn remove(id: &ConnectionId) -> Result<(), StoreError> {
    let target = target(id);
    // SAFETY: `target` ends with zero.
    if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } != 0 {
        return Ok(());
    }
    match last_error() {
        StoreError::Missing => Ok(()),
        error => Err(error),
    }
}

impl ConnectionStore for WindowsStore {
    /// List only entries with valid Studio display metadata. Never return a credential blob.
    fn list(&self) -> Result<Vec<SavedConnection>, StoreError> {
        let filter = wide(&format!("{PREFIX}*"));
        let mut count = 0;
        let mut found = ptr::null_mut();
        // SAFETY: the filter ends in zero and the arguments are valid output pointers.
        if unsafe { CredEnumerateW(filter.as_ptr(), 0, &mut count, &mut found) } == 0 {
            return match last_error() {
                StoreError::Missing => Ok(Vec::new()),
                error => Err(error),
            };
        }
        let mut saved = Vec::new();
        for at in 0..count as usize {
            // SAFETY: the call returned count pointers in the block owned by found.
            let entry = unsafe { &**found.add(at) };
            // SAFETY: the blob points to this many bytes within the allocated block.
            if !entry.CredentialBlob.is_null() {
                unsafe {
                    std::slice::from_raw_parts_mut(
                        entry.CredentialBlob,
                        entry.CredentialBlobSize as usize,
                    )
                }
                .zeroize();
            }
            if let Some(metadata) = metadata(entry)
                .and_then(|(connection, name)| SavedConnection::new(connection, name?))
            {
                saved.push(metadata);
            }
        }
        // SAFETY: the enumeration allocated one block, now no longer in use.
        unsafe { CredFree(found.cast()) };
        saved.sort_by(|a, b| {
            a.name()
                .cmp(b.name())
                .then_with(|| a.connection().id().cmp(b.connection().id()))
        });
        Ok(saved)
    }

    fn save(&self, saved: &SavedConnection, secret: Option<&Secret>) -> Result<(), StoreError> {
        let _writer = Writer::acquire()?;
        let current = match read(saved.connection().id()) {
            Ok(entry) => Some(entry),
            Err(StoreError::Missing) => None,
            Err(error) => return Err(error),
        };
        write(&Entry::save(current.as_ref(), saved, secret)?)
    }

    fn remove_saved(&self, saved: &SavedConnection) -> Result<(), StoreError> {
        let _writer = Writer::acquire()?;
        let id = saved.connection().id();
        read(id)?.matches(saved)?;
        remove(id)
    }
}

fn metadata(entry: &CREDENTIALW) -> Option<(Connection, Option<String>)> {
    if entry.Type != CRED_TYPE_GENERIC {
        return None;
    }
    // SAFETY: the entry is from Credential Manager. These fields are null or NUL-terminated.
    let (target, binding, name) = unsafe {
        (
            text(entry.TargetName)?,
            text(entry.UserName)?,
            if entry.Comment.is_null() {
                None
            } else {
                Some(text(entry.Comment)?)
            },
        )
    };
    let id = ConnectionId::new(target.strip_prefix(PREFIX)?)?;
    Some((Connection::from_binding(id, &binding)?, name))
}

/// SAFETY: raw is null or points to a NUL-terminated UTF-16 field of a returned credential.
unsafe fn text(raw: *const u16) -> Option<String> {
    if raw.is_null() {
        return None;
    }
    for length in 0..=1024 {
        // SAFETY: the loop stops at the first zero.
        if unsafe { *raw.add(length) } == 0 {
            // SAFETY: all units before this terminator are in the same field.
            return String::from_utf16(unsafe { std::slice::from_raw_parts(raw, length) }).ok();
        }
    }
    None
}

fn write(entry: &Entry) -> Result<(), StoreError> {
    let mut target = target(entry.connection.id());
    let mut binding = wide(&entry.connection.stored_binding());
    let mut name = entry.name.as_deref().map(wide);
    let mut blob = Zeroizing::new(entry.secret.reveal().as_bytes().to_vec());
    let entry = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: target.as_mut_ptr(),
        Comment: name
            .as_mut()
            .map_or(ptr::null_mut(), |name| name.as_mut_ptr()),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: binding.as_mut_ptr(),
        ..Default::default()
    };
    // SAFETY: all buffers live until after the call, which copies them.
    match unsafe { CredWriteW(&entry, 0) } {
        0 => Err(last_error()),
        _ => Ok(()),
    }
}
