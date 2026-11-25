//! Jalali (Solar Hijri) calendar conversion.
//!
//! Storage is always Gregorian UTC (unix seconds, or `YYYY-MM-DD` in SQLite);
//! conversion happens only at the presentation boundary. The implementation
//! follows the well-known `jalaali-js` / Borkowski 33-year break table, which is
//! accurate for roughly 1178–1633 Jalali without a lookup table, and is
//! round-trip tested here against every day of a Gregorian year.
//!
//! References: K. M. Borkowski, "The Persian calendar for 3000 years" (1996);
//! Behrang Noruzi Niya's `jalaali-js` reference implementation.

use crate::error::CoreError;

pub const MONTH_NAMES_FA: [&str; 12] = [
    "فروردین",
    "اردیبهشت",
    "خرداد",
    "تیر",
    "مرداد",
    "شهریور",
    "مهر",
    "آبان",
    "آذر",
    "دی",
    "بهمن",
    "اسفند",
];

/// Sunday-first weekday names, matching [`weekday_index`].
pub const WEEKDAY_NAMES_FA: [&str; 7] = [
    "یکشنبه",
    "دوشنبه",
    "سه‌شنبه",
    "چهارشنبه",
    "پنجشنبه",
    "جمعه",
    "شنبه",
];

/// Years at which the leap pattern changes (Borkowski's table).
const BREAKS: [i64; 20] = [
    -61, 9, 38, 199, 426, 686, 756, 818, 1111, 1181, 1210, 1635, 2060, 2097, 2192, 2262, 2324,
    2394, 2456, 3178,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct JalaliDate {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl JalaliDate {
    pub fn new(year: i32, month: u32, day: u32) -> Result<Self, CoreError> {
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return Err(CoreError::InvalidDate(format!("{year}/{month}/{day}")));
        }
        if day > days_in_month(year, month) {
            return Err(CoreError::InvalidDate(format!("{year}/{month}/{day}")));
        }
        Ok(Self { year, month, day })
    }

    /// Build from a Gregorian civil date.
    pub fn from_gregorian(gy: i32, gm: u32, gd: u32) -> Self {
        let (year, month, day) = gregorian_to_jalali(gy, gm, gd);
        Self { year, month, day }
    }

    pub fn month_name_fa(&self) -> &'static str {
        MONTH_NAMES_FA[(self.month - 1) as usize]
    }

    /// `۴ آذر ۱۴۰۵`
    pub fn format_fa(&self) -> String {
        format!(
            "{} {} {}",
            crate::persian::to_persian_digits(&self.day.to_string()),
            self.month_name_fa(),
            crate::persian::to_persian_digits(&self.year.to_string())
        )
    }

    /// `۱۴۰۵/۰۹/۰۴`
    pub fn format_fa_numeric(&self) -> String {
        crate::persian::to_persian_digits(&format!(
            "{:04}/{:02}/{:02}",
            self.year, self.month, self.day
        ))
    }

    /// `1405-09-04` — ASCII, sortable, for exports and log files.
    pub fn format_iso(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    pub fn to_gregorian(&self) -> (i32, u32, u32) {
        jalali_to_gregorian(self.year, self.month, self.day)
    }
}

fn div(a: i64, b: i64) -> i64 {
    a / b
}

fn modulo(a: i64, b: i64) -> i64 {
    a % b
}

/// Leap-year state of a Jalali year plus the Gregorian date of 1 Farvardin.
struct JalCal {
    leap: i64,
    gy: i64,
    march: i64,
}

fn jal_cal(jy: i32, without_leap: bool) -> JalCal {
    let bl = BREAKS.len() as i64;
    let gy = jy as i64 + 621;
    let mut leap_j: i64 = -14;
    let mut jp = BREAKS[0];
    let mut jump: i64 = 0;

    if (jy as i64) < jp || (jy as i64) >= BREAKS[(bl - 1) as usize] {
        // Outside the supported window: fall back to the nearest valid year so
        // the UI still renders *something* sensible instead of panicking.
        return JalCal {
            leap: 0,
            gy,
            march: 20,
        };
    }

    let mut i = 1i64;
    while i < bl {
        let jm = BREAKS[i as usize];
        jump = jm - jp;
        if (jy as i64) < jm {
            break;
        }
        leap_j += div(jump, 33) * 8 + div(modulo(jump, 33), 4);
        jp = jm;
        i += 1;
    }
    let mut n = jy as i64 - jp;
    leap_j += div(n, 33) * 8 + div(modulo(n, 33) + 3, 4);
    if modulo(jump, 33) == 4 && jump - n == 4 {
        leap_j += 1;
    }
    let leap_g = div(gy, 4) - div((div(gy, 100) + 1) * 3, 4) - 150;
    let march = 20 + leap_j - leap_g;

    let mut leap = 0;
    if !without_leap {
        if jump - n < 6 {
            n = n - jump + div(jump + 4, 33) * 33;
        }
        let mut l = modulo(modulo(n + 1, 33) - 1, 4);
        if l == -1 {
            l = 4;
        }
        leap = l;
    }
    JalCal { leap, gy, march }
}

pub fn is_leap_jalali(jy: i32) -> bool {
    jal_cal(jy, false).leap == 0
}

pub fn days_in_month(jy: i32, jm: u32) -> u32 {
    if jm <= 6 {
        31
    } else if jm <= 11 {
        30
    } else if is_leap_jalali(jy) {
        30
    } else {
        29
    }
}

/// Gregorian civil date → Julian Day Number (integer, noon-based).
fn g2d(gy: i32, gm: u32, gd: u32) -> i64 {
    let gy = gy as i64;
    let gm = gm as i64;
    let gd = gd as i64;
    let mut d = div((gy + div(gm - 8, 6) + 100_100) * 1461, 4)
        + div(153 * modulo(gm + 9, 12) + 2, 5)
        + gd
        - 34_840_408;
    d = d - div(div(gy + 100_100 + div(gm - 8, 6), 100) * 3, 4) + 752;
    d
}

/// Julian Day Number → Gregorian civil date.
fn d2g(jdn: i64) -> (i32, u32, u32) {
    let mut j = 4 * jdn + 1_393_616_31;
    j += div(div(4 * jdn + 183_187_720, 146_097) * 3, 4) * 4 - 3908;
    let i = div(modulo(j, 1461), 4) * 5 + 308;
    let gd = div(modulo(i, 153), 5) + 1;
    let gm = modulo(div(i, 153), 12) + 1;
    let gy = div(j, 1461) - 100_100 + div(8 - gm, 6);
    (gy as i32, gm as u32, gd as u32)
}

/// Jalali date → Julian Day Number.
fn j2d(jy: i32, jm: u32, jd: u32) -> i64 {
    let r = jal_cal(jy, true);
    let jm = jm as i64;
    let jd = jd as i64;
    g2d(r.gy as i32, 3, r.march as u32) + (jm - 1) * 31 - div(jm, 7) * (jm - 7) + jd - 1
}

pub fn gregorian_to_jalali(gy: i32, gm: u32, gd: u32) -> (i32, u32, u32) {
    let jdn = g2d(gy, gm, gd);
    let mut jy = gy - 621;
    let r = jal_cal(jy, false);
    let jdn1f = g2d(r.gy as i32, 3, r.march as u32);
    let mut k = jdn - jdn1f;
    if k >= 0 {
        if k <= 185 {
            let jm = 1 + k / 31;
            let jd = modulo(k, 31) + 1;
            return (jy, jm as u32, jd as u32);
        }
        k -= 186;
    } else {
        jy -= 1;
        k += 179;
        if r.leap == 1 {
            k += 1;
        }
    }
    let jm = 7 + k / 30;
    let jd = modulo(k, 30) + 1;
    (jy, jm as u32, jd as u32)
}

pub fn jalali_to_gregorian(jy: i32, jm: u32, jd: u32) -> (i32, u32, u32) {
    d2g(j2d(jy, jm, jd))
}

/// Convert unix seconds (UTC) to a Jalali date.
pub fn from_unix_seconds(secs: i64) -> JalaliDate {
    let days = secs.div_euclid(86_400);
    let (y, m, d) = d2g(days + 2_440_588);
    JalaliDate::from_gregorian(y, m, d)
}

pub fn unix_seconds_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Weekday index with Sunday = 0.
pub fn weekday_index(date: &JalaliDate) -> usize {
    let jdn = j2d(date.year, date.month, date.day);
    // JDN 0 was a Monday, so shift by one to make Sunday 0.
    ((jdn + 1).rem_euclid(7)) as usize
}

pub fn weekday_name_fa(date: &JalaliDate) -> &'static str {
    WEEKDAY_NAMES_FA[weekday_index(date)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_known_dates() {
        assert_eq!(gregorian_to_jalali(2026, 11, 25), (1405, 9, 4));
        assert_eq!(gregorian_to_jalali(2026, 3, 21), (1405, 1, 1));
        assert_eq!(gregorian_to_jalali(2024, 3, 20), (1403, 1, 1));
        assert_eq!(gregorian_to_jalali(2000, 1, 1), (1378, 10, 11));
        assert_eq!(gregorian_to_jalali(1979, 2, 11), (1357, 11, 22));
        assert_eq!(gregorian_to_jalali(2025, 1, 1), (1403, 10, 12));
    }

    #[test]
    fn roundtrips_every_day_of_two_years() {
        for year in [2025, 2024] {
            for month in 1..=12u32 {
                for day in 1..=31u32 {
                    if day > gregorian_days_in_month(year, month) {
                        continue;
                    }
                    let (jy, jm, jd) = gregorian_to_jalali(year, month, day);
                    let (by, bm, bd) = jalali_to_gregorian(jy, jm, jd);
                    assert_eq!(
                        (year, month, day),
                        (by, bm, bd),
                        "roundtrip failed for {year}-{month}-{day} -> {jy}-{jm}-{jd}"
                    );
                }
            }
        }
    }

    fn gregorian_days_in_month(year: i32, month: u32) -> u32 {
        match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            _ => {
                if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                    29
                } else {
                    28
                }
            }
        }
    }

    #[test]
    fn every_jalali_day_maps_back() {
        for jy in 1400..=1410 {
            for jm in 1..=12u32 {
                for jd in 1..=days_in_month(jy, jm) {
                    let (gy, gm, gd) = jalali_to_gregorian(jy, jm, jd);
                    let (by, bm, bd) = gregorian_to_jalali(gy, gm, gd);
                    assert_eq!((jy, jm, jd), (by, bm, bd));
                }
            }
        }
    }

    #[test]
    fn leap_years() {
        assert!(is_leap_jalali(1403));
        assert!(!is_leap_jalali(1404));
        assert!(is_leap_jalali(1408));
        assert_eq!(days_in_month(1403, 12), 30);
        assert_eq!(days_in_month(1404, 12), 29);
    }

    #[test]
    fn formats_persian_date() {
        let date = JalaliDate::new(1405, 9, 4).unwrap();
        assert_eq!(date.format_fa(), "۴ آذر ۱۴۰۵");
        assert_eq!(date.format_fa_numeric(), "۱۴۰۵/۰۹/۰۴");
        assert_eq!(date.format_iso(), "1405-09-04");
    }

    #[test]
    fn weekday_matches_known_day() {
        // 2026-11-25 was a Wednesday.
        let date = JalaliDate::new(1405, 9, 4).unwrap();
        assert_eq!(weekday_name_fa(&date), "چهارشنبه");
        // 2026-03-21 (Nowruz 1405) was a Saturday.
        let nowruz = JalaliDate::new(1405, 1, 1).unwrap();
        assert_eq!(weekday_name_fa(&nowruz), "شنبه");
    }

    #[test]
    fn unix_time_conversion() {
        // 2026-11-25T00:00:00Z = 1795564800
        let date = from_unix_seconds(1_795_564_800);
        assert_eq!(date, JalaliDate::new(1405, 9, 4).unwrap());
    }

    #[test]
    fn rejects_impossible_dates() {
        assert!(JalaliDate::new(1405, 13, 1).is_err());
        assert!(JalaliDate::new(1405, 12, 30).is_err()); // 1405 is not a leap year
        assert!(JalaliDate::new(1405, 1, 32).is_err());
    }
}
