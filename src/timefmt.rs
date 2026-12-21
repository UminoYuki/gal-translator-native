/// Format a Unix epoch millisecond timestamp as local `YYYY-MM-DD HH:MM:SS`.
pub fn format_datetime(ms: i64) -> String {
    let (y, mo, d, h, mi, s) = local_parts(ms);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
}

/// Format a Unix epoch millisecond timestamp as local `HH:MM:SS`.
pub fn format_time(ms: i64) -> String {
    let (_, _, _, h, mi, s) = local_parts(ms);
    format!("{h:02}:{mi:02}:{s:02}")
}

/// Session name stamp similar to `zh-CN` locale (`YYYY/M/D HH:MM:SS`).
pub fn format_session_stamp(ms: i64) -> String {
    let (y, mo, d, h, mi, s) = local_parts(ms);
    format!("{y}/{mo}/{d} {h:02}:{mi:02}:{s:02}")
}

/// Backup stamp: ISO-like without punctuation, matching the original app.
pub fn backup_stamp() -> String {
    let ms = now_ms();
    let (y, mo, d, h, mi, s) = utc_parts(ms);
    format!("{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}")
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn local_parts(ms: i64) -> (i32, u32, u32, u32, u32, u32) {
    #[cfg(windows)]
    {
        windows_local_parts(ms)
    }
    #[cfg(not(windows))]
    {
        unix_local_parts(ms)
    }
}

fn utc_parts(ms: i64) -> (i32, u32, u32, u32, u32, u32) {
    civil_from_days_time(ms.div_euclid(1000))
}

#[cfg(not(windows))]
fn unix_local_parts(ms: i64) -> (i32, u32, u32, u32, u32, u32) {
    let secs = ms.div_euclid(1000);
    let mut tm: libc_tm = unsafe { std::mem::zeroed() };
    let t = secs as i64;
    unsafe {
        localtime_r(&t, &mut tm);
    }
    (
        tm.tm_year + 1900,
        (tm.tm_mon + 1) as u32,
        tm.tm_mday as u32,
        tm.tm_hour as u32,
        tm.tm_min as u32,
        tm.tm_sec as u32,
    )
}

#[cfg(not(windows))]
#[repr(C)]
struct libc_tm {
    tm_sec: i32,
    tm_min: i32,
    tm_hour: i32,
    tm_mday: i32,
    tm_mon: i32,
    tm_year: i32,
    tm_wday: i32,
    tm_yday: i32,
    tm_isdst: i32,
    tm_gmtoff: i64,
    tm_zone: *const i8,
}

#[cfg(not(windows))]
extern "C" {
    fn localtime_r(timep: *const i64, result: *mut libc_tm) -> *mut libc_tm;
}

#[cfg(windows)]
fn windows_local_parts(ms: i64) -> (i32, u32, u32, u32, u32, u32) {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

    // FILETIME is 100ns intervals since 1601-01-01.
    let unix_100ns = (ms as i128) * 10_000;
    let epoch_diff: i128 = 116_444_736_000_000_000;
    let total = unix_100ns + epoch_diff;
    let ft = FILETIME {
        dwLowDateTime: (total as u64 & 0xFFFF_FFFF) as u32,
        dwHighDateTime: (total as u64 >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    unsafe {
        let _ = FileTimeToSystemTime(&ft, &mut utc);
        if SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_ok() {
            return (
                local.wYear as i32,
                local.wMonth as u32,
                local.wDay as u32,
                local.wHour as u32,
                local.wMinute as u32,
                local.wSecond as u32,
            );
        }
    }
    utc_parts(ms)
}

/// Convert Unix seconds to civil UTC date/time (proleptic Gregorian).
fn civil_from_days_time(secs: i64) -> (i32, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400) as u32;
    let h = tod / 3600;
    let mi = (tod % 3600) / 60;
    let s = tod % 60;

    // Howard Hinnant civil_from_days
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32, h, mi, s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datetime_format_shape() {
        let text = format_datetime(1_700_000_000_000);
        assert_eq!(text.len(), 19);
        assert_eq!(&text[4..5], "-");
        assert_eq!(&text[10..11], " ");
    }
}
