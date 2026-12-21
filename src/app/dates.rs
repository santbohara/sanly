//! Gregorian (AD) and Bikram Sambat (BS) dates.

use super::model::Date;
use super::nepali_table::{FIRST_YEAR, YEARS};

pub const BS_MONTHS: [&str; 12] = [
    "Baisakh", "Jestha", "Asar", "Shrawan", "Bhadra", "Ashwin", "Kartik", "Mangsir", "Poush",
    "Magh", "Falgun", "Chaitra",
];
const AD_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// Days since 1970-01-01 of a Gregorian date.
pub fn to_days(date: Date) -> i64 {
    let year = i64::from(date.year) - i64::from(date.month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month = (i64::from(date.month) + 9) % 12;
    let day_of_year = (153 * month + 2) / 5 + i64::from(date.day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

pub fn from_days(days: i64) -> Date {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month + 2) / 5 + 1) as u32;
    let month = if month < 10 { month + 3 } else { month - 9 } as u32;
    let year = (year_of_era + era * 400 + i64::from(month <= 2)) as i32;
    Date { year, month, day }
}

pub fn weekday(date: Date) -> &'static str {
    WEEKDAYS[(to_days(date) + 4).rem_euclid(7) as usize]
}

fn month_days(year_bits: u32, month: u32) -> u32 {
    29 + ((year_bits >> (2 * (month - 1))) & 3)
}

/// 2000 Baisakh 1 BS.
fn bs_epoch() -> i64 {
    to_days(Date {
        year: 1943,
        month: 4,
        day: 14,
    })
}

/// The BS date of an AD date, within the years of the table.
pub fn ad_to_bs(ad: Date) -> Option<Date> {
    let mut left = to_days(ad) - bs_epoch();
    if left < 0 {
        return None;
    }
    for (i, &bits) in YEARS.iter().enumerate() {
        for month in 1..=12 {
            let days = i64::from(month_days(bits, month));
            if left < days {
                return Some(Date {
                    year: FIRST_YEAR + i as i32,
                    month,
                    day: left as u32 + 1,
                });
            }
            left -= days;
        }
    }
    None
}

pub fn bs_to_ad(bs: Date) -> Option<Date> {
    let index = usize::try_from(bs.year.checked_sub(FIRST_YEAR)?).ok()?;
    let bits = *YEARS.get(index)?;
    if !(1..=12).contains(&bs.month) || bs.day == 0 || bs.day > month_days(bits, bs.month) {
        return None;
    }
    let years: u32 = YEARS[..index]
        .iter()
        .map(|&y| (1..=12).map(|m| month_days(y, m)).sum::<u32>())
        .sum();
    let months: u32 = (1..bs.month).map(|m| month_days(bits, m)).sum();
    Some(from_days(
        bs_epoch() + i64::from(years + months + bs.day - 1),
    ))
}

/// `2026-12-21`, `2026/12/21` or `2026.12.21`.
pub fn parse(text: &str) -> Option<Date> {
    let mut parts = text.trim().split(['-', '/', '.']);
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    let plausible =
        (1..=9999).contains(&year) && (1..=12).contains(&month) && (1..=32).contains(&day);
    (parts.next().is_none() && plausible).then_some(Date { year, month, day })
}

/// Whether `date` exists in the Gregorian calendar.
pub fn is_real(date: Date) -> bool {
    from_days(to_days(date)) == date
}

pub fn iso(date: Date) -> String {
    format!("{:04}-{:02}-{:02}", date.year, date.month, date.day)
}

pub fn long_ad(date: Date) -> String {
    format!(
        "{}, {} {} {}",
        weekday(date),
        date.day,
        AD_MONTHS[(date.month - 1) as usize],
        date.year
    )
}

/// A BS date in words; the weekday comes from its AD date.
pub fn long_bs(bs: Date, ad: Date) -> String {
    format!(
        "{}, {} {} {}",
        weekday(ad),
        bs.day,
        BS_MONTHS[(bs.month - 1) as usize],
        bs.year
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(year: i32, month: u32, day: u32) -> Date {
        Date { year, month, day }
    }

    #[test]
    fn days_round_trip() {
        assert_eq!(to_days(d(1970, 1, 1)), 0);
        for days in [-800_000, -1, 0, 59, 60, 11_016, 20_808, 500_000] {
            assert_eq!(to_days(from_days(days)), days);
        }
        assert_eq!(weekday(d(2026, 12, 21)), "Monday");
        assert!(!is_real(d(2026, 2, 29)));
        assert!(is_real(d(2028, 2, 29)));
    }

    #[test]
    fn new_year_days_match() {
        for (bs, ad) in [
            (2000, d(1943, 4, 14)),
            (2070, d(2013, 4, 14)),
            (2077, d(2020, 4, 13)),
            (2080, d(2023, 4, 14)),
            (2081, d(2024, 4, 13)),
            (2082, d(2025, 4, 14)),
            (2083, d(2026, 4, 14)),
        ] {
            assert_eq!(bs_to_ad(d(bs, 1, 1)), Some(ad), "{bs}");
            assert_eq!(ad_to_bs(ad), Some(d(bs, 1, 1)), "{bs}");
        }
    }

    #[test]
    fn every_day_round_trips() {
        let start = bs_epoch();
        for days in (start..start + 33_000).step_by(11) {
            let ad = from_days(days);
            let bs = ad_to_bs(ad).unwrap();
            assert_eq!(bs_to_ad(bs), Some(ad));
        }
    }

    #[test]
    fn rejects_dates_outside_the_table() {
        assert_eq!(ad_to_bs(d(1943, 4, 13)), None);
        assert_eq!(ad_to_bs(d(2100, 1, 1)), None);
        assert_eq!(bs_to_ad(d(1999, 1, 1)), None);
        assert_eq!(bs_to_ad(d(2083, 1, 33)), None);
        assert_eq!(parse("2026-13-01"), None);
        assert_eq!(parse("2026-1-1"), Some(d(2026, 1, 1)));
    }
}
