//! The loader's log file. Lines are `time [source] LEVEL message`. The loader itself never writes what people say:
//! event names and counts, never payloads. A plugin's own log lines are its author's responsibility.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use endcord_runtime::Level;

/// Past this, the log moves to `endcord.old.log` when Discord next starts
const ROTATE_AT: u64 = 2 << 20;

pub struct Log {
    file: Mutex<Option<File>>,
}

impl Log {
    pub fn open(path: &Path) -> Self {
        if let Some(parent) = path.parent() {
            _ = fs::create_dir_all(parent);
        }
        if fs::metadata(path).is_ok_and(|meta| meta.len() > ROTATE_AT) {
            _ = fs::rename(path, path.with_extension("old.log"));
        }
        let file = OpenOptions::new().create(true).append(true).open(path).ok();
        Self { file: Mutex::new(file) }
    }

    pub fn write(&self, source: &str, level: Level, message: &str) {
        let level = match level {
            Level::Info => "INFO ",
            Level::Warn => "WARN ",
            Level::Error => "ERROR",
        };
        let line = format!("{} [{source}] {level} {message}\n", timestamp(SystemTime::now()));
        if let Some(file) = self.file.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_mut() {
            _ = file.write_all(line.as_bytes());
        }
    }

    pub fn info(&self, message: &str) {
        self.write("endcord", Level::Info, message);
    }

    pub fn warn(&self, message: &str) {
        self.write("endcord", Level::Warn, message);
    }

    pub fn error(&self, message: &str) {
        self.write("endcord", Level::Error, message);
    }
}

pub fn unix_millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

/// `2026-12-03 14:05:09.123` in UTC
pub fn timestamp(time: SystemTime) -> String {
    let millis = unix_millis(time);
    let (days, rest) = (millis / 86_400_000, millis % 86_400_000);
    let (year, month, day) = civil(days as i64);
    let (hours, minutes, seconds, ms) = (rest / 3_600_000, rest / 60_000 % 60, rest / 1000 % 60, rest % 1000);
    format!("{year:04}-{month:02}-{day:02} {hours:02}:{minutes:02}:{seconds:02}.{ms:03}")
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm)
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn timestamps_are_utc_calendar_time() {
        assert_eq!(timestamp(UNIX_EPOCH), "1970-01-01 00:00:00.000");
        assert_eq!(timestamp(UNIX_EPOCH + Duration::from_millis(1_796_345_109_123)), "2026-12-04 00:45:09.123");
        assert_eq!(timestamp(UNIX_EPOCH + Duration::from_secs(951_782_400)), "2000-02-29 00:00:00.000");
    }
}
