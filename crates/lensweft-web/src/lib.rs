//! One reading request (GET) to one https address.
//!
//! It follows no redirect, keeps no cookie, signs in nowhere by itself and says
//! nothing about the computer or its user. Whoever calls it has the consent for
//! the host. Nothing in Lensweft calls it yet.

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
    /// The certificate is missing, too old, or for another name.
    Certificate,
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
