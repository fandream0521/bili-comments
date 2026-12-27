//! Comment timestamps use China Standard Time even when Windows uses a different zone.
use std::{
    fmt,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date(time::Date);
impl Date {
    pub fn new(year: i32, month: u8, day: u8) -> Option<Self> {
        if !(1..=9999).contains(&year) {
            return None;
        }
        time::Date::from_calendar_date(year, month.try_into().ok()?, day)
            .ok()
            .map(Self)
    }
    pub fn add_days(self, n: i64) -> Self {
        Self(self.0.saturating_add(time::Duration::days(n)))
    }
    pub fn days_until(self, end: Self) -> i64 {
        (end.0 - self.0).whole_days()
    }
    pub fn year(self) -> i32 {
        self.0.year()
    }
    pub fn month(self) -> u8 {
        self.0.month() as u8
    }
    pub fn day(self) -> u8 {
        self.0.day()
    }
    pub fn weekday(self) -> u8 {
        self.0.weekday().number_days_from_monday()
    }
}
impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
pub fn today() -> Date {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    Date::new(1970, 1, 1)
        .unwrap()
        .add_days(((secs + 28800) / 86400) as i64)
}
pub fn period_ending(now: Date, days: u16) -> (String, String) {
    if days == 0 {
        return Default::default();
    }
    (
        now.add_days(1 - i64::from(days)).to_string(),
        now.add_days(1).to_string(),
    )
}
#[test]
fn leap_day_and_week_boundaries() {
    let d = Date::new(2024, 3, 1).unwrap();
    assert_eq!(d.add_days(-1).to_string(), "2024-02-29");
    assert_eq!(d.add_days(3).weekday(), 0);
    assert_eq!(d.add_days(2).weekday(), 6);
    assert_eq!(
        period_ending(d, 2),
        ("2024-02-29".into(), "2024-03-02".into())
    );
    assert!(Date::new(0, 1, 1).is_none());
    assert!(Date::new(2025, 2, 29).is_none());
}
