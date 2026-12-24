//! The day of today where the user is, for a run that asks for it.
use lensweft_editor::Date;

/// None when the time zone of the computer is not known: then no day is
/// guessed, because near midnight it would be the wrong one.
pub(crate) fn today() -> Option<Date> {
    let zone = jiff::tz::TimeZone::try_system().ok()?;
    let day = jiff::Timestamp::now().to_zoned(zone).date();
    Date::new(
        u16::try_from(day.year()).ok()?,
        u8::try_from(day.month()).ok()?,
        u8::try_from(day.day()).ok()?,
    )
}
