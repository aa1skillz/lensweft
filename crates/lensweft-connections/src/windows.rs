use crate::{
    Connection, ConnectionId, Host, Method, SavedConnection, Secret, SecretStore, StoreError,
};
use std::ptr;
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_NOT_FOUND},
    Security::Credentials::{
        CredDeleteW, CredEnumerateW, CredFree, CredReadW, CredWriteW, CREDENTIALW,
        CRED_PERSIST_LOCAL_MACHINE, CRED_PRESERVE_CREDENTIAL_BLOB, CRED_TYPE_GENERIC,
    },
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

/// Whether the text at `text`, up to its zero, is `wanted`, which has its own.
///
/// # Safety
/// `text` is null or points to a text that ends with zero.
unsafe fn is_text(text: *const u16, wanted: &[u16]) -> bool {
    // SAFETY: the reading ends at the first unit that differs, so never behind the
    // zero of `text`.
    !text.is_null() && (0..wanted.len()).all(|at| unsafe { *text.add(at) } == wanted[at])
}

/// Of the call just before.
fn last_error() -> StoreError {
    // SAFETY: it only reads the error of this thread.
    match unsafe { GetLastError() } {
        ERROR_NOT_FOUND => StoreError::Missing,
        code => StoreError::System(code),
    }
}

impl SecretStore for WindowsStore {
    fn read(&self, connection: &Connection) -> Result<Secret, StoreError> {
        let target = target(connection.id());
        let binding = wide(&connection.binding());
        let mut found: *mut CREDENTIALW = ptr::null_mut();
        // SAFETY: `target` ends with zero and `found` takes one pointer.
        if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) } == 0 {
            return Err(last_error());
        }
        // SAFETY: the call gave one entry, which is ours until CredFree.
        let entry = unsafe { &*found };
        // SAFETY: the user name is null or ends with zero, in the same block.
        let same = unsafe { is_text(entry.UserName, &binding) };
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
        if !same {
            return Err(StoreError::OtherConnection);
        }
        secret.ok_or(StoreError::Unreadable)
    }

    fn write(&self, connection: &Connection, secret: &Secret) -> Result<(), StoreError> {
        write(connection, None, Some(secret))
    }

    fn remove(&self, id: &ConnectionId) -> Result<(), StoreError> {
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
}

impl WindowsStore {
    /// List only entries with valid Studio display metadata. Never return a credential blob.
    pub fn list(&self) -> Result<Vec<SavedConnection>, StoreError> {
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
            if let Some(metadata) = metadata(entry) {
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

    /// Save metadata with a new sign-in value, or preserve the current blob when renaming.
    pub fn save(&self, saved: &SavedConnection, secret: Option<&Secret>) -> Result<(), StoreError> {
        write(saved.connection(), Some(saved.name()), secret)
    }
}

fn metadata(entry: &CREDENTIALW) -> Option<SavedConnection> {
    if entry.Type != CRED_TYPE_GENERIC {
        return None;
    }
    // SAFETY: the entry is from Credential Manager. These fields are null or NUL-terminated.
    let (target, binding, name) = unsafe {
        (
            text(entry.TargetName)?,
            text(entry.UserName)?,
            text(entry.Comment)?,
        )
    };
    let id = ConnectionId::new(target.strip_prefix(PREFIX)?)?;
    let (host, method) = binding.split_once(' ')?;
    let method = match method {
        "bearer" => Method::Bearer,
        "key" => Method::BasicKey,
        _ => match method.split_once(' ')? {
            ("basic", user) => Method::Basic { user: user.into() },
            ("header", name) => Method::Header { name: name.into() },
            _ => return None,
        },
    };
    SavedConnection::new(Connection::new(id, Host::read(host)?, method)?, name)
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

fn write(
    connection: &Connection,
    name: Option<&str>,
    secret: Option<&Secret>,
) -> Result<(), StoreError> {
    let mut target = target(connection.id());
    let mut binding = wide(&connection.binding());
    let mut name = name.map(wide);
    let mut blob = secret.map(|secret| Zeroizing::new(secret.reveal().as_bytes().to_vec()));
    let entry = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: target.as_mut_ptr(),
        Comment: name
            .as_mut()
            .map_or(ptr::null_mut(), |name| name.as_mut_ptr()),
        CredentialBlobSize: blob.as_ref().map_or(0, |blob| blob.len() as u32),
        CredentialBlob: blob
            .as_mut()
            .map_or(ptr::null_mut(), |blob| blob.as_mut_ptr()),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: binding.as_mut_ptr(),
        ..Default::default()
    };
    let flags = if secret.is_none() {
        CRED_PRESERVE_CREDENTIAL_BLOB
    } else {
        0
    };
    // SAFETY: all buffers live until after the call, which copies them.
    match unsafe { CredWriteW(&entry, flags) } {
        0 => Err(last_error()),
        _ => Ok(()),
    }
}
