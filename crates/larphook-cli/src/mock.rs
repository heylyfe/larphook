//! `larphook-cli mock`: run one mod folder against a stand-in game.
//!
//! The stand-in is a host, not the game. It records every draw, sound, prompt,
//! input read, world read and storage write a mod makes, answers prompts from a
//! script, and runs a frame loop on a fake clock while feeding key and mouse
//! lines to the mod. Storage, config and assets are real files on disk, so a
//! second run sees what the first wrote.
//!
//! Noise is kept out of the log: no wall-clock time, no temporary path, and a
//! fixed order, so two identical runs print the same lines. The screen shows
//! the first frames only; `--frames-log` keeps every line.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use larphook_core::buildinfo::BuildInfo;
use larphook_core::capabilities::{self, CapabilitySet};
use larphook_core::config::Config;
use larphook_core::error::{ErrorCode, LarpError, LarpResult};
use larphook_core::paths::{Layout, safe_join, validate_mod_id};
use larphook_events::Event;
use larphook_host::audio::{AudioHandle, AudioHost, AudioRequest};
use larphook_host::clock::ClockHost;
use larphook_host::draw::DrawHost;
use larphook_host::input::{InputHost, check_key};
use larphook_host::ui::{PromptHandle, PromptSpec, RegisteredPrompt, UiHost};
use larphook_host::world::{PlayerView, WorldHost};
use larphook_host::{DetachedHost, UnsupportedLoader};
use larphook_packages::ModManifest;
use larphook_runtime::{Runtime, ScriptBackends, StartOptions, Startup, VERSION};

/// The folder the stand-in keeps storage, config and the copied mod in. It
/// sits inside the mod folder, so a second run finds it, and the copy skips it.
pub const STATE_DIR: &str = ".larphook-mock";
/// Fake time one frame adds, in milliseconds.
pub const DEFAULT_STEP_MS: u64 = 16;
/// Seconds of fake time the mock runs when the caller gives no frames.
pub const DEFAULT_SECONDS: u64 = 3;
/// Most frames one run may ask for.
pub const MAX_FRAMES: u64 = 100_000;
/// Frames whose calls the screen shows in full.
pub const SCREEN_FRAMES: u64 = 5;
/// Mod log lines the screen shows before it says the rest are in the file.
const SCREEN_MOD_LOG: usize = 20;

pub struct MockOptions {
    /// The folder with `mod.toml`.
    pub folder: PathBuf,
    /// How many frames to run. `None` means `--seconds`.
    pub frames: Option<u64>,
    /// Seconds of fake mod time, used when `frames` is `None`.
    pub seconds: Option<u64>,
    /// Fake time one frame adds, in milliseconds.
    pub step_ms: u64,
    /// Where storage and config live. Defaults to `<folder>/.larphook-mock`.
    pub state: Option<PathBuf>,
    /// One answer per line, used for prompts in order.
    pub answers: Option<PathBuf>,
    /// World values: `weather = "rain"` and a `[player]` table.
    pub values: Option<PathBuf>,
    /// Input script: one `<frame> <event> ...` line per event.
    pub input: Option<PathBuf>,
    /// Also write the printed log here.
    pub log: Option<PathBuf>,
    /// Write every recorded call here, not only the first frames.
    pub frames_log: Option<PathBuf>,
    /// Fire this event after the mod loads.
    pub event: Option<String>,
}

/// What one mock run printed and where it stopped.
pub struct MockReport {
    /// The lines the screen shows.
    pub lines: Vec<String>,
    /// Every recorded call, without the per-frame cap.
    pub full: Vec<String>,
    pub code: u8,
}

/// The fake clock the frame loop moves.
struct FakeClock {
    ms: AtomicU64,
}

impl ClockHost for FakeClock {
    fn now_ms(&self) -> u64 {
        self.ms.load(Ordering::SeqCst)
    }
}

/// One line of the input script.
#[derive(Debug, Clone, PartialEq)]
enum InputEvent {
    KeyDown(String),
    KeyUp(String),
    MouseMove(f32, f32),
    Click { button: String, x: f32, y: f32 },
    Choose(String),
}

/// The input script, grouped by frame.
struct InputScript {
    events: BTreeMap<u64, Vec<InputEvent>>,
    lines: usize,
}

/// The calls a mod made, in order, and the counters the summary needs.
struct MockGame {
    /// Every recorded line, in order.
    lines: Mutex<Vec<String>>,
    /// The lines the screen shows: the first frames only.
    screen: Mutex<Vec<String>>,
    answers: Mutex<VecDeque<String>>,
    values: BTreeMap<String, String>,
    player: Option<PlayerView>,
    prompts: Mutex<BTreeMap<u64, PromptSpec>>,
    activated: Mutex<Vec<PromptHandle>>,
    /// Prompts that already have an answer.
    answered: Mutex<BTreeSet<u64>>,
    next_prompt: AtomicU64,
    next_sound: AtomicU64,
    master_volume: Mutex<f32>,
    draws: AtomicU64,
    sounds: AtomicU64,
    answers_used: AtomicU64,
    events: AtomicU64,
    /// The frame the calls belong to. Frame 0 is the load.
    frame: AtomicU64,
    /// True between the start and the end of one frame.
    in_frame: AtomicBool,
    /// Calls that broke the frame rule, for example a draw at load.
    violations: AtomicU64,
    /// The last violation, for the message the run prints.
    violation: Mutex<Option<String>>,
    down: Mutex<BTreeSet<String>>,
    mouse: Mutex<(f32, f32)>,
    /// Keys a `mouse.click` line pressed, released after its frame.
    one_frame: Mutex<Vec<String>>,
}

impl MockGame {
    fn new(
        answers: Vec<String>,
        values: BTreeMap<String, String>,
        player: Option<PlayerView>,
    ) -> Self {
        Self {
            lines: Mutex::new(Vec::new()),
            screen: Mutex::new(Vec::new()),
            answers: Mutex::new(answers.into()),
            values,
            player,
            prompts: Mutex::new(BTreeMap::new()),
            activated: Mutex::new(Vec::new()),
            answered: Mutex::new(BTreeSet::new()),
            next_prompt: AtomicU64::new(1),
            next_sound: AtomicU64::new(1),
            master_volume: Mutex::new(1.0),
            draws: AtomicU64::new(0),
            sounds: AtomicU64::new(0),
            answers_used: AtomicU64::new(0),
            events: AtomicU64::new(0),
            frame: AtomicU64::new(0),
            in_frame: AtomicBool::new(false),
            violations: AtomicU64::new(0),
            violation: Mutex::new(None),
            down: Mutex::new(BTreeSet::new()),
            mouse: Mutex::new((0.0, 0.0)),
            one_frame: Mutex::new(Vec::new()),
        }
    }

    fn record(&self, line: String) {
        let frame = self.frame.load(Ordering::SeqCst);
        let text = format!("f{frame:04} {line}");
        if frame <= SCREEN_FRAMES {
            self.screen.lock().expect("mock lock").push(text.clone());
        }
        self.lines.lock().expect("mock lock").push(text);
    }

    fn set_frame(&self, frame: u64) {
        self.frame.store(frame, Ordering::SeqCst);
    }

    fn begin_frame(&self) {
        self.in_frame.store(true, Ordering::SeqCst);
    }

    fn end_frame(&self) {
        self.in_frame.store(false, Ordering::SeqCst);
    }

    /// Release the buttons a `mouse.click` line pressed, so a click lasts one
    /// frame and a `key.down` line lasts until its `key.up`.
    fn release_clicks(&self) {
        let pressed: Vec<String> = std::mem::take(&mut *self.one_frame.lock().expect("mock lock"));
        let mut down = self.down.lock().expect("mock lock");
        for key in pressed {
            down.remove(&key);
        }
    }

    fn lines(&self) -> Vec<String> {
        self.lines.lock().expect("mock lock").clone()
    }

    fn screen(&self) -> Vec<String> {
        self.screen.lock().expect("mock lock").clone()
    }

    fn violations(&self) -> u64 {
        self.violations.load(Ordering::SeqCst)
    }

    fn take_violation(&self) -> Option<String> {
        self.violation.lock().expect("mock lock").take()
    }

    /// Refuse a call that cannot happen inside a frame.
    fn outside_frame(&self, call: &str) -> LarpError {
        let message =
            "draw calls must come from Larp.OnFrame: the stand-in draws inside a frame only"
                .to_owned();
        self.violations.fetch_add(1, Ordering::SeqCst);
        self.record(format!("{call} refused reason=outside_a_frame"));
        let mut slot = self.violation.lock().expect("mock lock");
        if slot.is_none() {
            *slot = Some(message.clone());
        }
        LarpError::new(ErrorCode::Unsupported, message)
    }

    /// Feed the input lines that belong to `frame`. Each line is recorded, so
    /// the log shows what the mod was told.
    fn apply_input(&self, frame: u64, script: &InputScript) -> Result<(), String> {
        let Some(list) = script.events.get(&frame) else {
            return Ok(());
        };
        for event in list {
            match event {
                InputEvent::KeyDown(key) => {
                    self.down.lock().expect("mock lock").insert(key.clone());
                    self.record(format!("input.key.down key={key}"));
                }
                InputEvent::KeyUp(key) => {
                    self.down.lock().expect("mock lock").remove(key);
                    self.record(format!("input.key.up key={key}"));
                }
                InputEvent::MouseMove(x, y) => {
                    *self.mouse.lock().expect("mock lock") = (*x, *y);
                    self.record(format!("input.mouse.move x={x} y={y}"));
                }
                InputEvent::Click { button, x, y } => {
                    *self.mouse.lock().expect("mock lock") = (*x, *y);
                    let key = format!("mouse.{button}");
                    self.down.lock().expect("mock lock").insert(key.clone());
                    self.one_frame.lock().expect("mock lock").push(key);
                    self.record(format!("input.mouse.click button={button} x={x} y={y}"));
                }
                InputEvent::Choose(answer) => {
                    let target = {
                        let prompts = self.prompts.lock().expect("mock lock");
                        let answered = self.answered.lock().expect("mock lock");
                        prompts.keys().find(|id| !answered.contains(id)).copied()
                    };
                    let Some(id) = target else {
                        return Err(format!(
                            "frame {frame}: prompt.choose with no prompt waiting for an answer"
                        ));
                    };
                    self.answered.lock().expect("mock lock").insert(id);
                    self.answers_used.fetch_add(1, Ordering::SeqCst);
                    self.record(format!("input.prompt.choose id={id} with=\"{answer}\""));
                    self.activated
                        .lock()
                        .expect("mock lock")
                        .push(PromptHandle(id));
                }
            }
            self.events.fetch_add(1, Ordering::SeqCst);
        }
        Ok(())
    }
}

impl DrawHost for MockGame {
    fn text(&self, text: String, x: f32, y: f32, size: f32) -> LarpResult<()> {
        larphook_host::draw::check_text(&text, x, y, size)?;
        if !self.in_frame.load(Ordering::SeqCst) {
            return Err(
                self.outside_frame(&format!("draw.text \"{text}\" x={x} y={y} size={size}"))
            );
        }
        self.draws.fetch_add(1, Ordering::SeqCst);
        self.record(format!("draw.text \"{text}\" x={x} y={y} size={size}"));
        Ok(())
    }

    fn rect(&self, x: f32, y: f32, width: f32, height: f32) -> LarpResult<()> {
        larphook_host::draw::check_rect(x, y, width, height)?;
        if !self.in_frame.load(Ordering::SeqCst) {
            return Err(self.outside_frame(&format!(
                "draw.rect x={x} y={y} width={width} height={height}"
            )));
        }
        self.draws.fetch_add(1, Ordering::SeqCst);
        self.record(format!(
            "draw.rect x={x} y={y} width={width} height={height}"
        ));
        Ok(())
    }

    fn clear(&self) -> LarpResult<()> {
        if !self.in_frame.load(Ordering::SeqCst) {
            return Err(self.outside_frame("draw.clear"));
        }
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
            self.answered.lock().expect("mock lock").insert(id);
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

impl InputHost for MockGame {
    fn is_down(&self, name: &str) -> LarpResult<bool> {
        check_key(name)?;
        self.record(format!("input.isDown \"{name}\""));
        Ok(self.down.lock().expect("mock lock").contains(name))
    }

    fn mouse(&self) -> LarpResult<(f32, f32)> {
        self.record("input.mouse".to_owned());
        Ok(*self.mouse.lock().expect("mock lock"))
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
        1 => "a mod was refused, or the script stopped the run",
        2 => "a Lua error or a rule was broken",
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

fn read_number(name: &str, value: Option<&str>, path: &Path, line: usize) -> Result<f32, String> {
    let Some(text) = value else {
        return Err(format!("{} line {line}: {name} is missing", path.display()));
    };
    let parsed: f32 = text.parse().map_err(|_| {
        format!(
            "{} line {line}: {name} must be a number, not {text:?}",
            path.display()
        )
    })?;
    if !parsed.is_finite() {
        return Err(format!(
            "{} line {line}: {name} must be a finite number",
            path.display()
        ));
    }
    Ok(parsed)
}

/// One line per event: `<frame> <event> [arguments]`. A line that starts with
/// `#` and an empty line are skipped.
fn read_input(path: &Path) -> Result<InputScript, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    let mut events: BTreeMap<u64, Vec<InputEvent>> = BTreeMap::new();
    let mut lines = 0;
    for (index, raw) in text.lines().enumerate() {
        let number = index + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut words = line.split_whitespace();
        let Some(first) = words.next() else {
            continue;
        };
        let frame: u64 = first.parse().map_err(|_| {
            format!(
                "{} line {number}: the first word must be a frame number, not {first:?}",
                path.display()
            )
        })?;
        if frame == 0 {
            return Err(format!(
                "{} line {number}: frames start at 1",
                path.display()
            ));
        }
        let rest: Vec<&str> = words.collect();
        let Some(event) = rest.first().copied() else {
            return Err(format!(
                "{} line {number}: frame {frame} has no event: write the frame, then the event",
                path.display()
            ));
        };
        let parsed = match event {
            "key.down" | "key.up" => {
                let key = rest.get(1).copied().unwrap_or("");
                check_key(key).map_err(|error| {
                    format!("{} line {number}: {}", path.display(), error.message)
                })?;
                if event == "key.down" {
                    InputEvent::KeyDown(key.to_owned())
                } else {
                    InputEvent::KeyUp(key.to_owned())
                }
            }
            "mouse.move" => InputEvent::MouseMove(
                read_number("x", rest.get(1).copied(), path, number)?,
                read_number("y", rest.get(2).copied(), path, number)?,
            ),
            "mouse.click" => {
                let button = rest.get(1).copied().unwrap_or("");
                check_key(button).map_err(|error| {
                    format!("{} line {number}: {}", path.display(), error.message)
                })?;
                InputEvent::Click {
                    button: button.to_owned(),
                    x: read_number("x", rest.get(2).copied(), path, number)?,
                    y: read_number("y", rest.get(3).copied(), path, number)?,
                }
            }
            "prompt.choose" => {
                let answer = rest[1..].join(" ");
                let answer = answer.trim().trim_matches('"').trim();
                if answer.is_empty() {
                    return Err(format!(
                        "{} line {number}: prompt.choose needs an answer",
                        path.display()
                    ));
                }
                InputEvent::Choose(answer.to_owned())
            }
            other => {
                return Err(format!(
                    "{} line {number}: unknown event {other:?}: use key.down, key.up, mouse.move, mouse.click or prompt.choose",
                    path.display()
                ));
            }
        };
        lines += 1;
        events.entry(frame).or_default().push(parsed);
    }
    Ok(InputScript { events, lines })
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

/// How long the run is, in frames and milliseconds.
fn frame_count(options: &MockOptions) -> Result<(u64, u64), String> {
    if options.step_ms == 0 || options.step_ms > 1000 {
        return Err("--step-ms must be between 1 and 1000".to_owned());
    }
    let frames = match options.frames {
        Some(frames) => frames,
        None => {
            let seconds = options.seconds.unwrap_or(DEFAULT_SECONDS);
            (seconds.saturating_mul(1000)).div_ceil(options.step_ms)
        }
    };
    if frames > MAX_FRAMES {
        return Err(format!(
            "{frames} frames is above the cap of {MAX_FRAMES} frames: lower --frames or --seconds"
        ));
    }
    if frames == 0 {
        return Err("a run needs at least one frame: raise --frames or --seconds".to_owned());
    }
    Ok((frames, frames.saturating_mul(options.step_ms)))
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
    let (frames, total_ms) = frame_count(options)?;

    let answers = match &options.answers {
        Some(path) => read_lines(path)?,
        None => Vec::new(),
    };
    let (values, player) = match &options.values {
        Some(path) => read_values(path)?,
        None => (BTreeMap::new(), None),
    };
    let script = match &options.input {
        Some(path) => Some(read_input(path)?),
        None => None,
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
    let clock = Arc::new(FakeClock {
        ms: AtomicU64::new(0),
    });
    let mut capabilities = CapabilitySet::framework();
    capabilities.insert(capabilities::names::AUDIO);
    capabilities.insert(capabilities::names::UI_PROMPTS);
    capabilities.insert(capabilities::names::INPUT_KEYBOARD);
    let host = Arc::new(DetachedHost::with_capabilities(build_info(), capabilities));
    let backends = ScriptBackends {
        audio: Some(Arc::clone(&game) as Arc<dyn AudioHost>),
        ui: Some(Arc::clone(&game) as Arc<dyn UiHost>),
        draw: Some(Arc::clone(&game) as Arc<dyn DrawHost>),
        world: Some(Arc::clone(&game) as Arc<dyn WorldHost>),
        clock: Some(Arc::clone(&clock) as Arc<dyn ClockHost>),
        input: Some(Arc::clone(&game) as Arc<dyn InputHost>),
    };

    let mut out: Vec<String> = Vec::new();
    out.push(format!(
        "larphook-cli mock {VERSION}: stand-in game, no game data"
    ));
    out.push(format!("mod: {id} from {}", folder.display()));
    out.push(format!("state: {}", state.display()));
    out.push(format!(
        "clock: {} ms per frame, {frames} frame(s), {total_ms} ms of fake time",
        options.step_ms
    ));
    if let Some(script) = &script {
        out.push(format!(
            "input: {} line(s) from {}",
            script.lines,
            options
                .input
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default()
        ));
    }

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
            return Ok(finish(out, &game, 0, 0, 0, 3));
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

    let mut panicked = false;
    let mut stopped: Option<(String, u8)> = None;
    let mut ran = 0;

    // A draw at load is outside a frame. Say so once, then stop.
    if game.violations() > 0 {
        let message = game
            .take_violation()
            .unwrap_or_else(|| "a draw happened outside a frame".to_owned());
        stopped = Some((message, 2));
    }

    while stopped.is_none() && ran < frames {
        let frame = ran + 1;
        let now = frame.saturating_mul(options.step_ms);
        clock.ms.store(now, Ordering::SeqCst);
        game.set_frame(frame);
        if let Some(script) = &script
            && let Err(message) = game.apply_input(frame, script)
        {
            stopped = Some((message, 1));
            break;
        }
        game.begin_frame();
        let ticked = catch_unwind(AssertUnwindSafe(|| runtime.tick(now)));
        game.end_frame();
        game.release_clicks();
        ran = frame;
        if ticked.is_err() {
            panicked = true;
            break;
        }
        if game.violations() > 0 {
            let message = game
                .take_violation()
                .unwrap_or_else(|| "a draw happened outside a frame".to_owned());
            stopped = Some((format!("frame {frame}: {message}"), 2));
            break;
        }
        let log_text = fs::read_to_string(layout.log_path()).unwrap_or_default();
        if log_text.contains("[ERROR]") {
            stopped = Some((
                format!("frame {frame}: the mod log has an error, so the run stopped"),
                2,
            ));
            break;
        }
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
        + u32::from(panicked)
        + game.violations() as u32;
    let code = if panicked {
        3
    } else if let Some((_, code)) = &stopped {
        *code
    } else if errors > 0 {
        2
    } else if !refused.is_empty() || loaded.is_empty() {
        1
    } else {
        0
    };

    out.extend(game.screen());
    if ran > SCREEN_FRAMES {
        out.push(format!(
            "... {} more frame(s) not shown: {} draws and {} input line(s) in the whole run; --frames-log <file> writes every line",
            ran - SCREEN_FRAMES,
            game.draws.load(Ordering::SeqCst),
            game.events.load(Ordering::SeqCst)
        ));
    }
    if let Some((message, _)) = &stopped {
        out.push(format!("stopped: {message}"));
    }
    if !refused.is_empty() {
        out.push("refused:".to_owned());
        out.extend(refused.iter().map(|reason| format!("  {reason}")));
    }
    let mod_lines: Vec<&str> = log_text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    if !mod_lines.is_empty() {
        out.push("mod log:".to_owned());
        for line in mod_lines.iter().take(SCREEN_MOD_LOG) {
            out.push(format!("  {}", strip_time(line)));
        }
        if mod_lines.len() > SCREEN_MOD_LOG {
            out.push(format!(
                "  ... {} more line(s) in the mod log file: {}",
                mod_lines.len() - SCREEN_MOD_LOG,
                layout.log_path().display()
            ));
        }
    }
    Ok(finish(out, &game, ran, fired, errors, code))
}

fn finish(
    out: Vec<String>,
    game: &MockGame,
    frames: u64,
    fired: u64,
    errors: u32,
    code: u8,
) -> MockReport {
    let draws = game.draws.load(Ordering::SeqCst);
    let sounds = game.sounds.load(Ordering::SeqCst);
    let answered = game.answers_used.load(Ordering::SeqCst);
    let events = game.events.load(Ordering::SeqCst);
    let full = game.lines();
    let mut lines = out;
    lines.push(format!(
        "summary: {frames} frame(s), {draws} draws, {sounds} sound(s), {answered} prompt(s) answered, {fired} timer(s) fired, {events} input event(s), {errors} error(s)"
    ));
    lines.push(format!("exit {code}: {}", describe(code)));
    MockReport { lines, full, code }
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
    let frames_path = options.frames_log.clone();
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
    if let Some(path) = frames_path {
        let mut text = report.full.join("\n");
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&report.lines[report.lines.len().saturating_sub(2)..].join("\n"));
        text.push('\n');
        if let Err(error) = fs::write(&path, text) {
            eprintln!("larphook-cli: could not write {}: {error}", path.display());
            return ExitCode::from(1);
        }
    }
    ExitCode::from(report.code)
}
