use super::{Error, Result};
use std::{sync::mpsc, thread, time::Duration};

#[derive(PartialEq)]
pub enum Status {
    Good,
    Revoked,
    Unknown,
}

impl Status {
    pub fn result(self) -> Result<()> {
        match self {
            Self::Good => Ok(()),
            Self::Revoked => Err(Error::Revoked),
            Self::Unknown => Err(Error::RevocationUnknown),
        }
    }
}

pub fn verify(
    cached: Status,
    timeout: Duration,
    online: impl FnOnce() -> Status + Send + 'static,
) -> Result<()> {
    if cached != Status::Unknown {
        return cached.result();
    }
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let _ = tx.send(online());
    });
    match rx.recv_timeout(timeout) {
        Ok(status) => status.result(),
        Err(mpsc::RecvTimeoutError::Timeout) => Err(Error::RevocationTimeout),
        Err(_) => Err(Error::RevocationUnknown),
    }
}

#[test]
fn cache_then_one_bounded_retry() {
    use Status::*;
    let bound = Duration::from_secs(1);
    assert_eq!(verify(Good, bound, || panic!()), Ok(()));
    assert_eq!(verify(Revoked, bound, || panic!()), Err(Error::Revoked));
    assert_eq!(verify(Unknown, bound, || Good), Ok(()));
    assert_eq!(
        verify(Unknown, bound, || Unknown),
        Err(Error::RevocationUnknown)
    );
    assert_eq!(verify(Unknown, bound, || Revoked), Err(Error::Revoked));
    let (tx, rx) = mpsc::channel::<()>();
    assert_eq!(
        verify(Unknown, Duration::from_millis(5), move || {
            let _ = rx.recv_timeout(bound);
            Good
        }),
        Err(Error::RevocationTimeout)
    );
    drop(tx);
}
