//! The host's immutable selection for one confirmed run.
use super::*;
use lensweft_connections::{Connection, Secret, SecretStore, StoreError};

use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{sync_channel, RecvTimeoutError},
        Arc,
    },
    time::Instant,
};

type Store = Arc<dyn SecretStore + Send + Sync>;
const UNAVAILABLE: WebProblem = WebProblem::Refused(WebRefusal::NoConnection);

// A synchronous system read cannot be cancelled. Bound abandoned readers
// across runs. They own no transport, and a late Secret is wiped on drop.
static READERS: AtomicUsize = AtomicUsize::new(0);
struct Reader<'a>(&'a AtomicUsize);

impl<'a> Reader<'a> {
    fn take(readers: &'a AtomicUsize) -> Result<Self, WebProblem> {
        readers
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < 8).then_some(n + 1)
            })
            .map_err(|_| WebError::TooManyRequestsEnding)?;
        Ok(Self(readers))
    }
}

impl Drop for Reader<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn remaining(end: Instant, stopped: &dyn Fn() -> bool) -> Result<Duration, WebProblem> {
    if stopped() {
        return Err(WebError::Stopped.into());
    }
    let left = end.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(WebError::TimedOut.into());
    }
    Ok(left)
}

fn read_secret(
    store: Store,
    connection: Connection,
    end: Instant,
    stopped: &dyn Fn() -> bool,
) -> Result<Secret, WebProblem> {
    remaining(end, stopped)?;
    let pinned = connection.versioned();
    let reader = Reader::take(&READERS)?;
    let (give, take) = sync_channel(1);
    std::thread::Builder::new()
        .name("credential read".into())
        .spawn(move || {
            let result = store.read(&connection);
            drop(reader);
            let _ = give.send(result);
        })
        .map_err(|_| UNAVAILABLE)?;
    loop {
        let left = remaining(end, stopped)?;
        match take.recv_timeout(left.min(Duration::from_millis(10))) {
            Ok(result) => {
                remaining(end, stopped)?;
                return result.map_err(|error| match error {
                    StoreError::OtherConnection | StoreError::Missing if pinned => {
                        WebProblem::Refused(WebRefusal::ConnectionChanged)
                    }
                    _ => UNAVAILABLE,
                });
            }
            Err(RecvTimeoutError::Disconnected) => return Err(UNAVAILABLE),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// A transport must bind the same credentials to the answer and never log wire data.
pub type WebGet = for<'a> fn(
    &Address,
    Option<(&'a Connection, &'a Secret)>,
    Limits,
    &dyn Fn() -> bool,
) -> Result<lensweft_web::WireAnswer<'a>, WebError>;

/// Construct only after showing the selected needs and connections to the user.
/// Keep the same snapshot through preflight and execution. Never construct for
/// preview. A missing connection must not turn into an anonymous request.
/// Stop ends the wait: a request that has begun may still reach the server, for
/// up to 300 seconds. The form must say so. Do not use this host for requests
/// that write before the transport can cancel them.
pub struct ConfirmedWeb<'a> {
    pub run: &'a RunKey,
    pub confirmed: &'a [WebNeed],
    pub connections: &'a [Connection],
    pub store: Store,
    /// Additional host cancellation independent of the runtime's run control.
    pub preflight_stopped: &'a dyn Fn() -> bool,
    pub send: WebGet,
}

impl<'a> ConfirmedWeb<'a> {
    /// For one explicit confirmation only. Drop this host when the run ends.
    #[cfg(windows)]
    pub fn windows(
        run: &'a RunKey,
        confirmed: &'a [WebNeed],
        connections: &'a [Connection],
        preflight_stopped: &'a dyn Fn() -> bool,
    ) -> Self {
        Self {
            run,
            confirmed,
            connections,
            store: Arc::new(lensweft_connections::WindowsStore),
            preflight_stopped,
            send: lensweft_web::get,
        }
    }

    fn need(&self, calls: &[Id], node: &Id) -> Result<&WebNeed, WebRefusal> {
        let mut found = self
            .confirmed
            .iter()
            .filter(|n| n.calls == calls && n.node == *node);
        let need = found.next().ok_or(WebRefusal::NotConfirmed)?;
        if found.next().is_some() {
            return Err(WebRefusal::NotConfirmed);
        }
        Ok(need)
    }

    fn credentials(
        &self,
        need: &WebNeed,
        end: Instant,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Option<(&Connection, Secret)>, WebProblem> {
        let Some(id) = &need.connection else {
            return Ok(None);
        };
        let mut found = self.connections.iter().filter(|c| c.id() == id);
        let connection = found.next().ok_or(UNAVAILABLE)?;
        if found.next().is_some() || connection.host() != &need.server {
            return Err(UNAVAILABLE);
        }
        let secret = read_secret(self.store.clone(), connection.clone(), end, stopped)?;
        Ok(Some((connection, secret)))
    }
}

impl WebHost for ConfirmedWeb<'_> {
    fn grants(&self, run: &RunKey, claim: WebClaim<'_>) -> Result<(), WebRefusal> {
        let need = self.need(claim.calls, claim.node)?;
        if self.run != run
            || &need.server != claim.server
            || need.connection.as_ref() != claim.connection
            || need.path.as_deref() != claim.path
            || need.pages.as_ref() != claim.pages
        {
            return Err(WebRefusal::NotConfirmed);
        }
        // Reject missing secrets even in untaken branches. Keep none in the plan.
        let end = claim
            .deadline
            .expires_at()
            .min(Instant::now() + Duration::from_secs(5));
        self.credentials(need, end, &|| {
            (claim.stopped)() || (self.preflight_stopped)()
        })
        .map(drop)
        .map_err(|problem| match problem {
            WebProblem::Failed(WebError::TooManyRequestsEnding) => {
                WebRefusal::TooManyRequestsEnding
            }
            WebProblem::Refused(reason) => reason,
            _ => WebRefusal::NoConnection,
        })
    }

    fn get(
        &self,
        read: WebRead<'_>,
        limits: Limits,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Answer, WebProblem> {
        self.get_metered(read, limits, stopped, &|_| {})
    }

    fn get_metered(
        &self,
        read: WebRead<'_>,
        limits: Limits,
        stopped: &dyn Fn() -> bool,
        received: &dyn Fn(usize),
    ) -> Result<Answer, WebProblem> {
        let need = self
            .need(read.calls, read.node)
            .map_err(WebProblem::Refused)?;
        let expected = match (need.pages.as_ref(), read.page_index) {
            (Some(pages), Some(index)) if index < pages.max_pages => need
                .path
                .as_deref()
                .map(|path| page_address(&need.server, path, pages, index, read.page_rows)),
            (None, None) => need.path.as_deref().map(|path| address(&need.server, path)),
            _ => return Err(WebProblem::Refused(WebRefusal::NotConfirmed)),
        };
        if &need.server != read.address.host()
            || need.connection.as_ref() != read.connection
            || expected.is_some_and(|address| address.as_ref() != Some(read.address))
        {
            return Err(WebProblem::Refused(WebRefusal::NotConfirmed));
        }
        let end = Instant::now()
            .checked_add(limits.time)
            .ok_or(WebError::TimedOut)?;
        let credentials = self.credentials(need, end, stopped)?;
        let time = remaining(end, stopped)?;
        let pair = credentials
            .as_ref()
            .map(|(connection, secret)| (*connection, secret));
        let wire = (self.send)(read.address, pair, Limits { time, ..limits }, stopped)?;
        received(wire.wire_bytes());
        if wire.wire_bytes() > limits.bytes {
            return Err(WebError::TooLarge.into());
        }
        let check = || remaining(end, stopped).map(drop);
        check()?;
        let answer = wire.finish(
            |answer| {
                if answer.bytes.len() > limits.bytes {
                    return Err(WebError::TooLarge.into());
                }
                decode(answer).ok_or(WebProblem::NotText)
            },
            check,
        )?;
        check()?;
        if answer.bytes.len() > limits.bytes {
            return Err(WebError::TooLarge.into());
        }
        Ok(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_workers_hold_slots_until_they_exit() {
        let readers = AtomicUsize::new(0);
        let mut workers: Vec<_> = (0..8).map(|_| Reader::take(&readers).unwrap()).collect();
        assert!(matches!(
            Reader::take(&readers),
            Err(WebProblem::Failed(WebError::TooManyRequestsEnding))
        ));
        workers.pop();
        assert!(Reader::take(&readers).is_ok());
    }
}
