//! `mod.toml` parsing and validation.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};

use larphook_core::error::{ErrorCode, LarpError, LarpResult};
use larphook_core::paths::{safe_join, validate_mod_id};

pub const CURRENT_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModType {
    Lua,
    Native,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Permissions {
    pub storage: bool,
    pub input: bool,
    pub ui: bool,
    pub network: bool,
    /// Read-only access to files the package ships, through `Larp.Assets`.
    pub assets: bool,
    /// Play sounds through `Larp.Audio`.
    pub audio: bool,
    /// Register interaction prompts through `Larp.UI`.
    #[serde(rename = "ui.prompts")]
    pub ui_prompts: bool,
}

impl Default for Permissions {
    fn default() -> Self {
        Self {
            storage: true,
            input: false,
            ui: false,
            network: false,
            assets: false,
            audio: false,
            ui_prompts: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModSection {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(rename = "type")]
    pub kind: ModType,
    pub entry: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompatibilitySection {
    #[serde(default = "any_version")]
    pub larphook: String,
}

fn any_version() -> String {
    "*".to_owned()
}

impl Default for CompatibilitySection {
    fn default() -> Self {
        Self {
            larphook: any_version(),
        }
    }
}

/// Parsed `mod.toml`. Version constraints stay as strings here and are parsed
/// during validation so error messages can point at the offending mod.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModManifest {
    pub schema_version: u32,
    pub r#mod: ModSection,
    #[serde(default)]
    pub compatibility: CompatibilitySection,
    #[serde(default)]
    pub dependencies: BTreeMap<String, String>,
    #[serde(default)]
    pub optional_dependencies: BTreeMap<String, String>,
    #[serde(default)]
    pub conflicts: BTreeMap<String, String>,
    #[serde(default)]
    pub permissions: Permissions,
}

/// A manifest plus the folder it lives in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub manifest: ModManifest,
    pub root: PathBuf,
}

impl ModManifest {
    pub fn parse(text: &str) -> LarpResult<Self> {
        let manifest: Self = toml::from_str(text).map_err(|error| {
            LarpError::new(ErrorCode::ManifestInvalid, format!("mod.toml: {error}"))
        })?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn load(path: &Path) -> LarpResult<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(LarpError::io(format!("could not read {}", path.display())))?;
        Self::parse(&text)
    }

    pub fn id(&self) -> &str {
        &self.r#mod.id
    }

    pub fn version(&self) -> LarpResult<Version> {
        Version::parse(&self.r#mod.version).map_err(|error| {
            LarpError::new(
                ErrorCode::ManifestInvalid,
                format!(
                    "{}: invalid version {}: {error}",
                    self.id(),
                    self.r#mod.version
                ),
            )
        })
    }

    pub fn larphook_requirement(&self) -> LarpResult<VersionReq> {
        VersionReq::parse(&self.compatibility.larphook).map_err(|error| {
            LarpError::new(
                ErrorCode::ManifestInvalid,
                format!(
                    "{}: invalid compatibility.larphook {}: {error}",
                    self.id(),
                    self.compatibility.larphook
                ),
            )
        })
    }

    /// Structural checks that do not need the other packages.
    pub fn validate(&self) -> LarpResult<()> {
        if self.schema_version == 0 || self.schema_version > CURRENT_SCHEMA_VERSION {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                format!(
                    "{}: schema_version must be 1..={CURRENT_SCHEMA_VERSION}",
                    self.id()
                ),
            ));
        }
        validate_mod_id(self.id())?;
        self.version()?;
        self.larphook_requirement()?;
        if self.r#mod.name.trim().is_empty() || self.r#mod.name.len() > 80 {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                format!("{}: name must be 1..=80 characters", self.id()),
            ));
        }
        if self.r#mod.description.len() > 1000 {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                format!("{}: description is longer than 1000 characters", self.id()),
            ));
        }
        if self.permissions.network {
            // Accepted by the schema, refused by the loader unless the user
            // enables security.allow_network_access.
        }
        let entry = safe_join(Path::new("."), &self.r#mod.entry)?;
        let extension = entry
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match self.r#mod.kind {
            ModType::Lua if extension != "lua" => {
                return Err(LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!("{}: a lua mod's entry must be a .lua file", self.id()),
                ));
            }
            ModType::Native if extension != "dll" && extension != "asi" => {
                return Err(LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!(
                        "{}: a native mod's entry must be a .dll or .asi file",
                        self.id()
                    ),
                ));
            }
            _ => {}
        }
        for (name, requirement) in self.dependencies.iter().chain(&self.optional_dependencies) {
            validate_mod_id(name).map_err(|error| {
                LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!("{}: invalid dependency id: {}", self.id(), error.message),
                )
            })?;
            if name == self.id() {
                return Err(LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!("{}: cannot depend on itself", self.id()),
                ));
            }
            VersionReq::parse(requirement).map_err(|error| {
                LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!("{}: invalid requirement for {name}: {error}", self.id()),
                )
            })?;
        }
        for (name, requirement) in &self.conflicts {
            validate_mod_id(name)?;
            VersionReq::parse(requirement).map_err(|error| {
                LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!(
                        "{}: invalid conflict requirement for {name}: {error}",
                        self.id()
                    ),
                )
            })?;
        }
        Ok(())
    }

    /// Permission check against the security configuration.
    pub fn check_permissions(&self, allow_native: bool, allow_network: bool) -> LarpResult<()> {
        if self.r#mod.kind == ModType::Native && !allow_native {
            return Err(LarpError::new(
                ErrorCode::PermissionDenied,
                format!(
                    "{}: native packages are disabled (security.allow_native_packages)",
                    self.id()
                ),
            ));
        }
        if self.permissions.network && !allow_network {
            return Err(LarpError::new(
                ErrorCode::PermissionDenied,
                format!(
                    "{}: network access is disabled (security.allow_network_access)",
                    self.id()
                ),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const VALID: &str = r#"
schema_version = 1
[mod]
id = "example.performance-hud"
name = "Performance HUD"
version = "1.0.0"
author = "Example Author"
description = "Displays runtime performance metrics"
type = "lua"
entry = "main.lua"
[compatibility]
larphook = ">=0.1.0, <1.0.0"
[dependencies]
[permissions]
storage = true
input = true
ui = true
network = false
"#;

    #[test]
    fn a_valid_manifest_parses() {
        let manifest = ModManifest::parse(VALID).unwrap();
        assert_eq!(manifest.id(), "example.performance-hud");
        assert_eq!(manifest.r#mod.kind, ModType::Lua);
        assert!(manifest.permissions.input);
        assert!(manifest.dependencies.is_empty());
    }

    #[test]
    fn missing_type_is_an_error_not_a_default() {
        let text = VALID.replace("type = \"lua\"\n", "");
        let error = ModManifest::parse(&text).unwrap_err();
        assert_eq!(error.code, ErrorCode::ManifestInvalid);
    }

    #[test]
    fn entry_must_match_the_type() {
        let text = VALID.replace("entry = \"main.lua\"", "entry = \"main.dll\"");
        assert!(ModManifest::parse(&text).is_err());
    }

    #[test]
    fn entry_may_not_escape_the_package() {
        let text = VALID.replace("entry = \"main.lua\"", "entry = \"../main.lua\"");
        let error = ModManifest::parse(&text).unwrap_err();
        assert_eq!(error.code, ErrorCode::PermissionDenied);
    }

    #[test]
    fn ids_are_validated() {
        let text = VALID.replace("id = \"example.performance-hud\"", "id = \"Bad Id\"");
        assert!(ModManifest::parse(&text).is_err());
    }

    #[test]
    fn self_dependency_is_refused() {
        let text = VALID.replace(
            "[dependencies]",
            "[dependencies]\n\"example.performance-hud\" = \"^1\"",
        );
        assert!(ModManifest::parse(&text).is_err());
    }

    #[test]
    fn bad_requirement_is_refused() {
        let text = VALID.replace(
            "[dependencies]",
            "[dependencies]\n\"lib.core\" = \"not a req\"",
        );
        let error = ModManifest::parse(&text).unwrap_err();
        assert_eq!(error.code, ErrorCode::ManifestInvalid);
    }

    #[test]
    fn native_permission_defaults_to_denied() {
        let text = VALID
            .replace("type = \"lua\"", "type = \"native\"")
            .replace("entry = \"main.lua\"", "entry = \"main.dll\"");
        let manifest = ModManifest::parse(&text).unwrap();
        let error = manifest.check_permissions(false, false).unwrap_err();
        assert_eq!(error.code, ErrorCode::PermissionDenied);
        manifest.check_permissions(true, false).unwrap();
    }

    #[test]
    fn audio_and_prompts_default_to_off() {
        let manifest = ModManifest::parse(VALID).unwrap();
        assert!(!manifest.permissions.audio);
        assert!(!manifest.permissions.ui_prompts);
    }

    #[test]
    fn ui_prompts_uses_a_dotted_key() {
        let text = VALID.replace("[permissions]", "[permissions]\n\"ui.prompts\" = true");
        let manifest = ModManifest::parse(&text).unwrap();
        assert!(manifest.permissions.ui_prompts);
    }

    #[test]
    fn unknown_keys_are_refused() {
        let text = format!("{VALID}\n[sneaky]\nx = 1\n");
        assert!(ModManifest::parse(&text).is_err());
    }
}
