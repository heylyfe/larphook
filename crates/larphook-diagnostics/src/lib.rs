//! Session records, crash recovery and diagnostic export.
//!
//! The session file is written at startup and updated as stages complete. If
//! the previous session did not end cleanly, the next start reports it. The
//! framework never decides by itself that a mod caused a crash.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use larphook_core::error::{ErrorCode, LarpError, LarpResult};
use larphook_core::paths::Layout;
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionRecord {
    pub session_id: String,
    pub framework_version: String,
    pub host_fingerprint: String,
    pub stage: String,
    pub loaded_mods: Vec<String>,
    pub last_package: Option<String>,
    pub clean_shutdown: bool,
    pub started_unix: u64,
    pub startup_errors: Vec<String>,
}

/// Writes and updates `<LarpHook>/data/session.json`.
pub struct SessionTracker {
    path: PathBuf,
    record: SessionRecord,
    persist_enabled: bool,
}

fn new_record(framework_version: &str, host_fingerprint: &str) -> SessionRecord {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    SessionRecord {
        session_id: format!("{}-{}", std::process::id(), now.as_nanos()),
        framework_version: framework_version.to_owned(),
        host_fingerprint: host_fingerprint.to_owned(),
        stage: "starting".to_owned(),
        loaded_mods: Vec::new(),
        last_package: None,
        clean_shutdown: false,
        started_unix: now.as_secs(),
        startup_errors: Vec::new(),
    }
}

impl SessionTracker {
    /// Start a session. Returns the previous record when it did not end cleanly.
    pub fn begin(
        path: impl Into<PathBuf>,
        framework_version: &str,
        host_fingerprint: &str,
    ) -> LarpResult<(Self, Option<SessionRecord>)> {
        let path = path.into();
        let previous = read_session(&path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(LarpError::io(format!(
                "could not create {}",
                parent.display()
            )))?;
        }
        let record = new_record(framework_version, host_fingerprint);
        let tracker = Self {
            path,
            record,
            persist_enabled: true,
        };
        tracker.persist()?;
        let previous = previous.filter(|record| !record.clean_shutdown);
        Ok((tracker, previous))
    }

    /// Start a session without failing when `data/session.json` cannot be
    /// written. The returned error is for one log line; startup continues.
    pub fn begin_best_effort(
        path: impl Into<PathBuf>,
        framework_version: &str,
        host_fingerprint: &str,
    ) -> (Self, Option<SessionRecord>, Option<LarpError>) {
        let path = path.into();
        let previous = read_session(&path);
        let record = new_record(framework_version, host_fingerprint);
        let mut tracker = Self {
            path,
            record,
            persist_enabled: true,
        };
        let warning = tracker.persist().err();
        if warning.is_some() {
            tracker.persist_enabled = false;
        }
        let previous = previous.filter(|record| !record.clean_shutdown);
        (tracker, previous, warning)
    }

    pub fn record(&self) -> &SessionRecord {
        &self.record
    }

    pub fn stage(&mut self, stage: &str) -> LarpResult<()> {
        self.record.stage = stage.to_owned();
        self.persist()
    }

    pub fn loaded_mod(&mut self, id: &str) -> LarpResult<()> {
        if !self.record.loaded_mods.iter().any(|entry| entry == id) {
            self.record.loaded_mods.push(id.to_owned());
        }
        self.record.last_package = Some(id.to_owned());
        self.persist()
    }

    pub fn startup_error(&mut self, message: &str) -> LarpResult<()> {
        self.record.startup_errors.push(message.to_owned());
        self.persist()
    }

    pub fn finish(&mut self) -> LarpResult<()> {
        self.record.clean_shutdown = true;
        self.record.stage = "stopped".to_owned();
        self.persist()
    }

    fn persist(&self) -> LarpResult<()> {
        if !self.persist_enabled {
            return Ok(());
        }
        let text = serde_json::to_string_pretty(&self.record)
            .map_err(|error| LarpError::new(ErrorCode::InternalError, error.to_string()))?;
        let temporary = self.path.with_extension("json.tmp");
        fs::write(&temporary, text)
            .and_then(|_| fs::rename(&temporary, &self.path))
            .map_err(|error| {
                let _ = fs::remove_file(&temporary);
                LarpError::io(format!("could not write {}", self.path.display()))(error)
            })
    }
}

pub fn read_session(path: &Path) -> Option<SessionRecord> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticExport {
    pub path: PathBuf,
    pub files: usize,
    pub bytes: u64,
}

/// Export logs, the session record and a build summary into a ZIP.
///
/// Deliberately excluded: mod data folders, mod packages, saves and any file
/// outside the LarpHook folder.
pub fn export(
    layout: &Layout,
    version: &str,
    fingerprint: &str,
    release: &str,
) -> LarpResult<DiagnosticExport> {
    let logs = layout.logs_dir();
    fs::create_dir_all(&logs).map_err(LarpError::io(format!(
        "could not create {}",
        logs.display()
    )))?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let path = logs.join(format!("larphook-diagnostics-{stamp}.zip"));
    let file = File::create(&path).map_err(LarpError::io(format!(
        "could not create {}",
        path.display()
    )))?;
    let mut zip = zip::ZipWriter::new(file);
    let options = SimpleFileOptions::default();
    let mut files = 0;
    let mut bytes = 0u64;

    let summary = format!(
        "LarpHook diagnostics\nversion: {version}\nrelease: {release}\nhost fingerprint: {fingerprint}\nexported unix: {stamp}\n"
    );
    zip.start_file("build.txt", options).map_err(zip_error)?;
    zip.write_all(summary.as_bytes()).map_err(LarpError::from)?;
    files += 1;
    bytes += summary.len() as u64;

    if let Ok(entries) = fs::read_dir(layout.logs_dir()) {
        let mut logs_found: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|entry| {
                entry.is_file()
                    && entry
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| {
                            name.starts_with("larphook.log") || name.ends_with(".log")
                        })
            })
            .collect();
        logs_found.sort();
        for log in logs_found {
            let name = log
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("larphook.log");
            let mut content = Vec::new();
            File::open(&log)
                .and_then(|mut file| file.read_to_end(&mut content))
                .map_err(LarpError::io(format!("could not read {}", log.display())))?;
            zip.start_file(format!("logs/{name}"), options)
                .map_err(zip_error)?;
            zip.write_all(&content).map_err(LarpError::from)?;
            files += 1;
            bytes += content.len() as u64;
        }
    }

    if let Ok(session) = fs::read(layout.session_path()) {
        zip.start_file("session.json", options).map_err(zip_error)?;
        zip.write_all(&session).map_err(LarpError::from)?;
        files += 1;
        bytes += session.len() as u64;
    }

    if let Ok(config) = fs::read(layout.config_path()) {
        zip.start_file("config.toml", options).map_err(zip_error)?;
        zip.write_all(&config).map_err(LarpError::from)?;
        files += 1;
        bytes += config.len() as u64;
    }

    zip.finish().map_err(zip_error)?;
    Ok(DiagnosticExport { path, files, bytes })
}

fn zip_error(error: zip::result::ZipError) -> LarpError {
    LarpError::new(ErrorCode::Io, format!("diagnostic ZIP: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use larphook_core::logging::LogLevel;
    use tempfile::tempdir;

    #[test]
    fn an_unclean_session_is_reported_once() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("session.json");
        {
            let (mut tracker, previous) = SessionTracker::begin(&path, "0.2.0", "abc").unwrap();
            assert!(previous.is_none());
            tracker.stage("packages").unwrap();
            tracker.loaded_mod("example.test").unwrap();
            // No finish(): think of a crash.
        }
        let (mut tracker, previous) = SessionTracker::begin(&path, "0.2.0", "abc").unwrap();
        let previous = previous.expect("previous session must be reported");
        assert_eq!(previous.last_package.as_deref(), Some("example.test"));
        assert!(!previous.clean_shutdown);
        tracker.finish().unwrap();
        let (_, previous) = SessionTracker::begin(&path, "0.2.0", "abc").unwrap();
        assert!(previous.is_none(), "a clean session must not warn");
    }

    #[test]
    fn a_corrupt_session_file_is_ignored() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("session.json");
        fs::write(&path, "{not json").unwrap();
        let (_, previous) = SessionTracker::begin(&path, "0.2.0", "abc").unwrap();
        assert!(previous.is_none());
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"clean_shutdown\": false"));
    }

    #[test]
    fn export_contains_logs_and_session_but_not_mod_data() {
        let dir = tempdir().unwrap();
        let layout = Layout::new(dir.path());
        layout.ensure_dirs().unwrap();
        let logger = larphook_core::Logger::new(LogLevel::Info, layout.log_path(), 1 << 20, 1);
        logger.log(LogLevel::Info, "core", None, None, "test line");
        logger.flush();
        let (mut tracker, _) =
            SessionTracker::begin(layout.session_path(), "0.2.0", "abc").unwrap();
        tracker.finish().unwrap();
        fs::create_dir_all(layout.data_dir().join("example.secret")).unwrap();
        fs::write(
            layout.data_dir().join("example.secret/personal.txt"),
            "private",
        )
        .unwrap();

        let export = export(&layout, "0.2.0", "abc", "v1.3.1-amd-rc.4").unwrap();
        assert!(export.path.exists());
        let file = File::open(&export.path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let names: Vec<String> = (0..archive.len())
            .map(|index| archive.by_index(index).unwrap().name().to_owned())
            .collect();
        assert!(names.contains(&"build.txt".to_owned()));
        assert!(names.contains(&"session.json".to_owned()));
        assert!(names.iter().any(|name| name.contains("larphook.log")));
        assert!(
            !names.iter().any(|name| name.contains("personal")),
            "{names:?}"
        );
        assert_eq!(export.files, names.len());
    }
}
