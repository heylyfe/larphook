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

pub const SCHEMA_VERSION: u32 = 1;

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

/// The compatibility manifest shipped beside the framework.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompatibilityManifest {
    pub schema_version: u32,
    #[serde(default)]
    pub signature: SignaturePolicy,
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
    pub fn parse(text: &str) -> LarpResult<Self> {
        let manifest: Self = toml::from_str(text).map_err(|error| {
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
