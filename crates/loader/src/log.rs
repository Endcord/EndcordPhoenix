//! The loader's log file, lines of `time [source] LEVEL message`.
//! The loader logs event names and counts, never plugin-supplied payloads.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use endcord_common::LogRetention;
use endcord_runtime::Level;

/// Past this size the log moves to `endcord.old.log`, at the next start or as it's written
const ROTATE_AT: u64 = 2 << 20;

struct Open {
    file: Option<File>,
    path: PathBuf,
    size: u64,
    limit: u64,
}

pub struct Log {
    open: Mutex<Open>,
}

impl Log {
    pub fn open(path: &Path) -> Self {
        Self::open_with(path, ROTATE_AT)
    }

    fn open_with(path: &Path, limit: u64) -> Self {
        let file = (|| {
            if let Some(parent) = path.parent() {
                private_directory(parent)?;
            }
            // Tighten permissions on old releases' logs before reading or rotating them.
            let old = path.with_extension("old.log");
            private_existing_file(&old)?;
            private_existing_file(path)?;
            if fs::metadata(path).is_ok_and(|meta| meta.len() > limit) {
                fs::rename(path, old)?;
            }
            open_private_file(path)
        })()
        .ok();
        let size = file.as_ref().and_then(|file| file.metadata().ok()).map_or(0, |meta| meta.len());
        Self { open: Mutex::new(Open { file, path: path.to_owned(), size, limit }) }
    }

    pub fn retain(&self, retention: LogRetention, now: SystemTime) -> io::Result<()> {
        let Some(age) = retention.age() else { return Ok(()) };
        let cutoff = timestamp(now.checked_sub(age).unwrap_or(UNIX_EPOCH));
        let mut open = self.open.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(parent) = open.path.parent() {
            private_directory(parent)?;
        }
        // Close before replacing on Windows. The same lock excludes concurrent log writes.
        open.file = None;
        prune(&open.path.with_extension("old.log"), cutoff.as_bytes(), open.limit * 2)?;
        prune(&open.path, cutoff.as_bytes(), open.limit * 2)?;
        let file = open_private_file(&open.path)?;
        open.size = file.metadata()?.len();
        open.file = Some(file);
        Ok(())
    }

    pub fn write(&self, source: &str, level: Level, message: &str) {
        let level = match level {
            Level::Info => "INFO ",
            Level::Warn => "WARN ",
            Level::Error => "ERROR",
        };
        let line = format!("{} [{source}] {level} {message}\n", timestamp(SystemTime::now()));
        let mut open = self.open.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // A long session with debug logging on would otherwise grow the file without end
        if open.size + line.len() as u64 > open.limit * 2 {
            open.file = None;
            // Fail closed rather than growing a log that couldn't rotate or become private.
            if private_existing_file(&open.path).is_err()
                || private_existing_file(&open.path.with_extension("old.log")).is_err()
                || fs::rename(&open.path, open.path.with_extension("old.log")).is_err()
            {
                return;
            }
            open.file = open_private_file(&open.path).ok();
            open.size = 0;
        }
        if let Some(file) = open.file.as_mut() {
            if file.write_all(line.as_bytes()).is_ok() {
                open.size += line.len() as u64;
            } else {
                // A failed write may already have written part of the line.
                open.file = None;
            }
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

fn dated_line(line: &[u8]) -> Option<&[u8]> {
    let date = line.get(..23)?;
    if line.get(23) != Some(&b' ') {
        return None;
    }
    for (index, &byte) in date.iter().enumerate() {
        let valid = match index {
            4 | 7 => byte == b'-',
            10 => byte == b' ',
            13 | 16 => byte == b':',
            19 => byte == b'.',
            _ => byte.is_ascii_digit(),
        };
        if !valid {
            return None;
        }
    }
    Some(date)
}

fn prune(path: &Path, cutoff: &[u8], limit: u64) -> io::Result<()> {
    private_existing_file(path)?;
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let metadata = file.metadata()?;
    check_log_file(&metadata)?;
    // Older releases may have left logs bigger than the current rotation limit.
    let start = metadata.len().saturating_sub(limit);
    let mut partial = false;
    if start > 0 {
        file.seek(SeekFrom::Start(start - 1))?;
        let mut previous = [0];
        file.read_exact(&mut previous)?;
        partial = previous[0] != b'\n';
        file.seek(SeekFrom::Start(start))?;
    }
    let mut contents = Vec::new();
    Read::by_ref(&mut file).take(limit).read_to_end(&mut contents)?;
    let mut kept = Vec::with_capacity(contents.len());
    for line in contents.split_inclusive(|&byte| byte == b'\n') {
        if partial {
            partial = false;
            continue;
        }
        if dated_line(line).is_some_and(|date| date >= cutoff) {
            kept.extend_from_slice(line);
        }
    }
    drop(file);
    if start != 0 || kept.len() != contents.len() {
        endcord_common::write_atomic(path, &kept)?;
    }
    Ok(())
}

fn private_directory(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)?;
    if !fs::symlink_metadata(path)?.is_dir() {
        return Err(io::Error::other("log directory is not a directory"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn private_existing_file(path: &Path) -> io::Result<()> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    check_log_file(&metadata)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn check_log_file(metadata: &fs::Metadata) -> io::Result<()> {
    if !metadata.is_file() {
        return Err(io::Error::other("log path is not a regular file"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & REPARSE_POINT != 0 {
            return Err(io::Error::other("log path is a reparse point"));
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() != 1 {
            return Err(io::Error::other("log file is hard-linked"));
        }
    }
    Ok(())
}

fn open_private_file(path: &Path) -> io::Result<File> {
    private_existing_file(path)?;
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    check_log_file(&file.metadata()?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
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
    fn a_log_that_grows_too_big_moves_aside_while_running() {
        let folder = std::env::temp_dir().join(format!("endcord-log-{}", std::process::id()));
        let path = folder.join("endcord.log");
        let log = Log::open_with(&path, 1000);
        for _ in 0..100 {
            log.info("a line that takes up some room in the file");
        }
        assert!(fs::metadata(&path).unwrap().len() <= 2000);
        assert!(path.with_extension("old.log").exists());
        let last = fs::read_to_string(&path).unwrap();
        assert!(last.ends_with("in the file\n"), "whole lines, one per write");
        _ = fs::remove_dir_all(folder);
    }

    #[cfg(unix)]
    #[test]
    fn new_existing_and_rotated_logs_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let folder = std::env::temp_dir().join(format!("endcord-private-log-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        let path = folder.join("endcord.log");
        let old = path.with_extension("old.log");
        fs::write(&path, "old log").unwrap();
        fs::write(&old, "older log").unwrap();
        for file in [&path, &old] {
            fs::set_permissions(file, fs::Permissions::from_mode(0o644)).unwrap();
        }
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let log = Log::open_with(&path, 1000);
        assert_eq!(mode(&folder), 0o700);
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(&old), 0o600);
        for _ in 0..100 {
            log.info("a line that takes up some room in the file");
        }
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(&old), 0o600);
        drop(log);
        _ = fs::remove_dir_all(folder);
    }

    #[cfg(unix)]
    #[test]
    fn linked_logs_fail_closed() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let folder = std::env::temp_dir().join(format!("endcord-linked-log-{}", std::process::id()));
        let path = folder.join("logs/endcord.log");
        let target = folder.join("keep.txt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&target, "unrelated data").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
        symlink(&target, &path).unwrap();
        Log::open(&path).info("not written");
        fs::remove_file(&path).unwrap();
        fs::hard_link(&target, &path).unwrap();
        Log::open(&path).info("not written");
        assert_eq!(fs::read_to_string(&target).unwrap(), "unrelated data");
        assert_eq!(fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o644);
        _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn age_retention_prunes_both_logs_and_keeps_writing() {
        let folder = std::env::temp_dir().join(format!("endcord-age-log-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("endcord.log");
        let old = path.with_extension("old.log");
        let now = UNIX_EPOCH + Duration::from_secs(1_796_345_109);
        let before = format!("{} [endcord] INFO old\n", timestamp(now - Duration::from_secs(90_000)));
        let recent = format!("{} [endcord] INFO new\n", timestamp(now - Duration::from_secs(300)));
        for file in [&path, &old] {
            fs::write(file, format!("{before}undated private legacy line\n{recent}")).unwrap();
        }
        let log = Log::open_with(&path, 1000);
        log.retain(LogRetention::SizeOnly, now).unwrap();
        assert!(fs::read_to_string(&path).unwrap().contains(&before));
        log.retain(LogRetention::Day, now).unwrap();
        for file in [&path, &old] {
            assert_eq!(fs::read_to_string(file).unwrap(), recent);
        }
        log.info("still writing");
        assert!(fs::read_to_string(&path).unwrap().ends_with("still writing\n"));
        drop(log);
        _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn age_retention_keeps_the_newest_complete_line_in_a_large_old_log() {
        let folder = std::env::temp_dir().join(format!("endcord-age-large-log-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("endcord.log");
        let old = path.with_extension("old.log");
        let now = UNIX_EPOCH + Duration::from_secs(1_796_345_109);
        let recent = format!("{} [endcord] INFO recent line with enough text to fill the log\n", timestamp(now - Duration::from_secs(300)));
        let last = format!("{} [endcord] INFO newest complete line\n", timestamp(now - Duration::from_secs(60)));
        let mut content = recent.repeat(100);
        content.push_str(&last);
        assert!(content.len() > 2000);
        fs::write(&old, &content).unwrap();

        let log = Log::open_with(&path, 1000);
        log.retain(LogRetention::Day, now).unwrap();
        let kept = fs::read_to_string(&old).unwrap();
        assert!(kept.ends_with(&last), "the final newline and last line stay intact");
        assert!(kept.lines().all(|line| line.ends_with("INFO recent line with enough text to fill the log") || line.ends_with("INFO newest complete line")));
        drop(log);
        _ = fs::remove_dir_all(folder);
    }

    #[cfg(unix)]
    #[test]
    fn age_retention_never_follows_a_linked_old_log() {
        use std::os::unix::fs::symlink;
        let folder = std::env::temp_dir().join(format!("endcord-age-links-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("endcord.log");
        let target = folder.join("keep.txt");
        fs::write(&target, "unrelated data").unwrap();
        let log = Log::open_with(&path, 1000);
        symlink(&target, path.with_extension("old.log")).unwrap();
        assert!(log.retain(LogRetention::Day, SystemTime::now()).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "unrelated data");
        drop(log);
        _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn timestamps_are_utc_calendar_time() {
        assert_eq!(timestamp(UNIX_EPOCH), "1970-01-01 00:00:00.000");
        assert_eq!(timestamp(UNIX_EPOCH + Duration::from_millis(1_796_345_109_123)), "2026-12-04 00:45:09.123");
        assert_eq!(timestamp(UNIX_EPOCH + Duration::from_secs(951_782_400)), "2000-02-29 00:00:00.000");
    }
}
