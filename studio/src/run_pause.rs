//! The Wait step that a live run is in. The worker writes it directly, because
//! the bounded event inbox may drop the one event that says a wait began.
use super::*;
use lensweft_editor::{Input, workflow::WaitDurationMillis};

/// Shared with the worker of one visit.
#[derive(Clone, Default)]
pub(super) struct Pause(Arc<Mutex<Option<(Id, Instant)>>>);

/// The worker's side: how long each Wait step of the pinned workflow lasts.
pub(super) struct Waits {
    durations: HashMap<Id, Duration>,
    pause: Pause,
}

impl Pause {
    pub(super) fn watch(&self, body: &[Node]) -> Waits {
        let mut durations = HashMap::new();
        collect(body, &mut durations);
        Waits {
            durations,
            pause: self.clone(),
        }
    }

    /// The wait that runs now and the seconds left, rounded up.
    pub(super) fn left(&self) -> Option<(Id, u64)> {
        let pause = self.0.lock().unwrap();
        let (node, until) = pause.as_ref()?;
        let left = until.saturating_duration_since(Instant::now());
        Some((node.clone(), left.as_millis().div_ceil(1_000) as u64))
    }
}

impl Waits {
    pub(super) fn observe(&self, event: &runtime_v1::Event) {
        let wait = self
            .durations
            .get(&event.node)
            .filter(|_| event.phase == Phase::Started)
            .and_then(|duration| Instant::now().checked_add(*duration));
        *self.pause.0.lock().unwrap() = wait.map(|until| (event.node.clone(), until));
    }
}

fn collect(nodes: &[Node], durations: &mut HashMap<Id, Duration>) {
    for node in nodes {
        if let Node::Action {
            id,
            action: identity @ Action::Catalog(action),
        } = node
            && identity.id() == "system.wait"
            && let Some(Input::Duration(value)) = action.bindings().inputs.get("duration")
            // Version 1 saved the same whole milliseconds as a bare number.
            && let Some(millis) = value
                .milliseconds()
                .or_else(|| WaitDurationMillis::from_wire(value.as_wire()))
        {
            let duration = Duration::from_millis(u64::from(millis.millis()));
            durations.insert(id.clone(), duration);
        }
        for (_, nodes) in node.arms() {
            collect(nodes, durations);
        }
    }
}

impl Panel {
    /// "1 h 02 min 05 s left" while a wait runs and nobody asked to stop.
    pub(super) fn time_left(&self, studio: &Studio) -> Option<String> {
        if self.execution_status(studio)? != ExecutionStatus::Waiting {
            return None;
        }
        let (_, seconds) = self.active.as_ref()?.waiting.as_ref()?;
        Some(text(*seconds, studio.locale))
    }
}

fn text(seconds: u64, locale: Locale) -> String {
    let (hours, minutes, rest) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
    let (hour, minute, second) = match locale {
        Locale::En => ("h", "min", "s"),
        Locale::Vi => ("giờ", "phút", "giây"),
    };
    let left = if hours > 0 {
        format!("{hours} {hour} {minutes:02} {minute} {rest:02} {second}")
    } else if minutes > 0 {
        format!("{minutes} {minute} {rest:02} {second}")
    } else {
        format!("{rest} {second}")
    };
    match locale {
        Locale::En => format!("{left} left"),
        Locale::Vi => format!("Còn {left}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_left_shows_the_largest_unit_first() {
        for (seconds, en, vi) in [
            (0, "0 s left", "Còn 0 giây"),
            (59, "59 s left", "Còn 59 giây"),
            (60, "1 min 00 s left", "Còn 1 phút 00 giây"),
            (3_725, "1 h 02 min 05 s left", "Còn 1 giờ 02 phút 05 giây"),
        ] {
            assert_eq!(text(seconds, Locale::En), en);
            assert_eq!(text(seconds, Locale::Vi), vi);
        }
    }
}
