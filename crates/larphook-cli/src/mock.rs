//! `larphook-cli mock`: run one mod folder against a stand-in game.
//!
//! The stand-in is a host, not the game. It records every draw, sound, prompt,
//! world read and storage write a mod makes, answers prompts from a script of
//! answers, and moves a fake clock forward in one jump so a timer due in ten
//! seconds fires at once. Storage, config and assets are real files on disk, so
//! a second run sees what the first wrote.
//!
//! Noise is kept out of the log: no wall-clock time, no temporary path, and a
//! fixed order, so two identical runs print the same lines.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use larphook_core::buildinfo::BuildInfo;
use larphook_core::capabilities::{self, CapabilitySet};
use larphook_core::config::Config;
use larphook_core::error::{ErrorCode, LarpError, LarpResult};
use larphook_core::paths::{Layout, safe_join, validate_mod_id};
use larphook_events::Event;
use larphook_host::audio::{AudioHandle, AudioHost, AudioRequest};
use larphook_host::draw::DrawHost;
use larphook_host::ui::{PromptHandle, PromptSpec, RegisteredPrompt, UiHost};
use larphook_host::world::{PlayerView, WorldHost};
use larphook_host::{DetachedHost, UnsupportedLoader};
use larphook_packages::ModManifest;
use larphook_runtime::{Runtime, ScriptBackends, StartOptions, Startup, VERSION};

/// The folder the stand-in keeps storage, config and the copied mod in. It
/// sits inside the mod folder, so a second run finds it, and the copy skips it.
pub const STATE_DIR: &str = ".larphook-mock";

pub struct MockOptions {
    /// The folder with `mod.toml`.
    pub folder: PathBuf,
    /// Seconds of fake mod time to run. One jump, so due timers fire once.
    pub seconds: u64,
    /// Where storage and config live. Defaults to `<folder>/.larphook-mock`.
    pub state: Option<PathBuf>,
    /// One answer per line, used for prompts in order.
    pub answers: Option<PathBuf>,
    /// World values: `weather = "rain"` and a `[player]` table.
    pub values: Option<PathBuf>,
    /// Also write the log here.
    pub log: Option<PathBuf>,
    /// Fire this event after the mod loads.
    pub event: Option<String>,
}

/// What one mock run printed and where it stopped.
pub struct MockReport {
    pub lines: Vec<String>,
    pub code: u8,
}

/// The calls a mod made, in order, and the counters the summary needs.
struct MockGame {
    lines: Mutex<Vec<String>>,
    answers: Mutex<VecDeque<String>>,
    values: BTreeMap<String, String>,
    player: Option<PlayerView>,
    prompts: Mutex<BTreeMap<u64, PromptSpec>>,
    activated: Mutex<Vec<PromptHandle>>,
    next_prompt: AtomicU64,
    next_sound: AtomicU64,
    master_volume: Mutex<f32>,
    draws: AtomicU64,
    sounds: AtomicU64,
    answers_used: AtomicU64,
}

impl MockGame {
    fn new(
        answers: Vec<String>,
        values: BTreeMap<String, String>,
        player: Option<PlayerView>,
    ) -> Self {
        Self {
            lines: Mutex::new(Vec::new()),
            answers: Mutex::new(answers.into()),
            values,
            player,
            prompts: Mutex::new(BTreeMap::new()),
            activated: Mutex::new(Vec::new()),
            next_prompt: AtomicU64::new(1),
            next_sound: AtomicU64::new(1),
            master_volume: Mutex::new(1.0),
            draws: AtomicU64::new(0),
            sounds: AtomicU64::new(0),
            answers_used: AtomicU64::new(0),
        }
    }

    fn record(&self, line: String) {
        self.lines.lock().expect("mock lock").push(line);
    }

    fn lines(&self) -> Vec<String> {
        self.lines.lock().expect("mock lock").clone()
    }
}

impl DrawHost for MockGame {
    fn text(&self, text: String, x: f32, y: f32, size: f32) -> LarpResult<()> {
        larphook_host::draw::check_text(&text, x, y, size)?;
        self.draws.fetch_add(1, Ordering::SeqCst);
        self.record(format!("draw.text \"{text}\" x={x} y={y} size={size}"));
        Ok(())
    }

    fn rect(&self, x: f32, y: f32, width: f32, height: f32) -> LarpResult<()> {
        larphook_host::draw::check_rect(x, y, width, height)?;
        self.draws.fetch_add(1, Ordering::SeqCst);
        self.record(format!(
            "draw.rect x={x} y={y} width={width} height={height}"
        ));
        Ok(())
    }

    fn clear(&self) -> LarpResult<()> {
        self.draws.fetch_add(1, Ordering::SeqCst);
        self.record("draw.clear".to_owned());
        Ok(())
    }
}

impl AudioHost for MockGame {
    fn play(&self, request: AudioRequest) -> LarpResult<AudioHandle> {
        let handle = self.next_sound.fetch_add(1, Ordering::SeqCst);
        self.sounds.fetch_add(1, Ordering::SeqCst);
        self.record(format!(
            "audio.play \"{}\" volume={}",
            request.name, request.volume
        ));
        Ok(AudioHandle(handle))
    }

    fn stop(&self, handle: AudioHandle) -> LarpResult<()> {
        self.record(format!("audio.stop handle={}", handle.0));
        Ok(())
    }

    fn set_master_volume(&self, volume: f32) -> LarpResult<()> {
        *self.master_volume.lock().expect("mock lock") = volume;
        self.record(format!("audio.volume volume={volume}"));
        Ok(())
    }

    fn master_volume(&self) -> f32 {
        *self.master_volume.lock().expect("mock lock")
    }
}

impl UiHost for MockGame {
    fn add_prompt(&self, spec: PromptSpec) -> LarpResult<PromptHandle> {
        let id = self.next_prompt.fetch_add(1, Ordering::SeqCst);
        self.record(format!(
            "prompt.add id={id} label=\"{}\" distance={}",
            spec.label, spec.distance
        ));
        self.prompts.lock().expect("mock lock").insert(id, spec);
        if let Some(answer) = self.answers.lock().expect("mock lock").pop_front() {
            self.answers_used.fetch_add(1, Ordering::SeqCst);
            self.record(format!("prompt.answer id={id} with=\"{answer}\""));
            self.activated
                .lock()
                .expect("mock lock")
                .push(PromptHandle(id));
        }
        Ok(PromptHandle(id))
    }

    fn remove_prompt(&self, handle: PromptHandle) -> LarpResult<()> {
        if self
            .prompts
            .lock()
            .expect("mock lock")
            .remove(&handle.0)
            .is_none()
        {
            return Err(LarpError::new(
                ErrorCode::InvalidHandle,
                format!("no prompt is registered with handle {}", handle.0),
            ));
        }
        self.activated
            .lock()
            .expect("mock lock")
            .retain(|queued| *queued != handle);
        self.record(format!("prompt.remove id={}", handle.0));
        Ok(())
    }

    fn prompts(&self) -> Vec<RegisteredPrompt> {
        self.prompts
            .lock()
            .expect("mock lock")
            .iter()
            .map(|(id, spec)| RegisteredPrompt {
                handle: PromptHandle(*id),
                spec: spec.clone(),
            })
            .collect()
    }

    fn take_activated(&self) -> Vec<PromptHandle> {
        std::mem::take(&mut self.activated.lock().expect("mock lock"))
    }
}

impl WorldHost for MockGame {
    fn player(&self) -> LarpResult<PlayerView> {
        self.record("world.player".to_owned());
        self.player.ok_or_else(|| {
            LarpError::new(
                ErrorCode::Unsupported,
                "the mock has no player: pass --values with a [player] table",
            )
        })
    }

    fn value(&self, name: &str) -> LarpResult<String> {
        self.record(format!("world.get \"{name}\""));
        self.values.get(name).cloned().ok_or_else(|| {
            LarpError::new(
                ErrorCode::Unsupported,
                format!("the mock has no world value {name}: add it to --values"),
            )
        })
    }
}

fn describe(code: u8) -> &'static str {
    match code {
        0 => "clean",
        1 => "a mod was refused",
        2 => "a Lua error",
        _ => "a panic was caught",
    }
}

fn build_info() -> BuildInfo {
    BuildInfo {
        release: "mock".to_owned(),
        architecture: std::env::consts::ARCH.to_owned(),
        executable_sha256: "0".repeat(64),
        executable_size: 0,
        larphook_version: VERSION.to_owned(),
        adapter_version: VERSION.to_owned(),
        capabilities: CapabilitySet::framework(),
    }
}

fn read_lines(path: &Path) -> Result<Vec<String>, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    Ok(text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect())
}

/// `weather = "rain"` and a `[player]` table with x, y, z and heading.
fn read_values(path: &Path) -> Result<(BTreeMap<String, String>, Option<PlayerView>), String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    let table: toml::Table = toml::from_str(&text)
        .map_err(|error| format!("{} is not valid TOML: {error}", path.display()))?;
    let mut values = BTreeMap::new();
    for (key, value) in &table {
        if key == "player" {
            continue;
        }
        match value {
            toml::Value::String(text) => {
                values.insert(key.clone(), text.clone());
            }
            toml::Value::Integer(number) => {
                values.insert(key.clone(), number.to_string());
            }
            toml::Value::Boolean(flag) => {
                values.insert(key.clone(), flag.to_string());
            }
            toml::Value::Float(number) => {
                values.insert(key.clone(), number.to_string());
            }
            _ => {
                return Err(format!(
                    "{}: {key} must be text or a number",
                    path.display()
                ));
            }
        }
    }
    let player = table
        .get("player")
        .and_then(|value| value.as_table())
        .map(|player| {
            let read = |name: &str| {
                player
                    .get(name)
                    .and_then(|value| {
                        value
                            .as_float()
                            .or_else(|| value.as_integer().map(|n| n as f64))
                    })
                    .unwrap_or(0.0) as f32
            };
            PlayerView {
                position: [read("x"), read("y"), read("z")],
                heading: read("heading"),
            }
        });
    Ok((values, player))
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        let text = name.to_string_lossy();
        if text == ".git" || text == "target" || text == STATE_DIR {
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

/// A config for the stand-in: native plugins and network access are off, so a
/// mod that asks for either is refused at load with a clear reason.
fn write_config(layout: &Layout) -> Result<(), String> {
    let mut config = Config::default();
    config.security.allow_native_packages = false;
    config.security.allow_network_access = false;
    config
        .save_atomic(&layout.config_path())
        .map_err(|error| error.message)
}

/// Run one mod folder against the stand-in game. Prints the log and returns a
/// report, so a test can check every line.
pub fn execute(options: &MockOptions) -> Result<MockReport, String> {
    let folder = &options.folder;
    if !folder.join("mod.toml").is_file() {
        return Err(format!(
            "{} has no mod.toml: pass the folder of one mod",
            folder.display()
        ));
    }
    let manifest = ModManifest::load(&folder.join("mod.toml"))
        .map_err(|error| format!("{}: {}", folder.display(), error.message))?;
    let id = manifest.id().to_owned();
    validate_mod_id(&id).map_err(|error| error.message)?;

    let answers = match &options.answers {
        Some(path) => read_lines(path)?,
        None => Vec::new(),
    };
    let (values, player) = match &options.values {
        Some(path) => read_values(path)?,
        None => (BTreeMap::new(), None),
    };

    let state = options
        .state
        .clone()
        .unwrap_or_else(|| folder.join(STATE_DIR));
    let layout = Layout::new(&state);
    layout.ensure_dirs().map_err(|error| error.message)?;
    write_config(&layout)?;
    let package = layout.packages_dir().join(&id);
    copy_tree(folder, &package)
        .map_err(|error| format!("could not copy {}: {error}", folder.display()))?;
    let entry = safe_join(&package, &manifest.r#mod.entry)
        .map_err(|error| format!("{}: {}", folder.display(), error.message))?;
    if !entry.is_file() {
        return Err(format!(
            "{} has no entry {}: check [mod].entry in mod.toml",
            folder.display(),
            manifest.r#mod.entry
        ));
    }

    let game = Arc::new(MockGame::new(answers, values, player));
    let mut capabilities = CapabilitySet::framework();
    capabilities.insert(capabilities::names::AUDIO);
    capabilities.insert(capabilities::names::UI_PROMPTS);
    let host = Arc::new(DetachedHost::with_capabilities(build_info(), capabilities));
    let backends = ScriptBackends {
        audio: Some(Arc::clone(&game) as Arc<dyn AudioHost>),
        ui: Some(Arc::clone(&game) as Arc<dyn UiHost>),
        draw: Some(Arc::clone(&game) as Arc<dyn DrawHost>),
        world: Some(Arc::clone(&game) as Arc<dyn WorldHost>),
    };

    let mut out: Vec<String> = Vec::new();
    out.push(format!(
        "larphook-cli mock {VERSION}: stand-in game, no game data"
    ));
    out.push(format!("mod: {id} from {}", folder.display()));
    out.push(format!("state: {}", state.display()));
    out.push(format!(
        "clock: {} ms of mod time in one jump",
        options.seconds.saturating_mul(1000)
    ));

    let startup = match catch_unwind(AssertUnwindSafe(|| {
        Runtime::start_with_backends(
            layout.clone(),
            host,
            StartOptions::default(),
            Box::new(UnsupportedLoader),
            backends,
        )
    })) {
        Ok(Ok(startup)) => startup,
        Ok(Err(error)) => return Err(format!("the runtime did not start: {}", error.message)),
        Err(_) => {
            out.push("panic: caught while the runtime started".to_owned());
            return Ok(finish(out, &game, 0, 0, 3));
        }
    };
    let Startup::Running(mut runtime) = startup else {
        return Err("framework.enabled = false: nothing to run".to_owned());
    };

    if let Some(name) = &options.event {
        let _ = runtime
            .bus()
            .dispatch(Event::with_payload(name.clone(), serde_json::Value::Null));
    }

    // One jump of the fake clock: a timer due inside it fires once, not on
    // every step. A panic inside a callback is caught, never printed raw.
    let mut panicked = false;
    if catch_unwind(AssertUnwindSafe(|| runtime.tick(0))).is_err() {
        panicked = true;
    }
    if !panicked
        && catch_unwind(AssertUnwindSafe(|| {
            runtime.tick(options.seconds.saturating_mul(1000))
        }))
        .is_err()
    {
        panicked = true;
    }
    let fired = runtime.fired_timers();
    let loaded = runtime.report().loaded.clone();
    let refused: Vec<String> = runtime
        .report()
        .rejected
        .iter()
        .map(|rejection| rejection.reason.clone())
        .collect();
    if catch_unwind(AssertUnwindSafe(|| runtime.shutdown())).is_err() {
        panicked = true;
    }

    let log_text = fs::read_to_string(layout.log_path()).unwrap_or_default();
    let errors = log_text
        .lines()
        .filter(|line| line.contains("[ERROR]"))
        .count() as u32
        + u32::from(panicked);
    let code = if panicked {
        3
    } else if errors > 0 {
        2
    } else if !refused.is_empty() || loaded.is_empty() {
        1
    } else {
        0
    };

    out.extend(
        game.lines()
            .iter()
            .enumerate()
            .map(|(index, line)| format!("{:02} {line}", index + 1)),
    );
    if !refused.is_empty() {
        out.push("refused:".to_owned());
        out.extend(refused.iter().map(|reason| format!("  {reason}")));
    }
    if !log_text.trim().is_empty() {
        out.push("mod log:".to_owned());
        out.extend(
            log_text
                .lines()
                .filter(|line| !line.trim().is_empty())
                .map(|line| format!("  {}", strip_time(line))),
        );
    }
    Ok(finish(out, &game, fired, errors, code))
}

fn finish(out: Vec<String>, game: &MockGame, fired: u64, errors: u32, code: u8) -> MockReport {
    let draws = game.draws.load(Ordering::SeqCst);
    let sounds = game.sounds.load(Ordering::SeqCst);
    let answered = game.answers_used.load(Ordering::SeqCst);
    let mut lines = out;
    let summary = format!(
        "summary: {draws} draws, {sounds} sound(s), {answered} prompt(s) answered, {fired} timer(s) fired, {errors} error(s)"
    );
    lines.push(summary);
    lines.push(format!("exit {code}: {}", describe(code)));
    MockReport { lines, code }
}

/// Drop the wall-clock stamp so two runs print the same text.
fn strip_time(line: &str) -> &str {
    match line.strip_prefix('[') {
        Some(rest) => match rest.find("] ") {
            Some(index) => &rest[index + 2..],
            None => line,
        },
        None => line,
    }
}

/// `larphook-cli mock`: print the log, write it when asked, and return the
/// exit code.
pub fn run(options: MockOptions) -> ExitCode {
    let log_path = options.log.clone();
    let report = match execute(&options) {
        Ok(report) => report,
        Err(message) => {
            eprintln!("larphook-cli: {message}");
            return ExitCode::from(1);
        }
    };
    for line in &report.lines {
        println!("{line}");
    }
    if let Some(path) = log_path
        && let Err(error) = fs::write(&path, report.lines.join("\n") + "\n")
    {
        eprintln!("larphook-cli: could not write {}: {error}", path.display());
        return ExitCode::from(1);
    }
    ExitCode::from(report.code)
}
