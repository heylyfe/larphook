//! `larphook-cli`: inspect an installation, manage packages and create
//! developer templates. Every file-changing command validates its target path
//! and refuses to write outside the LarpHook folder.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

mod doctor;
mod install;
mod ls;
mod mock;
mod package_state;
mod run;
mod toggle;
mod trust;

use clap::{Parser, Subcommand};
use larphook_core::paths::{Layout, validate_mod_id};
use larphook_packages::resolver::Candidate;
use larphook_packages::{
    ArchiveLimits, Installer, ModManifest, ModType, SigningKey, TrustStore, VerifyingKey,
    sign_archive, sign_folder, verify_path,
};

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
    /// Print the last lines of the newest log and the older log files.
    Logs {
        /// How many lines of the newest log to print.
        #[arg(long, default_value_t = 50)]
        tail: usize,
    },
    /// Run mods headlessly, with the null backends and a fast clock. No game.
    Run {
        /// Load only this mod id.
        #[arg(long)]
        r#mod: Option<String>,
        /// How many seconds of fast mod time to run.
        #[arg(long, default_value_t = 10)]
        seconds: u64,
        /// Fire this event after the mods load.
        #[arg(long)]
        event: Option<String>,
        /// JSON payload for --event.
        #[arg(long)]
        payload: Option<String>,
        /// Touch this file mid-run to prove hot reload.
        #[arg(long)]
        reload: Option<PathBuf>,
        /// Load this mod with a stand-in native plugin that panics.
        #[arg(long)]
        simulate_panic: Option<String>,
    },
    /// Run one or more mod folders against a stand-in game and print what they did.
    Mock {
        /// The mod folders, each of which holds `mod.toml`. Give several to run
        /// them together in one session.
        #[arg(required = true, value_name = "FOLDER")]
        folders: Vec<PathBuf>,
        /// How many frames to run. Overrides `--seconds`.
        #[arg(long)]
        frames: Option<u64>,
        /// Seconds of fake mod time to run. Default 3.
        #[arg(long)]
        seconds: Option<u64>,
        /// Fake time one frame adds, in milliseconds. Default 16.
        #[arg(long, default_value_t = crate::mock::DEFAULT_STEP_MS)]
        step_ms: u64,
        /// Where storage and config live. Defaults to `<folder>/.larphook-mock`,
        /// so a second run sees what the first wrote.
        #[arg(long)]
        state: Option<PathBuf>,
        /// One prompt answer per line, used in order.
        #[arg(long)]
        answers: Option<PathBuf>,
        /// World values: `weather = "rain"` and a `[player]` table.
        #[arg(long)]
        values: Option<PathBuf>,
        /// Input script: one `<frame> <event> ...` line per key or mouse event.
        #[arg(long)]
        input: Option<PathBuf>,
        /// Also write the printed log to this file.
        #[arg(long)]
        log: Option<PathBuf>,
        /// Write every recorded call to this file, not only the first frames.
        #[arg(long)]
        frames_log: Option<PathBuf>,
        /// Fire this framework event after the mod loads.
        #[arg(long)]
        event: Option<String>,
    },
    /// Install a .larpmod package, after the checks `ls` shows.
    Install {
        /// The package file to install.
        file: PathBuf,
        /// Answer the signature question with yes, for scripts.
        #[arg(long)]
        yes: bool,
        /// Install an older version over a newer one.
        #[arg(long)]
        force: bool,
    },
    /// Turn one installed mod off, in the loader config. Its files stay.
    Disable {
        /// The mod id to turn off.
        id: String,
    },
    /// Turn a mod back on.
    Enable {
        /// The mod id to turn on.
        id: String,
    },
    /// Remove an installed mod folder and its storage folder.
    Uninstall {
        /// The mod id to remove.
        id: String,
    },
    /// Write a ready Lua mod from a template. Never overwrites a file.
    New {
        /// The mod id, for example `com.example.hud`.
        id: String,
        /// The folder to create the package folder in.
        #[arg(long, default_value = ".")]
        dir: PathBuf,
    },
    #[command(subcommand)]
    Mods(ModsCommand),
    /// Read and change the keys the loader trusts.
    #[command(subcommand)]
    Trust(TrustCommand),
    #[command(subcommand)]
    Create(CreateCommand),
    /// Show every package, its signature and permissions, and why it would not load.
    Ls {
        /// The Larp folder that contains `mods`. Defaults to `--root`.
        #[arg(value_name = "ROOT")]
        path: Option<PathBuf>,
        /// Print JSON with a fixed shape, for scripts.
        #[arg(long)]
        json: bool,
    },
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
    /// Ask a running game to reload a Lua mod (needs hot_reload = true).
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
enum TrustCommand {
    /// Show each trusted key with its fingerprint and the day it was added.
    List {
        /// Print JSON with a fixed shape, for scripts.
        #[arg(long)]
        json: bool,
    },
    /// Trust one key, from a public key file or from hex or base64 text.
    Add {
        /// A public key file, 64 hex characters, or base64 text of 32 bytes.
        key: String,
        /// Create the trust store without asking, for scripts.
        #[arg(long)]
        yes: bool,
    },
    /// Stop trusting one key, by fingerprint.
    Remove {
        /// The fingerprint, or its start, as `trust list` prints it.
        fingerprint: String,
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
        Command::Logs { tail } => logs(&layout, tail),
        Command::Run {
            r#mod,
            seconds,
            event,
            payload,
            reload,
            simulate_panic,
        } => {
            return run::run(
                &cli.root,
                run::RunOptions {
                    only: r#mod,
                    seconds,
                    event,
                    payload,
                    reload,
                    simulate_panic,
                },
            );
        }
        Command::Mock {
            folders,
            frames,
            seconds,
            step_ms,
            state,
            answers,
            values,
            input,
            log,
            frames_log,
            event,
        } => {
            return mock::run(mock::MockOptions {
                folders,
                frames,
                seconds,
                step_ms,
                state,
                answers,
                values,
                input,
                log,
                frames_log,
                event,
            });
        }
        Command::Ls { path, json } => {
            return ls::run(ls::Options {
                root: path.unwrap_or_else(|| cli.root.clone()),
                json,
            });
        }
        Command::Disable { id } => toggle::disable(&cli.root, &id).map_err(Into::into),
        Command::Enable { id } => toggle::enable(&cli.root, &id).map_err(Into::into),
        Command::Install { file, yes, force } => install::install(install::InstallOptions {
            root: cli.root.clone(),
            file,
            yes,
            force,
        })
        .map_err(Into::into),
        Command::Uninstall { id } => install::uninstall(&cli.root, &id).map_err(Into::into),
        Command::Trust(command) => match command {
            TrustCommand::List { json } => trust::list(&cli.root, json).map_err(Into::into),
            TrustCommand::Add { key, yes } => trust::add(trust::AddOptions {
                root: cli.root.clone(),
                key,
                yes,
            })
            .map_err(Into::into),
            TrustCommand::Remove { fingerprint } => {
                trust::remove(&cli.root, &fingerprint).map_err(Into::into)
            }
        },
        Command::New { id, dir } => new_mod(&layout, &id, &dir),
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
    let report = doctor::examine(layout, show_capabilities);
    report.print(show_capabilities);
    if report.failures() == 0 {
        ExitCode::SUCCESS
    } else {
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

/// Print the newest log's last lines and the paths of the older rotated files.
/// Read only: nothing is opened for writing.
fn logs(layout: &Layout, tail: usize) -> Result<(), Box<dyn std::error::Error>> {
    let newest = layout.log_path();
    if !newest.is_file() {
        return Err(format!(
            "{} is missing: start LarpCity once so LarpHook writes its log, or pass --root with the Larp folder that holds mods\\LarpHook\\logs.",
            newest.display()
        )
        .into());
    }
    let text = fs::read_to_string(&newest)?;
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let start = lines.len().saturating_sub(tail);
    println!(
        "{} ({} lines, {} bytes)",
        newest.display(),
        lines.len(),
        text.len()
    );
    for line in &lines[start..] {
        println!("{line}");
    }
    let mut older = Vec::new();
    for index in 1..=32u32 {
        let path = rotation_path(&newest, index);
        if !path.is_file() {
            continue;
        }
        let size = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        older.push((path, size));
    }
    if older.is_empty() {
        println!("\nno older log files");
    } else {
        println!("\nolder log files, newest first:");
        for (path, size) in older {
            println!("  {} ({size} bytes)", path.display());
        }
    }
    Ok(())
}

fn rotation_path(path: &Path, index: u32) -> PathBuf {
    PathBuf::from(format!("{}.{index}", path.display()))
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
            if store.add(&key, &label, &trust::today()) {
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
            println!("reload requested for {id}; needs hot_reload = true in compatibility.toml");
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

/// Write one file and refuse to replace an existing one.
fn write_new(path: &Path, content: &str) -> Result<(), Box<dyn std::error::Error>> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("{}: {error} (no file is overwritten)", path.display()))?;
    file.write_all(content.as_bytes())?;
    Ok(())
}

/// Scaffold a Lua mod that loads, runs and unloads with no edits, so
/// `mods pack` and `mods sign` work on it as it is. An id that is taken, an
/// invalid id and a folder with files in it are refused, and no file is ever
/// overwritten.
fn new_mod(layout: &Layout, id: &str, dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    validate_mod_id(id)?;
    let (candidates, _) = scan_packages(layout);
    if candidates
        .iter()
        .any(|candidate| candidate.manifest.id() == id)
    {
        return Err(format!(
            "{id} is already installed in {}: pick another id, or remove that folder first",
            layout.packages_dir().display()
        )
        .into());
    }
    let target = dir.join(id);
    if target.exists() {
        if !target.is_dir() {
            return Err(format!(
                "{} is a file, not a folder: pick another --dir",
                target.display()
            )
            .into());
        }
        if fs::read_dir(&target)?.next().is_some() {
            return Err(format!(
                "{} is not empty: use a new folder so that no file is overwritten",
                target.display()
            )
            .into());
        }
    }
    fs::create_dir_all(&target)?;
    write_new(&target.join("mod.toml"), &lua_manifest(id))?;
    write_new(
        &target.join("main.lua"),
        &LUA_TEMPLATE.replace("__ID__", id),
    )?;
    write_new(&target.join("README.md"), &lua_readme(id))?;
    println!("created {id} at {}", target.display());
    println!("  mod.toml, main.lua and README.md are ready; no file was overwritten");
    println!("  next: larphook-cli mods validate {}", target.display());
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
            fs::write(user_dir.join("README.md"), lua_readme(&name))?;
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
version = "0.1.0"
author = "Your name"
description = "A LarpHook mod"
type = "lua"
entry = "main.lua"
[compatibility]
larphook = ">=0.3.0, <1.0.0"
[permissions]
storage = true
input = false
ui = false
network = false
assets = false
audio = false
"ui.prompts" = false
"#
    )
}

fn lua_readme(id: &str) -> String {
    format!(
        r#"# {id}

A LarpHook Lua mod: one event handler, one timer and a clean unload in
`main.lua`. Copy this folder into `Larp/mods/LarpHook/packages/`.

## Tests

- `larphook-cli mods validate .` checks the manifest and the entry file.
- `larphook-cli mods pack .` builds a `.larpmod`, and `larphook-cli mods sign`
  adds a signature to it.
- With `hot_reload = true` in `Larp/mods/LarpHook/compatibility.toml`, saving
  `main.lua` reloads the mod. `larphook-cli logs --tail 50` shows the log.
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
-- One event handler, one timer and a clean unload.
--
-- Set hot_reload = true in compatibility.toml, then save this file: the runtime
-- unloads the mod and loads it again once the writes stop.

local ticks = 0

Larp.Events.on("framework.ready", function()
    Larp.Storage.set("loaded", "yes")
    Larp.Log.info("__ID__ is ready (Lua API " .. tostring(Larp.API_VERSION) .. ")")
end)

Larp.Timer.every(5000, function()
    ticks = ticks + 1
    Larp.Log.info("__ID__ tick " .. ticks)
end)

Larp.OnUnload(function()
    Larp.Storage.set("ticks", tostring(ticks))
    Larp.Log.info("__ID__ unloaded after " .. ticks .. " tick(s)")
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
mod tests;
