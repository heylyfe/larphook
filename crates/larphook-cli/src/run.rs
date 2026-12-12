//! `larphook-cli run`: a headless host for mod folders.
//!
//! It uses the real package loader and the null backends, so a mod runs the
//! way it does in the game, minus the game. Mod time comes from a fast clock:
//! [`STEP_MS`] of mod time per step, and the steps run back to back, so a five
//! second timer fires many times in a moment. The wall clock is never read for
//! mod time, and the log timestamps are dropped, so two identical runs print
//! the same lines in the same order.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use larphook_core::abi::LarpHookApiV1;
use larphook_core::buildinfo::BuildInfo;
use larphook_core::capabilities::CapabilitySet;
use larphook_core::config::Config;
use larphook_core::paths::{Layout, safe_join, validate_mod_id};
use larphook_events::Event;
use larphook_host::{DetachedHost, NativePlugin, NativePluginLoader};
use larphook_packages::ModManifest;
use larphook_runtime::{Runtime, StartOptions, Startup, VERSION};
use serde_json::Value;

/// Mod time added by one step. [`Runtime::tick`] takes the time from the
/// caller, so this step is the only clock a mod sees.
const STEP_MS: u64 = 100;

/// How many steps the reload probe waits for the 300 ms debounce, ten
/// milliseconds of real time apart, before it gives up.
const RELOAD_WAIT_MS: u64 = 10;
const RELOAD_WAIT_STEPS: u64 = 150;

pub struct RunOptions {
    /// Load only this mod id.
    pub only: Option<String>,
    /// How many seconds of mod time to run.
    pub seconds: u64,
    /// Fire this framework event after the mods load.
    pub event: Option<String>,
    /// JSON payload for the event.
    pub payload: Option<String>,
    /// Touch this file mid-run, to prove hot reload works.
    pub reload: Option<PathBuf>,
    /// Load this mod with a stand-in native plugin that panics.
    pub simulate_panic: Option<String>,
}

/// One mod folder and the copy the runtime loads.
struct Copy {
    id: String,
    source: PathBuf,
    package: PathBuf,
}

pub fn run(root: &Path, options: RunOptions) -> ExitCode {
    match execute(root, options) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("larphook-cli: {message}");
            ExitCode::from(1)
        }
    }
}

fn execute(root: &Path, options: RunOptions) -> Result<ExitCode, String> {
    let payload = match (&options.event, &options.payload) {
        (Some(_), Some(text)) => Some(
            serde_json::from_str::<Value>(text)
                .map_err(|error| format!("--payload is not JSON: {error}"))?,
        ),
        (None, Some(_)) => return Err("--payload needs --event".to_owned()),
        _ => None,
    };
    let sources = select_sources(root, options.only.as_deref())?;

    // The runtime writes a session file, a log and storage. It reads all of
    // them from a layout, so the mods are copied into a fresh one and the
    // author's folder is never touched by the framework.
    let temp = tempfile::TempDir::new()
        .map_err(|error| format!("could not make a temporary folder: {error}"))?;
    let layout = Layout::new(temp.path());
    layout.ensure_dirs().map_err(|error| error.message)?;
    write_dev_config(&layout, options.reload.is_some())?;
    let copies = copy_sources(&layout, &sources)?;

    let panic_entry = match &options.simulate_panic {
        Some(id) => Some(panic_entry(&layout, &copies, id)?),
        None => None,
    };

    println!("larphook-cli run {VERSION}: headless host, no game, null backends");
    println!(
        "clock: fast. mod time is not the wall clock: one step is {STEP_MS} ms of mod time and the steps run back to back."
    );
    println!("root: {}", root.display());

    let host = Arc::new(DetachedHost::new(build_info()));
    let loader = StandInLoader { panic_entry };
    let startup = match catch_unwind(AssertUnwindSafe(|| {
        Runtime::start_with_loader(
            layout.clone(),
            host,
            StartOptions::default(),
            Box::new(loader),
        )
    })) {
        Ok(Ok(startup)) => startup,
        Ok(Err(error)) => return Err(format!("the runtime did not start: {}", error.message)),
        Err(_) => {
            println!("panic: caught while the runtime started");
            return Ok(ExitCode::from(3));
        }
    };
    let Startup::Running(mut runtime) = startup else {
        return Err("framework.enabled = false: nothing to run".to_owned());
    };

    let mut tail = LogTail::new(layout.log_path(), temp.path().display().to_string());
    let mut printed: Vec<String> = Vec::new();
    drain(&mut tail, &mut printed);

    if let Some(name) = &options.event {
        let payload = payload.clone().unwrap_or(Value::Null);
        println!("event {name} {payload}");
        if let Err(error) = runtime
            .bus()
            .dispatch(Event::with_payload(name.clone(), payload))
        {
            println!("event {name} was refused: {}", error.message);
        }
    }

    // Mod time. Nothing here reads the wall clock, so the same command gives
    // the same lines.
    let steps = options.seconds.saturating_mul(1000) / STEP_MS;
    let mut now = 0u64;
    let mut panicked = false;
    for _ in 0..steps {
        now += STEP_MS;
        if catch_unwind(AssertUnwindSafe(|| runtime.tick(now))).is_err() {
            println!("panic: caught while a mod ran");
            panicked = true;
            break;
        }
        drain(&mut tail, &mut printed);
    }

    let mut reloads = count(&printed, "reloaded");
    if let Some(file) = &options.reload {
        touch_for_reload(file, &copies)?;
        println!("reload: touched {}", file.display());
        let mut waited = 0;
        while waited < RELOAD_WAIT_STEPS {
            std::thread::sleep(Duration::from_millis(RELOAD_WAIT_MS));
            if catch_unwind(AssertUnwindSafe(|| runtime.tick(now))).is_err() {
                println!("panic: caught while a mod ran");
                panicked = true;
                break;
            }
            drain(&mut tail, &mut printed);
            reloads = count(&printed, "reloaded");
            if reloads > 0 {
                break;
            }
            waited += 1;
        }
        if reloads == 0 {
            println!("reload: no reload was seen, so hot reload could not be proven");
        }
    }

    let loaded: Vec<String> = runtime.report().loaded.clone();
    let refused: Vec<String> = runtime
        .report()
        .rejected
        .iter()
        .map(|rejection| rejection.reason.clone())
        .collect();
    if catch_unwind(AssertUnwindSafe(|| runtime.shutdown())).is_err() {
        println!("panic: caught during shutdown");
        panicked = true;
    }
    drain(&mut tail, &mut printed);
    for id in &loaded {
        println!("unload {id}");
    }

    let script_failed = printed.iter().any(|line| line.contains("[ERROR] [lua]"))
        || refused
            .iter()
            .any(|reason| reason.contains("stopped at load"));
    let plugin_panicked = panicked
        || refused
            .iter()
            .any(|reason| reason.contains("panicked during"))
        || printed.iter().any(|line| line.contains("panicked during"));
    let code = if plugin_panicked {
        3
    } else if script_failed {
        2
    } else if !refused.is_empty() {
        1
    } else {
        0
    };
    println!(
        "run finished: {} loaded, {} refused, {} lua error(s), {} reload(s)",
        loaded.len(),
        refused.len(),
        u32::from(script_failed),
        reloads
    );
    println!("exit {code}: {}", describe(code));
    Ok(ExitCode::from(code))
}

fn describe(code: u8) -> &'static str {
    match code {
        0 => "clean",
        1 => "a mod was refused",
        2 => "a Lua error",
        _ => "a panic was caught",
    }
}

fn count(lines: &[String], needle: &str) -> usize {
    lines.iter().filter(|line| line.contains(needle)).count()
}

fn build_info() -> BuildInfo {
    BuildInfo {
        release: "dev".to_owned(),
        architecture: std::env::consts::ARCH.to_owned(),
        executable_sha256: "0".repeat(64),
        executable_size: 0,
        larphook_version: VERSION.to_owned(),
        adapter_version: VERSION.to_owned(),
        capabilities: CapabilitySet::framework(),
    }
}

/// A dev config: native packages are allowed, so a native mod reaches the
/// loader and a refusal says why. Nothing here is written to the author's
/// folder.
fn write_dev_config(layout: &Layout, hot_reload: bool) -> Result<(), String> {
    let mut config = Config::default();
    config.security.allow_native_packages = true;
    config
        .save_atomic(&layout.config_path())
        .map_err(|error| error.message)?;
    let compatibility = format!(
        "schema_version = 1\n\
         signature = \"off\"\n\
         exe_hash = \"off\"\n\
         hot_reload = {hot_reload}\n\
         [build]\n\
         release = \"dev\"\n\
         architecture = \"{}\"\n\
         adapter_version = \"{VERSION}\"\n",
        std::env::consts::ARCH
    );
    fs::write(
        layout.larphook_dir().join("compatibility.toml"),
        compatibility,
    )
    .map_err(|error| format!("could not write compatibility.toml: {error}"))
}

/// Accept a mod folder, a folder of mod folders, or a Larp folder. `only`
/// narrows the set to one id.
fn select_sources(root: &Path, only: Option<&str>) -> Result<Vec<PathBuf>, String> {
    let mut sources = if root.join("mod.toml").is_file() {
        vec![root.to_path_buf()]
    } else {
        let packages = root.join("mods").join("LarpHook").join("packages");
        let folder = if packages.is_dir() {
            packages
        } else {
            root.to_path_buf()
        };
        let mut found = Vec::new();
        let entries = fs::read_dir(&folder).map_err(|error| {
            format!(
                "{} cannot be read ({}): --root must be a mod folder, a folder of mods, or a Larp folder with mods/LarpHook/packages",
                folder.display(),
                error
            )
        })?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path.join("mod.toml").is_file() {
                found.push(path);
            }
        }
        found.sort();
        found
    };
    if sources.is_empty() {
        return Err(format!(
            "no mod.toml in {}: --root must be a mod folder, a folder of mods, or a Larp folder with mods/LarpHook/packages",
            root.display()
        ));
    }
    if let Some(only) = only {
        validate_mod_id(only).map_err(|error| error.message)?;
        sources.retain(|source| id_of(source) == only);
        if sources.is_empty() {
            return Err(format!("no mod with the id {only} in {}", root.display()));
        }
    }
    Ok(sources)
}

/// The id in `mod.toml`, or the folder name when the manifest cannot be read,
/// so a broken package still reaches the loader and gets a readable refusal.
fn id_of(folder: &Path) -> String {
    ModManifest::load(&folder.join("mod.toml"))
        .map(|manifest| manifest.id().to_owned())
        .unwrap_or_else(|_| {
            folder
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .to_owned()
        })
}

fn copy_sources(layout: &Layout, sources: &[PathBuf]) -> Result<Vec<Copy>, String> {
    let mut copies = Vec::new();
    for source in sources {
        let id = id_of(source);
        let package = layout.packages_dir().join(&id);
        copy_tree(source, &package)
            .map_err(|error| format!("could not copy {}: {error}", source.display()))?;
        copies.push(Copy {
            id,
            source: source.clone(),
            package,
        });
    }
    Ok(copies)
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        let text = name.to_string_lossy();
        if text == ".git" || text == "target" {
            continue;
        }
        let path = entry.path();
        let target = to.join(&name);
        if path.is_dir() {
            copy_tree(&path, &target)?;
        } else if path
            .extension()
            .is_none_or(|extension| extension != "larpmod")
        {
            fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

/// The entry path of the mod that `--simulate-panic` names, so the stand-in
/// loader can answer for exactly that package.
fn panic_entry(layout: &Layout, copies: &[Copy], id: &str) -> Result<PathBuf, String> {
    validate_mod_id(id).map_err(|error| error.message)?;
    let Some(copy) = copies.iter().find(|copy| copy.id == id) else {
        return Err(format!(
            "--simulate-panic {id}: no mod with that id was loaded"
        ));
    };
    let manifest = ModManifest::load(&copy.package.join("mod.toml"))
        .map_err(|error| format!("--simulate-panic {id}: {}", error.message))?;
    safe_join(&copy.package, &manifest.r#mod.entry)
        .map_err(|error| format!("--simulate-panic {id}: {}", error.message))
        .and_then(|entry| {
            if entry.is_file() {
                Ok(entry)
            } else {
                Err(format!(
                    "--simulate-panic {id}: {} is missing",
                    entry
                        .display()
                        .to_string()
                        .replace(layout.root().to_string_lossy().as_ref(), ".")
                ))
            }
        })
}

/// Loads the stand-in plugin for `--simulate-panic` and refuses every other
/// native package: a headless host cannot load a real DLL.
struct StandInLoader {
    panic_entry: Option<PathBuf>,
}

impl NativePluginLoader for StandInLoader {
    fn open(&self, path: &Path) -> Result<Box<dyn NativePlugin>, String> {
        if self.panic_entry.as_deref() == Some(path) {
            return Ok(Box::new(PanicPlugin));
        }
        Err("`run` does not load native plugins; use the game for a native mod, or --simulate-panic <id> to test the panic guard".to_owned())
    }
}

/// A plugin that panics in init, so the guard and exit code 3 can be checked
/// on any platform.
struct PanicPlugin;

impl NativePlugin for PanicPlugin {
    fn init(&mut self, _api: &LarpHookApiV1) -> Result<(), String> {
        panic!("simulated panic from --simulate-panic");
    }

    fn shutdown(&mut self) {}
}

/// Write the file back with the same bytes, in the author's folder and in the
/// copy the runtime watches, so the watcher sees one change and the file
/// content stays as it was.
fn touch_for_reload(file: &Path, copies: &[Copy]) -> Result<(), String> {
    let relative = copies.iter().find_map(|copy| {
        file.strip_prefix(&copy.source)
            .ok()
            .map(|rest| (copy, rest.to_path_buf()))
    });
    let Some((copy, relative)) = relative else {
        return Err(format!(
            "--reload {}: the file is not inside a mod folder that run loaded",
            file.display()
        ));
    };
    let bytes = fs::read(file).map_err(|error| format!("--reload {}: {error}", file.display()))?;
    fs::write(file, &bytes).map_err(|error| format!("--reload {}: {error}", file.display()))?;
    let mirror = copy.package.join(relative);
    fs::write(&mirror, &bytes)
        .map_err(|error| format!("--reload {}: {error}", mirror.display()))?;
    Ok(())
}

/// New complete lines from the runtime log, without the wall-clock timestamp,
/// with the temporary folder replaced by `.` and with framework chatter that
/// names no mod dropped.
struct LogTail {
    path: PathBuf,
    offset: u64,
    pending: String,
    temporary: String,
}

impl LogTail {
    fn new(path: PathBuf, temporary: String) -> Self {
        Self {
            path,
            offset: 0,
            pending: String::new(),
            temporary,
        }
    }

    fn poll(&mut self) -> Vec<String> {
        let Ok(mut file) = File::open(&self.path) else {
            return Vec::new();
        };
        if file.seek(SeekFrom::Start(self.offset)).is_err() {
            return Vec::new();
        }
        let mut text = String::new();
        if file.read_to_string(&mut text).is_err() {
            return Vec::new();
        }
        self.offset += text.len() as u64;
        self.pending.push_str(&text);
        let mut lines = Vec::new();
        while let Some(index) = self.pending.find('\n') {
            let line: String = self.pending.drain(..index + 1).collect();
            if let Some(line) = self.clean(line.trim_end()) {
                lines.push(line);
            }
        }
        lines
    }

    fn clean(&self, line: &str) -> Option<String> {
        let without_time = match line.strip_prefix('[') {
            Some(rest) => match rest.find("] ") {
                Some(index) => &rest[index + 2..],
                None => line,
            },
            None => line,
        };
        let line = without_time.replace(&self.temporary, ".");
        keep(&line).then_some(line)
    }
}

/// Keep a mod's lines and every error. A framework line with no mod id is
/// dropped, so a temporary folder path never reaches the output.
fn keep(line: &str) -> bool {
    if line.contains("[ERROR]") {
        return true;
    }
    line.splitn(3, ']')
        .nth(2)
        .is_some_and(|rest| rest.starts_with(" ["))
}

fn drain(tail: &mut LogTail, printed: &mut Vec<String>) {
    for line in tail.poll() {
        println!("{line}");
        printed.push(line);
    }
}
