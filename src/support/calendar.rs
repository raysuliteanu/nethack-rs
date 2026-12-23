// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from calendar.c. The Git history records
// each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2007.
// Copyright (c) Robert Patrick Rankin, 1991
// NetHack may be freely redistributed.  See license for details.

//! Date and time helpers from `calendar.c`.
//!
//! C reads the clock inside each function (`getnow()`, `getlt()`). Here the
//! caller passes the local time instead, so the calendar is injectable and
//! tests are deterministic; the program reads the system clock
//! ([`current_time()`]) when it starts and whenever it waits for a key.

/// A broken-down local time: the fields of C `struct tm` that the game
/// reads.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LocalTime {
    /// C `tm_year`: years since 1900.
    pub year: i32,
    /// C `tm_mon`: 0 to 11.
    pub month: i32,
    /// 1 to 31.
    /// C: tm_mday
    pub month_day: i32,
    pub hour: i32,
    /// C: tm_min
    pub minute: i32,
    /// C: tm_sec
    pub second: i32,
    /// Days since Sunday.
    /// C: tm_wday
    pub weekday: i32,
    /// Days since January 1.
    /// C: tm_yday
    pub year_day: i32,
}

/// C `struct tm` as macOS and glibc lay it out: nine `int`s, then the
/// zone offset and name, which are only read through `localtime_r()`.
#[repr(C)]
struct Tm {
    tm_sec: std::ffi::c_int,
    tm_min: std::ffi::c_int,
    tm_hour: std::ffi::c_int,
    tm_mday: std::ffi::c_int,
    tm_mon: std::ffi::c_int,
    tm_year: std::ffi::c_int,
    tm_wday: std::ffi::c_int,
    tm_yday: std::ffi::c_int,
    tm_isdst: std::ffi::c_int,
    tm_gmtoff: std::ffi::c_long,
    tm_zone: *const std::ffi::c_char,
}

unsafe extern "C" {
    fn localtime_r(clock: *const i64, result: *mut Tm) -> *mut Tm;
    fn mktime(time: *mut Tm) -> i64;
}

impl LocalTime {
    /// `time`, in seconds since the epoch, as the C library's local time,
    /// as C's `getlt()` converts the clock.
    /// C: calendar.c:getlt()
    pub(crate) fn from_epoch(time: i64) -> Self {
        // SAFETY: Tm is plain data; localtime_r() fills it or fails.
        let mut tm: Tm = unsafe { std::mem::zeroed() };
        // SAFETY: both pointers are valid for the call.
        let result = unsafe { localtime_r(&time, &mut tm) };
        assert!(!result.is_null(), "localtime_r({time}) failed");
        Self {
            year: tm.tm_year,
            month: tm.tm_mon,
            month_day: tm.tm_mday,
            hour: tm.tm_hour,
            minute: tm.tm_min,
            second: tm.tm_sec,
            weekday: tm.tm_wday,
            year_day: tm.tm_yday,
        }
    }

    /// The full year, also from a `localtime()` that gives the year modulo
    /// 100 instead of years since 1900.
    fn full_year(&self) -> i64 {
        i64::from(self.year) + if self.year < 70 { 2000 } else { 1900 }
    }
}

/// The time now, in seconds since the epoch.
/// C: calendar.c:getnow()
pub(crate) fn current_time() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |time| time.as_secs() as i64)
}

/// The time, in seconds since the epoch, of a local date and time of the form
/// "yyyymmddhhmmss". C looks up whether it is summer time now and takes that
/// for the date's, so a time from the other half of the year is an hour off:
/// UB-080 (docs/upstream-bugs.md), bug-compatible with C.
/// C: calendar.c:time_from_yyyymmddhhmmss()
pub(crate) fn time_from_digits(digits: &str, now: i64) -> Option<i64> {
    if digits.len() != 14 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number = |range: std::ops::Range<usize>| digits[range].parse::<i32>().ok();
    // SAFETY: Tm is plain data; localtime_r() fills it or fails.
    let mut tm: Tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are valid for the call.
    if unsafe { localtime_r(&now, &mut tm) }.is_null() {
        return None;
    }
    tm.tm_year = number(0..4)? - 1900;
    tm.tm_mon = number(4..6)? - 1;
    tm.tm_mday = number(6..8)?;
    tm.tm_hour = number(8..10)?;
    tm.tm_min = number(10..12)?;
    tm.tm_sec = number(12..14)?;
    // SAFETY: the pointer is valid for the call.
    let time = unsafe { mktime(&mut tm) };
    Some(if time == -1 { 0 } else { time })
}

/// C: calendar.c:getyear()
pub fn current_year(now: &LocalTime) -> i32 {
    1900 + now.year
}

/// The date as the number yyyymmdd.
/// C: calendar.c:yyyymmdd()
pub fn yyyymmdd(time: &LocalTime) -> i64 {
    (time.full_year() * 100 + i64::from(time.month + 1)) * 100 + i64::from(time.month_day)
}

/// The time of day as the number hhmmss.
/// C: calendar.c:hhmmss()
pub fn hhmmss(time: &LocalTime) -> i64 {
    i64::from(time.hour) * 10_000 + i64::from(time.minute) * 100 + i64::from(time.second)
}

/// The date and time as the string "yyyymmddhhmmss".
/// C: calendar.c:yyyymmddhhmmss()
pub fn yyyymmddhhmmss(time: &LocalTime) -> String {
    // C formats into a 15-byte buffer, so it keeps at most 14 characters.
    let mut text = format!(
        "{:04}{:02}{:02}{:02}{:02}{:02}",
        time.full_year(),
        time.month + 1,
        time.month_day,
        time.hour,
        time.minute,
        time.second
    );
    text.truncate(14);
    text
}

/// The phase of the moon, 0 to 7: 0 is new, 4 is full.
/// C: calendar.c:phase_of_the_moon()
pub fn phase_of_the_moon(now: &LocalTime) -> i32 {
    let day_of_year = now.year_day;
    let golden_number = (now.year % 19) + 1;
    let mut moon_age = (11 * golden_number + 18) % 30;
    if (moon_age == 25 && golden_number > 11) || moon_age == 24 {
        moon_age += 1;
    }
    (((((day_of_year + moon_age) * 6) + 11) % 177) / 22) & 7
}

/// C: calendar.c:friday_13th()
pub fn friday_13th(now: &LocalTime) -> bool {
    now.weekday == 5 && now.month_day == 13
}

/// Before 6:00 or after 21:59.
/// C: calendar.c:night()
pub fn night(now: &LocalTime) -> bool {
    now.hour < 6 || now.hour > 21
}

/// The hour after midnight.
/// C: calendar.c:midnight()
pub fn midnight(now: &LocalTime) -> bool {
    now.hour == 0
}
