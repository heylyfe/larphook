//! Package checks for the doctor: signature, permissions and config gates.

use std::collections::BTreeMap;
use std::path::Path;

use larphook_core::buildinfo::SignaturePolicy;
use larphook_core::capabilities::CapabilitySet;
use larphook_packages::{ModManifest, ModType, SignatureState, TrustStore, verify_folder};

use super::Report;

/// The facts one package is judged against.
pub(super) struct PackageFacts<'a> {
    pub(super) policy: SignaturePolicy,
    pub(super) trust: &'a TrustStore,
    pub(super) capabilities: &'a BTreeMap<String, bool>,
    pub(super) allow_native: bool,
    pub(super) allow_network: bool,
    pub(super) disabled: bool,
}

/// The permission each `mod.toml` flag asks for, and the capability that
/// guards it. `network` is a config switch, not a capability.
const PERMISSIONS: [(&str, &str); 7] = [
    ("storage", "storage"),
    ("input", "input.keyboard"),
    ("ui", "ui.overlay"),
    ("network", "network"),
    ("assets", "assets"),
    ("audio", "audio"),
    ("ui.prompts", "ui.prompts"),
];

fn asked_permissions(manifest: &ModManifest) -> Vec<(&'static str, &'static str)> {
    let permissions = &manifest.permissions;
    let flags = [
        permissions.storage,
        permissions.input,
        permissions.ui,
        permissions.network,
        permissions.assets,
        permissions.audio,
        permissions.ui_prompts,
    ];
    PERMISSIONS
        .iter()
        .zip(flags)
        .filter(|(_, on)| *on)
        .map(|(pair, _)| *pair)
        .collect()
}

pub(super) fn examine_package(
    report: &mut Report,
    folder: &Path,
    folder_name: &str,
    facts: &PackageFacts<'_>,
) {
    let manifest_path = folder.join("mod.toml");
    let manifest = match ModManifest::load(&manifest_path) {
        Ok(manifest) => manifest,
        Err(error) => {
            report.fail(
                format!("package {folder_name}"),
                error.message,
                "Correct mod.toml and run doctor again.",
            );
            return;
        }
    };
    let id = manifest.id();
    let state = if facts.policy == SignaturePolicy::Off {
        None
    } else {
        Some(verify_folder(folder, facts.trust))
    };

    let mut detail = format!(
        "{} {} ({}): {}",
        id,
        manifest.r#mod.version,
        match manifest.r#mod.kind {
            ModType::Lua => "lua",
            ModType::Native => "native",
        },
        match &state {
            None => "signatures are not checked".to_owned(),
            Some(state) => state.describe(),
        }
    );
    let asked = asked_permissions(&manifest);
    detail.push_str("; ");
    if asked.is_empty() {
        detail.push_str("no permissions");
    } else {
        let names: Vec<&str> = asked.iter().map(|(name, _)| *name).collect();
        detail.push_str(&format!("permissions: {}", names.join(", ")));
    }
    if facts.disabled {
        detail.push_str("; disabled");
        report.ok(format!("package {id}"), detail);
        return;
    }

    let mut failures: Vec<(String, String)> = Vec::new();
    let mut warnings: Vec<(String, String)> = Vec::new();

    if let Some(state) = &state {
        let fix = signature_fix(state);
        match (facts.policy, state.is_trusted()) {
            (SignaturePolicy::Require, false) => {
                failures.push((state.describe(), fix.unwrap_or_default()))
            }
            (SignaturePolicy::Warn, false) => {
                warnings.push((state.describe(), fix.unwrap_or_default()))
            }
            _ => {}
        }
    }

    for (permission, capability) in &asked {
        if !facts
            .capabilities
            .get(*capability)
            .copied()
            .unwrap_or(false)
        {
            failures.push((
                format!("asks for {permission}, but compatibility.toml does not allow {capability}"),
                format!(
                    "set \"{capability}\" = true in compatibility.toml, or set {permission} = false in mod.toml"
                ),
            ));
        } else if *capability != "network" && !CapabilitySet::framework().has(capability) {
            warnings.push((
                format!(
                    "asks for {permission}, and compatibility.toml allows {capability}, but this build has no such host hook"
                ),
                format!(
                    "expect unsupported calls until a host provides {capability}; set {permission} = false to keep the mod quiet"
                ),
            ));
        }
    }
    if manifest.r#mod.kind == ModType::Native && !facts.allow_native {
        failures.push((
            "is native, but config.toml has security.allow_native_packages = false".to_owned(),
            "set allow_native_packages = true in config.toml, or ship a Lua mod".to_owned(),
        ));
    }
    if manifest.permissions.network && !facts.allow_network {
        failures.push((
            "asks for network, but config.toml has security.allow_network_access = false"
                .to_owned(),
            "set allow_network_access = true in config.toml, or set network = false in mod.toml"
                .to_owned(),
        ));
    }

    if !failures.is_empty() {
        detail.push_str("; ");
        detail.push_str(
            &failures
                .iter()
                .map(|(problem, _)| problem.as_str())
                .collect::<Vec<_>>()
                .join("; "),
        );
        let action = failures
            .iter()
            .chain(warnings.iter())
            .map(|(_, fix)| fix.as_str())
            .collect::<Vec<_>>()
            .join("; ");
        report.fail(format!("package {id}"), detail, action);
    } else if !warnings.is_empty() {
        detail.push_str("; ");
        detail.push_str(
            &warnings
                .iter()
                .map(|(problem, _)| problem.as_str())
                .collect::<Vec<_>>()
                .join("; "),
        );
        let action = warnings
            .iter()
            .map(|(_, fix)| fix.as_str())
            .collect::<Vec<_>>()
            .join("; ");
        report.warn(format!("package {id}"), detail, action);
    } else {
        report.ok(format!("package {id}"), detail);
    }
}

fn signature_fix(state: &SignatureState) -> Option<String> {
    match state {
        SignatureState::Missing => Some(
            "ask the author for a signed package (signature.toml), or set signature = \"warn\" in compatibility.toml"
                .to_owned(),
        ),
        SignatureState::Untrusted { key_id } => Some(format!(
            "add key {key_id} with larphook-cli mods trust <public-key-file>, or set signature = \"warn\" in compatibility.toml"
        )),
        SignatureState::Invalid { .. } => Some(
            "download the package again: its files changed after signing".to_owned(),
        ),
        SignatureState::Trusted { .. } => None,
    }
}
