//! The host's immutable selection for one confirmed run.
use super::*;
use lensweft_connections::{Connection, Secret, SecretStore};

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
    pub store: &'a dyn SecretStore,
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

    fn credentials(&self, need: &WebNeed) -> Result<Option<(&Connection, Secret)>, WebRefusal> {
        let Some(id) = &need.connection else {
            return Ok(None);
        };
        let mut found = self.connections.iter().filter(|c| c.id() == id);
        let connection = found.next().ok_or(WebRefusal::NoConnection)?;
        if found.next().is_some() || connection.host() != &need.server {
            return Err(WebRefusal::NoConnection);
        }
        let secret = self
            .store
            .read(connection)
            .map_err(|_| WebRefusal::NoConnection)?;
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
        self.credentials(need).map(drop)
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
        if stopped() {
            return Err(WebError::Stopped.into());
        }
        let started = std::time::Instant::now();
        let credentials = self.credentials(need).map_err(WebProblem::Refused)?;
        if stopped() {
            return Err(WebError::Stopped.into());
        }
        let time = limits.time.saturating_sub(started.elapsed());
        if time.is_zero() {
            return Err(WebError::TimedOut.into());
        }
        let pair = credentials
            .as_ref()
            .map(|(connection, secret)| (*connection, secret));
        let mut answer = (self.send)(read.address, pair, Limits { time, ..limits }, stopped)?;
        if let Some((connection, secret)) = pair {
            // Never expose response headers or error bodies to the workflow.
            answer.redirect = None;
            if (200..300).contains(&answer.status) {
                if answer.bytes.len() > limits.bytes {
                    return Err(WebError::TooLarge.into());
                }
                let text = decode(&answer).ok_or(WebProblem::NotText)?;
                answer.bytes = connection.hide(secret, text.into_bytes());
                if answer.bytes.len() > limits.bytes {
                    return Err(WebError::TooLarge.into());
                }
            } else {
                answer.bytes.clear();
            }
            answer.content_type = None;
        }
        Ok(answer)
    }
}
