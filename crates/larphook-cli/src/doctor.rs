//! `larphook-cli doctor`: one read-only report of a real installation.
//!
//! The doctor never writes a file and never starts the game. Every check is a
//! line that says `OK`, `WARN` or `FAIL`, followed by what to do about it.

use std::fs;
use std::path::Path;

use larphook_core::buildinfo::{
    CompatibilityManifest, ExeHashDecision, ExeHashPolicy, SignaturePolicy, check_executable,
};
use larphook_core::capabilities;
use larphook_core::config::Config;
use larphook_core::paths::Layout;
use larphook_packages::TrustStore;

mod packages;

use packages::{PackageFacts, examine_package};

/// How bad one check is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok,
    Warn,
    Fail,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Ok => " OK ",
            Self::Warn => "WARN",
            Self::Fail => "FAIL",
        }
    }
}

/// One line of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub status: Status,
    pub area: String,
    pub detail: String,
    pub action: String,
}

/// The whole report. Nothing here touches the installation.
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub checks: Vec<Check>,
    /// The last log lines, printed under the log check.
    pub log_tail: Vec<String>,
}

impl Report {
    fn push(
        &mut self,
        status: Status,
        area: impl Into<String>,
        detail: impl Into<String>,
        action: impl Into<String>,
    ) {
        self.checks.push(Check {
            status,
            area: area.into(),
            detail: detail.into(),
            action: action.into(),
        });
    }

    fn ok(&mut self, area: impl Into<String>, detail: impl Into<String>) {
        self.push(Status::Ok, area, detail, "");
    }

    fn warn(
        &mut self,
        area: impl Into<String>,
        detail: impl Into<String>,
        action: impl Into<String>,
    ) {
        self.push(Status::Warn, area, detail, action);
    }

    fn fail(
        &mut self,
        area: impl Into<String>,
        detail: impl Into<String>,
        action: impl Into<String>,
    ) {
        self.push(Status::Fail, area, detail, action);
    }

    pub fn failures(&self) -> usize {
        self.checks
            .iter()
            .filter(|check| check.status == Status::Fail)
            .count()
    }

    pub fn warnings(&self) -> usize {
        self.checks
            .iter()
            .filter(|check| check.status == Status::Warn)
            .count()
    }

    pub fn ok_count(&self) -> usize {
        self.checks
            .iter()
            .filter(|check| check.status == Status::Ok)
            .count()
    }

    /// Print every check. A `WARN` or `FAIL` carries its fix on the same line.
    pub fn print(&self, show_capabilities: bool) {
        for check in &self.checks {
            let action = if check.action.is_empty() {
                String::new()
            } else {
                let tail = if check.action.ends_with('.') { "" } else { "." };
                if check.detail.ends_with('.') {
                    format!(" To fix: {}{tail}", check.action)
                } else {
                    format!(". To fix: {}{tail}", check.action)
                }
            };
            println!(
                "[{}] {}: {}{action}",
                check.status.label(),
                check.area,
                check.detail
            );
            if check.area == "log" {
                for line in &self.log_tail {
                    println!("       {line}");
                }
            }
        }
        if show_capabilities {
            println!("\nCapabilities:");
            for name in capabilities::FRAMEWORK_CAPABILITIES {
                println!("  available    {name}");
            }
            for name in capabilities::GAME_CAPABILITIES {
                println!("  unavailable  {name} (needs a verified host hook)");
            }
        }
        println!(
            "\n{} ok, {} warning(s), {} failure(s).",
            self.ok_count(),
            self.warnings(),
            self.failures()
        );
    }
}

fn short(hash: &str) -> &str {
    &hash[..hash.len().min(12)]
}

/// Examine one installation. Reads only.
pub fn examine(layout: &Layout, show_capabilities: bool) -> Report {
    let mut report = Report::default();

    // ---- Game folder and executable
    if layout.root().is_dir() {
        report.ok("game folder", layout.root().display().to_string());
    } else {
        report.fail(
            "game folder",
            format!("{} does not exist", layout.root().display()),
            "Pass --root with the Larp folder that holds bin\\larp.exe.",
        );
    }

    let executable = layout.executable_path();
    let executable_ok = executable.is_file();
    if executable_ok {
        let size = fs::metadata(&executable)
            .map(|meta| meta.len())
            .unwrap_or(0);
        report.ok(
            "game executable",
            format!("{} ({size} bytes)", executable.display()),
        );
    } else {
        report.fail(
            "game executable",
            format!("{} is missing", executable.display()),
            "Install LarpCity in this folder, or pass --root with the folder that contains bin\\larp.exe.",
        );
    }

    // ---- Compatibility file
    let compatibility_path = layout.larphook_dir().join("compatibility.toml");
    let mut compatibility: Option<CompatibilityManifest> = None;
    match larphook_core::text::read(
        &compatibility_path,
        "compatibility.toml",
        larphook_core::buildinfo::MAX_COMPATIBILITY_BYTES as u64,
    ) {
        Ok(source) => match CompatibilityManifest::parse(&source) {
            Ok(manifest) => {
                let enabled = manifest
                    .capabilities
                    .values()
                    .filter(|value| **value)
                    .count();
                report.ok(
                    "compatibility",
                    format!(
                        "{}: build {} ({}), signature = {}, exe_hash = {}, hot_reload = {}, log {} MiB x {} file(s), {enabled} capability flag(s)",
                        compatibility_path.display(),
                        manifest.build.release,
                        manifest.build.architecture,
                        manifest.signature,
                        manifest.exe_hash,
                        manifest.hot_reload,
                        manifest.logging.max_file_size_mb,
                        manifest.logging.retained_files
                    ),
                );
                compatibility = Some(manifest);
            }
            Err(error) => report.fail(
                "compatibility",
                format!("{}: {}", compatibility_path.display(), error.message),
                "Correct compatibility.toml, or copy a fresh one from the LarpHook download.",
            ),
        },
        Err(error) if error.code == larphook_core::ErrorCode::LimitExceeded => report.fail(
            "compatibility",
            format!("{}: {}", compatibility_path.display(), error.message),
            "Correct compatibility.toml; it may not be larger than 64 KiB.",
        ),
        Err(_) => report.warn(
            "compatibility",
            format!(
                "{} is missing: game capabilities stay off",
                compatibility_path.display()
            ),
            "Copy compatibility.toml from the LarpHook download into mods\\LarpHook.",
        ),
    }

    // ---- Executable hash against the pinned value
    let policy = compatibility
        .as_ref()
        .map(|manifest| manifest.exe_hash)
        .unwrap_or(ExeHashPolicy::Warn);
    let pinned = compatibility
        .as_ref()
        .map(|manifest| manifest.build.executable_sha256.clone())
        .unwrap_or_default();
    if !executable_ok {
        report.warn(
            "executable hash",
            "not checked: the executable is missing".to_owned(),
            "Fix the executable path first, then run doctor again.",
        );
    } else {
        let result = check_executable(&executable, &pinned, policy);
        match result.decision {
            ExeHashDecision::Match => report.ok(
                "executable hash",
                format!(
                    "{} matches the pinned {}{}",
                    short(result.actual.as_deref().unwrap_or_default()),
                    short(&pinned),
                    if pinned.len() > 12 { "..." } else { "" }
                ),
            ),
            ExeHashDecision::Skipped if policy == ExeHashPolicy::Off => report.ok(
                "executable hash",
                "exe_hash = \"off\": the hash is not checked",
            ),
            ExeHashDecision::Skipped => report.warn(
                "executable hash",
                "compatibility.toml pins no hash".to_owned(),
                "Run larphook-cli verify-executable --root <Larp> and paste the hash into [build] executable_sha256.",
            ),
            ExeHashDecision::Warn(message) => report.warn(
                "executable hash",
                message,
                "Run larphook-cli verify-executable and paste the new hash, or set exe_hash = \"warn\" in compatibility.toml.",
            ),
            ExeHashDecision::Refuse(error) => report.fail(
                "executable hash",
                error.message,
                "Run larphook-cli verify-executable and paste the new hash, or set exe_hash = \"warn\" in compatibility.toml.",
            ),
        }
    }

    // ---- Loader build
    let dll = layout.mods_dir().join("larphook.dll");
    if dll.is_file() {
        let size = fs::metadata(&dll).map(|meta| meta.len()).unwrap_or(0);
        report.ok(
            "loader build",
            format!(
                "larphook-cli {}, larphook.dll {size} bytes in {}",
                env!("CARGO_PKG_VERSION"),
                layout.mods_dir().display()
            ),
        );
    } else {
        report.fail(
            "loader build",
            format!("{} is missing", dll.display()),
            "Copy larphook.dll into mods\\ next to the LarpHook folder.",
        );
    }

    // ---- Config: read only, never quarantine
    let (config, config_problem) = match fs::read_to_string(layout.config_path()) {
        Ok(text) => match Config::parse(&text) {
            Ok((config, warnings)) => (config, warnings.into_iter().next()),
            Err(error) => (Config::default(), Some(error.message)),
        },
        Err(_) => (
            Config::default(),
            None::<String>, // missing means defaults; not a fault
        ),
    };
    match config_problem {
        Some(problem) => report.warn(
            "config",
            format!("{}: {problem}", layout.config_path().display()),
            "Correct config.toml, or delete it to use defaults.",
        ),
        None => report.ok(
            "config",
            if layout.config_path().is_file() {
                "valid".to_owned()
            } else {
                format!(
                    "{} is missing: defaults are used",
                    layout.config_path().display()
                )
            },
        ),
    }

    // ---- Mods folder and every package
    let packages_dir = layout.packages_dir();
    let mut package_count = 0;
    let (trust, trust_problem) = TrustStore::load(&layout.trust_store_path());
    let signature_policy = compatibility
        .as_ref()
        .map(|manifest| manifest.signature)
        .unwrap_or(SignaturePolicy::Warn);
    let capabilities = compatibility
        .as_ref()
        .map(|manifest| manifest.capabilities.clone())
        .unwrap_or_default();

    if !packages_dir.is_dir() {
        report.fail(
            "mods folder",
            format!("{} is missing", packages_dir.display()),
            "Start LarpCity once, or create mods\\LarpHook\\packages by hand.",
        );
    } else {
        report.ok("mods folder", packages_dir.display().to_string());
        for folder in read_folders(&packages_dir) {
            let name = folder
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .to_owned();
            let disabled = name.starts_with(".disabled-");
            if name.starts_with('.') && !disabled {
                continue;
            }
            if !folder.join("mod.toml").is_file() {
                report.fail(
                    format!("package {name}"),
                    format!("{} has no mod.toml", folder.display()),
                    "Add mod.toml, or remove the folder from packages.",
                );
                continue;
            }
            package_count += 1;
            let facts = PackageFacts {
                policy: signature_policy,
                trust: &trust,
                capabilities: &capabilities,
                allow_native: config.security.allow_native_packages,
                allow_network: config.security.allow_network_access,
                disabled,
            };
            examine_package(&mut report, &folder, &name, &facts);
        }
        if package_count == 0 {
            report.ok("packages", "no packages installed".to_owned());
        }
    }

    // ---- Trust store
    let trust_path = layout.trust_store_path();
    if let Some(problem) = trust_problem {
        report.fail(
            "trust store",
            format!("{}: {problem}", trust_path.display()),
            "Fix or delete trusted-keys.toml, then add each author key again with larphook-cli mods trust.",
        );
    } else if trust_path.is_file() {
        report.ok(
            "trust store",
            format!(
                "{} key(s) trusted in {}",
                trust.keys.len(),
                trust_path.display()
            ),
        );
    } else if signature_policy == SignaturePolicy::Require {
        report.warn(
            "trust store",
            format!(
                "{} is missing: signature = \"require\" refuses every untrusted package",
                trust_path.display()
            ),
            "Add the author's public key with larphook-cli mods trust <public-key-file>.",
        );
    } else {
        report.ok(
            "trust store",
            "no keys yet: signed packages stay untrusted until you add a key",
        );
    }

    // ---- Last log lines, with the file size and the rotation in effect
    let logging = compatibility
        .as_ref()
        .map(|manifest| manifest.logging)
        .unwrap_or_default();
    let log_path = layout.log_path();
    let mut last_load = None;
    match fs::read_to_string(&log_path) {
        Ok(text) => {
            last_load = text
                .lines()
                .filter_map(larphook_core::logging::parse_loader_loaded)
                .next_back();
            let mut lines: Vec<&str> = text
                .lines()
                .filter(|line| !line.trim().is_empty())
                .collect();
            let size = fs::metadata(&log_path).map(|meta| meta.len()).unwrap_or(0);
            let start = lines.len().saturating_sub(5);
            let tail: Vec<String> = lines
                .split_off(start)
                .into_iter()
                .map(str::to_owned)
                .collect();
            report.ok(
                "log",
                format!(
                    "{} ({size} bytes), rotates at {} MiB, keeps {} old file(s); last {} line(s)",
                    log_path.display(),
                    logging.max_file_size_mb,
                    logging.retained_files,
                    tail.len()
                ),
            );
            report.log_tail = tail;
        }
        Err(_) => report.warn(
            "log",
            format!("{} is missing", log_path.display()),
            "Start LarpCity once so LarpHook writes its log, then run doctor again.",
        ),
    }
    if let Some(load) = last_load {
        report.ok("last load", load.one_line());
    }

    let _ = show_capabilities; // printed by `Report::print`
    report
}

fn read_folders(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut folders: Vec<std::path::PathBuf> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect()
        })
        .unwrap_or_default();
    folders.sort();
    folders
}

#[cfg(test)]
mod tests;
