//! `larphook-cli install` and `uninstall`: put one package in, take it out.
//!
//! `install` runs the same checks as `ls` before it writes: the archive caps,
//! the path rules, the manifest, the signature policy and the permissions. A
//! package that would not load is refused, and nothing is written.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use larphook_core::buildinfo::SignaturePolicy;
use larphook_core::paths::{Layout, validate_mod_id};
use larphook_packages::{
    ArchiveLimits, InstallOutcome, Installer, ModManifest, SignatureState, verify_path,
};
use semver::Version;

use crate::package_state::{
    permission_names, read_config, read_trust, signature_policy, signature_text,
};

/// What `install` takes from the command line.
pub struct InstallOptions {
    /// The Larp folder: the parent of `mods`.
    pub root: PathBuf,
    /// The `.larpmod` file to install.
    pub file: PathBuf,
    /// Answer the signature question with yes, for scripts.
    pub yes: bool,
    /// Install an older version over a newer one.
    pub force: bool,
}

/// The folder that holds a package with this id, and whether it is on.
///
/// A turned-off package lives in a folder whose name starts with
/// `.disabled-`; the id still comes from its `mod.toml`.
pub(crate) fn existing(layout: &Layout, id: &str) -> Option<(PathBuf, bool)> {
    let entries = fs::read_dir(layout.packages_dir()).ok()?;
    let mut found = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let enabled = !name.starts_with('.');
        if !enabled && !name.starts_with(".disabled-") {
            continue;
        }
        let manifest_path = path.join("mod.toml");
        if !manifest_path.is_file() {
            continue;
        }
        if let Ok(manifest) = ModManifest::load(&manifest_path)
            && manifest.id() == id
        {
            found = Some((path, enabled));
        }
    }
    found
}

/// The package as a person reads it, before the question.
fn describe(
    manifest: &ModManifest,
    state: &SignatureState,
    policy: SignaturePolicy,
    files: usize,
    bytes: u64,
) {
    let permissions = permission_names(&manifest.permissions);
    println!(
        "{}  \"{}\" {}",
        manifest.id(),
        manifest.r#mod.name,
        manifest.r#mod.version
    );
    println!("  size         {files} file(s), {bytes} bytes");
    println!("  signature    {}", signature_text(state));
    println!(
        "  permissions  {}",
        if permissions.is_empty() {
            "none".to_owned()
        } else {
            permissions.join(", ")
        }
    );
    println!(
        "  policy       compatibility.toml sets signature = \"{}\"",
        match policy {
            SignaturePolicy::Off => "off",
            SignaturePolicy::Warn => "warn",
            SignaturePolicy::Require => "require",
        }
    );
    if let Some(hint) = fix_hint(state) {
        println!("  fix          {hint}");
    }
}

/// The one command that fixes a signature the policy will not accept, for the
/// player to copy. The fingerprint says which key is missing.
fn fix_hint(state: &SignatureState) -> Option<String> {
    match state {
        SignatureState::Untrusted { key_id } => Some(format!(
            "larphook-cli trust add <public-key-file>    (this key is {key_id})"
        )),
        SignatureState::Missing => Some(
            "larphook-cli mods sign <package> --key <private-key>    (the package has no signature)"
                .to_owned(),
        ),
        SignatureState::Invalid { .. } => Some(
            "ask the author for the package again: the signature does not match".to_owned(),
        ),
        SignatureState::Trusted { .. } => None,
    }
}

/// Ask one yes or no question. No answer, an empty line and anything else that
/// is not yes mean no.
fn ask() -> Result<bool, String> {
    print!("Install it anyway? [y/N] ");
    io::stdout()
        .flush()
        .map_err(|error| format!("could not write the question: {error}"))?;
    let mut line = String::new();
    io::stdin()
        .read_line(&mut line)
        .map_err(|error| format!("could not read the answer: {error}"))?;
    Ok(matches!(
        line.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

/// Print what the install did, in the words `ls` uses.
fn report(
    verb: &str,
    manifest: &ModManifest,
    path: &Path,
    state: &SignatureState,
    previous: Option<&Version>,
) {
    let permissions = permission_names(&manifest.permissions);
    println!(
        "{verb} {}  \"{}\" {}",
        manifest.id(),
        manifest.r#mod.name,
        manifest.r#mod.version
    );
    if let Some(previous) = previous {
        println!("  previous     {previous}");
    }
    println!("  folder       {}", path.display());
    println!("  signature    {}", signature_text(state));
    println!(
        "  permissions  {}",
        if permissions.is_empty() {
            "none".to_owned()
        } else {
            permissions.join(", ")
        }
    );
    println!("  loads now    yes");
}

/// `larphook-cli install`: check the package, then put it in place in one step.
pub fn install(options: InstallOptions) -> Result<(), String> {
    let layout = Layout::new(&options.root);
    if !options.file.is_file() {
        return Err(format!(
            "{} is not a package file: give one .larpmod, for example my-mod-1.0.0.larpmod",
            options.file.display()
        ));
    }
    let policy = signature_policy(&layout);
    let config = read_config(&layout);
    let trust = read_trust(&layout);
    let installer = Installer::new(layout.packages_dir(), ArchiveLimits::default());
    let (info, manifest) = installer.inspect(&options.file).map_err(|error| {
        format!(
            "not installed: the package would not load: {}.",
            error.message
        )
    })?;
    let id = manifest.id().to_owned();
    let version = manifest
        .version()
        .map_err(|error| format!("not installed: {}.", error.message))?;
    let state = verify_path(&options.file, &trust);
    // A yes is the answer the `require` policy waits for, so the package goes
    // in; the state is printed again below, unchanged.
    if policy != SignaturePolicy::Off && !state.is_trusted() && !options.yes {
        describe(&manifest, &state, policy, info.files, info.total_bytes);
        if !ask()? {
            let hint = fix_hint(&state).unwrap_or_default();
            return Err(format!(
                "not installed: {}. To fix: {hint}",
                state.describe()
            ));
        }
    }
    manifest
        .check_permissions(
            config.security.allow_native_packages,
            config.security.allow_network_access,
        )
        .map_err(|error| format!("not installed: {}.", error.message))?;

    let mut previous = None;
    if let Some((folder, enabled)) = existing(&layout, &id) {
        let expected = layout.packages_dir().join(&id);
        if folder != expected {
            return Err(format!(
                "not installed: {id} is already there in {}; remove it with `larphook-cli uninstall {id}` first.",
                folder.display()
            ));
        }
        if !enabled {
            return Err(format!(
                "not installed: {id} is already there but turned off in {}; run `larphook-cli mods enable {id}`, or remove that folder first.",
                folder.display()
            ));
        }
        let installed = ModManifest::load(&expected.join("mod.toml"))
            .map_err(|error| format!("not installed: {}.", error.message))?;
        let installed_version = installed
            .version()
            .map_err(|error| format!("not installed: {}.", error.message))?;
        if version < installed_version && !options.force {
            return Err(format!(
                "not installed: {id} {installed_version} is already there and this package is {version}; an older version needs --force."
            ));
        }
        previous = Some(installed_version);
    }

    match installer.install(
        &options.file,
        config.security.allow_native_packages,
        config.security.allow_network_access,
    ) {
        Ok(InstallOutcome::Installed { id: _, path }) => {
            report("installed", &manifest, &path, &state, previous.as_ref());
        }
        Ok(InstallOutcome::Updated { id: _, path, .. }) => {
            report("updated", &manifest, &path, &state, previous.as_ref());
        }
        Err(error) => {
            return Err(format!(
                "not installed: {}. Nothing of the old version was moved.",
                error.message
            ));
        }
    }
    Ok(())
}

/// `larphook-cli uninstall`: remove the package folder and its storage folder.
pub fn uninstall(root: &Path, id: &str) -> Result<(), String> {
    validate_mod_id(id).map_err(|error| error.message)?;
    let layout = Layout::new(root);
    let Some((folder, _enabled)) = existing(&layout, id) else {
        return Err(format!(
            "{id} is not installed in {}",
            layout.packages_dir().display()
        ));
    };
    let manifest = ModManifest::load(&folder.join("mod.toml")).ok();
    fs::remove_dir_all(&folder)
        .map_err(|error| format!("could not remove {}: {error}", folder.display()))?;
    let storage = layout.data_dir().join(id);
    let storage_removed = if storage.exists() {
        fs::remove_dir_all(&storage)
            .map_err(|error| format!("could not remove {}: {error}", storage.display()))?;
        true
    } else {
        false
    };
    match &manifest {
        Some(manifest) => println!(
            "removed {}  \"{}\" {}",
            manifest.id(),
            manifest.r#mod.name,
            manifest.r#mod.version
        ),
        None => println!("removed {id}"),
    }
    println!("  folder       {}", folder.display());
    if storage_removed {
        println!("  storage      {}", storage.display());
    } else {
        println!("  storage      none");
    }
    Ok(())
}
