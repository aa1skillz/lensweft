use crate::{Connection, ConnectionId, Secret, SecretStore, StoreError};
use std::ptr;
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_NOT_FOUND},
    Security::Credentials::{
        CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
        CRED_TYPE_GENERIC,
    },
};
use zeroize::{Zeroize, Zeroizing};

/// The Credential Manager of Windows: for this user on this computer. Other
/// programs of the same user can read it too.
pub struct WindowsStore;

fn target(id: &ConnectionId) -> Vec<u16> {
    wide(&format!("Lensweft/connection/{}", id.as_str()))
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
        let mut target = target(connection.id());
        // Shown by Windows as the user name of the entry.
        let mut binding = wide(&connection.binding());
        let mut blob = Zeroizing::new(secret.reveal().as_bytes().to_vec());
        let entry = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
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
