//! Build fingerprinting and compatibility manifests.
//!
//! An unknown executable never inherits another build's assumptions: game
//! capabilities stay off until an adapter for that exact build is present.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::capabilities::CapabilitySet;
use crate::error::{ErrorCode, LarpError, LarpResult};
use crate::text;

pub const SCHEMA_VERSION: u32 = 1;
/// Largest `compatibility.toml` accepted, in bytes.
pub const MAX_COMPATIBILITY_BYTES: usize = 64 * 1024;
/// Most capability flags a manifest may set.
pub const MAX_CAPABILITIES: usize = 64;
/// Longest build field accepted, in bytes.
pub const MAX_BUILD_FIELD_BYTES: usize = 200;

/// What this build is and what it is attached to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildInfo {
    /// Upstream release tag, for example `v1.3.1-amd-rc.4`.
    pub release: String,
    pub architecture: String,
    pub executable_sha256: String,
    pub executable_size: u64,
    pub larphook_version: String,
    pub adapter_version: String,
    pub capabilities: CapabilitySet,
}

impl BuildInfo {
    /// Short fingerprint shown in logs and the UI: first 12 hex digits.
    pub fn short_hash(&self) -> &str {
        &self.executable_sha256[..self.executable_sha256.len().min(12)]
    }
}

/// SHA-256 of a file, lowercase hex.
pub fn sha256_file(path: &Path) -> LarpResult<String> {
    let file =
        File::open(path).map_err(LarpError::io(format!("could not read {}", path.display())))?;
    sha256_reader(BufReader::new(file))
}

pub fn sha256_reader(mut reader: impl Read) -> LarpResult<String> {
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// What to do with a package whose signature is missing or wrong.
///
/// Set in `compatibility.toml` as `signature = "off" | "warn" | "require"`.
/// The default is `warn`, so an unsigned package still loads and leaves one
/// line in the log.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SignaturePolicy {
    /// Do not check signatures at all.
    Off,
    /// Load the package and log one line when it is not trusted.
    #[default]
    Warn,
    /// Refuse a package that is unsigned, signed by an unknown key or changed.
    Require,
}

impl SignaturePolicy {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Warn => "warn",
            Self::Require => "require",
        }
    }
}

impl fmt::Display for SignaturePolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What to do when the game executable hash does not match the pinned value.
///
/// Set in `compatibility.toml` as `exe_hash = "off" | "warn" | "require"`.
/// The default is `warn`, so a different build still starts and writes one
/// line to the log.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExeHashPolicy {
    /// Do not hash the executable at all.
    Off,
    /// Start, and log one line when the hash differs or the file is missing.
    #[default]
    Warn,
    /// Refuse to start when the hash differs. A missing file still only warns.
    Require,
}

impl ExeHashPolicy {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Warn => "warn",
            Self::Require => "require",
        }
    }
}

impl fmt::Display for ExeHashPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Log rotation settings from `compatibility.toml`.
///
/// The defaults keep at most four files of 4 MiB each, so a long session
/// cannot fill the disk. A player can change them without touching
/// `config.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CompatibilityLogging {
    /// Rotate when the current file reaches this size.
    pub max_file_size_mb: u64,
    /// How many older files stay after a rotation. `log.1` is the newest.
    pub retained_files: u32,
}

impl Default for CompatibilityLogging {
    fn default() -> Self {
        Self {
            max_file_size_mb: 4,
            retained_files: 3,
        }
    }
}

/// The decision the executable hash policy produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExeHashDecision {
    /// The policy is `off`, or the manifest pins no hash.
    Skipped,
    Match,
    /// Start anyway, and write this line to the log.
    Warn(String),
    /// Do not start.
    Refuse(LarpError),
}

/// What the hash check measured and decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExeHashReport {
    /// The executable's SHA-256, when the file was read.
    pub actual: Option<String>,
    /// The executable's size in bytes, when the file was read.
    pub size: u64,
    pub decision: ExeHashDecision,
}

/// Hash `path` in 64 KiB chunks and compare it with `pinned`.
///
/// The file is never read into memory whole. A missing or unreadable file is
/// never fatal: the report warns whatever the policy, because a broken install
/// must still start with the old behaviour.
pub fn check_executable(path: &Path, pinned: &str, policy: ExeHashPolicy) -> ExeHashReport {
    let pinned = pinned.trim();
    if policy == ExeHashPolicy::Off || pinned.is_empty() {
        return ExeHashReport {
            actual: None,
            size: 0,
            decision: ExeHashDecision::Skipped,
        };
    }
    let size = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    let actual = match sha256_file(path) {
        Ok(hash) => hash,
        Err(error) => {
            return ExeHashReport {
                actual: None,
                size,
                decision: ExeHashDecision::Warn(format!(
                    "the game executable {} cannot be read ({}): the pinned hash {} is not checked; starting anyway",
                    path.display(),
                    error.message,
                    short_hash(pinned)
                )),
            };
        }
    };
    let decision = if actual.eq_ignore_ascii_case(pinned) {
        ExeHashDecision::Match
    } else {
        let message = format!(
            "the game executable {} has hash {} but compatibility.toml pins {}; run `larphook-cli verify-executable` in the Larp folder to print the real hash",
            path.display(),
            actual,
            pinned
        );
        match policy {
            ExeHashPolicy::Require => {
                ExeHashDecision::Refuse(LarpError::new(ErrorCode::IncompatibleBuild, message))
            }
            _ => ExeHashDecision::Warn(message),
        }
    };
    ExeHashReport {
        actual: Some(actual),
        size,
        decision,
    }
}

fn short_hash(hash: &str) -> &str {
    &hash[..hash.len().min(12)]
}

/// The compatibility manifest shipped beside the framework.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompatibilityManifest {
    pub schema_version: u32,
    #[serde(default)]
    pub signature: SignaturePolicy,
    #[serde(default)]
    pub exe_hash: ExeHashPolicy,
    /// Reload a Lua package when a file in it changes. Off unless the player
    /// turns it on: a reload can restart a mod in the middle of an action.
    #[serde(default)]
    pub hot_reload: bool,
    /// Log rotation for this installation.
    #[serde(default)]
    pub logging: CompatibilityLogging,
    pub build: BuildSection,
    #[serde(default)]
    pub capabilities: BTreeMap<String, bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildSection {
    pub release: String,
    pub architecture: String,
    pub adapter_version: String,
    /// Empty means "any executable of this release".
    #[serde(default)]
    pub executable_sha256: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompatibilityStatus {
    /// Release, architecture and hash (when given) match.
    Verified,
    /// The manifest names a different build: diagnostics only.
    Incompatible,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompatibilityReport {
    pub status: CompatibilityStatus,
    pub problems: Vec<String>,
    /// Capabilities enabled by the manifest and present in the framework.
    pub capabilities: CapabilitySet,
}

impl CompatibilityManifest {
    pub fn parse(source: &str) -> LarpResult<Self> {
        text::guard("compatibility.toml", source, MAX_COMPATIBILITY_BYTES)?;
        let manifest: Self = toml::from_str(source).map_err(|error| {
            LarpError::new(
                ErrorCode::ManifestInvalid,
                format!("compatibility: {error}"),
            )
        })?;
        if manifest.schema_version > SCHEMA_VERSION {
            return Err(LarpError::new(
                ErrorCode::IncompatibleBuild,
                format!(
                    "compatibility schema {} is newer than {SCHEMA_VERSION}",
                    manifest.schema_version
                ),
            ));
        }
        if manifest.build.release.trim().is_empty() || manifest.build.architecture.trim().is_empty()
        {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                "compatibility [build] needs release and architecture",
            ));
        }
        for (field, value) in [
            ("release", &manifest.build.release),
            ("architecture", &manifest.build.architecture),
            ("adapter_version", &manifest.build.adapter_version),
            ("executable_sha256", &manifest.build.executable_sha256),
        ] {
            if value.len() > MAX_BUILD_FIELD_BYTES {
                return Err(LarpError::new(
                    ErrorCode::LimitExceeded,
                    format!(
                        "compatibility [build] {field} is longer than {MAX_BUILD_FIELD_BYTES} characters"
                    ),
                ));
            }
        }
        if manifest.capabilities.len() > MAX_CAPABILITIES {
            return Err(LarpError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "compatibility lists {} capability flags, the limit is {MAX_CAPABILITIES}",
                    manifest.capabilities.len()
                ),
            ));
        }
        if !(1..=1024).contains(&manifest.logging.max_file_size_mb) {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                "compatibility [logging] max_file_size_mb must be within 1..=1024",
            ));
        }
        if !(1..=32).contains(&manifest.logging.retained_files) {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                "compatibility [logging] retained_files must be within 1..=32",
            ));
        }
        Ok(manifest)
    }

    /// Compare with a real build fingerprint. A mismatch never panics and
    /// never enables a game capability.
    pub fn check(&self, info: &BuildInfo) -> CompatibilityReport {
        let mut problems = Vec::new();
        if self.build.release != info.release {
            problems.push(format!(
                "manifest is for {} but the host is {}",
                self.build.release, info.release
            ));
        }
        if self.build.architecture != info.architecture {
            problems.push(format!(
                "manifest is for {} but this build is {}",
                self.build.architecture, info.architecture
            ));
        }
        if !self.build.executable_sha256.is_empty()
            && !self
                .build
                .executable_sha256
                .eq_ignore_ascii_case(&info.executable_sha256)
        {
            problems.push(format!(
                "executable hash {} does not match the manifest's {}",
                info.short_hash(),
                &self.build.executable_sha256[..self.build.executable_sha256.len().min(12)]
            ));
        }
        if self.build.adapter_version != info.adapter_version {
            problems.push(format!(
                "adapter {} is not the manifest's {}",
                info.adapter_version, self.build.adapter_version
            ));
        }
        let status = if problems.is_empty() {
            CompatibilityStatus::Verified
        } else {
            CompatibilityStatus::Incompatible
        };
        let mut capabilities = info.capabilities.clone();
        capabilities.retain_verified(&self.capabilities);
        CompatibilityReport {
            status,
            problems,
            capabilities,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(release: &str, hash: &str) -> BuildInfo {
        BuildInfo {
            release: release.to_owned(),
            architecture: "x86_64".to_owned(),
            executable_sha256: hash.to_owned(),
            executable_size: 123,
            larphook_version: "0.2.0".to_owned(),
            adapter_version: "0.2.0".to_owned(),
            capabilities: CapabilitySet::framework(),
        }
    }

    const MANIFEST: &str = r#"
schema_version = 1
[build]
release = "v1.3.1-amd-rc.4"
architecture = "x86_64"
adapter_version = "0.2.0"
[capabilities]
logging = true
timers = true
lua = true
player_position = false
camera_control = false
vehicle_management = false
"#;

    #[test]
    fn matching_manifest_verifies_and_keeps_only_claimed_capabilities() {
        let manifest = CompatibilityManifest::parse(MANIFEST).unwrap();
        let report = manifest.check(&info("v1.3.1-amd-rc.4", "abc123"));
        assert_eq!(report.status, CompatibilityStatus::Verified);
        assert!(report.problems.is_empty());
        assert!(report.capabilities.has("lua"));
        assert!(!report.capabilities.has("player.position"));
        assert!(
            !report.capabilities.has("storage"),
            "not claimed by the manifest"
        );
    }

    #[test]
    fn unknown_build_disables_game_capabilities() {
        let manifest = CompatibilityManifest::parse(MANIFEST).unwrap();
        let report = manifest.check(&info("v9.9.9", "abc123"));
        assert_eq!(report.status, CompatibilityStatus::Incompatible);
        assert!(!report.capabilities.has("player.position"));
        assert!(!report.capabilities.has("camera_control"));
    }

    #[test]
    fn hash_mismatch_is_incompatible() {
        let text = MANIFEST.replace(
            "adapter_version = \"0.2.0\"",
            "adapter_version = \"0.2.0\"\nexecutable_sha256 = \"deadbeef\"",
        );
        let manifest = CompatibilityManifest::parse(&text).unwrap();
        let report = manifest.check(&info("v1.3.1-amd-rc.4", "abc123"));
        assert_eq!(report.status, CompatibilityStatus::Incompatible);
        assert!(report.problems[0].contains("hash"));
    }

    #[test]
    fn a_manifest_cannot_add_a_capability_the_host_does_not_claim() {
        let text = MANIFEST.replace(
            "vehicle_management = false",
            "vehicle_management = false\n\"ui.overlay\" = true",
        );
        let manifest = CompatibilityManifest::parse(&text).unwrap();
        let report = manifest.check(&info("v1.3.1-amd-rc.4", "abc123"));
        assert_eq!(report.status, CompatibilityStatus::Verified);
        assert!(
            !report.capabilities.has("ui.overlay"),
            "the host does not claim it"
        );
    }

    #[test]
    fn a_manifest_keeps_a_capability_the_host_claims() {
        let text = MANIFEST.replace(
            "vehicle_management = false",
            "vehicle_management = false\n\"ui.overlay\" = true",
        );
        let manifest = CompatibilityManifest::parse(&text).unwrap();
        let mut host = info("v1.3.1-amd-rc.4", "abc123");
        host.capabilities.insert("ui.overlay");
        let report = manifest.check(&host);
        assert!(report.capabilities.has("ui.overlay"));
    }

    #[test]
    fn the_signature_policy_defaults_to_warn_and_parses_each_value() {
        let manifest = CompatibilityManifest::parse(MANIFEST).unwrap();
        assert_eq!(manifest.signature, SignaturePolicy::Warn);
        for (text, expected) in [
            ("off", SignaturePolicy::Off),
            ("warn", SignaturePolicy::Warn),
            ("require", SignaturePolicy::Require),
        ] {
            let with_policy = MANIFEST.replace(
                "schema_version = 1",
                &format!("schema_version = 1\nsignature = \"{text}\""),
            );
            assert_eq!(
                CompatibilityManifest::parse(&with_policy)
                    .unwrap()
                    .signature,
                expected
            );
        }
        let bad = MANIFEST.replace(
            "schema_version = 1",
            "schema_version = 1\nsignature = \"maybe\"",
        );
        assert!(CompatibilityManifest::parse(&bad).is_err());
    }

    #[test]
    fn hot_reload_is_off_and_log_rotation_has_safe_defaults() {
        let manifest = CompatibilityManifest::parse(MANIFEST).unwrap();
        assert!(!manifest.hot_reload, "a player must opt in to hot reload");
        assert_eq!(manifest.logging.max_file_size_mb, 4);
        assert_eq!(manifest.logging.retained_files, 3);
    }

    #[test]
    fn hot_reload_and_log_rotation_parse_from_the_file() {
        let text = MANIFEST.replace(
            "schema_version = 1",
            "schema_version = 1\nhot_reload = true\n[logging]\nmax_file_size_mb = 2\nretained_files = 1",
        );
        let manifest = CompatibilityManifest::parse(&text).unwrap();
        assert!(manifest.hot_reload);
        assert_eq!(manifest.logging.max_file_size_mb, 2);
        assert_eq!(manifest.logging.retained_files, 1);
    }

    #[test]
    fn log_rotation_values_outside_the_range_are_refused() {
        for line in [
            "max_file_size_mb = 0",
            "max_file_size_mb = 2048",
            "retained_files = 0",
            "retained_files = 64",
        ] {
            let text = format!(
                "schema_version = 1\n[logging]\n{line}\n[build]\nrelease = \"v1\"\narchitecture = \"x86_64\"\nadapter_version = \"0.2.0\"\n"
            );
            let error = CompatibilityManifest::parse(&text).unwrap_err();
            assert_eq!(error.code, ErrorCode::ManifestInvalid, "{line}");
            assert!(error.message.contains("logging"), "{error}");
        }
    }

    #[test]
    fn the_exe_hash_policy_defaults_to_warn_and_parses_each_value() {
        let manifest = CompatibilityManifest::parse(MANIFEST).unwrap();
        assert_eq!(manifest.exe_hash, ExeHashPolicy::Warn);
        for (text, expected) in [
            ("off", ExeHashPolicy::Off),
            ("warn", ExeHashPolicy::Warn),
            ("require", ExeHashPolicy::Require),
        ] {
            let with_policy = MANIFEST.replace(
                "schema_version = 1",
                &format!("schema_version = 1\nexe_hash = \"{text}\""),
            );
            assert_eq!(
                CompatibilityManifest::parse(&with_policy).unwrap().exe_hash,
                expected
            );
        }
        let bad = MANIFEST.replace(
            "schema_version = 1",
            "schema_version = 1\nexe_hash = \"maybe\"",
        );
        assert!(CompatibilityManifest::parse(&bad).is_err());
    }

    fn temp_exe(bytes: &[u8]) -> (tempfile::TempDir, std::path::PathBuf, String) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("larp.exe");
        std::fs::write(&path, bytes).unwrap();
        let hash = sha256_file(&path).unwrap();
        (dir, path, hash)
    }

    #[test]
    fn a_matching_pinned_hash_passes() {
        let (_dir, path, hash) = temp_exe(b"a small game executable");
        let report = check_executable(&path, &hash, ExeHashPolicy::Require);
        assert_eq!(report.decision, ExeHashDecision::Match);
        assert_eq!(report.actual.as_deref(), Some(hash.as_str()));
        assert_eq!(report.size, 23);
    }

    #[test]
    fn a_different_hash_warns() {
        let (_dir, path, _) = temp_exe(b"one build");
        let report = check_executable(&path, &"00".repeat(32), ExeHashPolicy::Warn);
        assert_eq!(report.actual.as_deref().map(str::len), Some(64));
        match report.decision {
            ExeHashDecision::Warn(message) => {
                assert!(message.contains("but compatibility.toml pins"), "{message}");
                assert!(message.contains("verify-executable"), "{message}");
            }
            other => panic!("expected a warning, got {other:?}"),
        }
    }

    #[test]
    fn a_different_hash_refuses_under_require() {
        let (_dir, path, _) = temp_exe(b"one build");
        let report = check_executable(&path, &"00".repeat(32), ExeHashPolicy::Require);
        match report.decision {
            ExeHashDecision::Refuse(error) => {
                assert_eq!(error.code, ErrorCode::IncompatibleBuild);
                assert!(error.message.contains("has hash"), "{error}");
            }
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn a_missing_file_warns_and_does_not_panic() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing");
        for policy in [ExeHashPolicy::Warn, ExeHashPolicy::Require] {
            let report = check_executable(&path, &"ab".repeat(32), policy);
            assert!(report.actual.is_none());
            match report.decision {
                ExeHashDecision::Warn(message) => {
                    assert!(message.contains("cannot be read"), "{message}");
                    assert!(message.contains("starting anyway"), "{message}");
                }
                other => panic!("a missing file must only warn, got {other:?}"),
            }
        }
    }

    #[test]
    fn off_skips_the_hash_without_reading_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        let report = check_executable(&missing, &"ab".repeat(32), ExeHashPolicy::Off);
        assert_eq!(report.decision, ExeHashDecision::Skipped);
        assert!(report.actual.is_none());
        let unpinned = check_executable(&missing, "", ExeHashPolicy::Require);
        assert_eq!(unpinned.decision, ExeHashDecision::Skipped);
    }

    /// A `Read` that hands out a few bytes at a time, so the test proves the
    /// digest does not depend on the read size.
    struct TinyChunks {
        data: Vec<u8>,
        offset: usize,
    }

    impl Read for TinyChunks {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let take = buffer.len().min(7).min(self.data.len() - self.offset);
            buffer[..take].copy_from_slice(&self.data[self.offset..self.offset + take]);
            self.offset += take;
            Ok(take)
        }
    }

    #[test]
    fn a_large_file_is_streamed_to_the_same_result_as_a_small_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("larp.exe");
        let pattern = b"LarpCity executable padding, 64 bytes of it per block........";
        let mut data = Vec::with_capacity(3 * 1024 * 1024);
        while data.len() < 3 * 1024 * 1024 {
            data.extend_from_slice(pattern);
        }
        std::fs::write(&path, &data).unwrap();
        let from_file = sha256_file(&path).unwrap();
        let from_stream = sha256_reader(TinyChunks {
            data: data.clone(),
            offset: 0,
        })
        .unwrap();
        assert_eq!(from_file, from_stream);
        let small = sha256_reader(b"abc".as_slice()).unwrap();
        assert_ne!(from_file, small);
        let report = check_executable(&path, &from_file, ExeHashPolicy::Require);
        assert_eq!(report.decision, ExeHashDecision::Match);
        assert_eq!(report.size, data.len() as u64);
    }

    #[test]
    fn newer_schema_is_refused() {
        let text = MANIFEST.replace("schema_version = 1", "schema_version = 5");
        assert_eq!(
            CompatibilityManifest::parse(&text).unwrap_err().code,
            ErrorCode::IncompatibleBuild
        );
    }

    #[test]
    fn sha256_matches_a_known_vector() {
        assert_eq!(
            sha256_reader("abc".as_bytes()).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
