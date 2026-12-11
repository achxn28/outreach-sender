use chrono::{DateTime, Datelike, Days, TimeZone, Timelike, Utc, Weekday};
use chrono_tz::America::New_York;

pub(crate) fn next_opening(now: DateTime<Utc>) -> Option<i64> {
    let local = now.with_timezone(&New_York);
    let weekday = |day| !matches!(day, Weekday::Sat | Weekday::Sun);
    let mut day = local.date_naive();
    if weekday(day.weekday()) && (9..17).contains(&local.hour()) {
        return None;
    }
    if local.hour() >= 17 {
        day = day
            .checked_add_days(Days::new(1))
            .expect("next calendar day");
    }
    while !weekday(day.weekday()) {
        day = day
            .checked_add_days(Days::new(1))
            .expect("next calendar day");
    }
    Some(
        New_York
            .from_local_datetime(&day.and_hms_opt(9, 0, 0).expect("valid opening time"))
            .single()
            .expect("9 a.m. Eastern is unambiguous")
            .timestamp(),
    )
}

#[tauri::command]
pub(crate) fn next_send_time() -> Option<i64> {
    next_opening(Utc::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(value: &str) -> DateTime<Utc> {
        value.parse().unwrap()
    }

    #[test]
    fn opens_at_nine_and_defers_at_five() {
        assert_eq!(next_opening(utc("2026-12-10T14:00:00Z")), None);
        assert_eq!(next_opening(utc("2026-12-10T21:59:59Z")), None);
        assert_eq!(
            next_opening(utc("2026-12-10T22:00:00Z")),
            Some(utc("2026-12-11T14:00:00Z").timestamp())
        );
        assert_eq!(
            next_opening(utc("2026-12-11T13:59:59Z")),
            Some(utc("2026-12-11T14:00:00Z").timestamp())
        );
    }

    #[test]
    fn skips_the_weekend_across_daylight_saving() {
        assert_eq!(
            next_opening(utc("2026-03-06T22:00:00Z")),
            Some(utc("2026-03-09T13:00:00Z").timestamp())
        );
        assert_eq!(
            next_opening(utc("2026-10-31T13:00:00Z")),
            Some(utc("2026-11-02T14:00:00Z").timestamp())
        );
    }
}
