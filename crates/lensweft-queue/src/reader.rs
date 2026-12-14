//! Narrow read capability for one trusted host session. No writer, path,
//! coordinator handle or queue selector crosses into the view.

use crate::{bounded, Coordinator, QueueObservation};
use rusqlite::{Connection, MAIN_DB};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, Weak,
    },
    time::Duration,
};

pub struct QueueReader {
    owner: Weak<Coordinator>,
    connection: Mutex<Connection>,
    queue: String,
    retired: AtomicBool,
    permitted: Box<dyn Fn(&str) -> bool + Send + Sync>,
}

impl Coordinator {
    /// The host binds its current coordinator, a *dedicated*, clean, read-only
    /// connection to the same initialized store, and its existing permission
    /// check for this session. A connection is not authorization. Call off UI.
    ///
    /// The check must be a non-blocking in-memory check, including revocation.
    /// Retire the reader and notify the view on any binding or permission
    /// change. Never reuse a revoked binding or copy a live store.
    pub fn queue_reader(
        self: &Arc<Self>,
        db: Connection,
        queue: &str,
        permitted: impl Fn(&str) -> bool + Send + Sync + 'static,
    ) -> Option<QueueReader> {
        if !bounded(queue, 256)
            || !permitted(queue)
            || !db.is_autocommit()
            || !db.is_readonly(MAIN_DB).ok()?
        {
            return None;
        }
        // No writer retries or indefinite wait for an observation.
        db.busy_timeout(Duration::ZERO).ok()?;
        Some(QueueReader {
            owner: Arc::downgrade(self),
            connection: Mutex::new(db),
            queue: queue.to_owned(),
            retired: AtomicBool::new(false),
            permitted: Box::new(permitted),
        })
    }
}

impl QueueReader {
    /// Scope still held, not evidence of worker liveness or a current epoch.
    pub fn permitted(&self) -> bool {
        if self.owner.strong_count() == 0 || !(self.permitted)(&self.queue) {
            self.retired.store(true, Ordering::Release);
        }
        !self.retired.load(Ordering::Acquire)
    }

    /// Use on a background executor. Refuse concurrent, stale, conflicting
    /// or unauthorized reads without exposing metadata or storage errors.
    pub fn observe(&self) -> Option<QueueObservation> {
        if !self.permitted() {
            return None;
        }
        let mut db = self.connection.try_lock().ok()?;
        let observed = self
            .owner
            .upgrade()?
            .observe_queue(&mut db, &self.queue)
            .ok()?;
        self.permitted().then_some(observed)
    }
}
