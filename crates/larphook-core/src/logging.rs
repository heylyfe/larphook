//! Framework logging: one file per process, size rotation, rate limiting and a
//! stable line format.
//!
//! Format: `[2026-12-11T12:00:00.123Z] [INFO ] [core] [mod.id] message (CODE)`.
//! The upstream `play.log` is never touched.

use std::collections::HashMap;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::ErrorCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl LogLevel {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "error" => Some(Self::Error),
            "warn" | "warning" => Some(Self::Warn),
            "info" => Some(Self::Info),
            "debug" => Some(Self::Debug),
            "trace" => Some(Self::Trace),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warn => "WARN",
            Self::Info => "INFO",
            Self::Debug => "DEBUG",
            Self::Trace => "TRACE",
        }
    }
}

impl fmt::Display for LogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

struct Inner {
    level: LogLevel,
    path: PathBuf,
    file: Option<File>,
    size: u64,
    max_bytes: u64,
    retained: u32,
    limited: HashMap<String, (Instant, u32)>,
    dropped: u64,
}

/// A thread-safe log writer. Cloning is not supported; share with `Arc`.
pub struct Logger {
    inner: Mutex<Inner>,
}

impl Logger {
    /// Open or create `path`. The parent folder is created when needed.
    pub fn new(level: LogLevel, path: impl Into<PathBuf>, max_bytes: u64, retained: u32) -> Self {
        let path = path.into();
        let _ = path.parent().map(fs::create_dir_all);
        let (file, size) = open(&path);
        Self {
            inner: Mutex::new(Inner {
                level,
                path,
                file,
                size,
                max_bytes: max_bytes.max(512),
                retained: retained.min(32),
                limited: HashMap::new(),
                dropped: 0,
            }),
        }
    }

    pub fn path(&self) -> PathBuf {
        self.inner.lock().expect("log lock").path.clone()
    }

    pub fn level(&self) -> LogLevel {
        self.inner.lock().expect("log lock").level
    }

    pub fn set_level(&self, level: LogLevel) {
        self.inner.lock().expect("log lock").level = level;
    }

    /// Replace the rotation cap and the number of old files kept. Called once
    /// after `compatibility.toml` is read, before the first package loads.
    pub fn set_rotation(&self, max_bytes: u64, retained: u32) {
        let mut inner = self.inner.lock().expect("log lock");
        inner.max_bytes = max_bytes.max(512);
        inner.retained = retained.min(32);
    }

    /// Log one line. Returns false when the level filters it out or the write
    /// fails; logging never panics and never stops the caller.
    pub fn log(
        &self,
        level: LogLevel,
        subsystem: &str,
        mod_id: Option<&str>,
        code: Option<ErrorCode>,
        message: &str,
    ) -> bool {
        let mut inner = self.inner.lock().expect("log lock");
        if level > inner.level {
            return false;
        }
        write_line(&mut inner, level, subsystem, mod_id, code, message)
    }

    /// Write one INFO line even when the configured level hides INFO. The
    /// loader uses this for the "loaded" proof line and the final "shutdown"
    /// line, so both stay in the log at every log level.
    pub fn log_always(&self, subsystem: &str, message: &str) -> bool {
        let mut inner = self.inner.lock().expect("log lock");
        write_line(&mut inner, LogLevel::Info, subsystem, None, None, message)
    }

    /// Log at most `per_second` lines with the same key. Returns true when the
    /// line was written.
    pub fn log_limited(
        &self,
        key: &str,
        per_second: u32,
        level: LogLevel,
        subsystem: &str,
        message: &str,
    ) -> bool {
        {
            let mut inner = self.inner.lock().expect("log lock");
            let now = Instant::now();
            let entry = inner.limited.entry(key.to_owned()).or_insert((now, 0));
            if now.duration_since(entry.0) >= Duration::from_secs(1) {
                *entry = (now, 0);
            }
            if entry.1 >= per_second {
                inner.dropped += 1;
                return false;
            }
            entry.1 += 1;
        }
        self.log(level, subsystem, None, None, message)
    }

    /// Flush buffered writes. Called at shutdown.
    pub fn flush(&self) {
        if let Some(file) = self.inner.lock().expect("log lock").file.as_mut() {
            let _ = file.flush();
        }
    }
}

fn write_line(
    inner: &mut Inner,
    level: LogLevel,
    subsystem: &str,
    mod_id: Option<&str>,
    code: Option<ErrorCode>,
    message: &str,
) -> bool {
    let timestamp = timestamp(SystemTime::now());
    let mod_field = mod_id.map(|id| format!("[{id}] ")).unwrap_or_default();
    let code_field = code.map(|code| format!(" ({code})")).unwrap_or_default();
    let line = format!(
        "[{timestamp}] [{:<5}] [{subsystem}] {mod_field}{message}{code_field}\n",
        level.as_str()
    );
    let bytes = line.len() as u64;
    if inner.size + bytes > inner.max_bytes {
        rotate(inner);
    }
    let written = match inner.file.as_mut() {
        Some(file) => file.write_all(line.as_bytes()).is_ok(),
        None => false,
    };
    if written {
        inner.size += bytes;
    }
    written
}

fn open(path: &Path) -> (Option<File>, u64) {
    for attempt in 0..2 {
        let result = OpenOptions::new().create(true).append(true).open(path);
        match result {
            Ok(file) => {
                let size = file.metadata().map(|m| m.len()).unwrap_or(0);
                return (Some(file), size);
            }
            Err(_) if attempt == 0 => {
                let _ = path.parent().map(fs::create_dir_all);
            }
            Err(_) => return (None, 0),
        }
    }
    (None, 0)
}

/// Shift `log`, `log.1`, ... down one slot and start a new file.
fn rotate(inner: &mut Inner) {
    let _ = inner.file.take().map(|file| file.sync_all());
    let path = inner.path.clone();
    if inner.retained == 0 {
        let _ = fs::remove_file(&path);
    } else {
        for index in (1..=inner.retained).rev() {
            let from = if index == 1 {
                path.clone()
            } else {
                rotation_name(&path, index - 1)
            };
            let to = rotation_name(&path, index);
            if from.exists() {
                let _ = fs::remove_file(&to);
                let _ = fs::rename(&from, &to);
            }
        }
    }
    let (file, size) = open(&path);
    inner.file = file;
    inner.size = size;
}

fn rotation_name(path: &Path, index: u32) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{index}"));
    PathBuf::from(name)
}

/// UTC timestamp with millisecond precision, without a date library.
pub fn timestamp(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = since.as_secs() as i64;
    let millis = since.subsec_millis();
    let days = secs.div_euclid(86_400);
    let of_day = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = of_day / 3600;
    let minute = (of_day % 3600) / 60;
    let second = of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// The facts from the loader's `loaded` line in `larphook.log`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderLoad {
    pub version: String,
    pub dll: String,
    pub process: String,
    pub time: String,
}

impl LoaderLoad {
    /// One line with the same facts, for `larphook-cli doctor`.
    pub fn one_line(&self) -> String {
        format!(
            "LarpHook {} | dll {} | process {} | time {}",
            self.version, self.dll, self.process, self.time
        )
    }
}

/// Build the message of the loader proof line. The logger adds its own
/// timestamp before the message; the `time` field states the load moment too.
pub fn loader_loaded_message(version: &str, dll: &Path, process: &Path, time: &str) -> String {
    format!(
        "loaded: LarpHook {version} | dll {} | process {} | time {time}",
        dll.display(),
        process.display()
    )
}

/// Read the facts from a loader proof line. Returns `None` for any other
/// line, or for a line that is cut off or has extra fields.
pub fn parse_loader_loaded(line: &str) -> Option<LoaderLoad> {
    if !line.contains("[loader]") {
        return None;
    }
    let marker = "loaded: ";
    let start = line.find(marker)? + marker.len();
    let mut parts = line[start..].split(" | ");
    let version = parts.next()?.strip_prefix("LarpHook ")?;
    let dll = parts.next()?.strip_prefix("dll ")?;
    let process = parts.next()?.strip_prefix("process ")?;
    let time = parts.next()?.strip_prefix("time ")?;
    if parts.next().is_some()
        || version.is_empty()
        || dll.is_empty()
        || process.is_empty()
        || time.is_empty()
    {
        return None;
    }
    Some(LoaderLoad {
        version: version.to_owned(),
        dll: dll.to_owned(),
        process: process.to_owned(),
        time: time.to_owned(),
    })
}

/// Howard Hinnant's `civil_from_days`, valid for the whole proleptic range.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

static GLOBAL: OnceLock<Arc<Logger>> = OnceLock::new();

/// Install the process logger. Later calls are ignored.
pub fn install(logger: Arc<Logger>) -> bool {
    GLOBAL.set(logger).is_ok()
}

pub fn global() -> Option<Arc<Logger>> {
    GLOBAL.get().cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn timestamp_is_utc_and_padded() {
        assert_eq!(timestamp(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
        let later = UNIX_EPOCH + Duration::from_millis(1_700_000_000_123);
        assert_eq!(timestamp(later), "2023-11-14T22:13:20.123Z");
    }

    #[test]
    fn level_filter_and_format() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("logs/larphook.log");
        let logger = Logger::new(LogLevel::Info, &path, 1 << 20, 2);
        assert!(!logger.log(LogLevel::Debug, "core", None, None, "hidden"));
        assert!(logger.log(LogLevel::Info, "core", Some("example.mod"), None, "started"));
        logger.flush();
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("[INFO ] [core] [example.mod] started"),
            "{text}"
        );
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn rotation_keeps_the_configured_number_of_files() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("larphook.log");
        let logger = Logger::new(LogLevel::Trace, &path, 600, 2);
        for index in 0..40 {
            logger.log(
                LogLevel::Info,
                "core",
                None,
                None,
                &format!("line {index} padding"),
            );
        }
        logger.flush();
        assert!(path.exists());
        assert!(rotation_name(&path, 1).exists());
        assert!(rotation_name(&path, 2).exists());
        assert!(!rotation_name(&path, 3).exists());
        let newest = fs::read_to_string(&path).unwrap();
        assert!(newest.len() < 1000);
    }

    #[test]
    fn rate_limiting_drops_above_the_limit() {
        let dir = tempdir().unwrap();
        let logger = Logger::new(LogLevel::Info, dir.path().join("log"), 1 << 20, 1);
        assert!(logger.log_limited("k", 2, LogLevel::Warn, "api", "one"));
        assert!(logger.log_limited("k", 2, LogLevel::Warn, "api", "two"));
        assert!(!logger.log_limited("k", 2, LogLevel::Warn, "api", "three"));
        assert!(logger.log_limited("other", 1, LogLevel::Warn, "api", "other key"));
    }

    #[test]
    fn rotation_can_be_changed_after_the_logger_starts() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("larphook.log");
        let logger = Logger::new(LogLevel::Info, &path, 1 << 20, 1);
        logger.set_rotation(600, 3);
        for index in 0..40 {
            logger.log(
                LogLevel::Info,
                "core",
                None,
                None,
                &format!("line {index} padding"),
            );
        }
        logger.flush();
        assert!(rotation_name(&path, 3).exists(), "three old files stay");
        assert!(!rotation_name(&path, 4).exists());
        assert!(fs::metadata(&path).unwrap().len() <= 600);
    }

    #[test]
    fn log_always_writes_at_error_level_for_loader_lines() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("larphook.log");
        let logger = Logger::new(LogLevel::Error, &path, 1 << 20, 1);
        assert!(!logger.log(LogLevel::Info, "core", None, None, "hidden"));
        assert!(logger.log_always("loader", "loaded: proof"));
        assert!(logger.log_always("core", "shutdown"));
        logger.flush();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[loader] loaded: proof"), "{text}");
        assert!(text.ends_with("shutdown\n"), "{text}");
        assert!(!text.contains("hidden"), "{text}");
    }

    #[test]
    fn loader_loaded_line_round_trips_with_spaces_in_paths() {
        let dll = Path::new("C:\\Larp Game Folder\\mods\\larphook.dll");
        let process = Path::new("C:\\Larp Game Folder\\bin\\larp.exe");
        let message = loader_loaded_message("0.5.0", dll, process, "2026-12-15T10:00:00.000Z");
        let line = format!("[2026-12-15T10:00:00.000Z] [INFO ] [loader] {message}");
        let load = parse_loader_loaded(&line).expect("the proof line parses");
        assert_eq!(load.version, "0.5.0");
        assert_eq!(load.dll, dll.display().to_string());
        assert_eq!(load.process, process.display().to_string());
        assert_eq!(load.time, "2026-12-15T10:00:00.000Z");
        assert_eq!(
            load.one_line(),
            "LarpHook 0.5.0 | dll C:\\Larp Game Folder\\mods\\larphook.dll | process C:\\Larp Game Folder\\bin\\larp.exe | time 2026-12-15T10:00:00.000Z"
        );
        assert!(parse_loader_loaded("[INFO ] [core] loaded: not the loader").is_none());
        assert!(
            parse_loader_loaded("[INFO ] [loader] loaded: LarpHook 0.5.0 | dll x | process y")
                .is_none()
        );
    }

    #[test]
    fn error_code_is_appended() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("log");
        let logger = Logger::new(LogLevel::Info, &path, 1 << 20, 1);
        logger.log(
            LogLevel::Error,
            "lua",
            Some("faulty"),
            Some(ErrorCode::LimitExceeded),
            "hook",
        );
        logger.flush();
        let text = fs::read_to_string(path).unwrap();
        assert!(text.contains("(LIMIT_EXCEEDED)"), "{text}");
    }
}
