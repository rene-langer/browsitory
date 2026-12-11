//! git's `parse_date` (`date.c`'s `parse_date_basic`), which reads `GIT_AUTHOR_DATE` and
//! `GIT_COMMITTER_DATE` (#1337): `<unix> <tz>`, `@<unix> <tz>`, RFC 2822, ISO 8601 (with `T`
//! or a space, a fraction of a second, `Z` or `+hh:mm`), `YYYY.MM.DD`, `MM/DD/YYYY`,
//! `DD.MM.YYYY`, the compact `YYYYMMDDTHHMMSS`, and month, weekday and zone names. It reads the
//! text the way git does, token by token, skipping what it doesn't know; a date without a zone
//! is local time. Unlike `approxidate`, relative dates (`yesterday`) are refused, as git
//! refuses them in those variables.

use std::time::{SystemTime, UNIX_EPOCH};

/// git's `struct tm` while it parses: `-1` is "not seen yet". `year` counts from 1900, `mon`
/// from 0.
#[derive(Debug, Clone, Copy)]
struct Tm {
    year: i32,
    mon: i32,
    mday: i32,
    hour: i32,
    min: i32,
    sec: i32,
}

impl Tm {
    fn unset() -> Self {
        Tm {
            year: -1,
            mon: -1,
            mday: -1,
            hour: -1,
            min: -1,
            sec: -1,
        }
    }

    /// git's `nodate`: nothing seen yet.
    fn is_unset(&self) -> bool {
        (self.year & self.mon & self.mday & self.hour & self.min & self.sec) < 0
    }

    fn date_known(&self) -> bool {
        self.year != -1 && self.mon != -1 && self.mday != -1
    }
}

/// `offset` while it is unknown, as in git (so `-0001` reads as no zone, as there).
const NO_OFFSET: i32 = -1;

/// `date` as seconds since the epoch and the offset from UTC in minutes, `None` where git says
/// "invalid date format".
pub(crate) fn parse(date: &str) -> Option<(i64, i32)> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64);
    parse_at(date.as_bytes(), now, &local_offset)
}

/// [`parse`] at the time `now`, with `local` giving the local offset (minutes) at an instant.
fn parse_at(date: &[u8], now: i64, local: &dyn Fn(i64) -> Option<i32>) -> Option<(i64, i32)> {
    if let Some(stamp) = date.strip_prefix(b"@").and_then(object_header_date) {
        return Some(stamp);
    }
    let mut tm = Tm::unset();
    let mut offset = NO_OFFSET;
    let mut gmt = false;
    let mut at = 0;
    // Right after the `T` of a compact ISO 8601 time (no name starts with `T` and a digit).
    let mut after_t = false;
    while at < date.len() && date[at] != b'\n' && date[at] != 0 {
        let rest = &date[at..];
        let c = rest[0];
        let time_follows = compact_time(rest, &tm);
        let used = if c.is_ascii_alphabetic() {
            match_alpha(rest, &mut tm, &mut offset)
        } else if c.is_ascii_digit() {
            match_digit(rest, &mut tm, &mut offset, &mut gmt, after_t, now)
        } else if (c == b'-' || c == b'+') && byte(rest, 1).is_ascii_digit() {
            match_tz(rest, &mut offset)
        } else {
            0
        };
        at += used.max(1);
        after_t = time_follows;
    }
    let mut timestamp = tm_to_time_t(&tm)?;
    if offset == NO_OFFSET {
        // The fields are local time: the offset there, as git's `mktime` finds it.
        offset = local(timestamp - i64::from(local(timestamp)?) * 60)?;
    }
    if !gmt {
        timestamp -= i64::from(offset) * 60;
    }
    // git's timestamps are unsigned: one before the epoch is refused.
    (timestamp >= 0).then_some((timestamp, offset))
}

/// The byte at `at`, 0 past the end (the C string's terminator).
fn byte(bytes: &[u8], at: usize) -> u8 {
    bytes.get(at).copied().unwrap_or(0)
}

/// The decimal number at the start of `bytes` (saturating, as `strtoul` does) and how many
/// digits it took.
fn number(bytes: &[u8]) -> (u64, usize) {
    let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    let value = bytes[..digits].iter().fold(0u64, |value, digit| {
        value
            .saturating_mul(10)
            .saturating_add(u64::from(digit - b'0'))
    });
    (value, digits)
}

/// `@<seconds> +hhmm` and nothing after: git's `match_object_header_date`.
fn object_header_date(date: &[u8]) -> Option<(i64, i32)> {
    let (stamp, digits) = number(date);
    if digits == 0 || stamp == u64::MAX || byte(date, digits) != b' ' {
        return None;
    }
    let sign = byte(date, digits + 1);
    if sign != b'+' && sign != b'-' {
        return None;
    }
    let zone = &date[digits + 2..];
    let (value, zone_digits) = number(zone);
    if zone_digits != 4 || !matches!(byte(zone, 4), 0 | b'\n') {
        return None;
    }
    let value = value as i32;
    let offset = (value / 100) * 60 + value % 100;
    let offset = if sign == b'-' { -offset } else { offset };
    Some((i64::try_from(stamp).ok()?, offset))
}

const MONTHS: [&str; 12] = [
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
    "Sundays",
    "Mondays",
    "Tuesdays",
    "Wednesdays",
    "Thursdays",
    "Fridays",
    "Saturdays",
];

/// git's `timezone_names`: name, hours from UTC, and 1 for summer time (one hour more).
const ZONES: [(&str, i32, i32); 44] = [
    ("IDLW", -12, 0),
    ("NT", -11, 0),
    ("CAT", -10, 0),
    ("HST", -10, 0),
    ("HDT", -10, 1),
    ("YST", -9, 0),
    ("YDT", -9, 1),
    ("PST", -8, 0),
    ("PDT", -8, 1),
    ("MST", -7, 0),
    ("MDT", -7, 1),
    ("CST", -6, 0),
    ("CDT", -6, 1),
    ("EST", -5, 0),
    ("EDT", -5, 1),
    ("AST", -3, 0),
    ("ADT", -3, 1),
    ("WAT", -1, 0),
    ("GMT", 0, 0),
    ("UTC", 0, 0),
    ("Z", 0, 0),
    ("WET", 0, 0),
    ("BST", 0, 1),
    ("CET", 1, 0),
    ("MET", 1, 0),
    ("MEWT", 1, 0),
    ("MEST", 1, 1),
    ("CEST", 1, 1),
    ("MESZ", 1, 1),
    ("FWT", 1, 0),
    ("FST", 1, 1),
    ("EET", 2, 0),
    ("EEST", 2, 1),
    ("WAST", 7, 0),
    ("WADT", 7, 1),
    ("CCT", 8, 0),
    ("JST", 9, 0),
    ("EAST", 10, 0),
    ("EADT", 10, 1),
    ("GST", 10, 0),
    ("NZT", 12, 0),
    ("NZST", 12, 0),
    ("NZDT", 12, 1),
    ("IDLE", 12, 0),
];

/// How many bytes of `date` match `word` case-insensitively, up to the first byte that isn't a
/// letter or digit; 0 when a letter or digit differs (git's `match_string`).
fn match_string(date: &[u8], word: &str) -> usize {
    let word = word.as_bytes();
    let mut i = 0;
    while i < date.len() && date[i] != 0 {
        let w = byte(word, i);
        if date[i].eq_ignore_ascii_case(&w) {
            i += 1;
            continue;
        }
        if !date[i].is_ascii_alphanumeric() {
            break;
        }
        return 0;
    }
    i
}

/// A month, weekday or zone name, `AM`/`PM`, or the `T` of a compact ISO 8601 date.
fn match_alpha(date: &[u8], tm: &mut Tm, offset: &mut i32) -> usize {
    for (index, name) in MONTHS.iter().enumerate() {
        let matched = match_string(date, name);
        if matched >= 3 {
            tm.mon = index as i32;
            return matched;
        }
    }
    for name in WEEKDAYS {
        let matched = match_string(date, name);
        if matched >= 3 {
            return matched;
        }
    }
    for (name, hours, summer) in ZONES {
        let matched = match_string(date, name);
        if matched >= 3 || matched == name.len() {
            if *offset == NO_OFFSET {
                *offset = 60 * (hours + summer);
            }
            return matched;
        }
    }
    if match_string(date, "PM") == 2 {
        tm.hour = (tm.hour % 12) + 12;
        return 2;
    }
    if match_string(date, "AM") == 2 {
        tm.hour %= 12;
        return 2;
    }
    if compact_time(date, tm) {
        tm.min = 0;
        tm.sec = 0;
        return 1;
    }
    1 + date[1..]
        .iter()
        .take_while(|b| b.is_ascii_alphabetic())
        .count()
}

/// Whether `date` starts with the `T` of a compact ISO 8601 time (`HH`, `HHMM` or `HHMMSS`
/// after it) while no time is known; git reads other digits after a `T` as a word's.
fn compact_time(date: &[u8], tm: &Tm) -> bool {
    let digits = date
        .iter()
        .skip(1)
        .take_while(|b| b.is_ascii_digit())
        .count();
    date[0] == b'T' && matches!(digits, 2 | 4 | 6) && tm.hour == -1
}

/// A number: seconds since the epoch, a time, a date, a year, a zone or a day/month.
fn match_digit(
    date: &[u8],
    tm: &mut Tm,
    offset: &mut i32,
    gmt: &mut bool,
    after_t: bool,
    now: i64,
) -> usize {
    let (num, digits) = number(date);
    // More than eight digits: seconds since the epoch (eight could be `YYYYMMDD`).
    if num >= 100_000_000 && tm.is_unset() {
        if let Some(utc) = gmtime(num) {
            *tm = utc;
            *gmt = true;
            return digits;
        }
    }
    let separator = byte(date, digits);
    if matches!(separator, b':' | b'.' | b'/' | b'-') && byte(date, digits + 1).is_ascii_digit() {
        let matched = match_multi_number(num, separator, date, digits, tm, now);
        if matched > 0 {
            return matched;
        }
    }
    // `T` then `HH` or `HHMM`, as git reads them.
    if after_t && (digits == 2 || digits == 4) {
        let (hour, minute) = match digits {
            4 => (num / 100, num % 100),
            _ => (num, 0),
        };
        set_time(hour as i64, minute as i64, 0, tm);
        return digits;
    }
    let mut end = digits;
    if digits == 8 || digits == 6 {
        let first = (num / 10_000) as i32;
        let second = ((num % 10_000) / 100) as i32;
        let third = (num % 100) as i32;
        if digits == 8 {
            set_date(first, second, third, None, now, tm);
        } else if set_time(first.into(), second.into(), third.into(), tm)
            && byte(date, end) == b'.'
            && byte(date, end + 1).is_ascii_digit()
        {
            end += 1 + number(&date[end + 1..]).1;
        }
        return end;
    }
    if digits == 4 {
        if num <= 1400 && *offset == NO_OFFSET {
            *offset = (num / 100 * 60 + num % 100) as i32;
        } else if num > 1900 && num < 2100 {
            tm.year = num as i32 - 1900;
        }
        return digits;
    }
    if digits > 2 {
        return digits;
    }
    let num = num as i32;
    if num > 0 && num < 32 && tm.mday < 0 {
        tm.mday = num;
        return digits;
    }
    if digits == 2 && tm.year < 0 {
        if num < 10 && tm.mday >= 0 {
            tm.year = num + 100;
            return digits;
        }
        if num >= 70 {
            tm.year = num;
            return digits;
        }
    }
    if num > 0 && num < 13 && tm.mon < 0 {
        tm.mon = num - 1;
    }
    digits
}

/// `num`, `separator` and one or two more numbers: a time (`:`) or a date in one of the orders
/// git tries. 0 when none fits.
fn match_multi_number(
    num: u64,
    separator: u8,
    date: &[u8],
    digits: usize,
    tm: &mut Tm,
    now: i64,
) -> usize {
    let mut end = digits + 1;
    let (second, used) = number(&date[end..]);
    let second = second.min(i64::MAX as u64) as i64;
    end += used;
    let mut third: i64 = -1;
    if byte(date, end) == separator && byte(date, end + 1).is_ascii_digit() {
        let (value, used) = number(&date[end + 1..]);
        third = value.min(i64::MAX as u64) as i64;
        end += 1 + used;
    }
    if separator == b':' {
        let third = third.max(0);
        if !set_time(num.min(i64::MAX as u64) as i64, second, third, tm) {
            return 0;
        }
        // A fraction of a second after a full date and time.
        if byte(date, end) == b'.' && byte(date, end + 1).is_ascii_digit() && tm.date_known() {
            end += 1 + number(&date[end + 1..]).1;
        }
        return end;
    }
    let refuse_future = gmtime(now.max(0) as u64);
    let year_first = num > 70;
    // Truncated as git's `int` parameters truncate them.
    let (num, second, third) = (num as i32, second as i32, third as i32);
    let found = (year_first
        && (set_date(num, second, third, None, now, tm)
            || set_date(num, third, second, None, now, tm)))
        || (separator != b'.' && set_date(third, num, second, refuse_future, now, tm))
        || set_date(third, second, num, refuse_future, now, tm)
        || (separator == b'.' && set_date(third, num, second, refuse_future, now, tm));
    if found {
        end
    } else {
        0
    }
}

/// git's `set_date`: whether `year`/`month`/`day` make a date it takes (two-digit years
/// included; with `now_tm`, none more than ten days after `now`). As in git, without `now_tm`
/// the month and day are kept even when the year is refused.
fn set_date(year: i32, month: i32, day: i32, now_tm: Option<Tm>, now: i64, tm: &mut Tm) -> bool {
    if !(month > 0 && month < 13 && day > 0 && day < 32) {
        return false;
    }
    let mut check = *tm;
    let r = match now_tm {
        Some(_) => &mut check,
        None => &mut *tm,
    };
    r.mon = month - 1;
    r.mday = day;
    if year == -1 {
        match now_tm {
            Some(now_tm) => r.year = now_tm.year,
            None => return false,
        }
    } else if (1970..2100).contains(&year) {
        r.year = year - 1900;
    } else if year > 70 && year < 100 {
        r.year = year;
    } else if year < 38 {
        r.year = year + 100;
    } else {
        return false;
    }
    if now_tm.is_none() {
        return true;
    }
    if tm_to_time_t(&check).is_some_and(|specified| now + 10 * 24 * 3600 < specified) {
        return false;
    }
    tm.mon = check.mon;
    tm.mday = check.mday;
    if year != -1 {
        tm.year = check.year;
    }
    true
}

/// git's `set_time` (second 60 for a leap second).
fn set_time(hour: i64, minute: i64, second: i64, tm: &mut Tm) -> bool {
    if (0..=24).contains(&hour) && (0..60).contains(&minute) && (0..=60).contains(&second) {
        tm.hour = hour as i32;
        tm.min = minute as i32;
        tm.sec = second as i32;
        true
    } else {
        false
    }
}

/// `+hhmm`, `-hh:mm` or `+hh`: the offset, when it makes sense.
fn match_tz(date: &[u8], offset: &mut i32) -> usize {
    let (value, digits) = number(&date[1..]);
    let mut end = 1 + digits;
    let mut hour = value.min(i32::MAX as u64) as i32;
    let mut min = 0;
    if digits == 4 {
        min = hour % 100;
        hour /= 100;
    } else if digits != 2 {
        min = 99;
    } else if byte(date, end) == b':' {
        let (value, used) = number(&date[end + 1..]);
        min = value.min(99) as i32;
        end += 1 + used;
        if end - 1 != 5 {
            min = 99;
        }
    }
    if min < 60 && hour < 24 {
        let minutes = hour * 60 + min;
        *offset = if date[0] == b'-' { -minutes } else { minutes };
    }
    end
}

/// The fields as UTC seconds since the epoch, for 1970 to 2099 only, as git's `tm_to_time_t`.
fn tm_to_time_t(tm: &Tm) -> Option<i64> {
    const DAYS_BEFORE: [i64; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let year = i64::from(tm.year) - 70;
    if !(0..=129).contains(&year) || !(0..=11).contains(&tm.mon) {
        return None;
    }
    let month = tm.mon as usize;
    let mut day = i64::from(tm.mday);
    if month < 2 || (year + 2) % 4 != 0 {
        day -= 1;
    }
    if tm.hour < 0 || tm.min < 0 || tm.sec < 0 {
        return None;
    }
    Some(
        (year * 365 + (year + 1) / 4 + DAYS_BEFORE[month] + day) * 86_400
            + i64::from(tm.hour) * 3600
            + i64::from(tm.min) * 60
            + i64::from(tm.sec),
    )
}

/// The UTC fields of `seconds` since the epoch (`gmtime_r`), `None` past what they hold.
fn gmtime(seconds: u64) -> Option<Tm> {
    let seconds = i64::try_from(seconds).ok()?;
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let (year, month, day) = civil_from_days(days);
    Some(Tm {
        year: i32::try_from(year - 1900).ok()?,
        mon: month as i32 - 1,
        mday: day as i32,
        hour: (rest / 3600) as i32,
        min: (rest % 3600 / 60) as i32,
        sec: (rest % 60) as i32,
    })
}

/// `seconds` since the epoch at `offset_minutes` from UTC as git's `--date=short` shows a date
/// in its own time zone: `YYYY-MM-DD`.
pub(crate) fn short_date(seconds: i64, offset_minutes: i32) -> String {
    let local = seconds.saturating_add(i64::from(offset_minutes) * 60);
    let (year, month, day) = civil_from_days(local.div_euclid(86_400));
    format!("{year:04}-{month:02}-{day:02}")
}

/// Year, month (1-12) and day of `days` since 1970-01-01 (proleptic Gregorian).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Days from 1970-01-01 to the given date (proleptic Gregorian).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The local offset from UTC (minutes) at the instant `seconds`, from the C library's time zone
/// (`TZ` or the system's).
fn local_offset(seconds: i64) -> Option<i32> {
    let fields = local_fields(seconds)?;
    let local = days_from_civil(
        i64::from(fields.tm_year) + 1900,
        i64::from(fields.tm_mon) + 1,
        i64::from(fields.tm_mday),
    ) * 86_400
        + i64::from(fields.tm_hour) * 3600
        + i64::from(fields.tm_min) * 60
        + i64::from(fields.tm_sec);
    i32::try_from((local - seconds) / 60).ok()
}

#[cfg(unix)]
fn local_fields(seconds: i64) -> Option<libc::tm> {
    let time = libc::time_t::try_from(seconds).ok()?;
    // SAFETY: `tzset` only reads the environment; `localtime_r` writes the zeroed `tm` it is
    // given and nothing else.
    unsafe {
        extern "C" {
            fn tzset();
        }
        tzset();
        let mut fields: libc::tm = std::mem::zeroed();
        (!libc::localtime_r(&time, &mut fields).is_null()).then_some(fields)
    }
}

#[cfg(windows)]
fn local_fields(seconds: i64) -> Option<libc::tm> {
    let time = libc::time_t::try_from(seconds).ok()?;
    // SAFETY: `tzset` only reads the environment; `localtime_s` writes the zeroed `tm` it is
    // given and nothing else.
    unsafe {
        libc::tzset();
        let mut fields: libc::tm = std::mem::zeroed();
        (libc::localtime_s(&mut fields, &time) == 0).then_some(fields)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-07 12:00 UTC.
    const NOW: i64 = 1_796_644_800;

    fn utc(date: &str) -> Option<(i64, i32)> {
        parse_at(date.as_bytes(), NOW, &|_| Some(0))
    }

    #[test]
    fn reads_the_formats_git_documents() {
        assert_eq!(utc("1112911993 +0200"), Some((1_112_911_993, 120)));
        assert_eq!(utc("@1112911993 -0130"), Some((1_112_911_993, -90)));
        assert_eq!(
            utc("Thu, 07 Apr 2005 22:13:13 +0200"),
            Some((1_112_904_793, 120))
        );
        assert_eq!(utc("2005-04-07T22:13:13"), Some((1_112_911_993, 0)));
        assert_eq!(
            utc("2005-04-07 22:13:13.019+02:00"),
            Some((1_112_904_793, 120))
        );
        assert_eq!(utc("2005.04.07 22:13:13 Z"), Some((1_112_911_993, 0)));
        assert_eq!(utc("04/07/2005 22:13:13"), Some((1_112_911_993, 0)));
        assert_eq!(utc("07.04.2005 22:13:13"), Some((1_112_911_993, 0)));
        assert_eq!(utc("20050407T221313"), Some((1_112_911_993, 0)));
    }

    #[test]
    fn refuses_what_git_refuses() {
        for date in [
            "",
            "yesterday",
            "2005-04-07",
            "22:13:13",
            "1969-12-31 00:00:00",
        ] {
            assert_eq!(utc(date), None, "{date:?}");
        }
    }

    #[test]
    fn a_date_without_a_zone_is_local_time() {
        let cet = |_: i64| Some(60);
        assert_eq!(
            parse_at(b"2005-04-07 22:13:13", NOW, &cet),
            Some((1_112_908_393, 60))
        );
    }

    /// What `git commit` (2.56) wrote for each date as `GIT_AUTHOR_DATE` (`None`: refused), run
    /// on 2026-12-07 under `TZ=UTC`, so a date without a zone is UTC.
    const GIT_READS: &[(&str, Option<(i64, i32)>)] = &[
        ("Thu, 07 Apr 2005 22:13:13 IDLW", Some((1112955193, -720))),
        ("Thu, 07 Apr 2005 22:13:13 NT", Some((1112951593, -660))),
        ("Thu, 07 Apr 2005 22:13:13 CAT", Some((1112947993, -600))),
        ("Thu, 07 Apr 2005 22:13:13 HST", Some((1112947993, -600))),
        ("Thu, 07 Apr 2005 22:13:13 HDT", Some((1112944393, -540))),
        ("Thu, 07 Apr 2005 22:13:13 YST", Some((1112944393, -540))),
        ("Thu, 07 Apr 2005 22:13:13 YDT", Some((1112940793, -480))),
        ("Thu, 07 Apr 2005 22:13:13 PST", Some((1112940793, -480))),
        ("Thu, 07 Apr 2005 22:13:13 PDT", Some((1112937193, -420))),
        ("Thu, 07 Apr 2005 22:13:13 MST", Some((1112937193, -420))),
        ("Thu, 07 Apr 2005 22:13:13 MDT", Some((1112933593, -360))),
        ("Thu, 07 Apr 2005 22:13:13 CST", Some((1112933593, -360))),
        ("Thu, 07 Apr 2005 22:13:13 CDT", Some((1112929993, -300))),
        ("Thu, 07 Apr 2005 22:13:13 EST", Some((1112929993, -300))),
        ("Thu, 07 Apr 2005 22:13:13 EDT", Some((1112926393, -240))),
        ("Thu, 07 Apr 2005 22:13:13 AST", Some((1112922793, -180))),
        ("Thu, 07 Apr 2005 22:13:13 ADT", Some((1112919193, -120))),
        ("Thu, 07 Apr 2005 22:13:13 WAT", Some((1112915593, -60))),
        ("Thu, 07 Apr 2005 22:13:13 GMT", Some((1112911993, 0))),
        ("Thu, 07 Apr 2005 22:13:13 UTC", Some((1112911993, 0))),
        ("Thu, 07 Apr 2005 22:13:13 Z", Some((1112911993, 0))),
        ("Thu, 07 Apr 2005 22:13:13 WET", Some((1112911993, 0))),
        ("Thu, 07 Apr 2005 22:13:13 BST", Some((1112908393, 60))),
        ("Thu, 07 Apr 2005 22:13:13 CET", Some((1112908393, 60))),
        ("Thu, 07 Apr 2005 22:13:13 MET", Some((1112908393, 60))),
        ("Thu, 07 Apr 2005 22:13:13 MEWT", Some((1112908393, 60))),
        ("Thu, 07 Apr 2005 22:13:13 MEST", Some((1112904793, 120))),
        ("Thu, 07 Apr 2005 22:13:13 CEST", Some((1112904793, 120))),
        ("Thu, 07 Apr 2005 22:13:13 MESZ", Some((1112904793, 120))),
        ("Thu, 07 Apr 2005 22:13:13 FWT", Some((1112908393, 60))),
        ("Thu, 07 Apr 2005 22:13:13 FST", Some((1112904793, 120))),
        ("Thu, 07 Apr 2005 22:13:13 EET", Some((1112904793, 120))),
        ("Thu, 07 Apr 2005 22:13:13 EEST", Some((1112901193, 180))),
        ("Thu, 07 Apr 2005 22:13:13 WAST", Some((1112886793, 420))),
        ("Thu, 07 Apr 2005 22:13:13 WADT", Some((1112883193, 480))),
        ("Thu, 07 Apr 2005 22:13:13 CCT", Some((1112883193, 480))),
        ("Thu, 07 Apr 2005 22:13:13 JST", Some((1112879593, 540))),
        ("Thu, 07 Apr 2005 22:13:13 EAST", Some((1112875993, 600))),
        ("Thu, 07 Apr 2005 22:13:13 EADT", Some((1112872393, 660))),
        ("Thu, 07 Apr 2005 22:13:13 GST", Some((1112875993, 600))),
        ("Thu, 07 Apr 2005 22:13:13 NZT", Some((1112868793, 720))),
        ("Thu, 07 Apr 2005 22:13:13 NZST", Some((1112868793, 720))),
        ("Thu, 07 Apr 2005 22:13:13 NZDT", Some((1112865193, 780))),
        ("Thu, 07 Apr 2005 22:13:13 IDLE", Some((1112868793, 720))),
        ("Thu, 07 Apr 2005 22:13:13 cest", Some((1112904793, 120))),
        ("Thu, 07 Apr 2005 22:13:13 CESTX", Some((1112911993, 0))),
        ("Thu, 07 Apr 2005 22:13:13 Zulu", Some((1112911993, 0))),
        ("7 Ja 2005 22:13:13 +0000", None),
        ("7 Jan 2005 22:13:13 +0000", Some((1105135993, 0))),
        ("7 Feb 2005 22:13:13 +0000", Some((1107814393, 0))),
        ("7 Mar 2005 22:13:13 +0000", Some((1110233593, 0))),
        ("7 Apr 2005 22:13:13 +0000", Some((1112911993, 0))),
        ("7 May 2005 22:13:13 +0000", Some((1115503993, 0))),
        ("7 Jun 2005 22:13:13 +0000", Some((1118182393, 0))),
        ("7 Jul 2005 22:13:13 +0000", Some((1120774393, 0))),
        ("7 Aug 2005 22:13:13 +0000", Some((1123452793, 0))),
        ("7 Sep 2005 22:13:13 +0000", Some((1126131193, 0))),
        ("7 Oct 2005 22:13:13 +0000", Some((1128723193, 0))),
        ("7 Nov 2005 22:13:13 +0000", Some((1131401593, 0))),
        ("7 Dec 2005 22:13:13 +0000", Some((1133993593, 0))),
        ("7 Decx 2005 22:13:13 +0000", None),
        ("Sun 7 Apr 2005 22:13:13 +0000", Some((1112911993, 0))),
        ("Wednes 7 Apr 2005 22:13:13 +0000", Some((1112911993, 0))),
        (
            "Saturdays, 7 Apr 2005 22:13:13 +0000",
            Some((1112911993, 0)),
        ),
        ("7 1112911993 +0000", None),
        ("2005 1112911993 +0000", None),
        ("Apr 1112911993 +0000", None),
        ("22:00:00 1112911993 +0000", None),
        ("1112911993 1112911993 +0000", Some((1112911993, 0))),
        ("1112911993 Apr 7 2005 +0000", Some((1112911993, 0))),
        ("22:13:13.15 Apr 2005 +0000", Some((1113603193, 0))),
        ("Apr 2005 22:13:13.15 +0000", Some((1113603193, 0))),
        ("Apr 7 2005 22:13:13.15 +0000", Some((1112911993, 0))),
        ("Apr 7 2005 22:13:13.0100", Some((1112911993, 0))),
        ("22:13:13.0100 Apr 7 2005", Some((1112908393, 60))),
        ("20050407 221313.0100", Some((1112911993, 0))),
        ("20050407 221313.5 Apr", Some((1112911993, 0))),
        ("221313.0100 20050407", Some((1112911993, 0))),
        ("2005-04-07 22:13:13 +0001", Some((1112911933, 1))),
        ("2005-04-07 22:13:13 -0001", Some((1112911993, 0))),
        ("2005-04-07 22:13:13 -0002", Some((1112912113, -2))),
        ("2005-04-07 22:13:13 +0000 +0100", Some((1112908393, 60))),
        ("2005-04-07 22:13:13 0130", Some((1112906593, 90))),
        ("2005-04-07 22:13:13 1400", Some((1112861593, 840))),
        ("2005-04-07 22:13:13 1401", Some((1112911993, 0))),
        ("2005-04-07 22:13:13 0000", Some((1112911993, 0))),
        ("Apr 7 22:13:13 1900 +0000", None),
        ("Apr 7 22:13:13 1901 +0000", None),
        ("Apr 7 22:13:13 2099 +0000", Some((4079283193, 0))),
        ("Apr 7 22:13:13 2100 +0000", None),
        ("@1112911993", Some((1112911993, 0))),
        ("@1112911993 +0100", Some((1112911993, 60))),
        ("@1112911993 -0130", Some((1112911993, -90))),
        ("@1112911993 x0100", Some((1112911993, 60))),
        ("@1112911993 +01000", Some((1112911993, 0))),
        ("@1112911993 +010", Some((1112911993, 0))),
        ("@1112911993 +0100 x", Some((1112911993, 60))),
        ("@1112911993  +0100", Some((1112911993, 60))),
        ("@ 5 +0000", None),
        ("@18446744073709551616 +0000", None),
        ("@99999999999999999999 +0000", None),
        ("x1 PM Apr 7 2005 +0000", None),
        ("T1 PM Apr 7 2005 +0000", None),
        ("1 PM Apr 7 2005 +0000", None),
        ("12 AM Apr 7 2005 +0000", None),
        ("Apr 7 2005 PM 10:00:00 +0000", Some((1112868000, 0))),
        ("Apr 7 2005 10:00:00 PM +0000", Some((1112911200, 0))),
        ("Apr 7 2005 10:00:00 AM +0000", Some((1112868000, 0))),
        ("Apr 7 2005 12:00:00 AM +0000", Some((1112832000, 0))),
        ("Apr 7 2005 12:00:00 PM +0000", Some((1112875200, 0))),
        ("Apr 7 2005 10:00:00 PMX +0000", Some((1112868000, 0))),
        ("xT2213 Apr 7 2005 +0000", None),
        ("T22 Apr 7 2005 +0000", Some((1112911200, 0))),
        ("T2213 Apr 7 2005 +0000", Some((1112911980, 0))),
        ("T221313 Apr 7 2005 +0000", Some((1112911993, 0))),
        ("Apr 7 2005 T22 +0000", Some((1112911200, 0))),
        ("10:00:00 T5 Apr 7 2005 +0000", Some((1112695200, 0))),
        ("Apr 7 2005 22:13 +0000", Some((1112911980, 0))),
        ("Apr 7 2005 25:13 +0000", None),
        ("Apr 7 2005 24:00 +0000", Some((1112918400, 0))),
        ("Apr 7 2005 23:59:61 +0000", None),
        ("Apr 7 2005 22:13:13:14 +0000", Some((1112911993, 0))),
        ("2005- 04 07 22:13:13 +0000", Some((1120515193, 0))),
        ("2005-04- 07 22:13:13 +0000", None),
        ("2005-04-07-08 22:13:13 +0000", Some((1112911993, 0))),
        ("22: 13 Apr 7 2005 +0000", None),
        ("22:13 Apr 7 2005 +0000", Some((1112911980, 0))),
        ("Apr 32 2005 22:13:13 +0000", Some((1112220793, 0))),
        ("Apr 31 2005 22:13:13 +0000", Some((1114985593, 0))),
        ("7 Apr 09 22:13:13 +0000", Some((1239142393, 0))),
        ("7 Apr 10 22:13:13 +0000", None),
        ("7 Apr 70 22:13:13 +0000", Some((8374393, 0))),
        ("7 Apr 69 22:13:13 +0000", None),
        ("Apr 7 09 22:13:13 +0000", Some((1239142393, 0))),
        ("09 Apr 2005 22:13:13 +0000", Some((1113084793, 0))),
        ("13 2005 Apr 22:13:13 +0000", Some((1113430393, 0))),
        ("7 13 2005 22:13:13 +0000", None),
        ("7 12 2005 22:13:13 +0000", Some((1133993593, 0))),
        ("12 7 2005 22:13:13 +0000", Some((1121206393, 0))),
        ("0 7 2005 22:13:13 +0000", None),
        ("Apr 0 2005 22:13:13 +0000", Some((1112220793, 0))),
        ("4/7 22:13:13 +0000", None),
        ("7.4 22:13:13 +0000", None),
        ("4/7/71 22:13:13 +0000", Some((39910393, 0))),
        ("4/7/99 22:13:13 +0000", Some((923523193, 0))),
        ("4/7/100 22:13:13 +0000", None),
        ("4/7/70 22:13:13 +0000", Some((15977593, 0))),
        ("4/7/37 22:13:13 +0000", Some((2122755193, 0))),
        ("4/7/38 22:13:13 +0000", None),
        ("4/7/1970 22:13:13 +0000", Some((8374393, 0))),
        ("4/7/1969 22:13:13 +0000", None),
        ("4/7/2099 22:13:13 +0000", Some((4079283193, 0))),
        ("4/7/2100 22:13:13 +0000", None),
        ("13/7/05 22:13:13 +0000", Some((1121292793, 0))),
        ("7/13/05 22:13:13 +0000", Some((1121292793, 0))),
        ("12.7.05 22:13:13 +0000", Some((1121206393, 0))),
        ("7.12.05 22:13:13 +0000", Some((1133993593, 0))),
        ("13.7.05 22:13:13 +0000", Some((1121292793, 0))),
        ("7.13.05 22:13:13 +0000", Some((1121292793, 0))),
        ("0/7/05 22:13:13 +0000", None),
        ("4/0/05 22:13:13 +0000", None),
        ("4/32/05 22:13:13 +0000", None),
        ("70-01-02 22:13:13 +0000", None),
        ("70-01-02 2005 22:13:13 +0000", None),
        ("71-01-02 22:13:13 +0000", Some((31702393, 0))),
        ("2005-12-31 22:13:13 +0000", Some((1136067193, 0))),
        ("2005-31-12 22:13:13 +0000", Some((1136067193, 0))),
        ("2005-02-29 22:13:13 +0000", Some((1109715193, 0))),
        ("2004-02-29 22:13:13 +0000", Some((1078092793, 0))),
        ("2004-03-01 22:13:13 +0000", Some((1078179193, 0))),
        ("2000-03-01 22:13:13 +0000", Some((951948793, 0))),
        ("1970-01-01 00:00:00 +0000", Some((0, 0))),
        ("1970-01-01 00:00:00 -0100", Some((3600, -60))),
        ("2099-12-31 23:59:59 +0000", Some((4102444799, 0))),
        ("2005-04-07 22:13:13 -2300", Some((1112994793, -1380))),
        ("2005-04-07 22:13:13 +23:59", Some((1112825653, 1439))),
        ("2005-04-07 22:13:13 +24:00", Some((1112911993, 0))),
        ("2005-04-07 22:13:13 +12:60", Some((1112911993, 0))),
        ("2005-04-07 22:13:13 +1260", Some((1112911993, 0))),
        ("2005-04-07 22:13:13 -05", Some((1112929993, -300))),
        ("2005-04-07 22:13:13 +5", Some((1112911993, 0))),
        ("2005-04-07 22:13:13 +00005", Some((1112911993, 0))),
        ("2005-04-07 22:13:13 +05:300", Some((1112911993, 0))),
        ("2005-04-07 22:13:13 - 0100", Some((1112908393, 60))),
        ("20050407", None),
        ("20051407 221313 +0000", None),
        ("20050432 221313 +0000", None),
        ("20050407 241313 +0000", Some((1112919193, 0))),
        ("20050407 226013 +0000", None),
        ("20050407 221361 +0000", None),
        ("200504071 221313 +0000", Some((200527993, 0))),
        ("2005040 221313 +0000", None),
        ("100000000 +0000", Some((100000000, 0))),
        ("99999999 +0000", None),
        ("4102444799 +0000", Some((4102444799, 0))),
        ("4102444800 +0000", None),
        ("12/20 12:00:00 +0000", None),
        ("12/10 12:00:00 +0000", None),
        ("12/18 12:00:00 +0000", None),
        ("2026-12-20 12:00:00 +0000", Some((1797768000, 0))),
        ("12/20/2026 12:00:00 +0000", Some((1797768000, 0))),
        ("12/16/2026 12:00:00 +0000", Some((1797422400, 0))),
        ("12/18/2026 12:00:00 +0000", Some((1797595200, 0))),
        ("20.12.2026 12:00:00 +0000", Some((1797768000, 0))),
        ("@0 +0000", Some((0, 0))),
        ("@5 +0100", Some((5, 60))),
        ("@5 -0130", Some((5, -90))),
        ("@5x +0100", None),
        ("@5 0100", None),
        ("@5 +01000", None),
        ("@5 +010", None),
        ("@5 +0100 x", None),
        ("@5  +0100", None),
        ("@5", None),
        ("@ 5 +0100", None),
        ("@-5 +0000", None),
        ("@18446744073709551615 +0000", None),
        ("@4102444800 +0000", Some((4102444800, 0))),
        ("@4102444800", None),
        ("@99999999 +0000", Some((99999999, 0))),
        ("Apr 7 22:13:13.0100 2005", Some((1112908393, 60))),
        ("7 2005 22:13:13.0100 Apr", Some((1112908393, 60))),
        ("Apr 2005 22:13:13.0100 7", Some((1112908393, 60))),
        ("221313 5 Apr 2005 +0000", Some((1112739193, 0))),
        ("221313.15 Apr 2005 +0000", Some((1112220793, 0))),
        ("221313.1 Apr 7 2005 +0000", Some((1112911993, 0))),
        ("Jan 7 3 2005 22:13:13 +0000", Some((1105135993, 0))),
        ("4-7- 22:13:13 2005 +0000", Some((1112911993, 0))),
        ("4/7/ 22:13:13 2005 +0000", Some((1112911993, 0))),
        ("Apr 7 2005 T25 +0000", None),
        ("Apr 7 2005 T2560 +0000", None),
        ("951782400 +0000", Some((951782400, 0))),
        ("951868800 +0000", Some((951868800, 0))),
        ("1104537600 +0000", Some((1104537600, 0))),
        ("1107216000 +0000", Some((1107216000, 0))),
        ("1109635200 +0000", Some((1109635200, 0))),
        ("2005-00-07 Apr 22:13:13 +0000", Some((1112220793, 0))),
        ("12/10/2026 12:00:00 +0000", Some((1796904000, 0))),
        ("12/1/2026 12:00:00 +0000", Some((1796126400, 0))),
        ("1/12/2027 12:00:00 +0000", Some((1799755200, 0))),
        ("@ +0100", None),
        ("Apr 7 22:13:13 2100 05 +0000", Some((1112911993, 0))),
        ("4-7- 22:13:13 +0000", None),
        ("Apr 7 2005 22:13:13.50100", Some((1112911993, 0))),
        ("12:00:00 12/18/2026 +0000", None),
        ("12:00:00 12/16/2026 +0000", Some((1797422400, 0))),
        ("12:00:00 12/1/2026 +0000", Some((1796126400, 0))),
        ("12:00:00 1/12/2027 +0000", Some((1827662400, 0))),
        ("12:00:00 2026-12-20 +0000", Some((1797768000, 0))),
    ];

    #[test]
    fn reads_each_date_as_git_did() {
        let mismatches: Vec<String> = GIT_READS
            .iter()
            .filter(|(date, git)| utc(date) != *git)
            .map(|(date, git)| format!("{date:?}: ours {:?}, git {git:?}", utc(date)))
            .collect();
        assert!(mismatches.is_empty(), "{mismatches:#?}");
    }

    #[test]
    fn a_date_exactly_ten_days_ahead_is_not_in_the_future() {
        // git's `set_date` refuses a date only when `now + 10 days < specified` (the time must
        // come first for it to apply); NOW + 10 days is 2026-12-17 12:00 UTC.
        assert_eq!(
            utc("12:00:00 12/17/2026 +0000"),
            Some((NOW + 10 * 86_400, 0))
        );
        assert_eq!(utc("12:00:01 12/17/2026 +0000"), None);
    }

    #[test]
    fn the_local_offset_is_the_one_at_the_local_wall_time() {
        // A zone one hour ahead of UTC until 2005-04-07 20:30 UTC, two hours from then: 22:13
        // local is 20:13 UTC at +2 or 21:13 UTC at +1, and only the latter is that wall time.
        let switch = 1_112_905_800;
        let stepped = move |instant: i64| Some(if instant < switch { 60 } else { 120 });
        assert_eq!(
            parse_at(b"2005-04-07 22:13:13", NOW, &stepped),
            Some((1_112_908_393, 60))
        );
    }

    #[test]
    fn converts_days_both_ways() {
        for days in [-1_000_000, -1, 0, 1, 12_879, 47_482, 2_932_896] {
            let (year, month, day) = civil_from_days(days);
            assert_eq!(days_from_civil(year, month, day), days);
        }
    }
}
