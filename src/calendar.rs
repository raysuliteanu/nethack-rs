//! Date and time helpers from `calendar.c`.
//!
//! C reads the clock inside each function (`getnow()`, `getlt()`). Here the
//! caller passes the local time instead, so the calendar is injectable and
//! tests are deterministic; reading the system clock and converting it to
//! local time is part of startup (Phase 11), as is
//! `time_from_yyyymmddhhmmss()`, which needs the C library's `mktime()`.

/// A broken-down local time: the fields of C `struct tm` that the game
/// reads.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LocalTime {
    /// C `tm_year`: years since 1900.
    pub year: i32,
    /// C `tm_mon`: 0 to 11.
    pub month: i32,
    /// C `tm_mday`: 1 to 31.
    pub mday: i32,
    pub hour: i32,
    pub min: i32,
    pub sec: i32,
    /// C `tm_wday`: days since Sunday.
    pub wday: i32,
    /// C `tm_yday`: days since January 1.
    pub yday: i32,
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
}

impl LocalTime {
    /// `time`, in seconds since the epoch, as the C library's local time,
    /// as C's `getlt()` converts the clock.
    /// C: calendar.c:getlt()
    pub fn from_epoch(time: i64) -> Self {
        // SAFETY: Tm is plain data; localtime_r() fills it or fails.
        let mut tm: Tm = unsafe { std::mem::zeroed() };
        // SAFETY: both pointers are valid for the call.
        let result = unsafe { localtime_r(&time, &mut tm) };
        assert!(!result.is_null(), "localtime_r({time}) failed");
        Self {
            year: tm.tm_year,
            month: tm.tm_mon,
            mday: tm.tm_mday,
            hour: tm.tm_hour,
            min: tm.tm_min,
            sec: tm.tm_sec,
            wday: tm.tm_wday,
            yday: tm.tm_yday,
        }
    }

    /// The full year, also from a `localtime()` that gives the year modulo
    /// 100 instead of years since 1900.
    fn full_year(&self) -> i64 {
        i64::from(self.year) + if self.year < 70 { 2000 } else { 1900 }
    }
}

/// C: calendar.c:getyear()
pub fn getyear(now: &LocalTime) -> i32 {
    1900 + now.year
}

/// The date as the number yyyymmdd.
/// C: calendar.c:yyyymmdd()
pub fn yyyymmdd(time: &LocalTime) -> i64 {
    (time.full_year() * 100 + i64::from(time.month + 1)) * 100 + i64::from(time.mday)
}

/// The time of day as the number hhmmss.
/// C: calendar.c:hhmmss()
pub fn hhmmss(time: &LocalTime) -> i64 {
    i64::from(time.hour) * 10_000 + i64::from(time.min) * 100 + i64::from(time.sec)
}

/// The date and time as the string "yyyymmddhhmmss".
/// C: calendar.c:yyyymmddhhmmss()
pub fn yyyymmddhhmmss(time: &LocalTime) -> String {
    // C formats into a 15-byte buffer, so it keeps at most 14 characters.
    let mut text = format!(
        "{:04}{:02}{:02}{:02}{:02}{:02}",
        time.full_year(),
        time.month + 1,
        time.mday,
        time.hour,
        time.min,
        time.sec
    );
    text.truncate(14);
    text
}

/// The phase of the moon, 0 to 7: 0 is new, 4 is full.
/// C: calendar.c:phase_of_the_moon()
pub fn phase_of_the_moon(now: &LocalTime) -> i32 {
    let diy = now.yday;
    let goldn = (now.year % 19) + 1;
    let mut epact = (11 * goldn + 18) % 30;
    if (epact == 25 && goldn > 11) || epact == 24 {
        epact += 1;
    }
    (((((diy + epact) * 6) + 11) % 177) / 22) & 7
}

/// C: calendar.c:friday_13th()
pub fn friday_13th(now: &LocalTime) -> bool {
    now.wday == 5 && now.mday == 13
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
