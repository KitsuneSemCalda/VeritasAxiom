//! Calendar dates in the proleptic Gregorian calendar, years 0001 to 9999, no time zones.

use std::fmt;

use crate::CalcError;

/// Most business days one call may step over.
pub const MAX_BUSINESS_DAYS: i64 = 10_000;

const FIRST_DAY: i64 = -719_162; // 0001-01-01 as days since 1970-01-01
const LAST_DAY: i64 = 2_932_896; // 9999-12-31

/// Day of the week.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Weekday {
    /// Monday.
    Monday,
    /// Tuesday.
    Tuesday,
    /// Wednesday.
    Wednesday,
    /// Thursday.
    Thursday,
    /// Friday.
    Friday,
    /// Saturday.
    Saturday,
    /// Sunday.
    Sunday,
}

impl Weekday {
    /// Lowercase English name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Monday => "monday",
            Self::Tuesday => "tuesday",
            Self::Wednesday => "wednesday",
            Self::Thursday => "thursday",
            Self::Friday => "friday",
            Self::Saturday => "saturday",
            Self::Sunday => "sunday",
        }
    }
}

/// A date, stored as days since 1970-01-01.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date(i64);

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

// Howard Hinnant's civil-date algorithms (public domain):
// https://howardhinnant.github.io/date_algorithms.html
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

impl Date {
    fn from_days(days: i64) -> Result<Self, CalcError> {
        if (FIRST_DAY..=LAST_DAY).contains(&days) {
            Ok(Self(days))
        } else {
            Err(CalcError::OutOfRange("date outside 0001-01-01..9999-12-31"))
        }
    }

    fn civil(self) -> (i64, i64, i64) {
        civil_from_days(self.0)
    }

    /// Parse `YYYY-MM-DD` exactly.
    ///
    /// # Errors
    /// [`CalcError::Parse`] for any other shape or a day that does not exist.
    pub fn parse(text: &str) -> Result<Self, CalcError> {
        let bad = || CalcError::Parse {
            what: "date (YYYY-MM-DD)",
            text: text.to_owned(),
        };
        let bytes = text.as_bytes();
        if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
            return Err(bad());
        }
        let number = |range: std::ops::Range<usize>| -> Result<i64, CalcError> {
            let part = &text[range];
            if part.bytes().all(|b| b.is_ascii_digit()) {
                part.parse().map_err(|_| bad())
            } else {
                Err(bad())
            }
        };
        let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
        if year < 1 || !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
            return Err(bad());
        }
        Self::from_days(days_from_civil(year, month, day))
    }

    /// Day of the week.
    #[must_use]
    pub fn weekday(self) -> Weekday {
        // 1970-01-01 was a Thursday.
        match (self.0 + 3).rem_euclid(7) {
            0 => Weekday::Monday,
            1 => Weekday::Tuesday,
            2 => Weekday::Wednesday,
            3 => Weekday::Thursday,
            4 => Weekday::Friday,
            5 => Weekday::Saturday,
            _ => Weekday::Sunday,
        }
    }

    /// This date plus `n` days (negative goes back).
    ///
    /// # Errors
    /// [`CalcError::OutOfRange`] when the result leaves the supported years.
    pub fn add_days(self, n: i64) -> Result<Self, CalcError> {
        Self::from_days(self.0.checked_add(n).ok_or(CalcError::Overflow)?)
    }

    /// This date plus `n` months. When the target month is shorter the day is clamped to its last
    /// day (`2024-01-31` plus one month is `2024-02-29`).
    ///
    /// # Errors
    /// [`CalcError::OutOfRange`] when the result leaves the supported years.
    pub fn add_months(self, n: i64) -> Result<Self, CalcError> {
        let (year, month, day) = self.civil();
        let index = year
            .checked_mul(12)
            .and_then(|v| v.checked_add(month - 1))
            .and_then(|v| v.checked_add(n))
            .ok_or(CalcError::Overflow)?;
        let (year, month) = (index.div_euclid(12), index.rem_euclid(12) + 1);
        if !(1..=9999).contains(&year) {
            return Err(CalcError::OutOfRange("date outside 0001-01-01..9999-12-31"));
        }
        Self::from_days(days_from_civil(
            year,
            month,
            day.min(days_in_month(year, month)),
        ))
    }

    /// Signed number of days from `self` to `other`.
    #[must_use]
    pub fn days_until(self, other: Self) -> i64 {
        other.0 - self.0
    }

    /// Monday to Friday and not in `holidays`.
    #[must_use]
    pub fn is_business_day(self, holidays: &[Self]) -> bool {
        self.weekday() < Weekday::Saturday && !holidays.contains(&self)
    }

    /// Move `n` business days forward (or back when negative). `n = 0` returns the date unchanged
    /// even if it is not a business day.
    ///
    /// # Errors
    /// [`CalcError::OutOfRange`] when `|n|` exceeds [`MAX_BUSINESS_DAYS`] or the result leaves the
    /// supported years.
    pub fn add_business_days(self, n: i64, holidays: &[Self]) -> Result<Self, CalcError> {
        if n.abs() > MAX_BUSINESS_DAYS {
            return Err(CalcError::OutOfRange(
                "business day count is capped at 10000",
            ));
        }
        let step = n.signum();
        let mut date = self;
        let mut left = n.abs();
        while left > 0 {
            date = date.add_days(step)?;
            if date.is_business_day(holidays) {
                left -= 1;
            }
        }
        Ok(date)
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (year, month, day) = self.civil();
        write!(f, "{year:04}-{month:02}-{day:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> Date {
        Date::parse(text).unwrap()
    }

    #[test]
    fn known_dates_round_trip_and_have_the_right_weekday() {
        for (text, weekday) in [
            ("1970-01-01", Weekday::Thursday),
            ("2000-02-29", Weekday::Tuesday),
            ("2024-12-25", Weekday::Wednesday),
            ("0001-01-01", Weekday::Monday),
            ("9999-12-31", Weekday::Friday),
            ("1900-03-01", Weekday::Thursday),
        ] {
            assert_eq!(date(text).to_string(), text);
            assert_eq!(date(text).weekday(), weekday, "{text}");
        }
    }

    #[test]
    fn every_day_in_a_range_round_trips_and_weekdays_cycle() {
        let start = date("1899-12-25");
        let mut day = start;
        let mut offset = 0i64;
        while day < date("2101-01-05") {
            assert_eq!(Date::parse(&day.to_string()).unwrap(), day);
            assert_eq!(day.weekday() as i64, (start.weekday() as i64 + offset) % 7);
            day = day.add_days(1).unwrap();
            offset += 1;
        }
    }

    #[test]
    fn invalid_dates_are_refused() {
        for text in [
            "2023-02-29",
            "2024-13-01",
            "2024-00-10",
            "2024-04-31",
            "0000-01-01",
            "2024-1-01",
            "24-01-01",
            "2024/01/01",
            "2024-01-01 ",
            "2024-01-011",
            "+024-01-01",
            "２０２４-01-01",
        ] {
            assert!(Date::parse(text).is_err(), "{text:?} must be refused");
        }
        assert!(Date::parse("2024-02-29").is_ok());
    }

    #[test]
    fn add_days_and_difference() {
        assert_eq!(
            date("2024-02-28").add_days(2).unwrap().to_string(),
            "2024-03-01"
        );
        assert_eq!(
            date("2024-03-01").add_days(-1).unwrap().to_string(),
            "2024-02-29"
        );
        assert_eq!(date("2024-01-01").days_until(date("2025-01-01")), 366);
        assert_eq!(date("2025-01-01").days_until(date("2024-01-01")), -366);
        assert!(date("9999-12-31").add_days(1).is_err());
        assert!(date("0001-01-01").add_days(-1).is_err());
        assert!(date("2024-01-01").add_days(i64::MAX).is_err());
    }

    #[test]
    fn add_months_clamps_to_the_end_of_the_month() {
        assert_eq!(
            date("2024-01-31").add_months(1).unwrap().to_string(),
            "2024-02-29"
        );
        assert_eq!(
            date("2023-01-31").add_months(1).unwrap().to_string(),
            "2023-02-28"
        );
        assert_eq!(
            date("2024-03-31").add_months(-1).unwrap().to_string(),
            "2024-02-29"
        );
        assert_eq!(
            date("2024-11-15").add_months(3).unwrap().to_string(),
            "2025-02-15"
        );
        assert_eq!(
            date("2024-01-15").add_months(-13).unwrap().to_string(),
            "2022-12-15"
        );
        assert!(date("9999-12-01").add_months(1).is_err());
        assert!(date("0001-01-01").add_months(-1).is_err());
    }

    #[test]
    fn business_days_skip_weekends_and_holidays() {
        let friday = date("2024-12-20");
        assert_eq!(
            friday.add_business_days(1, &[]).unwrap().to_string(),
            "2024-12-23"
        );
        let holidays = [date("2024-12-23"), date("2024-12-25")];
        assert_eq!(
            friday.add_business_days(1, &holidays).unwrap().to_string(),
            "2024-12-24"
        );
        assert_eq!(
            friday.add_business_days(2, &holidays).unwrap().to_string(),
            "2024-12-26"
        );
        assert_eq!(
            date("2024-12-26")
                .add_business_days(-2, &holidays)
                .unwrap()
                .to_string(),
            "2024-12-20"
        );
        let saturday = date("2024-12-21");
        assert_eq!(saturday.add_business_days(0, &[]).unwrap(), saturday);
        assert!(!saturday.is_business_day(&[]));
        assert!(friday.is_business_day(&[]));
        assert!(!friday.is_business_day(&[friday]));
        assert!(
            friday
                .add_business_days(MAX_BUSINESS_DAYS + 1, &[])
                .is_err()
        );
        assert!(date("9999-12-30").add_business_days(5, &[]).is_err());
    }
}
