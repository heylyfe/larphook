//! Read the state of an installation without writing to it.
//!
//! `larphook-cli ls`, `install` and `uninstall` share these readers, so every
//! command sees the same signature policy, the same limits and the same words.

use std::fs;

use larphook_core::buildinfo::{CompatibilityManifest, SignaturePolicy};
use larphook_core::config::Config;
use larphook_core::paths::Layout;
use larphook_packages::{Permissions, SignatureState, TrustStore};

/// The `compatibility.toml` signature policy, or the default `warn` when the
/// file is missing or cannot be read. Reading only: a broken file is not moved.
pub(crate) fn signature_policy(layout: &Layout) -> SignaturePolicy {
    let path = layout.larphook_dir().join("compatibility.toml");
    let Ok(text) = fs::read_to_string(&path) else {
        return SignaturePolicy::Warn;
    };
    CompatibilityManifest::parse(&text)
        .map(|manifest| manifest.signature)
        .unwrap_or(SignaturePolicy::Warn)
}

/// `config.toml`, parsed with no side effect. A broken file yields the
/// defaults; `Config::load` would move it aside, and these commands write
/// nothing before the player says yes.
pub(crate) fn read_config(layout: &Layout) -> Config {
    let Ok(text) = fs::read_to_string(layout.config_path()) else {
        return Config::default();
    };
    Config::parse(&text)
        .map(|(config, _)| config)
        .unwrap_or_default()
}

/// The keys the user trusts, read with no side effect.
pub(crate) fn read_trust(layout: &Layout) -> TrustStore {
    let Ok(text) = fs::read_to_string(layout.trust_store_path()) else {
        return TrustStore::default();
    };
    TrustStore::parse(&text).unwrap_or_default()
}

/// The permissions a manifest asks for, in the order `mod.toml` lists them.
pub(crate) fn permission_names(permissions: &Permissions) -> Vec<String> {
    let mut names = Vec::new();
    for (on, name) in [
        (permissions.storage, "storage"),
        (permissions.input, "input"),
        (permissions.ui, "ui"),
        (permissions.network, "network"),
        (permissions.assets, "assets"),
        (permissions.audio, "audio"),
        (permissions.ui_prompts, "ui.prompts"),
    ] {
        if on {
            names.push(name.to_owned());
        }
    }
    names
}

/// The signature as one line: `trusted (key)`, `unsigned`, and so on.
pub(crate) fn signature_text(state: &SignatureState) -> String {
    match state {
        SignatureState::Missing => "unsigned".to_owned(),
        SignatureState::Trusted { key_id } => format!("trusted ({key_id})"),
        SignatureState::Untrusted { key_id } => format!("unknown key ({key_id})"),
        SignatureState::Invalid { key_id, .. } => match key_id {
            Some(key_id) => format!("does not match ({key_id})"),
            None => "does not match".to_owned(),
        },
    }
}
