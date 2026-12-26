//! The host's immutable selection for one confirmed run.
use super::*;
use lensweft_connections::{Connection, Secret, SecretStore};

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
struct Reader;
impl Drop for Reader {
    fn drop(&mut self) {
        READERS.fetch_sub(1, Ordering::Relaxed);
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
    READERS
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            (n < 8).then_some(n + 1)
        })
        .map_err(|_| UNAVAILABLE)?;
    let reader = Reader;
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
                return result.map_err(|_| UNAVAILABLE);
            }
            Err(RecvTimeoutError::Disconnected) => return Err(UNAVAILABLE),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Trusted GET implementation with the contract of lensweft_web::get. It must
/// check the header against the final address, never redirect and hide echoes
/// of the secret before returning. Byte masking alone misses UTF-16 and
/// can corrupt multibyte text. Before enabling a live transport, move masking
/// to a single strict decode boundary shared with that transport. Never log
/// raw bodies, headers or addresses. Tests supply a local function instead.
pub type WebGet = fn(
    &Address,
    Option<(&Connection, &Secret)>,
    Limits,
    &dyn Fn() -> bool,
) -> Result<Answer, WebError>;

/// Construct only after showing the selected needs and connections to the user.
/// Keep the same snapshot through preflight and execution. Never construct for
/// preview. A missing connection must not turn into an anonymous request.
pub struct ConfirmedWeb<'a> {
    pub run: &'a RunKey,
    pub confirmed: &'a [WebNeed],
    pub connections: &'a [Connection],
    pub store: Store,
    /// Additional host cancellation independent of the runtime's run control.
    pub preflight_stopped: &'a dyn Fn() -> bool,
    pub send: WebGet,
}

impl ConfirmedWeb<'_> {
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
        .map_err(|_| WebRefusal::NoConnection)
    }

    fn get(
        &self,
        read: WebRead<'_>,
        limits: Limits,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Answer, WebProblem> {
        let need = self
            .need(read.calls, read.node)
            .map_err(WebProblem::Refused)?;
        if &need.server != read.address.host()
            || need.connection.as_ref() != read.connection
            || need
                .path
                .as_ref()
                .is_some_and(|path| address(&need.server, path).as_ref() != Some(read.address))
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
        let mut answer = (self.send)(read.address, pair, Limits { time, ..limits }, stopped)?;
        remaining(end, stopped)?;
        if let Some((connection, secret)) = pair {
            // Never expose response headers or error bodies to the workflow.
            answer.redirect = None;
            if (200..300).contains(&answer.status) {
                if answer.bytes.len() > limits.bytes {
                    return Err(WebError::TooLarge.into());
                }
                let text = decode(&answer).ok_or(WebProblem::NotText)?;
                answer.bytes = connection.hide_checked(secret, text.into_bytes(), || {
                    remaining(end, stopped).map(drop)
                })?;
                if answer.bytes.len() > limits.bytes {
                    return Err(WebError::TooLarge.into());
                }
            } else {
                answer.bytes.clear();
            }
            answer.content_type = None;
        }
        remaining(end, stopped)?;
        Ok(answer)
    }
}
