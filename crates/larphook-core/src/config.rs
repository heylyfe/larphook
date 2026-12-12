//! `config.toml`: schema, defaults, validation, atomic save and migration.
//!
//! A corrupt file is moved aside, not deleted, and the defaults are used so a
//! bad edit cannot stop the game from starting.

use std::fs;
use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{ErrorCode, LarpError, LarpResult};
use crate::logging::LogLevel;
use crate::text;

/// The current config schema. Bump this when a field changes meaning.
pub const CURRENT_SCHEMA_VERSION: u32 = 1;

/// Largest `config.toml` accepted, in bytes.
pub const MAX_CONFIG_BYTES: usize = 64 * 1024;

/// Default hotkey. Checked against LarpCity's F10 settings menu and F7 camera
/// key, which it does not collide with.
pub const DEFAULT_TOGGLE_KEY: &str = "F8";

/// Most mod ids `mods.disabled` may list.
pub const MAX_DISABLED_MODS: usize = 4096;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub schema_version: u32,
    pub framework: FrameworkConfig,
    pub logging: LoggingConfig,
    pub scheduler: SchedulerConfig,
    pub lua: LuaConfig,
    pub ui: UiConfig,
    pub security: SecurityConfig,
    pub mods: ModsConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            framework: FrameworkConfig::default(),
            logging: LoggingConfig::default(),
            scheduler: SchedulerConfig::default(),
            lua: LuaConfig::default(),
            ui: UiConfig::default(),
            security: SecurityConfig::default(),
            mods: ModsConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FrameworkConfig {
    pub enabled: bool,
    pub safe_mode: bool,
    pub development_mode: bool,
}

impl Default for FrameworkConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            safe_mode: false,
            development_mode: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LoggingConfig {
    pub level: LogLevel,
    pub max_file_size_mb: u64,
    pub retained_files: u32,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: LogLevel::Info,
            max_file_size_mb: 5,
            retained_files: 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SchedulerConfig {
    /// Aggregate script budget for one frame, in milliseconds.
    pub frame_budget_ms: f64,
    /// Upper bound on queued game commands.
    pub maximum_pending_commands: usize,
    /// How long the script thread sleeps when no timer is due.
    pub idle_sleep_ms: u64,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            frame_budget_ms: 1.0,
            maximum_pending_commands: 256,
            idle_sleep_ms: 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LuaConfig {
    pub memory_limit_mb: usize,
    pub instruction_limit: u64,
    pub maximum_timers: usize,
    pub maximum_subscriptions: usize,
    pub maximum_pending_commands: usize,
    /// Repeated errors before a mod is quarantined.
    pub error_quarantine_threshold: u32,
}

impl Default for LuaConfig {
    fn default() -> Self {
        Self {
            memory_limit_mb: 32,
            instruction_limit: 100_000,
            maximum_timers: 128,
            maximum_subscriptions: 128,
            maximum_pending_commands: 64,
            error_quarantine_threshold: 5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiConfig {
    pub enabled: bool,
    pub toggle_key: String,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            toggle_key: DEFAULT_TOGGLE_KEY.to_owned(),
        }
    }
}

/// Which mods the player turned off. The loader skips every id listed here and
/// leaves the package folder as it is, so `larphook-cli enable` can turn it
/// back on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ModsConfig {
    /// Mod ids to skip, in sorted order.
    pub disabled: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SecurityConfig {
    pub allow_native_packages: bool,
    pub allow_network_access: bool,
}

impl Config {
    /// Reject values that would break the scheduler or the Lua limits.
    pub fn validate(&self) -> LarpResult<()> {
        if self.schema_version > CURRENT_SCHEMA_VERSION {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                format!(
                    "config schema_version {} is newer than this build supports ({CURRENT_SCHEMA_VERSION})",
                    self.schema_version
                ),
            ));
        }
        if !(0.05..=16.0).contains(&self.scheduler.frame_budget_ms)
            || self.scheduler.frame_budget_ms.is_nan()
        {
            return Err(LarpError::invalid(
                "scheduler.frame_budget_ms must be within 0.05..=16",
            ));
        }
        if self.scheduler.maximum_pending_commands == 0
            || self.scheduler.maximum_pending_commands > 65_536
        {
            return Err(LarpError::invalid(
                "scheduler.maximum_pending_commands must be within 1..=65536",
            ));
        }
        if self.scheduler.idle_sleep_ms > 250 {
            return Err(LarpError::invalid(
                "scheduler.idle_sleep_ms must be at most 250",
            ));
        }
        if !(1..=1024).contains(&self.lua.memory_limit_mb) {
            return Err(LarpError::invalid(
                "lua.memory_limit_mb must be within 1..=1024",
            ));
        }
        if !(1_000..=100_000_000).contains(&self.lua.instruction_limit) {
            return Err(LarpError::invalid(
                "lua.instruction_limit must be within 1000..=100000000",
            ));
        }
        if !(1..=4096).contains(&self.lua.maximum_timers) {
            return Err(LarpError::invalid(
                "lua.maximum_timers must be within 1..=4096",
            ));
        }
        if !(1..=4096).contains(&self.lua.maximum_subscriptions) {
            return Err(LarpError::invalid(
                "lua.maximum_subscriptions must be within 1..=4096",
            ));
        }
        if !(1..=4096).contains(&self.lua.maximum_pending_commands) {
            return Err(LarpError::invalid(
                "lua.maximum_pending_commands must be within 1..=4096",
            ));
        }
        if self.lua.error_quarantine_threshold == 0 {
            return Err(LarpError::invalid(
                "lua.error_quarantine_threshold must be at least 1",
            ));
        }
        if self.logging.max_file_size_mb == 0 || self.logging.max_file_size_mb > 1024 {
            return Err(LarpError::invalid(
                "logging.max_file_size_mb must be within 1..=1024",
            ));
        }
        if self.logging.retained_files > 32 {
            return Err(LarpError::invalid(
                "logging.retained_files must be at most 32",
            ));
        }
        if self.mods.disabled.len() > MAX_DISABLED_MODS {
            return Err(LarpError::invalid(format!(
                "mods.disabled lists {} ids; the limit is {MAX_DISABLED_MODS}",
                self.mods.disabled.len()
            )));
        }
        let mut listed = std::collections::BTreeSet::new();
        for id in &self.mods.disabled {
            crate::paths::validate_mod_id(id)?;
            if !listed.insert(id.as_str()) {
                return Err(LarpError::invalid(format!(
                    "mods.disabled lists {id} more than once"
                )));
            }
        }
        let key = self.ui.toggle_key.trim();
        if key.len() < 2 || key.len() > 16 || !key.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(LarpError::invalid(
                "ui.toggle_key must be 2..=16 ASCII letters or digits, for example F8",
            ));
        }
        Ok(())
    }

    /// Parse a config, migrating older schemas. Returns warnings for the log.
    pub fn parse(source: &str) -> LarpResult<(Self, Vec<String>)> {
        text::guard("config.toml", source, MAX_CONFIG_BYTES)?;
        let mut config: Config = toml::from_str(source).map_err(|error| {
            LarpError::new(ErrorCode::ManifestInvalid, format!("config.toml: {error}"))
        })?;
        let mut warnings = Vec::new();
        if config.schema_version < CURRENT_SCHEMA_VERSION {
            warnings.push(format!(
                "config schema {} migrated to {CURRENT_SCHEMA_VERSION}",
                config.schema_version
            ));
            config.schema_version = CURRENT_SCHEMA_VERSION;
        }
        config.validate()?;
        Ok((config, warnings))
    }

    /// Read the config file. A missing file yields defaults; a corrupt file is
    /// moved aside and defaults are used, so startup always continues.
    pub fn load(path: &Path) -> (Self, Vec<String>) {
        if !path.exists() {
            return (
                Self::default(),
                vec!["no config.toml: using defaults".to_owned()],
            );
        }
        let text = match text::read(path, "config.toml", MAX_CONFIG_BYTES as u64) {
            Ok(text) => text,
            Err(error) => {
                return (
                    Self::default(),
                    vec![format!("{}: using defaults", error.message)],
                );
            }
        };
        match Self::parse(&text) {
            Ok(result) => result,
            Err(error) => {
                let mut warnings = vec![format!("{}: using defaults", error.message)];
                if let Some(backup) = quarantine(path) {
                    warnings.push(format!("broken config kept as {}", backup.display()));
                }
                (Self::default(), warnings)
            }
        }
    }

    /// Write atomically: a temporary file in the same folder, then a rename.
    pub fn save_atomic(&self, path: &Path) -> LarpResult<()> {
        self.validate()?;
        let text = toml::to_string_pretty(self)
            .map_err(|error| LarpError::new(ErrorCode::InternalError, error.to_string()))?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temp = path.with_extension("toml.tmp");
        {
            let mut file = fs::File::create(&temp)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
        }
        fs::rename(&temp, path).map_err(|error| {
            let _ = fs::remove_file(&temp);
            LarpError::new(
                ErrorCode::Io,
                format!("could not replace {}: {error}", path.display()),
            )
        })
    }
}

/// Move a broken config aside. Returns the new path when the move worked.
fn quarantine(path: &Path) -> Option<std::path::PathBuf> {
    for index in 0..16 {
        let candidate = path.with_extension(format!("toml.corrupt-{index}"));
        if candidate.exists() {
            continue;
        }
        return fs::rename(path, &candidate).ok().map(|_| candidate);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn defaults_are_valid() {
        Config::default()
            .validate()
            .expect("default config must validate");
    }

    #[test]
    fn round_trip_keeps_values() {
        let mut config = Config::default();
        config.lua.instruction_limit = 20_000;
        config.ui.toggle_key = "F9".to_owned();
        let text = toml::to_string_pretty(&config).unwrap();
        let (parsed, warnings) = Config::parse(&text).unwrap();
        assert!(warnings.is_empty());
        assert_eq!(parsed, config);
    }

    #[test]
    fn unknown_keys_are_rejected_not_silently_ignored() {
        let error = Config::parse("[logging]\nlevl = \"info\"\n").unwrap_err();
        assert_eq!(error.code, ErrorCode::ManifestInvalid);
    }

    #[test]
    fn older_schema_is_migrated_with_a_warning() {
        let (config, warnings) = Config::parse("schema_version = 0\n").unwrap();
        assert_eq!(config.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn newer_schema_is_refused() {
        let error = Config::parse("schema_version = 9\n").unwrap_err();
        assert_eq!(error.code, ErrorCode::ManifestInvalid);
    }

    #[test]
    fn out_of_range_budget_is_refused() {
        let text = "[scheduler]\nframe_budget_ms = 40.0\n";
        assert!(Config::parse(text).is_err());
    }

    #[test]
    fn corrupt_file_is_quarantined_and_defaults_are_used() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "this is not toml =").unwrap();
        let (config, warnings) = Config::load(&path);
        assert_eq!(config, Config::default());
        assert!(!path.exists());
        assert!(
            warnings.iter().any(|w| w.contains("broken config kept as")),
            "{warnings:?}"
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn missing_file_yields_defaults() {
        let dir = tempdir().unwrap();
        let (config, warnings) = Config::load(&dir.path().join("config.toml"));
        assert_eq!(config, Config::default());
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn atomic_save_replaces_content() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("nested/config.toml");
        let mut config = Config::default();
        config.logging.level = LogLevel::Debug;
        config.save_atomic(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("level = \"debug\""));
        assert!(!path.with_extension("toml.tmp").exists());
    }
}
