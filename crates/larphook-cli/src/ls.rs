//! `larphook-cli ls`: read every package in a folder and say, for each one,
//! what it asks for and whether it would load now.
//!
//! Read only. No mod script runs, and no file is written: the loader's own
//! checks are read in the same order as the loader, with no side effects.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use larphook_core::buildinfo::SignaturePolicy;
use larphook_core::config::Config;
use larphook_core::paths::Layout;
use larphook_packages::{
    ArchiveLimits, Installer, ModManifest, ModType, SignatureDecision, SignatureState, TrustStore,
    apply_policy, verify_path,
};
use serde_json::{Value, json};

use crate::package_state::{permission_names, read_config, read_trust, signature_policy};

/// What the command reads and how it prints.
pub struct Options {
    /// The Larp folder: the parent of `mods`.
    pub root: PathBuf,
    /// Print JSON with a fixed shape, for scripts.
    pub json: bool,
}

/// The signature word for the plain output and for JSON.
fn signature_word(state: &SignatureState) -> (&'static str, Option<String>) {
    match state {
        SignatureState::Missing => ("unsigned", None),
        SignatureState::Trusted { key_id } => ("trusted", Some(key_id.clone())),
        SignatureState::Untrusted { key_id } => ("unknown key", Some(key_id.clone())),
        SignatureState::Invalid { key_id, .. } => ("does not match", key_id.clone()),
    }
}

fn policy_word(policy: SignaturePolicy) -> &'static str {
    match policy {
        SignaturePolicy::Off => "off",
        SignaturePolicy::Warn => "warn",
        SignaturePolicy::Require => "require",
    }
}

/// What `ls` learned about one folder or archive.
struct Entry {
    folder: String,
    id: Option<String>,
    name: Option<String>,
    version: Option<String>,
    loader: Option<String>,
    signature: Option<(String, Option<String>)>,
    permissions: Vec<String>,
    loads: bool,
    /// The player turned this mod off with `larphook-cli disable`, so it would
    /// not load on purpose. Such a mod does not count as a failure.
    disabled: bool,
    reason: Option<String>,
}

impl Entry {
    fn unreadable(folder: String, reason: String) -> Self {
        Self {
            folder,
            id: None,
            name: None,
            version: None,
            loader: None,
            signature: None,
            permissions: Vec::new(),
            loads: false,
            disabled: false,
            reason: Some(reason),
        }
    }

    fn to_json(&self) -> Value {
        let signature = match &self.signature {
            Some((state, key)) => json!({ "state": state, "key": key }),
            None => Value::Null,
        };
        json!({
            "folder": self.folder,
            "id": self.id,
            "name": self.name,
            "version": self.version,
            "loader": self.loader,
            "signature": signature,
            "permissions": self.permissions,
            "loads": self.loads,
            "disabled": self.disabled,
            "reason": self.reason,
        })
    }
}

/// Remove the `<id>: ` prefix that a loader message starts with, because the
/// block already shows the id.
fn without_id_prefix<'a>(id: &str, message: &'a str) -> &'a str {
    message
        .strip_prefix(id)
        .and_then(|rest| rest.strip_prefix(": "))
        .unwrap_or(message)
}

/// Read one package folder. Every failure becomes a reason, never an error.
fn read_folder(
    folder: &str,
    path: &Path,
    policy: SignaturePolicy,
    trust: &TrustStore,
    config: &Config,
) -> Entry {
    if folder.starts_with('.') {
        return Entry::unreadable(
            folder.to_owned(),
            "the folder name starts with '.', so the loader skips it; a folder named .disabled-<name> is turned off with `mods disable`".to_owned(),
        );
    }
    let manifest_path = path.join("mod.toml");
    if !manifest_path.is_file() {
        return Entry::unreadable(
            folder.to_owned(),
            "there is no mod.toml in this folder, so it is not a mod".to_owned(),
        );
    }
    let manifest = match ModManifest::load(&manifest_path) {
        Ok(manifest) => manifest,
        Err(error) => {
            return Entry::unreadable(
                folder.to_owned(),
                format!("the package fails a check: {}", error.message),
            );
        }
    };
    let state = if policy == SignaturePolicy::Off {
        SignatureState::Missing
    } else {
        verify_path(path, trust)
    };
    let (word, key) = signature_word(&state);
    let mut entry = Entry {
        folder: folder.to_owned(),
        id: Some(manifest.id().to_owned()),
        name: Some(manifest.r#mod.name.clone()),
        version: Some(manifest.r#mod.version.clone()),
        loader: Some(manifest.compatibility.larphook.clone()),
        signature: Some((word.to_owned(), key)),
        permissions: permission_names(&manifest.permissions),
        loads: true,
        disabled: config.mods.disabled.iter().any(|id| id == manifest.id()),
        reason: None,
    };
    if entry.disabled {
        entry.loads = false;
        return entry;
    }
    if policy != SignaturePolicy::Off
        && let SignatureDecision::Refuse(error) = apply_policy(policy, manifest.id(), &state)
    {
        entry.loads = false;
        entry.reason = Some(without_id_prefix(manifest.id(), &error.message).to_owned());
        return entry;
    }
    if let Err(error) = manifest.check_permissions(
        config.security.allow_native_packages,
        config.security.allow_network_access,
    ) {
        entry.loads = false;
        entry.reason = Some(without_id_prefix(manifest.id(), &error.message).to_owned());
        return entry;
    }
    if manifest.r#mod.kind == ModType::Lua {
        let entry_file = path.join(&manifest.r#mod.entry);
        if !entry_file.is_file() {
            entry.loads = false;
            entry.reason = Some(format!(
                "the entry file {} is missing from the folder",
                manifest.r#mod.entry
            ));
        }
    }
    entry
}

/// Read one `.larpmod` archive in the packages folder.
fn read_archive(
    name: &str,
    path: &Path,
    policy: SignaturePolicy,
    trust: &TrustStore,
    config: &Config,
) -> Entry {
    let installer = Installer::new(
        path.parent().unwrap_or_else(|| Path::new(".")),
        ArchiveLimits::default(),
    );
    let manifest = match installer.inspect(path) {
        Ok((_, manifest)) => manifest,
        Err(error) => {
            return Entry::unreadable(
                name.to_owned(),
                format!("the package cannot be read: {}", error.message),
            );
        }
    };
    let state = if policy == SignaturePolicy::Off {
        SignatureState::Missing
    } else {
        verify_path(path, trust)
    };
    let (word, key) = signature_word(&state);
    let mut entry = Entry {
        folder: name.to_owned(),
        id: Some(manifest.id().to_owned()),
        name: Some(manifest.r#mod.name.clone()),
        version: Some(manifest.r#mod.version.clone()),
        loader: Some(manifest.compatibility.larphook.clone()),
        signature: Some((word.to_owned(), key)),
        permissions: permission_names(&manifest.permissions),
        loads: true,
        disabled: config.mods.disabled.iter().any(|id| id == manifest.id()),
        reason: None,
    };
    if entry.disabled {
        entry.loads = false;
        return entry;
    }
    if policy != SignaturePolicy::Off
        && let SignatureDecision::Refuse(error) = apply_policy(policy, manifest.id(), &state)
    {
        entry.loads = false;
        entry.reason = Some(without_id_prefix(manifest.id(), &error.message).to_owned());
        return entry;
    }
    if let Err(error) = manifest.check_permissions(
        config.security.allow_native_packages,
        config.security.allow_network_access,
    ) {
        entry.loads = false;
        entry.reason = Some(without_id_prefix(manifest.id(), &error.message).to_owned());
    }
    entry
}

/// Read every entry of the packages folder, in name order.
fn read_entries(layout: &Layout) -> std::io::Result<Vec<Entry>> {
    let policy = signature_policy(layout);
    let trust = read_trust(layout);
    let config = read_config(layout);
    let mut paths = Vec::new();
    for entry in fs::read_dir(layout.packages_dir())?.flatten() {
        paths.push(entry.path());
    }
    paths.sort();
    let mut entries = Vec::new();
    for path in paths {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        if path.is_dir() {
            entries.push(read_folder(&name, &path, policy, &trust, &config));
        } else if name.to_ascii_lowercase().ends_with(".larpmod") {
            entries.push(read_archive(&name, &path, policy, &trust, &config));
        }
    }
    Ok(entries)
}

fn print_plain(layout: &Layout, policy: SignaturePolicy, config: &Config, entries: &[Entry]) {
    println!("packages in {}", layout.packages_dir().display());
    println!(
        "policy: signature = \"{}\", network = {}, native = {}",
        policy_word(policy),
        if config.security.allow_network_access {
            "on"
        } else {
            "off"
        },
        if config.security.allow_native_packages {
            "on"
        } else {
            "off"
        }
    );
    for entry in entries {
        println!();
        match (&entry.id, &entry.name, &entry.version) {
            (Some(id), Some(name), Some(version)) => println!("{id}  \"{name}\" {version}"),
            _ => println!("{}", entry.folder),
        }
        if let Some(loader) = &entry.loader {
            println!("  loader API   {loader}");
        }
        if let Some((_, Some(key))) = &entry.signature {
            let state = entry
                .signature
                .as_ref()
                .map(|(state, _)| state.as_str())
                .unwrap_or_default();
            println!("  signature    {state} ({key})");
        } else if let Some((state, _)) = &entry.signature {
            println!("  signature    {state}");
        }
        if !entry.permissions.is_empty() {
            println!("  permissions  {}", entry.permissions.join(", "));
        }
        if entry.disabled {
            println!("  loads now    off (disabled by you)");
        } else {
            println!("  loads now    {}", if entry.loads { "yes" } else { "no" });
        }
        if let Some(reason) = &entry.reason {
            println!("  reason       {reason}");
        }
    }
    let off = entries.iter().filter(|entry| entry.disabled).count();
    let refused = entries
        .iter()
        .filter(|entry| !entry.loads && !entry.disabled)
        .count();
    println!();
    if off == 0 {
        println!(
            "{} package(s): {} would load, {refused} would not",
            entries.len(),
            entries.len() - refused
        );
    } else {
        println!(
            "{} package(s): {} would load, {refused} would not, {off} off",
            entries.len(),
            entries.len() - refused - off
        );
    }
}

fn print_json(
    layout: &Layout,
    policy: SignaturePolicy,
    config: &Config,
    entries: &[Entry],
) -> String {
    let off = entries.iter().filter(|entry| entry.disabled).count();
    let refused = entries
        .iter()
        .filter(|entry| !entry.loads && !entry.disabled)
        .count();
    let document = json!({
        "root": layout.root().display().to_string(),
        "packages_dir": layout.packages_dir().display().to_string(),
        "policy": {
            "signature": policy_word(policy),
            "allow_network": config.security.allow_network_access,
            "allow_native": config.security.allow_native_packages,
        },
        "packages": entries.iter().map(Entry::to_json).collect::<Vec<_>>(),
        "summary": {
            "total": entries.len(),
            "loads": entries.len() - refused - off,
            "refused": refused,
            "off": off,
        },
    });
    serde_json::to_string_pretty(&document).unwrap_or_else(|_| "{}".to_owned())
}

/// `larphook-cli ls`: print every package and why it would not load.
///
/// Exit code 0 when every package that is on would load, 2 when at least one
/// would not, so a script can use it as a check. A mod the player turned off
/// does not set the exit code: it would not load on purpose, and `ls` says so.
pub fn run(options: Options) -> ExitCode {
    let layout = Layout::new(&options.root);
    let entries = match read_entries(&layout) {
        Ok(entries) => entries,
        Err(error) => {
            eprintln!(
                "larphook-cli: cannot read {}: {error}",
                layout.packages_dir().display()
            );
            return ExitCode::from(2);
        }
    };
    let policy = signature_policy(&layout);
    let config = read_config(&layout);
    if options.json {
        println!("{}", print_json(&layout, policy, &config, &entries));
    } else {
        print_plain(&layout, policy, &config, &entries);
    }
    if entries.iter().any(|entry| !entry.loads && !entry.disabled) {
        ExitCode::from(2)
    } else {
        ExitCode::SUCCESS
    }
}
