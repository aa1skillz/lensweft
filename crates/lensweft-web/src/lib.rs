//! One reading request (GET) to one https address.
//!
//! It follows no redirect, keeps no cookie, signs in nowhere by itself and says
//! nothing about the computer or its user. Whoever calls it has the consent for
//! the host. The runtime binds that consent to a single run.

mod address;
#[cfg(windows)]
mod windows;

pub use address::{Address, MAX_ADDRESS_BYTES};
#[cfg(windows)]
pub use windows::get;

use lensweft_connections::Host;
use std::time::Duration;

/// How much and how long.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Of the answer, counted while it arrives.
    pub bytes: usize,
    /// From the start to the last byte.
    pub time: Duration,
}

/// What the server said, whatever the status is.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Answer {
    pub status: u16,
    pub content_type: Option<String>,
    /// Where a redirect would lead, when that is a plain https host or this one.
    pub redirect: Option<Host>,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WebError {
    /// The connection is for another host, or its secret cannot be sent.
    Refused(lensweft_connections::Refused),
    /// No server has this name.
    NoSuchHost,
    NoConnection,
    /// Too many requests are still ending.
    TooManyRequestsEnding,
    /// The certificate is missing, too old, or for another name.
    Certificate,
    /// The service requires mutual TLS, which this host does not offer.
    ClientCertificate,
    TimedOut,
    TooLarge,
    /// The server does not say where its answer ends, so nobody can know whether
    /// all of it came.
    UnknownEnd,
    /// The answer is packed in a way that was not asked for.
    Packed,
    Stopped,
    /// The number is the one of the system.
    System(u32),
}

/// Untrusted wire data has no Debug or accessor. Even the live transport must
/// pass through strict text decoding before looking for credential echoes.
pub struct WireAnswer<'a> {
    answer: Answer,
    credentials: Option<(
        &'a lensweft_connections::Connection,
        &'a lensweft_connections::Secret,
    )>,
}

impl<'a> WireAnswer<'a> {
    pub fn new(
        answer: Answer,
        credentials: Option<(
            &'a lensweft_connections::Connection,
            &'a lensweft_connections::Secret,
        )>,
    ) -> Self {
        Self {
            answer,
            credentials,
        }
    }

    /// Body size before decoding or credential masking.
    pub fn wire_bytes(&self) -> usize {
        self.answer.bytes.len()
    }

    pub fn finish<E>(
        self,
        decode: impl FnOnce(&Answer) -> Result<String, E>,
        check: impl FnMut() -> Result<(), E>,
    ) -> Result<Answer, E> {
        let mut answer = self.answer;
        if let Some((connection, secret)) = self.credentials {
            answer.redirect = None;
            if (200..300).contains(&answer.status) {
                let text = decode(&answer)?;
                answer.bytes = connection.hide_checked(secret, text.into_bytes(), check)?;
            } else {
                answer.bytes.clear();
            }
            answer.content_type = None;
        }
        Ok(answer)
    }
}
