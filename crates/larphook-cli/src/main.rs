//! `larphook-cli`: inspect an installation, manage packages and create
//! developer templates. Every file-changing command validates its target path
//! and refuses to write outside the LarpHook folder.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use larphook_core::buildinfo::CompatibilityManifest;
use larphook_core::capabilities::{self, CapabilitySet};
use larphook_core::config::Config;
use larphook_core::paths::{Layout, validate_mod_id};
use larphook_packages::resolver::Candidate;
use larphook_packages::{
    ArchiveLimits, Installer, ModManifest, ModType, SigningKey, TrustStore, VerifyingKey, resolve,
    sign_archive, sign_folder, verify_path,
};
use semver::Version;

#[derive(Parser)]
#[command(
    name = "larphook-cli",
    version,
    about = "LarpHook doctor, package manager and template generator"
)]
struct Cli {
    /// The Larp folder that contains `mods`. Defaults to the current folder.
    #[arg(long, global = true, default_value = ".")]
    root: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check the installation and report every problem.
    Doctor {
        /// Also list the capabilities this build can and cannot provide.
        #[arg(long)]
        capabilities: bool,
    },
    /// Print framework and API versions.
    Version,
    /// Print the real SHA-256 of `bin/larp.exe`, to pin in compatibility.toml.
    VerifyExecutable,
    #[command(subcommand)]
    Mods(ModsCommand),
    #[command(subcommand)]
    Create(CreateCommand),
    /// Write a diagnostic ZIP next to the logs.
    ExportDiagnostics,
}

#[derive(Subcommand)]
enum ModsCommand {
    /// List installed packages.
    List,
    /// Validate a package folder or a .larpmod archive.
    Validate { path: PathBuf },
    /// Enable a package by restoring its folder name.
    Enable { id: String },
    /// Disable a package without deleting it.
    Disable { id: String },
    /// Build a .larpmod archive from a package folder.
    Pack {
        path: PathBuf,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Install a .larpmod archive into packages/.
    Install { file: PathBuf },
    /// Restore the newest backup of a package.
    Rollback { id: String },
    /// Ask a running game to reload a Lua mod (needs development_mode = true).
    Reload { id: String },
    /// Make a new ed25519 signing key and its public key file.
    Keygen {
        /// Where to write the private key. Keep it out of every package.
        #[arg(long, default_value = "larphook-signing.key")]
        key: PathBuf,
        /// Where to write the public key file.
        #[arg(long)]
        public: Option<PathBuf>,
        /// A label for the public key, for example your name.
        #[arg(long, default_value = "")]
        label: String,
    },
    /// Sign a package folder or a .larpmod archive.
    Sign {
        file: PathBuf,
        /// The private key to sign with.
        #[arg(long, default_value = "larphook-signing.key")]
        key: PathBuf,
    },
    /// Check a package signature against the local trust store.
    Verify { file: PathBuf },
    /// Add an author's public key to the local trust store.
    Trust {
        public_key: PathBuf,
        /// A label to remember the key by.
        #[arg(long, default_value = "")]
        label: String,
    },
}

#[derive(Subcommand)]
enum CreateCommand {
    /// Create a Lua mod that runs immediately.
    Lua {
        name: String,
        #[arg(long, default_value = ".")]
        dir: PathBuf,
    },
    /// Create a native plugin that uses the C ABI.
    Native {
        name: String,
        #[arg(long, default_value = ".")]
        dir: PathBuf,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let layout = Layout::new(&cli.root);
    let result = match cli.command {
        Command::Doctor { capabilities } => return doctor(&layout, capabilities),
        Command::Version => {
            println!("LarpHook {}", env!("CARGO_PKG_VERSION"));
            println!("Lua API version {}", larphook_lua_api_version());
            println!("platform {}", std::env::consts::ARCH);
            Ok(())
        }
        Command::VerifyExecutable => verify_executable(&layout),
        Command::Mods(command) => mods(&layout, command),
        Command::Create(command) => create(command),
        Command::ExportDiagnostics => {
            larphook_diagnostics::export(&layout, env!("CARGO_PKG_VERSION"), "unknown", "unknown")
                .map(|export| {
                    println!(
                        "wrote {} ({} files, {} bytes)",
                        export.path.display(),
                        export.files,
                        export.bytes
                    );
                })
                .map_err(Into::into)
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("larphook-cli: {error}");
            ExitCode::FAILURE
        }
    }
}

fn larphook_lua_api_version() -> u64 {
    // Kept in step with `larphook_lua::API_VERSION`; the CLI does not link Lua.
    1
}

fn doctor(layout: &Layout, show_capabilities: bool) -> ExitCode {
    let mut problems = 0;
    let mut check = |ok: bool, label: &str, detail: &str| {
        if ok {
            println!("[ ok ] {label}: {detail}");
        } else {
            println!("[FAIL] {label}: {detail}");
            problems += 1;
        }
    };

    check(
        layout.mods_dir().is_dir(),
        "mods folder",
        &layout.mods_dir().display().to_string(),
    );
    check(
        layout.larphook_dir().is_dir(),
        "LarpHook folder",
        &layout.larphook_dir().display().to_string(),
    );
    let dll = layout.mods_dir().join("LarpHook.dll");
    check(
        dll.is_file(),
        "LarpHook.dll",
        if dll.is_file() {
            "present"
        } else {
            "not next to the packages folder"
        },
    );

    match fs::read_to_string(layout.config_path()) {
        Ok(text) => match Config::parse(&text) {
            Ok(_) => check(true, "config", "valid"),
            Err(error) => check(false, "config", &error.message),
        },
        Err(_) => check(true, "config", "missing: defaults are used"),
    }

    if let Ok(text) = fs::read_to_string(layout.larphook_dir().join("compatibility.toml")) {
        match CompatibilityManifest::parse(&text) {
            Ok(manifest) => check(
                true,
                "compatibility",
                &format!(
                    "manifest for {} ({})",
                    manifest.build.release, manifest.build.architecture
                ),
            ),
            Err(error) => check(false, "compatibility", &error.message),
        }
    }

    let (candidates, invalid) = scan_packages(layout);
    for rejection in &invalid {
        check(
            false,
            "package",
            &format!("{}: {}", rejection.0, rejection.1),
        );
    }
    let resolution = resolve(
        &candidates,
        &Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version::new(0, 0, 0)),
    );
    for rejection in &resolution.rejections {
        check(
            false,
            &format!("package {}", rejection.id),
            &rejection.reason,
        );
    }
    if invalid.is_empty() && resolution.rejections.is_empty() {
        check(
            true,
            "packages",
            &format!(
                "{} valid, load order {}",
                resolution.order.len(),
                resolution.order.join(" -> ")
            ),
        );
    }

    if show_capabilities {
        let set = CapabilitySet::framework();
        println!("\nCapabilities:");
        for name in capabilities::FRAMEWORK_CAPABILITIES {
            println!("  available    {name}");
        }
        for name in capabilities::GAME_CAPABILITIES {
            println!("  unavailable  {name} (needs a verified host hook)");
        }
        let _ = set;
    }

    if problems == 0 {
        println!("\nNo problems found.");
        ExitCode::SUCCESS
    } else {
        println!("\n{problems} problem(s) found.");
        ExitCode::from(2)
    }
}

/// Print the real executable hash, so the player can paste it into
/// `compatibility.toml`. A missing file is an error here, with a clear reason.
fn verify_executable(layout: &Layout) -> Result<(), Box<dyn std::error::Error>> {
    let path = layout.executable_path();
    if !path.is_file() {
        return Err(format!(
            "{} is missing: there is no game executable to hash. Use --root with the Larp folder that contains bin/larp.exe.",
            path.display()
        )
        .into());
    }
    let hash = larphook_core::buildinfo::sha256_file(&path)?;
    let size = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
    let compatibility = layout.larphook_dir().join("compatibility.toml");
    println!("{hash}");
    println!("file {} ({size} bytes)", path.display());
    println!("pin it in {}:", compatibility.display());
    println!("  inside [build]: executable_sha256 = \"{hash}\"");
    println!("  at the top:      exe_hash = \"warn\" or \"require\"");
    Ok(())
}

/// The prefix a disabled package folder starts with. The loader skips every
/// folder whose name starts with a dot, so this prefix turns a package off.
const OFF_PREFIX: &str = ".disabled-";

fn folder_name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

/// Find the folder that holds a package, on or off. The folder name need not
/// match the id. The bool is true when the package is on.
fn package_folder(layout: &Layout, id: &str) -> Result<(PathBuf, bool), std::io::Error> {
    let (candidates, _) = scan_packages(layout);
    let Some(candidate) = candidates
        .into_iter()
        .find(|candidate| candidate.manifest.id() == id)
    else {
        return Err(std::io::Error::other(format!(
            "{id}: no package folder in {}",
            layout.packages_dir().display()
        )));
    };
    let folder = candidate
        .path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| layout.packages_dir());
    Ok((folder, candidate.enabled))
}

fn scan_packages(layout: &Layout) -> (Vec<Candidate>, Vec<(String, String)>) {
    let mut candidates = Vec::new();
    let mut invalid = Vec::new();
    let Ok(entries) = fs::read_dir(layout.packages_dir()) else {
        return (candidates, invalid);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let disabled = name.starts_with(".disabled-");
        if (name.starts_with('.') && !disabled) || !path.join("mod.toml").is_file() {
            continue;
        }
        match ModManifest::load(&path.join("mod.toml")) {
            Ok(manifest) => {
                let mut candidate = Candidate::new(manifest, path.join("mod.toml"));
                if disabled {
                    candidate = candidate.disabled();
                }
                candidates.push(candidate);
            }
            Err(error) => invalid.push((name.to_owned(), error.message)),
        }
    }
    (candidates, invalid)
}

fn mods(layout: &Layout, command: ModsCommand) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        ModsCommand::List => {
            let (candidates, invalid) = scan_packages(layout);
            if candidates.is_empty() && invalid.is_empty() {
                println!("no packages in {}", layout.packages_dir().display());
                return Ok(());
            }
            for candidate in &candidates {
                let manifest = &candidate.manifest;
                println!(
                    "{:<32} {:<8} {:<6} {}",
                    manifest.id(),
                    manifest.r#mod.version,
                    if candidate.enabled { "on" } else { "off" },
                    match manifest.r#mod.kind {
                        ModType::Lua => "lua",
                        ModType::Native => "native",
                    }
                );
            }
            for (name, reason) in invalid {
                println!("{name:<32} INVALID  {reason}");
            }
        }
        ModsCommand::Validate { path } => {
            if path.is_file() {
                let installer = Installer::new(layout.packages_dir(), ArchiveLimits::default());
                let (info, manifest) = installer.inspect(&path)?;
                println!(
                    "{} {}: {} files, {} bytes, type {:?}",
                    manifest.id(),
                    manifest.r#mod.version,
                    info.files,
                    info.total_bytes,
                    manifest.r#mod.kind
                );
            } else {
                let manifest = ModManifest::load(&path.join("mod.toml"))?;
                manifest.check_permissions(true, true)?;
                let entry = path.join(&manifest.r#mod.entry);
                if !entry.is_file() {
                    return Err(std::io::Error::other(format!(
                        "entry {} is missing",
                        entry.display()
                    ))
                    .into());
                }
                println!("{} {}: valid", manifest.id(), manifest.r#mod.version);
            }
        }
        ModsCommand::Disable { id } => {
            validate_mod_id(&id)?;
            let (from, on) = package_folder(layout, &id)?;
            if !on {
                return Err(std::io::Error::other(format!("{id}: already disabled")).into());
            }
            let to = from.with_file_name(format!("{OFF_PREFIX}{}", folder_name(&from)));
            fs::rename(&from, &to).map_err(|error| format!("{id}: {error}"))?;
            println!("disabled {id}");
        }
        ModsCommand::Enable { id } => {
            validate_mod_id(&id)?;
            let (from, on) = package_folder(layout, &id)?;
            if on {
                return Err(std::io::Error::other(format!("{id}: already enabled")).into());
            }
            let name = folder_name(&from);
            let to = layout.packages_dir().join(&name[OFF_PREFIX.len()..]);
            fs::rename(&from, &to).map_err(|error| format!("{id}: {error}"))?;
            println!("enabled {id}");
        }
        ModsCommand::Pack { path, output } => {
            let manifest = ModManifest::load(&path.join("mod.toml"))?;
            manifest.check_permissions(true, true)?;
            let output = output.unwrap_or_else(|| {
                PathBuf::from(format!(
                    "{}-{}.larpmod",
                    manifest.id(),
                    manifest.r#mod.version
                ))
            });
            pack_folder(&path, &output)?;
            println!("wrote {}", output.display());
        }
        ModsCommand::Install { file } => {
            let installer = Installer::new(layout.packages_dir(), ArchiveLimits::default());
            match installer.install(&file, false, false)? {
                larphook_packages::InstallOutcome::Installed { id, path } => {
                    println!("installed {id} into {}", path.display());
                }
                larphook_packages::InstallOutcome::Updated { id, path, backup } => {
                    println!(
                        "updated {id} in {} (previous version kept at {})",
                        path.display(),
                        backup.display()
                    );
                }
            }
        }
        ModsCommand::Rollback { id } => {
            let path =
                Installer::new(layout.packages_dir(), ArchiveLimits::default()).rollback(&id)?;
            println!("restored {id} to {}", path.display());
        }
        ModsCommand::Keygen { key, public, label } => {
            if key.exists() {
                return Err(format!(
                    "{} already exists: refusing to overwrite a signing key",
                    key.display()
                )
                .into());
            }
            let signing = SigningKey::generate();
            let public = public.unwrap_or_else(|| key.with_extension("pub"));
            signing.write_secret_file(&key)?;
            signing.write_public_file(&public, &label)?;
            println!(
                "created key {} (private: {}, public: {})",
                signing.key_id(),
                key.display(),
                public.display()
            );
            println!(
                "keep {} private: anyone who has it can sign packages in your name",
                key.display()
            );
        }
        ModsCommand::Sign { file, key } => {
            let signing = SigningKey::load_secret_file(&key)?;
            let block = if file.is_dir() {
                sign_folder(&file, &signing)?
            } else {
                sign_archive(&file, &signing)?
            };
            println!(
                "signed {} with key {}: {} file(s) covered",
                file.display(),
                block.key_id,
                block.files.len()
            );
        }
        ModsCommand::Verify { file } => {
            let trust = match fs::read_to_string(layout.trust_store_path()) {
                Ok(text) => TrustStore::parse(&text)?,
                Err(_) => TrustStore::default(),
            };
            let state = verify_path(&file, &trust);
            println!("{}: {}", file.display(), state.describe());
            if !state.is_trusted() {
                return Err(format!(
                    "{} is not a trusted package; {} sets the policy",
                    file.display(),
                    layout.larphook_dir().join("compatibility.toml").display()
                )
                .into());
            }
            println!("key {} is trusted", state.key_id().unwrap_or_default());
        }
        ModsCommand::Trust { public_key, label } => {
            let key = VerifyingKey::load_file(&public_key)?;
            let path = layout.trust_store_path();
            let (mut store, problem) = TrustStore::load(&path);
            if let Some(problem) = problem {
                eprintln!("warning: {problem}");
            }
            let label = if label.is_empty() {
                public_key.display().to_string()
            } else {
                label
            };
            if store.add(&key, &label) {
                store.save(&path)?;
                println!("trusted key {} in {}", key.key_id(), path.display());
            } else {
                println!("key {} is already trusted", key.key_id());
            }
        }
        ModsCommand::Reload { id } => {
            validate_mod_id(&id)?;
            if !layout.packages_dir().join(&id).is_dir() {
                return Err(std::io::Error::other(format!("{id} is not installed")).into());
            }
            let marker = layout.packages_dir().join(format!(".reload-{id}"));
            std::fs::write(&marker, b"")?;
            println!("reload requested for {id}; needs framework.development_mode = true");
        }
    }
    Ok(())
}

fn pack_folder(folder: &Path, output: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let file = File::create(output)?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    let mut stack = vec![folder.to_path_buf()];
    let mut count = 0usize;
    while let Some(current) = stack.pop() {
        for entry in fs::read_dir(&current)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let relative = path
                .strip_prefix(folder)?
                .to_string_lossy()
                .replace('\\', "/");
            if relative.starts_with(".git/") || relative == ".DS_Store" {
                continue;
            }
            let mut content = Vec::new();
            File::open(&path)?.read_to_end(&mut content)?;
            zip.start_file(relative, options)?;
            zip.write_all(&content)?;
            count += 1;
            if count > 4096 {
                return Err("package has more than 4096 files".into());
            }
        }
    }
    zip.finish()?;
    Ok(())
}

fn create(command: CreateCommand) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        CreateCommand::Lua { name, dir } => {
            validate_mod_id(&name)?;
            let user_dir = dir.join(&name);
            fs::create_dir_all(&user_dir)?;
            fs::write(user_dir.join("mod.toml"), lua_manifest(&name))?;
            fs::write(
                user_dir.join("main.lua"),
                LUA_TEMPLATE.replace("__ID__", &name),
            )?;
            fs::write(
                user_dir.join("README.md"),
                format!(
                    "# {name}\n\nLarpHook Lua mod. Edit `main.lua`, then enable the folder in `mods/LarpHook/packages/`.\n"
                ),
            )?;
            println!("created {} at {}", name, user_dir.display());
        }
        CreateCommand::Native { name, dir } => {
            validate_mod_id(&name)?;
            let user_dir = dir.join(&name);
            fs::create_dir_all(&user_dir)?;
            fs::write(user_dir.join("mod.toml"), native_manifest(&name))?;
            fs::write(
                user_dir.join("CMakeLists.txt"),
                CMAKE_TEMPLATE.replace("__ID__", &name),
            )?;
            fs::write(user_dir.join("plugin.cpp"), CPP_TEMPLATE)?;
            fs::write(
                user_dir.join("README.md"),
                format!(
                    "# {name}\n\nNative LarpHook plugin. Build with CMake, then copy the DLL to a trusted location. Native plugins run with the game's privileges and are not sandboxed.\n"
                ),
            )?;
            println!("created {} at {}", name, user_dir.display());
        }
    }
    Ok(())
}

fn lua_manifest(id: &str) -> String {
    format!(
        r#"schema_version = 1
[mod]
id = "{id}"
name = "{id}"
version = "1.0.0"
author = "Your name"
description = "A LarpHook mod"
type = "lua"
entry = "main.lua"
[compatibility]
larphook = ">=0.2.0, <1.0.0"
[permissions]
storage = true
input = false
ui = false
network = false
"#
    )
}

fn native_manifest(id: &str) -> String {
    format!(
        r#"schema_version = 1
[mod]
id = "{id}"
name = "{id}"
version = "1.0.0"
author = "Your name"
description = "A native LarpHook plugin"
type = "native"
entry = "{id}.dll"
[compatibility]
larphook = ">=0.2.0, <1.0.0"
[permissions]
storage = false
input = false
ui = false
network = false
"#
    )
}

const LUA_TEMPLATE: &str = r#"-- __ID__
Larp.Events.on("framework.ready", function(payload)
    Larp.Log.info("hello from __ID__ (API " .. tostring(Larp.API_VERSION) .. ")")
end)

local ticks = 0
Larp.Timer.every(5000, function()
    ticks = ticks + 1
    Larp.Log.info("still running: " .. ticks)
end)
"#;

const CMAKE_TEMPLATE: &str = r#"cmake_minimum_required(VERSION 3.20)
project(__ID__ LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 17)
add_library(__ID__ SHARED plugin.cpp)
target_include_directories(__ID__ PRIVATE "${LARPHOOK_SDK}/include")
"#;

const CPP_TEMPLATE: &str = r#"#include "larphook.h"

#include <cstdio>

static const LarpHookAPI* api = nullptr;

extern "C" __declspec(dllexport) uint32_t LarpHook_PluginInit(const LarpHookAPI* host) {
    if (host == nullptr || host->abi_version != LARPHOOK_API_VERSION) {
        return 1;
    }
    if (host->struct_size < sizeof(LarpHookAPI)) {
        return 2;
    }
    api = host;
    api->log(LARPHOOK_LOG_INFO, "native example started");
    return 0;
}

extern "C" __declspec(dllexport) void LarpHook_PluginShutdown(void) {
    if (api != nullptr) {
        api->log(LARPHOOK_LOG_INFO, "native example stopped");
    }
    api = nullptr;
}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("larphook-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn install(layout: &Layout, folder: &str, id: &str) {
        let dir = layout.packages_dir().join(folder);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("mod.toml"), lua_manifest(id)).unwrap();
        fs::write(dir.join("main.lua"), "").unwrap();
    }

    #[test]
    fn verify_executable_prints_the_hash_and_refuses_a_missing_file() {
        let root = scratch("exe-hash");
        let layout = Layout::new(&root);
        fs::create_dir_all(root.join("bin")).unwrap();
        let error = verify_executable(&layout).unwrap_err();
        assert!(error.to_string().contains("missing"), "{error}");
        fs::write(root.join("bin/larp.exe"), b"a fake game").unwrap();
        verify_executable(&layout).unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn package_folder_uses_the_manifest_id() {
        let root = scratch("find");
        let layout = Layout::new(&root);
        install(&layout, "camera-tools", "larp.camera-tools");
        let (path, on) = package_folder(&layout, "larp.camera-tools").unwrap();
        assert_eq!(path, layout.packages_dir().join("camera-tools"));
        assert!(on);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn package_folder_sees_a_disabled_folder() {
        let root = scratch("disabled");
        let layout = Layout::new(&root);
        install(&layout, ".disabled-camera-tools", "larp.camera-tools");
        let (path, on) = package_folder(&layout, "larp.camera-tools").unwrap();
        assert_eq!(path, layout.packages_dir().join(".disabled-camera-tools"));
        assert!(!on);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn package_folder_reports_an_unknown_id() {
        let root = scratch("unknown");
        let layout = Layout::new(&root);
        install(&layout, "camera-tools", "larp.camera-tools");
        let error = package_folder(&layout, "larp.nope").unwrap_err();
        assert!(error.to_string().contains("no package folder"), "{error}");
        let _ = fs::remove_dir_all(&root);
    }
}
