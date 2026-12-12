//! `larphook-cli mock`: run one or more mod folders against a stand-in game.
//!
//! The stand-in is a host, not the game. It records every draw, sound, prompt,
//! input read, world read and storage write a mod makes, answers prompts from a
//! script, and runs a frame loop on a fake clock while feeding key and mouse
//! lines to the mod. Storage, config and assets are real files on disk, so a
//! second run sees what the first wrote.
//!
//! One run can load several mods. They share one runtime, one clock and one
//! log, and each one keeps its own Lua state, storage folder and timers. Every
//! recorded line starts with the mod that made the call, so the order is easy
//! to check. A mod that errors, breaks a rule or spends its instruction budget
//! is unloaded and named; the other mods finish the run.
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

/// The folder the stand-in keeps storage, config and the copied mods in. It
/// sits inside the first mod folder, so a second run finds it, and the copy
/// skips it.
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
/// The events an input script line may name.
const INPUT_EVENTS: [&str; 5] = [
    "key.down",
    "key.up",
    "mouse.move",
    "mouse.click",
    "prompt.choose",
];

pub struct MockOptions {
    /// The folders with `mod.toml`. One or more; several run together.
    pub folders: Vec<PathBuf>,
    /// How many frames to run. `None` means `--seconds`.
    pub frames: Option<u64>,
    /// Seconds of fake mod time, used when `frames` is `None`.
    pub seconds: Option<u64>,
    /// Fake time one frame adds, in milliseconds.
    pub step_ms: u64,
    /// Where storage and config live. Defaults to `<first folder>/.larphook-mock`.
    pub state: Option<PathBuf>,
    /// One answer per line, used for prompts in order.
    pub answers: Option<PathBuf>,
    /// World values: `weather = "rain"` and a `[player]` table.
    pub values: Option<PathBuf>,
    /// Input script: one `<frame> [mod id] <event> ...` line per event.
    pub input: Option<PathBuf>,
    /// Also write the printed log here.
    pub log: Option<PathBuf>,
    /// Write every recorded call here, not only the first frames.
    pub frames_log: Option<PathBuf>,
    /// Fire this event after the mods load.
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

/// The fake clock the frame loop moves. Every mod sees this one clock.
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

/// One parsed line: the event and, when the run has several mods, its mod.
#[derive(Debug, Clone, PartialEq)]
struct ScriptLine {
    id: Option<String>,
    event: InputEvent,
}

/// The input script, grouped by frame.
struct InputScript {
    events: BTreeMap<u64, Vec<ScriptLine>>,
    lines: usize,
}

impl InputScript {
    /// The lines that belong to `frame` and to `id`. A line with no mod id was
    /// written for a single-mod run, so it goes to every mod.
    fn for_mod(&self, frame: u64, id: &str) -> Vec<InputEvent> {
        self.events
            .get(&frame)
            .map(|lines| {
                lines
                    .iter()
                    .filter(|line| line.id.as_deref().is_none_or(|target| target == id))
                    .map(|line| line.event.clone())
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// The recorded calls of every mod, in the order they happened, and the frame
/// the calls belong to.
struct MockLog {
    lines: Mutex<Vec<String>>,
    screen: Mutex<Vec<String>>,
    /// Frame 0 is the load, before the first frame.
    frame: AtomicU64,
}

impl MockLog {
    fn new() -> Self {
        Self {
            lines: Mutex::new(Vec::new()),
            screen: Mutex::new(Vec::new()),
            frame: AtomicU64::new(0),
        }
    }

    fn set_frame(&self, frame: u64) {
        self.frame.store(frame, Ordering::SeqCst);
    }

    fn record(&self, id: &str, line: String) {
        let frame = self.frame.load(Ordering::SeqCst);
        let text = format!("f{frame:04} [{id}] {line}");
        if frame <= SCREEN_FRAMES {
            self.screen.lock().expect("mock lock").push(text.clone());
        }
        self.lines.lock().expect("mock lock").push(text);
    }

    fn lines(&self) -> Vec<String> {
        self.lines.lock().expect("mock lock").clone()
    }

    fn screen(&self) -> Vec<String> {
        self.screen.lock().expect("mock lock").clone()
    }
}

/// One mod's calls, input state and counters.
struct MockGame {
    id: String,
    log: Arc<MockLog>,
    answers: Mutex<VecDeque<String>>,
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
    /// Frames this mod's hook ran.
    frames: AtomicU64,
    /// Recorded lines that start with this mod.
    logged: AtomicU64,
    /// Errors in the mod log, plus broken rules.
    errors: AtomicU64,
    /// Why this mod left the run, once it has.
    stopped: Mutex<Option<String>>,
}

impl MockGame {
    fn new(id: &str, log: Arc<MockLog>, answers: Vec<String>) -> Self {
        Self {
            id: id.to_owned(),
            log,
            answers: Mutex::new(answers.into()),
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
            in_frame: AtomicBool::new(false),
            violations: AtomicU64::new(0),
            violation: Mutex::new(None),
            down: Mutex::new(BTreeSet::new()),
            mouse: Mutex::new((0.0, 0.0)),
            one_frame: Mutex::new(Vec::new()),
            frames: AtomicU64::new(0),
            logged: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            stopped: Mutex::new(None),
        }
    }

    fn record(&self, line: String) {
        self.logged.fetch_add(1, Ordering::SeqCst);
        self.log.record(&self.id, line);
    }

    fn begin_frame(&self) {
        self.in_frame.store(true, Ordering::SeqCst);
    }

    fn end_frame(&self) {
        self.in_frame.store(false, Ordering::SeqCst);
    }

    fn ran_frame(&self) {
        self.frames.fetch_add(1, Ordering::SeqCst);
    }

    fn is_running(&self) -> bool {
        self.stopped.lock().expect("mock lock").is_none()
    }

    /// Write down why this mod left the run. The first reason wins, so a mod
    /// that errors twice is named once.
    fn stop(&self, reason: String) {
        let mut slot = self.stopped.lock().expect("mock lock");
        if slot.is_none() {
            *slot = Some(reason);
        }
    }

    fn stopped(&self) -> Option<String> {
        self.stopped.lock().expect("mock lock").clone()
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

    /// Feed this mod's input lines for `frame`. Each line is recorded, so the
    /// log shows what the mod was told.
    fn apply_input(&self, frame: u64, events: &[InputEvent]) -> Result<(), String> {
        for event in events {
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
                            "frame {frame}: prompt.choose with no prompt waiting for an answer in {}",
                            self.id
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

/// The hosts the runtime hands to every mod. A call is written down under the
/// mod whose code is running, which the runtime reports.
struct MockSink {
    games: BTreeMap<String, Arc<MockGame>>,
    values: BTreeMap<String, String>,
    player: Option<PlayerView>,
}

impl MockSink {
    /// The mod that made the current call. A host call that comes from no mod
    /// is a bug in the runtime, not in the mod.
    fn game(&self) -> LarpResult<Arc<MockGame>> {
        let id = larphook_runtime::current_mod_id();
        id.as_deref()
            .and_then(|id| self.games.get(id))
            .cloned()
            .ok_or_else(|| {
                LarpError::new(
                    ErrorCode::InternalError,
                    "a host call came from no mod: this is a loader problem, not a mod problem",
                )
            })
    }
}

impl DrawHost for MockSink {
    fn text(&self, text: String, x: f32, y: f32, size: f32) -> LarpResult<()> {
        larphook_host::draw::check_text(&text, x, y, size)?;
        let game = self.game()?;
        if !game.in_frame.load(Ordering::SeqCst) {
            return Err(
                game.outside_frame(&format!("draw.text \"{text}\" x={x} y={y} size={size}"))
            );
        }
        game.draws.fetch_add(1, Ordering::SeqCst);
        game.record(format!("draw.text \"{text}\" x={x} y={y} size={size}"));
        Ok(())
    }

    fn rect(&self, x: f32, y: f32, width: f32, height: f32) -> LarpResult<()> {
        larphook_host::draw::check_rect(x, y, width, height)?;
        let game = self.game()?;
        if !game.in_frame.load(Ordering::SeqCst) {
            return Err(game.outside_frame(&format!(
                "draw.rect x={x} y={y} width={width} height={height}"
            )));
        }
        game.draws.fetch_add(1, Ordering::SeqCst);
        game.record(format!(
            "draw.rect x={x} y={y} width={width} height={height}"
        ));
        Ok(())
    }

    fn clear(&self) -> LarpResult<()> {
        let game = self.game()?;
        if !game.in_frame.load(Ordering::SeqCst) {
            return Err(game.outside_frame("draw.clear"));
        }
        game.draws.fetch_add(1, Ordering::SeqCst);
        game.record("draw.clear".to_owned());
        Ok(())
    }
}

impl AudioHost for MockSink {
    fn play(&self, request: AudioRequest) -> LarpResult<AudioHandle> {
        let game = self.game()?;
        let handle = game.next_sound.fetch_add(1, Ordering::SeqCst);
        game.sounds.fetch_add(1, Ordering::SeqCst);
        game.record(format!(
            "audio.play \"{}\" volume={}",
            request.name, request.volume
        ));
        Ok(AudioHandle(handle))
    }

    fn stop(&self, handle: AudioHandle) -> LarpResult<()> {
        let game = self.game()?;
        game.record(format!("audio.stop handle={}", handle.0));
        Ok(())
    }

    fn set_master_volume(&self, volume: f32) -> LarpResult<()> {
        let game = self.game()?;
        *game.master_volume.lock().expect("mock lock") = volume;
        game.record(format!("audio.volume volume={volume}"));
        Ok(())
    }

    fn master_volume(&self) -> f32 {
        self.game()
            .map(|game| *game.master_volume.lock().expect("mock lock"))
            .unwrap_or(1.0)
    }
}

impl UiHost for MockSink {
    fn add_prompt(&self, spec: PromptSpec) -> LarpResult<PromptHandle> {
        let game = self.game()?;
        let id = game.next_prompt.fetch_add(1, Ordering::SeqCst);
        game.record(format!(
            "prompt.add id={id} label=\"{}\" distance={}",
            spec.label, spec.distance
        ));
        game.prompts.lock().expect("mock lock").insert(id, spec);
        if let Some(answer) = game.answers.lock().expect("mock lock").pop_front() {
            game.answered.lock().expect("mock lock").insert(id);
            game.answers_used.fetch_add(1, Ordering::SeqCst);
            game.record(format!("prompt.answer id={id} with=\"{answer}\""));
            game.activated
                .lock()
                .expect("mock lock")
                .push(PromptHandle(id));
        }
        Ok(PromptHandle(id))
    }

    fn remove_prompt(&self, handle: PromptHandle) -> LarpResult<()> {
        let game = self.game()?;
        if game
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
        game.activated
            .lock()
            .expect("mock lock")
            .retain(|queued| *queued != handle);
        game.record(format!("prompt.remove id={}", handle.0));
        Ok(())
    }

    fn prompts(&self) -> Vec<RegisteredPrompt> {
        self.game()
            .map(|game| {
                game.prompts
                    .lock()
                    .expect("mock lock")
                    .iter()
                    .map(|(id, spec)| RegisteredPrompt {
                        handle: PromptHandle(*id),
                        spec: spec.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn take_activated(&self) -> Vec<PromptHandle> {
        match self.game() {
            Ok(game) => std::mem::take(&mut game.activated.lock().expect("mock lock")),
            Err(_) => Vec::new(),
        }
    }
}

impl InputHost for MockSink {
    fn is_down(&self, name: &str) -> LarpResult<bool> {
        check_key(name)?;
        let game = self.game()?;
        game.record(format!("input.isDown \"{name}\""));
        Ok(game.down.lock().expect("mock lock").contains(name))
    }

    fn mouse(&self) -> LarpResult<(f32, f32)> {
        let game = self.game()?;
        game.record("input.mouse".to_owned());
        Ok(*game.mouse.lock().expect("mock lock"))
    }
}

impl WorldHost for MockSink {
    fn player(&self) -> LarpResult<PlayerView> {
        let game = self.game()?;
        game.record("world.player".to_owned());
        self.player.ok_or_else(|| {
            LarpError::new(
                ErrorCode::Unsupported,
                "the mock has no player: pass --values with a [player] table",
            )
        })
    }

    fn value(&self, name: &str) -> LarpResult<String> {
        let game = self.game()?;
        game.record(format!("world.get \"{name}\""));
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

/// One line per event: `<frame> <event> [arguments]`, or
/// `<frame> <mod id> <event> [arguments]` when the run has several mods. A line
/// that starts with `#` and an empty line are skipped.
fn read_input(path: &Path, ids: &[String]) -> Result<InputScript, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    let mut events: BTreeMap<u64, Vec<ScriptLine>> = BTreeMap::new();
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
        let Some(second) = words.next() else {
            return Err(format!(
                "{} line {number}: frame {frame} has no event: write the frame, then the event",
                path.display()
            ));
        };
        // A line names the event first. Anything else is a mod id, so a run
        // with several mods can say which one the line is for.
        let (id, event) = if INPUT_EVENTS.contains(&second) {
            (None, second)
        } else if let Some(id) = ids.iter().find(|id| id.as_str() == second) {
            let Some(event) = words.next() else {
                return Err(format!(
                    "{} line {number}: frame {frame} has no event for {id}: write the frame, the mod id, then the event",
                    path.display()
                ));
            };
            if !INPUT_EVENTS.contains(&event) {
                return Err(format!(
                    "{} line {number}: unknown event {event:?}: use key.down, key.up, mouse.move, mouse.click or prompt.choose",
                    path.display()
                ));
            }
            (Some(id.clone()), event)
        } else {
            return Err(format!(
                "{} line {number}: unknown event or mod {second:?}: use key.down, key.up, mouse.move, mouse.click or prompt.choose, or the id of a mod in this run",
                path.display()
            ));
        };
        if id.is_none() && ids.len() > 1 {
            return Err(format!(
                "{} line {number}: this run has {} mods, so say which one the line is for: write the frame, the mod id, then the event, for example `{frame} {} {event} ...`",
                path.display(),
                ids.len(),
                ids[0]
            ));
        }
        let rest: Vec<&str> = words.collect();
        let parsed = match event {
            "key.down" | "key.up" => {
                let key = rest.first().copied().unwrap_or("");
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
                read_number("x", rest.first().copied(), path, number)?,
                read_number("y", rest.get(1).copied(), path, number)?,
            ),
            "mouse.click" => {
                let button = rest.first().copied().unwrap_or("");
                check_key(button).map_err(|error| {
                    format!("{} line {number}: {}", path.display(), error.message)
                })?;
                InputEvent::Click {
                    button: button.to_owned(),
                    x: read_number("x", rest.get(1).copied(), path, number)?,
                    y: read_number("y", rest.get(2).copied(), path, number)?,
                }
            }
            "prompt.choose" => {
                let answer = rest.join(" ");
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
        events
            .entry(frame)
            .or_default()
            .push(ScriptLine { id, event: parsed });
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

/// Make `packages/` hold only the mods of this run, so a folder left by an
/// older run cannot load beside them.
fn clear_packages(layout: &Layout) -> std::io::Result<()> {
    let dir = layout.packages_dir();
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    fs::create_dir_all(&dir)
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

/// The error lines of the mod log, from `seen` on, each with the mod it names.
fn new_errors(text: &str, seen: usize, ids: &[String]) -> Vec<(String, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut found = Vec::new();
    for line in lines.iter().skip(seen) {
        if !line.contains("[ERROR]") {
            continue;
        }
        let Some(id) = ids
            .iter()
            .find(|id| line.contains(&format!("[{id}]")))
            .cloned()
        else {
            continue;
        };
        let message = line
            .split_once(&format!("[{id}] "))
            .map(|(_, rest)| rest)
            .unwrap_or_else(|| strip_time(line))
            .trim_end();
        found.push((id, message.to_owned()));
    }
    found
}

/// Run one or more mod folders against the stand-in game. Prints the log and
/// returns a report, so a test can check every line.
pub fn execute(options: &MockOptions) -> Result<MockReport, String> {
    if options.folders.is_empty() {
        return Err("mock needs at least one mod folder: larphook-cli mock mods/a".to_owned());
    }
    let mut prepared: Vec<(PathBuf, String, ModManifest)> = Vec::new();
    for folder in &options.folders {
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
        if let Some((other, _, _)) = prepared.iter().find(|(_, other, _)| *other == id) {
            return Err(format!(
                "{} and {} both have the mod id {id}: pass one folder per mod",
                other.display(),
                folder.display()
            ));
        }
        prepared.push((folder.clone(), id, manifest));
    }
    let ids: Vec<String> = prepared.iter().map(|(_, id, _)| id.clone()).collect();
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
        Some(path) => Some(read_input(path, &ids)?),
        None => None,
    };

    let state = options
        .state
        .clone()
        .unwrap_or_else(|| prepared[0].0.join(STATE_DIR));
    let layout = Layout::new(&state);
    layout.ensure_dirs().map_err(|error| error.message)?;
    write_config(&layout)?;
    clear_packages(&layout).map_err(|error| {
        format!(
            "could not clear {}: {error}",
            layout.packages_dir().display()
        )
    })?;
    for (folder, id, manifest) in &prepared {
        let package = layout.packages_dir().join(id);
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
    }

    let log = Arc::new(MockLog::new());
    let mut games: BTreeMap<String, Arc<MockGame>> = BTreeMap::new();
    for id in &ids {
        games.insert(
            id.clone(),
            Arc::new(MockGame::new(id, Arc::clone(&log), answers.clone())),
        );
    }
    let sink = Arc::new(MockSink {
        games: games.clone(),
        values,
        player,
    });
    let clock = Arc::new(FakeClock {
        ms: AtomicU64::new(0),
    });
    let mut capabilities = CapabilitySet::framework();
    capabilities.insert(capabilities::names::AUDIO);
    capabilities.insert(capabilities::names::UI_PROMPTS);
    capabilities.insert(capabilities::names::INPUT_KEYBOARD);
    let host = Arc::new(DetachedHost::with_capabilities(build_info(), capabilities));
    let backends = ScriptBackends {
        audio: Some(Arc::clone(&sink) as Arc<dyn AudioHost>),
        ui: Some(Arc::clone(&sink) as Arc<dyn UiHost>),
        draw: Some(Arc::clone(&sink) as Arc<dyn DrawHost>),
        world: Some(Arc::clone(&sink) as Arc<dyn WorldHost>),
        clock: Some(Arc::clone(&clock) as Arc<dyn ClockHost>),
        input: Some(Arc::clone(&sink) as Arc<dyn InputHost>),
    };

    let mut out: Vec<String> = Vec::new();
    out.push(format!(
        "larphook-cli mock {VERSION}: stand-in game, no game data"
    ));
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
            return Ok(finish(out, &log, &games, &[], 0, 0, 3));
        }
    };
    let Startup::Running(mut runtime) = startup else {
        return Err("framework.enabled = false: nothing to run".to_owned());
    };

    // The runtime loads from one folder, so it decides the order: the mod ids
    // as the loader sorts them. A mod that was refused is named, not run.
    let order: Vec<String> = runtime.report().loaded.clone();
    let refused: Vec<String> = runtime
        .report()
        .rejected
        .iter()
        .map(|rejection| rejection.reason.clone())
        .collect();
    let given: Vec<&str> = prepared.iter().map(|(_, id, _)| id.as_str()).collect();
    out.push(format!("mods: {}", order.len()));
    if order.is_empty() {
        out.push("  none: every folder was refused".to_owned());
    }
    for id in &order {
        let folder = prepared
            .iter()
            .find(|(_, other, _)| other == id)
            .map(|(folder, _, _)| folder.display().to_string())
            .unwrap_or_default();
        out.push(format!("  {id} from {folder}"));
    }
    if order.len() == given.len() && order.iter().map(String::as_str).ne(given.iter().copied()) {
        out.push(format!(
            "note: the loader sorts mods by id, so the run order is {}; the folders were listed as {}",
            order.join(", "),
            given.join(", ")
        ));
    }
    out.push(
        "order: each frame gives every mod its input, then its due timers, then its frame hook, in load order"
            .to_owned(),
    );

    if let Some(name) = &options.event {
        let _ = runtime
            .bus()
            .dispatch(Event::with_payload(name.clone(), serde_json::Value::Null));
    }

    // A draw at load is outside a frame. Say so once for each mod that did it.
    for id in &order {
        let Some(game) = games.get(id) else { continue };
        if game.violations() > 0 {
            let message = game
                .take_violation()
                .unwrap_or_else(|| "a draw happened outside a frame".to_owned());
            game.errors.fetch_add(1, Ordering::SeqCst);
            let reason = format!("frame 0: {message}");
            game.stop(reason);
            let _ = runtime.unload(id, "stopped after a draw outside a frame");
        }
    }

    let mut panicked = false;
    let mut stopped_run: Option<(String, u8)> = None;
    let mut ran = 0;
    let mut seen_log = 0;

    while stopped_run.is_none() && ran < frames {
        let frame = ran + 1;
        let now = frame.saturating_mul(options.step_ms);
        clock.ms.store(now, Ordering::SeqCst);
        log.set_frame(frame);

        let active: Vec<String> = order
            .iter()
            .filter(|id| games.get(*id).is_some_and(|game| game.is_running()))
            .cloned()
            .collect();

        // 1. Input, for every mod that still runs, in load order.
        if let Some(script) = &script {
            for id in &active {
                let Some(game) = games.get(id) else { continue };
                if let Err(message) = game.apply_input(frame, &script.for_mod(frame, id)) {
                    stopped_run = Some((message, 1));
                    break;
                }
            }
        }
        if stopped_run.is_some() {
            break;
        }

        // 2. Due timers, then 3. the frame hook, both in load order inside the
        //    runtime. A draw is allowed only inside this window.
        for game in games.values() {
            game.begin_frame();
        }
        let ticked = catch_unwind(AssertUnwindSafe(|| runtime.tick(now)));
        for game in games.values() {
            game.end_frame();
            game.release_clicks();
        }
        ran = frame;
        if ticked.is_err() {
            panicked = true;
            break;
        }
        for id in &active {
            if let Some(game) = games.get(id) {
                game.ran_frame();
            }
        }

        // A mod that broke the frame rule, errored or spent its budget leaves
        // the run; the others keep going.
        for id in &order {
            let Some(game) = games.get(id) else { continue };
            if !game.is_running() {
                continue;
            }
            if game.violations() > 0 {
                let message = game
                    .take_violation()
                    .unwrap_or_else(|| "a draw happened outside a frame".to_owned());
                game.errors.fetch_add(1, Ordering::SeqCst);
                game.stop(format!("frame {frame}: {message}"));
                let _ = runtime.unload(id, "stopped after a draw outside a frame");
            }
        }

        let text = fs::read_to_string(layout.log_path()).unwrap_or_default();
        for (id, line) in new_errors(&text, seen_log, &order) {
            let Some(game) = games.get(&id) else { continue };
            if !game.is_running() {
                continue;
            }
            game.errors.fetch_add(1, Ordering::SeqCst);
            game.stop(format!("frame {frame}: {line}"));
            let _ = runtime.unload(
                &id,
                "stopped after an error, so the other mods can finish the run",
            );
        }
        seen_log = text.lines().count();
    }

    let fired = runtime.fired_timers();
    if catch_unwind(AssertUnwindSafe(|| runtime.shutdown())).is_err() {
        panicked = true;
    }

    let log_text = fs::read_to_string(layout.log_path()).unwrap_or_default();
    let errors: u32 = games
        .values()
        .map(|game| game.errors.load(Ordering::SeqCst) as u32)
        .sum();
    let code = if panicked {
        3
    } else if let Some((_, code)) = &stopped_run {
        *code
    } else if errors > 0 {
        2
    } else if !refused.is_empty() || order.is_empty() {
        1
    } else {
        0
    };

    out.extend(log.screen());
    if ran > SCREEN_FRAMES {
        let draws: u64 = games
            .values()
            .map(|game| game.draws.load(Ordering::SeqCst))
            .sum();
        let events: u64 = games
            .values()
            .map(|game| game.events.load(Ordering::SeqCst))
            .sum();
        out.push(format!(
            "... {} more frame(s) not shown: {draws} draws and {events} input line(s) in the whole run; --frames-log <file> writes every line",
            ran - SCREEN_FRAMES
        ));
    }
    for id in &order {
        if let Some(game) = games.get(id)
            && let Some(reason) = game.stopped()
        {
            out.push(format!("stopped: {id}: {reason}"));
        }
    }
    if let Some((message, _)) = &stopped_run {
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
    Ok(finish(out, &log, &games, &order, ran, fired, code))
}

fn finish(
    mut lines: Vec<String>,
    log: &MockLog,
    games: &BTreeMap<String, Arc<MockGame>>,
    order: &[String],
    frames: u64,
    fired: u64,
    code: u8,
) -> MockReport {
    let sum = |pick: fn(&MockGame) -> u64| -> u64 { games.values().map(|game| pick(game)).sum() };
    let draws = sum(|game| game.draws.load(Ordering::SeqCst));
    let sounds = sum(|game| game.sounds.load(Ordering::SeqCst));
    let answered = sum(|game| game.answers_used.load(Ordering::SeqCst));
    let events = sum(|game| game.events.load(Ordering::SeqCst));
    let errors = sum(|game| game.errors.load(Ordering::SeqCst));
    let full = log.lines();
    lines.push(format!(
        "summary: {frames} frame(s), {draws} draws, {sounds} sound(s), {answered} prompt(s) answered, {fired} timer(s) fired, {events} input event(s), {errors} error(s)"
    ));
    lines.push("per mod:".to_owned());
    let listed: Vec<&String> = if order.is_empty() {
        games.keys().collect()
    } else {
        order.iter().collect()
    };
    for id in listed {
        let game = games.get(id);
        let ran = game
            .map(|game| game.frames.load(Ordering::SeqCst))
            .unwrap_or(0);
        let logged = game
            .map(|game| game.logged.load(Ordering::SeqCst))
            .unwrap_or(0);
        let errors = game
            .map(|game| game.errors.load(Ordering::SeqCst))
            .unwrap_or(0);
        lines.push(format!(
            "  {id}: {ran} frame(s), {logged} call line(s), {errors} error(s)"
        ));
    }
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
        let from = report
            .lines
            .iter()
            .position(|line| line.starts_with("summary:") || line.starts_with("exit "))
            .unwrap_or(report.lines.len());
        text.push_str(&report.lines[from..].join("\n"));
        text.push('\n');
        if let Err(error) = fs::write(&path, text) {
            eprintln!("larphook-cli: could not write {}: {error}", path.display());
            return ExitCode::from(1);
        }
    }
    ExitCode::from(report.code)
}
