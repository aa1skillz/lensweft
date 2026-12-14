use lensweft_catalog::{availability, Availability};
use lensweft_runtime::portable_date::{month_boundary, Date, Error, MonthBoundary};
use lensweft_wait::{Deadline, StopSignal, WaitError};
use std::time::Duration;

const ACTION: &str = "date.boundary";

#[test]
fn first_and_last_day_do_not_shift_year_month_or_enable_execution() {
    let signal = StopSignal::default();
    let control = signal.control();
    let deadline = Deadline::after(Duration::from_secs(5)).unwrap();
    for (year, month, day, last) in [
        (1, 1, 1, 31),
        (1582, 10, 15, 31),
        (1900, 2, 16, 28),
        (2000, 2, 29, 29),
        (2024, 2, 1, 29),
        (2026, 4, 30, 30),
        (2100, 2, 28, 28),
        (9999, 12, 31, 31),
    ] {
        let date = Date::new(year, month, day).unwrap();
        for (which, expected) in [(MonthBoundary::Start, 1), (MonthBoundary::End, last)] {
            let got = month_boundary(ACTION, 1, date, which, &control, deadline).unwrap();
            assert_eq!(got.components(), (year, month, expected));
            assert_eq!(
                month_boundary(ACTION, 1, got, which, &control, deadline),
                Ok(got)
            );
        }
        assert_eq!(date.components(), (year, month, day));
    }
    assert_eq!(availability(ACTION, Some(1)), Availability::Unsupported);
}

#[test]
fn every_month_of_a_gregorian_cycle_matches_an_independent_day_count() {
    // Count leap days between successive Jan 1 boundaries, independently of
    // the implementation's per-year divisibility predicate.
    let days = |n: u32| 365 * n + n / 4 - n / 100 + n / 400;
    let control = StopSignal::default().control();
    let deadline = Deadline::after(Duration::from_secs(30)).unwrap();
    let mut total = 0_u32;
    for year in 2000_u16..2400 {
        let y = u32::from(year);
        let feb = u8::try_from(days(y) - days(y - 1) - 337).unwrap();
        let lengths = [31, feb, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
        for (month, last) in (1..=12).zip(lengths) {
            let middle = Date::new(year, month, 15).unwrap();
            let end =
                month_boundary(ACTION, 1, middle, MonthBoundary::End, &control, deadline).unwrap();
            assert_eq!(end.components(), (year, month, last));
            let start =
                month_boundary(ACTION, 1, end, MonthBoundary::Start, &control, deadline).unwrap();
            assert_eq!(start.components(), (year, month, 1));
            assert_eq!(Date::new(year, month, last + 1), Err(Error::InvalidDate));
            total += u32::from(end.components().2);
        }
    }
    assert_eq!(total, 146_097);
}

#[test]
fn malformed_dates_never_roll_forward_or_clamp() {
    for (year, month, day) in [
        (0, 1, 1),
        (10000, 1, 1),
        (u16::MAX, 1, 1),
        (2024, 0, 1),
        (2024, 13, 1),
        (2024, u8::MAX, 1),
        (2024, 1, 0),
        (2024, 2, 30),
        (2025, 2, 29),
        (1900, 2, 29),
        (2025, 4, 31),
        (2025, 12, u8::MAX),
    ] {
        assert_eq!(Date::new(year, month, day), Err(Error::InvalidDate));
    }
}

#[test]
fn wrong_operation_and_version_are_never_date_boundary() {
    let date = Date::new(2025, 6, 7).unwrap();
    let control = StopSignal::default().control();
    let deadline = Deadline::after(Duration::from_secs(5)).unwrap();
    for (id, version) in [
        (ACTION, 0),
        (ACTION, 2),
        ("date.add", 1),
        ("date.now", 1),
        ("date.Boundary", 1),
        ("date.boundary ", 1),
        ("Get start/end of month", 1),
        ("text.split", 1),
        ("data.parse_json", 1),
    ] {
        assert_eq!(
            month_boundary(id, version, date, MonthBoundary::Start, &control, deadline),
            Err(Error::Unsupported)
        );
    }
}

#[test]
fn original_budget_is_not_renewed_and_stop_precedes_cancellation() {
    let signal = StopSignal::default();
    let control = signal.control();
    let date = Date::new(2024, 2, 21).unwrap();
    let run = |deadline| month_boundary(ACTION, 1, date, MonthBoundary::End, &control, deadline);
    let budget = Deadline::after(Duration::from_millis(1)).unwrap();
    std::thread::sleep(budget.remaining());
    assert_eq!(run(budget), Err(Error::Wait(WaitError::TimedOut)));
    let live = Deadline::after(Duration::from_secs(5)).unwrap();
    control.cancel();
    assert_eq!(run(live), Err(Error::Wait(WaitError::Cancelled)));
    signal.stop();
    assert_eq!(run(live), Err(Error::Wait(WaitError::Stopped)));
    assert_eq!(run(budget), Err(Error::Wait(WaitError::Stopped)));
}
