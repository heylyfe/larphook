//! `mod.toml` parsing and validation.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};

use larphook_core::error::{ErrorCode, LarpError, LarpResult};
use larphook_core::paths::{safe_join, validate_mod_id};
use larphook_core::text;

pub const CURRENT_SCHEMA_VERSION: u32 = 1;
/// Largest `mod.toml` any loader accepts, in bytes.
pub const MAX_MANIFEST_BYTES: usize = 32 * 1024;
/// Most entries one dependency table may hold.
pub const MAX_DEPENDENCIES: usize = 64;
/// Longest author name accepted, in bytes.
pub const MAX_AUTHOR_BYTES: usize = 200;
/// Longest entry path accepted, in bytes.
pub const MAX_ENTRY_BYTES: usize = 260;
/// Longest version range accepted, in bytes.
pub const MAX_RANGE_BYTES: usize = 200;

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
    pub fn parse(source: &str) -> LarpResult<Self> {
        text::guard("mod.toml", source, MAX_MANIFEST_BYTES)?;
        let manifest: Self = toml::from_str(source).map_err(|error| {
            LarpError::new(
                ErrorCode::ManifestInvalid,
                format!(
                    "mod.toml is not valid TOML: {}",
                    one_line(&error.to_string())
                ),
            )
        })?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Read one `mod.toml`. Every error names the file and says what to change.
    ///
    /// The file is size-checked before it is read, so a hostile package cannot
    /// make the loader allocate a huge string.
    pub fn load(path: &Path) -> LarpResult<Self> {
        let text = text::read(path, "mod.toml", MAX_MANIFEST_BYTES as u64).map_err(|error| {
            LarpError::new(
                error.code,
                format!(
                    "{}: {}. To fix: check that the file exists and is at most 32 KiB.",
                    path.display(),
                    error.message
                ),
            )
        })?;
        Self::parse(&text).map_err(|error| {
            LarpError::new(
                error.code,
                if error.message.contains("To fix:") {
                    format!("{}: {}", path.display(), error.message)
                } else {
                    format!(
                        "{}: {}. To fix: correct mod.toml, then restart LarpCity.",
                        path.display(),
                        error.message
                    )
                },
            )
        })
    }

    pub fn id(&self) -> &str {
        &self.r#mod.id
    }

    pub fn version(&self) -> LarpResult<Version> {
        Version::parse(&self.r#mod.version).map_err(|_| {
            LarpError::new(
                ErrorCode::ManifestInvalid,
                format!(
                    "{}: mod.toml has version \"{}\", which is not a version. To fix: write it as 1.0.0.",
                    self.id(),
                    self.r#mod.version
                ),
            )
        })
    }

    pub fn larphook_requirement(&self) -> LarpResult<VersionReq> {
        VersionReq::parse(&self.compatibility.larphook).map_err(|_| {
            LarpError::new(
                ErrorCode::ManifestInvalid,
                format!(
                    "{}: compatibility.larphook = \"{}\" is not a version range. To fix: write it as \">=0.2.0, <1.0.0\".",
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
                    "{}: mod.toml has schema_version {}, but this build reads 1..={CURRENT_SCHEMA_VERSION}. To fix: set schema_version = 1.",
                    self.id(),
                    self.schema_version
                ),
            ));
        }
        validate_mod_id(self.id()).map_err(|error| {
            LarpError::new(
                ErrorCode::ManifestInvalid,
                format!(
                    "{}: the id in mod.toml is not valid ({}). To fix: use lowercase letters, digits, '.', '-' and '_', 1..=64 characters.",
                    self.r#mod.name, error.message
                ),
            )
        })?;
        self.version()?;
        if self.compatibility.larphook.len() > MAX_RANGE_BYTES {
            return Err(LarpError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "{}: compatibility.larphook is longer than {MAX_RANGE_BYTES} characters. To fix: write one short version range.",
                    self.id()
                ),
            ));
        }
        self.larphook_requirement()?;
        if self.r#mod.name.trim().is_empty() || self.r#mod.name.len() > 80 {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                format!(
                    "{}: the name in mod.toml must be 1 to 80 characters. To fix: shorten it or fill the name field.",
                    self.id()
                ),
            ));
        }
        if self.r#mod.description.len() > 1000 {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                format!(
                    "{}: the description in mod.toml is longer than 1000 characters. To fix: shorten it.",
                    self.id()
                ),
            ));
        }
        if self.r#mod.author.len() > MAX_AUTHOR_BYTES {
            return Err(LarpError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "{}: the author in mod.toml is longer than {MAX_AUTHOR_BYTES} characters. To fix: shorten it.",
                    self.id()
                ),
            ));
        }
        if self.r#mod.entry.len() > MAX_ENTRY_BYTES {
            return Err(LarpError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "{}: the entry path in mod.toml is longer than {MAX_ENTRY_BYTES} characters. To fix: use a shorter file name.",
                    self.id()
                ),
            ));
        }
        for (table, entries) in [
            ("[dependencies]", &self.dependencies),
            ("[optional_dependencies]", &self.optional_dependencies),
            ("[conflicts]", &self.conflicts),
        ] {
            if entries.len() > MAX_DEPENDENCIES {
                return Err(LarpError::new(
                    ErrorCode::LimitExceeded,
                    format!(
                        "{}: {table} lists {} entries, the limit is {MAX_DEPENDENCIES}. To fix: remove the extra lines.",
                        self.id(),
                        entries.len()
                    ),
                ));
            }
        }
        if self.permissions.network {
            // Accepted by the schema, refused by the loader unless the user
            // enables security.allow_network_access.
        }
        let entry = safe_join(Path::new("."), &self.r#mod.entry).map_err(|_| {
            LarpError::new(
                ErrorCode::PermissionDenied,
                format!(
                    "{}: the entry \"{}\" in mod.toml leaves the package folder. To fix: use a relative path such as main.lua.",
                    self.id(),
                    self.r#mod.entry
                ),
            )
        })?;
        let extension = entry
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match self.r#mod.kind {
            ModType::Lua if extension != "lua" => {
                return Err(LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!(
                        "{}: entry \"{}\" is not a .lua file. To fix: set entry to the .lua file that starts the mod.",
                        self.id(),
                        self.r#mod.entry
                    ),
                ));
            }
            ModType::Native if extension != "dll" && extension != "asi" => {
                return Err(LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!(
                        "{}: entry \"{}\" is not a .dll or .asi file. To fix: set entry to the native file that exports LarpHook_PluginInit.",
                        self.id(),
                        self.r#mod.entry
                    ),
                ));
            }
            _ => {}
        }
        for (name, requirement) in self.dependencies.iter().chain(&self.optional_dependencies) {
            validate_mod_id(name).map_err(|error| {
                LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!(
                        "{}: \"{}\" is not a valid dependency id ({}). To fix: use lowercase letters, digits, '.', '-' and '_'.",
                        self.id(),
                        name,
                        error.message
                    ),
                )
            })?;
            if name == self.id() {
                return Err(LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!(
                        "{}: mod.toml lists the mod as its own dependency. To fix: remove \"{}\" from [dependencies].",
                        self.id(),
                        name
                    ),
                ));
            }
            VersionReq::parse(requirement).map_err(|_| {
                LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!(
                        "{}: the version range \"{}\" for {} is not valid. To fix: write a range such as ^1.0.0.",
                        self.id(),
                        requirement,
                        name
                    ),
                )
            })?;
        }
        for (name, requirement) in &self.conflicts {
            validate_mod_id(name).map_err(|error| {
                LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!(
                        "{}: \"{}\" in [conflicts] is not a valid mod id ({}). To fix: use the other mod's id.",
                        self.id(),
                        name,
                        error.message
                    ),
                )
            })?;
            VersionReq::parse(requirement).map_err(|_| {
                LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!(
                        "{}: the conflict range \"{}\" for {} is not valid. To fix: write a range such as <2.0.0.",
                        self.id(),
                        requirement,
                        name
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
                    "{}: mod.toml declares type = \"native\", but config.toml has security.allow_native_packages = false. To fix: set allow_native_packages = true in config.toml, or ship a Lua mod.",
                    self.id()
                ),
            ));
        }
        if self.permissions.network && !allow_network {
            return Err(LarpError::new(
                ErrorCode::PermissionDenied,
                format!(
                    "{}: mod.toml asks for network = true, but config.toml has security.allow_network_access = false. To fix: set allow_network_access = true in config.toml, or set network = false in mod.toml.",
                    self.id()
                ),
            ));
        }
        Ok(())
    }
}

/// TOML errors can span several lines with a source snippet. One sentence is
/// what the log and the player need.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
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
    fn a_syntax_error_is_one_readable_line() {
        let error = ModManifest::parse("schema_version = 1\n[mod\nid = \"x\"").unwrap_err();
        assert_eq!(error.code, ErrorCode::ManifestInvalid);
        assert!(
            error.message.starts_with("mod.toml is not valid TOML:"),
            "{error}"
        );
        assert!(!error.message.contains('\n'), "{error}");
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
