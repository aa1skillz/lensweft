use super::*;
use std::cell::Cell;
use std::sync::mpsc;
use std::thread;

type Sample = Observation<u8, u8>;

fn ready(identity: u8, fingerprint: u8) -> Sample {
    Observation::Unique {
        target: Target {
            identity,
            fingerprint,
        },
        visible: true,
        enabled: true,
        receives_input: true,
    }
}

fn policy(condition: Condition, stable_ms: u64) -> WaitPolicy {
    WaitPolicy::new(condition, ms(stable_ms), ms(10), ms(25)).unwrap()
}

struct FakeClock {
    start: Instant,
    elapsed: Cell<Duration>,
}

impl FakeClock {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            elapsed: Cell::new(Duration::ZERO),
        }
    }

    fn now(&self) -> Instant {
        self.start + self.elapsed.get()
    }

    fn wait_until(&self, until: Instant) {
        assert!(until > self.now());
        self.elapsed.set(until - self.start);
    }
}

#[test]
fn policy_rejects_out_of_range_or_unstable_actionability() {
    for timeout in [0, 3_600_001] {
        assert_eq!(Deadline::after(ms(timeout)), Err(InvalidPolicy::Timeout));
    }
    assert!(Deadline::after(ms(1)).is_ok());
    assert!(Deadline::after(ms(3_600_000)).is_ok());

    for (min, max) in [(0, 50), (9, 50), (20, 10), (1001, 2000), (10, 5001)] {
        assert_eq!(
            WaitPolicy::new(Condition::Exists, ms(0), ms(min), ms(max)).unwrap_err(),
            InvalidPolicy::PollInterval,
        );
    }
    for stability in [0, 60_001] {
        assert_eq!(
            WaitPolicy::new(Condition::Actionable, ms(stability), ms(10), ms(50)).unwrap_err(),
            InvalidPolicy::StableDuration,
        );
    }
    assert!(WaitPolicy::new(Condition::Actionable, ms(60_000), ms(1000), ms(5000)).is_ok());
}

#[test]
fn phases_share_one_deadline_and_backoff_is_capped_and_clipped() {
    let clock = FakeClock::new();
    let deadline = Deadline(clock.now() + ms(95));
    let control = StopSignal::default().control();
    let result = wait_with(
        deadline,
        policy(Condition::Exists, 0),
        &control,
        |probe_deadline, _| {
            assert_eq!(probe_deadline, deadline);
            clock.elapsed.set(ms(7));
            ready(1, 1)
        },
        || clock.now(),
        |_| panic!("existence should already be satisfied"),
    );
    assert!(matches!(result, Ok(Satisfied::Target(_))));

    let mut probes = Vec::new();
    let mut wakes = Vec::new();
    let result = wait_with(
        deadline,
        policy(Condition::Actionable, 20),
        &control,
        |probe_deadline, _| {
            assert_eq!(probe_deadline, deadline);
            let elapsed = clock.elapsed.get();
            probes.push(elapsed);
            clock.elapsed.set(elapsed + ms(7));
            Observation::<u8, u8>::Absent
        },
        || clock.now(),
        |until| {
            clock.wait_until(until);
            wakes.push(clock.elapsed.get());
        },
    );
    assert_eq!(result, Err(WaitError::TimedOut));
    assert_eq!(probes, [ms(7), ms(24), ms(51), ms(83)]);
    assert_eq!(wakes, [ms(24), ms(51), ms(83), ms(95)]);
}

#[test]
fn expired_budget_skips_probes_and_discards_late_success() {
    for observed_ms in [10, 11] {
        let clock = FakeClock::new();
        let deadline = Deadline(clock.now() + ms(10));
        let control = StopSignal::default().control();
        let result = wait_with(
            deadline,
            policy(Condition::Exists, 0),
            &control,
            |_, _| {
                clock.elapsed.set(ms(observed_ms));
                ready(1, 1)
            },
            || clock.now(),
            |_| panic!("probe already spent the budget"),
        );
        assert_eq!(result, Err(WaitError::TimedOut));
    }
    let control = StopSignal::default().control();
    let result = wait_for(
        Deadline(Instant::now()),
        policy(Condition::Exists, 0),
        &control,
        |_, _| panic!("expired wait must skip probes"),
    );
    assert_eq!(result, Err::<Satisfied<u8, u8>, _>(WaitError::TimedOut));
}

#[test]
fn absence_requires_fresh_accessible_zero_matches() {
    for (sample, expected) in [
        (Observation::Absent, Ok(Satisfied::Absent)),
        (Observation::Inaccessible, Err(WaitError::Inaccessible)),
        (Observation::Ambiguous, Err(WaitError::Ambiguous)),
        (Observation::Stale, Err(WaitError::Stale)),
        (Observation::Unavailable, Err(WaitError::Unavailable)),
        (Observation::Unsupported, Err(WaitError::Unsupported)),
    ] {
        let deadline = Deadline::after(ms(1000)).unwrap();
        let control = StopSignal::default().control();
        let mut sample: Option<Sample> = Some(sample);
        let result = wait_for(deadline, policy(Condition::Absent, 0), &control, |_, _| {
            sample.take().expect("terminal observation was retried")
        });
        assert_eq!(result, expected);
    }
}

#[test]
fn selector_must_still_be_unique_and_fresh_at_the_stability_boundary() {
    // A synthetic Save button is unique at 0 and 10 ms. At 20 ms, a
    // duplicate or stale observation must not validate the cached target.
    for condition in [Condition::Exists, Condition::Actionable] {
        for (last, expected) in [
            (
                ready(1, 1),
                Ok(Satisfied::Target(Target {
                    identity: 1,
                    fingerprint: 1,
                })),
            ),
            (Observation::Ambiguous, Err(WaitError::Ambiguous)),
            (Observation::Stale, Err(WaitError::Stale)),
        ] {
            let clock = FakeClock::new();
            let mut samples = [ready(1, 1), ready(1, 1), last].into_iter();
            let result = wait_with(
                Deadline(clock.now() + ms(100)),
                policy(condition, 20),
                &StopSignal::default().control(),
                |_, _| samples.next().expect("terminal sample must not be retried"),
                || clock.now(),
                |until| clock.wait_until(until),
            );
            assert_eq!(result, expected, "{condition:?}");
            assert_eq!(samples.len(), 0);
            assert_eq!(clock.elapsed.get(), ms(20));
        }
    }
}

#[test]
fn target_changes_and_failed_actionability_restart_the_stability_window() {
    let blocked = |visible, enabled, receives_input| Observation::Unique {
        target: Target {
            identity: 1,
            fingerprint: 1,
        },
        visible,
        enabled,
        receives_input,
    };
    for (interruption, ready_at) in [
        (ready(2, 1), 40),
        (ready(1, 2), 40),
        (blocked(false, true, true), 50),
        (blocked(true, false, true), 50),
        (blocked(true, true, false), 50),
        (Observation::Absent, 50),
    ] {
        let clock = FakeClock::new();
        let deadline = Deadline(clock.now() + ms(100));
        let control = StopSignal::default().control();
        let mut second_sample = Some(interruption);
        let result = wait_with(
            deadline,
            policy(Condition::Actionable, 20),
            &control,
            |_, _| {
                if clock.elapsed.get() == ms(10) {
                    second_sample.take().unwrap()
                } else {
                    ready(1, 1)
                }
            },
            || clock.now(),
            |until| clock.wait_until(until),
        );
        assert_eq!(
            result,
            Ok(Satisfied::Target(Target {
                identity: 1,
                fingerprint: 1,
            })),
        );
        assert_eq!(clock.elapsed.get(), ms(ready_at));
    }
}

#[test]
fn a_hidden_target_exists_and_cannot_satisfy_absence() {
    let clock = FakeClock::new();
    let deadline = Deadline(clock.now() + ms(40));
    let control = StopSignal::default().control();
    let hidden = |_, _: &WaitControl| Observation::Unique {
        target: Target {
            identity: 1,
            fingerprint: 1,
        },
        visible: false,
        enabled: true,
        receives_input: false,
    };
    for (condition, expected) in [
        (
            Condition::Exists,
            Ok(Satisfied::Target(Target {
                identity: 1,
                fingerprint: 1,
            })),
        ),
        (Condition::Absent, Err(WaitError::TimedOut)),
    ] {
        let result = wait_with(
            deadline,
            policy(condition, 0),
            &control,
            hidden,
            || clock.now(),
            |until| clock.wait_until(until),
        );
        assert_eq!(result, expected);
    }
}

#[test]
fn cancel_and_stop_wake_real_backoff_without_reprobing() {
    for expected in [WaitError::Cancelled, WaitError::Stopped] {
        let stop = StopSignal::default();
        let control = stop.control();
        let sibling = stop.control();
        let deadline = Deadline::after(ms(4000)).unwrap();
        let policy = WaitPolicy::new(Condition::Exists, ms(0), ms(1000), ms(2000)).unwrap();
        let (backoff_tx, backoff_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();

        thread::scope(|scope| {
            scope.spawn(|| {
                let mut probes = 0;
                let result = wait_for(deadline, policy, &control, |_, _| {
                    probes += 1;
                    if probes == 2 {
                        // The next backoff lasts 2 s unless interrupted.
                        backoff_tx.send(()).unwrap();
                    }
                    Sample::Absent
                });
                done_tx.send((result, probes)).unwrap();
            });
            backoff_rx.recv_timeout(ms(2000)).unwrap();
            assert_eq!(
                done_rx.recv_timeout(ms(50)),
                Err(mpsc::RecvTimeoutError::Timeout)
            );
            if expected == WaitError::Cancelled {
                control.cancel();
                assert_eq!(sibling.check(), Ok(()));
            } else {
                stop.stop();
                assert_eq!(sibling.check(), Err(WaitError::Stopped));
                assert_eq!(stop.control().check(), Err(WaitError::Stopped));
            }
            assert_eq!(done_rx.recv_timeout(ms(1000)).unwrap(), (Err(expected), 2));
        });
    }
}

#[test]
fn latched_interrupts_prevent_probes_and_override_in_flight_results() {
    for expected in [WaitError::Cancelled, WaitError::Stopped] {
        let stop = StopSignal::default();
        let control = stop.control();
        let deadline = Deadline::after(ms(1000)).unwrap();
        let policy = policy(Condition::Exists, 0);
        let result = wait_for(deadline, policy, &control, |_, control| {
            if expected == WaitError::Cancelled {
                control.cancel();
            } else {
                stop.stop();
            }
            ready(1, 1)
        });
        assert_eq!(result, Err(expected));
        let result = wait_for(deadline, policy, &control, |_, _| {
            panic!("latched interruption must skip probes")
        });
        assert_eq!(result, Err::<Satisfied<u8, u8>, _>(expected));
    }
}
