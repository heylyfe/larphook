//! `larphook-cli disable` and `larphook-cli enable`: turn one mod off or on.
//!
//! The state lives in `config.toml`, in `[mods] disabled`, because that is what
//! the loader already reads. Nothing inside the package folder changes, so the
//! mod stays installed and can be turned on again. The config is written with
//! `Config::save_atomic`: a temporary file first, then one move, so a
//! half-written config cannot happen and a failed move leaves the old file.

use std::fs;
use std::path::Path;

use larphook_core::config::Config;
use larphook_core::paths::{Layout, validate_mod_id};
use larphook_packages::ModManifest;

use crate::install;

/// Turn one installed mod off.
pub fn disable(root: &Path, id: &str) -> Result<(), String> {
    change(root, id, false)
}

/// Turn one mod on again.
pub fn enable(root: &Path, id: &str) -> Result<(), String> {
    change(root, id, true)
}

fn change(root: &Path, id: &str, on: bool) -> Result<(), String> {
    let layout = Layout::new(root);
    validate_mod_id(id).map_err(|error| error.message)?;
    let (folder, folder_on) = install::existing(&layout, id).ok_or_else(|| {
        format!(
            "{id} is not installed: there is no package with that id in {}.",
            layout.packages_dir().display()
        )
    })?;
    if !folder_on {
        // An older `mods disable` renamed the folder. The config does not list
        // this id, so only `mods enable` can put the folder name back.
        return Err(format!(
            "{id} is already off, because its folder is named {}; run `larphook-cli mods enable {id}` to turn it on.",
            folder
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
        ));
    }
    let manifest = ModManifest::load(&folder.join("mod.toml"))
        .map_err(|error| format!("{id}: {}.", error.message))?;
    let mut config = read_config(&layout)?;
    let listed = config.mods.disabled.iter().any(|entry| entry == id);
    if on && !listed {
        return Err(format!("{id} is already on."));
    }
    if !on && listed {
        return Err(format!("{id} is already off."));
    }
    if on {
        config.mods.disabled.retain(|entry| entry != id);
    } else {
        config.mods.disabled.push(id.to_owned());
        config.mods.disabled.sort();
    }
    config
        .save_atomic(&layout.config_path())
        .map_err(|error| format!("{id} is unchanged: {}", error.message))?;
    println!(
        "{} {id}  \"{}\" {}",
        if on { "enabled" } else { "disabled" },
        manifest.r#mod.name,
        manifest.r#mod.version
    );
    println!("  config       {}", layout.config_path().display());
    println!("  loads now    {}", if on { "yes" } else { "no (off)" });
    Ok(())
}

/// Read the config, or the defaults when there is no file yet. A file that has
/// a problem is refused, not rewritten, so no other setting is lost.
fn read_config(layout: &Layout) -> Result<Config, String> {
    let path = layout.config_path();
    if !path.is_file() {
        return Ok(Config::default());
    }
    let text = fs::read_to_string(&path)
        .map_err(|error| format!("{} cannot be read: {error}", path.display()))?;
    Config::parse(&text)
        .map(|(config, _)| config)
        .map_err(|error| {
            format!(
                "{} has a problem, so nothing was written: {}. Fix it first.",
                path.display(),
                error.message
            )
        })
}
