//! Lua 5.4 scripting runtime.
//!
//! One `Lua` state per mod. The state is sandboxed: `io`, `package`, `debug`,
//! `os.execute`, file loading and `require` are removed. Every call runs under
//! an instruction budget and a memory limit.
//!
//! The Lua state is not `Send`. `ScriptHost` must be created and used on one
//! thread (the runtime's script thread). Event callbacks arrive through a
//! bounded channel, so the event bus never touches Lua directly.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use larphook_core::capabilities::{self, CapabilitySet};
use larphook_core::error::{ErrorCode, LarpError, LarpResult};
use larphook_core::lifecycle::LifecycleState;
use larphook_core::logging::{LogLevel, Logger};
use larphook_core::paths::{safe_join, validate_mod_id};
use larphook_events::{EventBus, SubscriptionHandle};
use larphook_host::audio::{AudioHandle, AudioHost, AudioRequest};
use larphook_host::clock::ClockHost;
use larphook_host::draw::DrawHost;
use larphook_host::input::InputHost;
use larphook_host::ui::{PromptHandle, PromptSpec, UiHost};
use larphook_host::world::{WorldHost, check_value_name};
use larphook_scheduler::{Scheduler, TimerHandle};
use mlua::{Function, HookTriggers, Lua, MultiValue, RegistryKey, Table, Value, VmState};
use serde_json::json;

pub mod api;
pub mod api_page;
pub mod site;

thread_local! {
    /// The mod whose Lua code is running on this thread. A host that records
    /// calls reads it, so each line can name the mod that made the call.
    static CURRENT_MOD: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The mod whose Lua code is running on this thread, or `None` outside a mod.
///
/// A host is shared by every mod, so this is how it tells them apart. It is set
/// while one mod's code runs, and put back before the next mod gets a turn.
pub fn current_mod_id() -> Option<String> {
    CURRENT_MOD.with(|slot| slot.borrow().clone())
}

/// Run `body` with `id` as the current mod, then put back the mod that was
/// current before. A nested call puts back the outer mod.
fn with_mod<R>(id: &str, body: impl FnOnce() -> R) -> R {
    let previous = CURRENT_MOD.with(|slot| slot.replace(Some(id.to_owned())));
    let result = body();
    CURRENT_MOD.with(|slot| *slot.borrow_mut() = previous);
    result
}

/// The Lua API version. A mod may test `Larp.API_VERSION`.
pub const API_VERSION: u64 = 1;
/// Largest source file accepted for a mod entry point.
pub const MAX_SOURCE_BYTES: u64 = 1024 * 1024;
/// Largest value accepted by `Larp.Storage.set`.
pub const MAX_STORAGE_VALUE_BYTES: usize = 64 * 1024;
/// Most events queued for one script before the bus reports `QUEUE_FULL`.
pub const EVENT_QUEUE_CAPACITY: usize = 128;

const HOOK_CHUNK: u64 = 500;

/// What one mod's manifest allows. Every entry is off unless set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModPermissions {
    pub assets: bool,
    pub audio: bool,
    pub prompts: bool,
}

/// A refused call, with the reason a script sees as the second return value.
#[derive(Debug, Clone, Copy)]
struct FeatureGate {
    allowed: bool,
    capable: bool,
    permission: &'static str,
}

impl FeatureGate {
    fn new(
        allowed: bool,
        capabilities: &CapabilitySet,
        name: &str,
        permission: &'static str,
    ) -> Self {
        Self {
            allowed,
            capable: capabilities.has(name),
            permission,
        }
    }

    fn refusal(&self) -> Option<String> {
        if !self.allowed {
            return Some(format!(
                "PERMISSION_DENIED: the {} permission is off in mod.toml",
                self.permission
            ));
        }
        if !self.capable {
            return Some(format!(
                "UNSUPPORTED: the {} capability is off for this build",
                self.permission
            ));
        }
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LuaLimits {
    pub memory_bytes: usize,
    pub instruction_limit: u64,
    pub maximum_timers: usize,
    pub maximum_subscriptions: usize,
}

impl LuaLimits {
    pub fn from_config(config: &larphook_core::config::LuaConfig) -> Self {
        Self {
            memory_bytes: config.memory_limit_mb * 1024 * 1024,
            instruction_limit: config.instruction_limit,
            maximum_timers: config.maximum_timers,
            maximum_subscriptions: config.maximum_subscriptions,
        }
    }
}

/// A failure from a script. The code is one of the public error codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptFailure {
    pub code: ErrorCode,
    pub message: String,
}

impl ScriptFailure {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// Recover the code from an `mlua` error. Our API raises
    /// `CODE: message`; mlua may wrap it with a traceback prefix.
    pub fn from_lua(error: &mlua::Error) -> Self {
        let text = error.to_string();
        for code in ErrorCode::ALL {
            let needle = format!("{}: ", code.as_str());
            if let Some(position) = text.find(&needle) {
                return Self::new(code, text[position + needle.len()..].trim().to_owned());
            }
        }
        if text.contains("syntax error") {
            return Self::new(ErrorCode::ManifestInvalid, text);
        }
        if text.contains("instruction budget") {
            return Self::new(ErrorCode::LimitExceeded, text);
        }
        if text.contains("not enough memory") || text.contains("memory allocation") {
            return Self::new(ErrorCode::LimitExceeded, text);
        }
        Self::new(ErrorCode::InternalError, text)
    }
}

fn raise(lua: &Lua, error: LarpError) -> mlua::Error {
    let _ = lua;
    mlua::Error::RuntimeError(format!("{}: {}", error.code, error.message))
}

/// `nil, reason`: the failure shape used by `Larp.Assets`, `Larp.Audio` and
/// `Larp.UI`. The reason starts with a stable error code.
fn refused(lua: &Lua, reason: String) -> mlua::Result<MultiValue> {
    let mut out = MultiValue::new();
    out.push_back(Value::Nil);
    out.push_back(Value::String(lua.create_string(&reason)?));
    Ok(out)
}

fn single_value(value: Value) -> MultiValue {
    let mut out = MultiValue::new();
    out.push_back(value);
    out
}

/// Read the optional `{ volume, looping }` table of `Larp.Audio.play`.
fn play_options(lua: &Lua, opts: Option<Table>) -> mlua::Result<(f32, bool)> {
    let mut volume = 1.0f32;
    let mut looping = false;
    if let Some(opts) = opts {
        if let Some(value) = opts.get::<Option<f64>>("volume")? {
            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                return Err(raise(
                    lua,
                    LarpError::invalid("volume must be between 0 and 1"),
                ));
            }
            volume = value as f32;
        }
        if let Some(value) = opts.get::<Option<bool>>("looping")? {
            looping = value;
        }
    }
    Ok((volume, looping))
}

#[derive(Default)]
struct Counters {
    errors: u32,
}

/// Timer bookkeeping shared with the Lua API closures.
struct TimerState {
    next_token: u64,
    active: HashMap<u64, TimerHandle>,
    pending: Vec<TimerOp>,
    count: usize,
}

impl TimerState {
    fn new() -> Self {
        Self {
            next_token: 1,
            active: HashMap::new(),
            pending: Vec::new(),
            count: 0,
        }
    }
}

enum TimerOp {
    After {
        token: u64,
        delay_ms: u64,
        callback: RegistryKey,
    },
    Every {
        token: u64,
        interval_ms: u64,
        callback: RegistryKey,
    },
    Cancel {
        token: u64,
    },
}

struct InboundEvent {
    callback_id: u64,
    payload: serde_json::Value,
}

type Subscriptions = HashMap<u64, (SubscriptionHandle, RegistryKey)>;

/// One mod's Lua state, its subscriptions and its timers.
pub struct ModScript {
    pub id: String,
    lua: Lua,
    limits: LuaLimits,
    lifecycle: LifecycleState,
    logger: Arc<Logger>,
    capabilities: CapabilitySet,
    scheduler: Rc<RefCell<Scheduler>>,
    timers: Rc<RefCell<TimerState>>,
    counters: Rc<RefCell<Counters>>,
    fuel: Rc<Cell<u64>>,
    subscriptions: Rc<RefCell<Subscriptions>>,
    on_unload: Rc<RefCell<Option<RegistryKey>>>,
    on_frame: Rc<RefCell<Option<RegistryKey>>>,
    events: Receiver<InboundEvent>,
    data_dir: PathBuf,
    package_root: PathBuf,
    permissions: ModPermissions,
    audio: Arc<dyn AudioHost>,
    ui: Arc<dyn UiHost>,
    draw: Arc<dyn DrawHost>,
    world: Arc<dyn WorldHost>,
    clock: Arc<dyn ClockHost>,
    input: Arc<dyn InputHost>,
    audio_handles: Rc<RefCell<BTreeMap<u64, AudioHandle>>>,
    prompts: Rc<RefCell<BTreeMap<u64, PromptEntry>>>,
}

/// One registered prompt: its backend handle and the Lua callback.
struct PromptEntry {
    handle: PromptHandle,
    spec: PromptSpec,
    callback: RegistryKey,
}

impl ModScript {
    /// Create a sandboxed state and install the `Larp` API.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: &str,
        limits: LuaLimits,
        lifecycle: LifecycleState,
        logger: Arc<Logger>,
        capabilities: CapabilitySet,
        bus: Arc<EventBus>,
        scheduler: Rc<RefCell<Scheduler>>,
        data_dir: PathBuf,
        package_root: PathBuf,
        permissions: ModPermissions,
        audio: Arc<dyn AudioHost>,
        ui: Arc<dyn UiHost>,
        draw: Arc<dyn DrawHost>,
        world: Arc<dyn WorldHost>,
        clock: Arc<dyn ClockHost>,
        input: Arc<dyn InputHost>,
        config: serde_json::Value,
    ) -> LarpResult<Self> {
        validate_mod_id(id)?;
        let lua = Lua::new();
        lua.set_memory_limit(limits.memory_bytes).map_err(|error| {
            LarpError::new(ErrorCode::InternalError, format!("memory limit: {error}"))
        })?;
        let fuel = Rc::new(Cell::new(limits.instruction_limit));
        let hook_fuel = Rc::clone(&fuel);
        lua.set_hook(
            HookTriggers {
                every_nth_instruction: Some(HOOK_CHUNK as u32),
                ..Default::default()
            },
            move |_lua, _debug| {
                let left = hook_fuel.get();
                if left <= HOOK_CHUNK {
                    hook_fuel.set(0);
                    return Err(mlua::Error::RuntimeError(
                        "LIMIT_EXCEEDED: instruction budget exhausted".to_owned(),
                    ));
                }
                hook_fuel.set(left - HOOK_CHUNK);
                Ok(VmState::Continue)
            },
        );

        let timers = Rc::new(RefCell::new(TimerState::new()));
        let counters = Rc::new(RefCell::new(Counters::default()));
        let subscriptions = Rc::new(RefCell::new(Subscriptions::new()));
        let on_unload = Rc::new(RefCell::new(None));
        let on_frame = Rc::new(RefCell::new(None));
        let (tx, rx) = sync_channel::<InboundEvent>(EVENT_QUEUE_CAPACITY);

        let script = Self {
            id: id.to_owned(),
            lua,
            limits,
            lifecycle,
            logger,
            capabilities,
            scheduler,
            timers,
            counters,
            fuel,
            subscriptions,
            on_unload,
            on_frame,
            events: rx,
            data_dir,
            package_root,
            permissions,
            audio,
            ui,
            draw,
            world,
            clock,
            input,
            audio_handles: Rc::new(RefCell::new(BTreeMap::new())),
            prompts: Rc::new(RefCell::new(BTreeMap::new())),
        };
        script.sandbox()?;
        script.install_api(bus, tx, config)?;
        Ok(script)
    }

    /// Remove unsafe globals and send `print` to the log.
    fn sandbox(&self) -> LarpResult<()> {
        let globals = self.lua.globals();
        for name in [
            "io",
            "package",
            "debug",
            "dofile",
            "loadfile",
            "loadstring",
            "load",
            "require",
            "collectgarbage",
        ] {
            globals
                .set(name, Value::Nil)
                .map_err(|error| LarpError::new(ErrorCode::InternalError, error.to_string()))?;
        }
        if let Ok(os) = globals.get::<Table>("os") {
            for name in [
                "execute",
                "exit",
                "remove",
                "rename",
                "tmpname",
                "setlocale",
                "getenv",
            ] {
                os.set(name, Value::Nil)
                    .map_err(|error| LarpError::new(ErrorCode::InternalError, error.to_string()))?;
            }
        }
        Ok(())
    }

    fn install_api(
        &self,
        bus: Arc<EventBus>,
        tx: SyncSender<InboundEvent>,
        config: serde_json::Value,
    ) -> LarpResult<()> {
        let lua = &self.lua;
        let internal = |error: mlua::Error| {
            LarpError::new(ErrorCode::InternalError, format!("Lua API: {error}"))
        };

        let root = lua.create_table().map_err(internal)?;
        root.set("API_VERSION", API_VERSION).map_err(internal)?;
        root.set("VERSION", env!("CARGO_PKG_VERSION"))
            .map_err(internal)?;
        root.set("MOD_ID", self.id.as_str()).map_err(internal)?;

        // ---- Larp.System
        let system = lua.create_table().map_err(internal)?;
        let capabilities = self.capabilities.clone();
        system
            .set(
                "hasCapability",
                lua.create_function(move |_, name: String| Ok(capabilities.has(&name)))
                    .map_err(internal)?,
            )
            .map_err(internal)?;
        let capabilities = self.capabilities.clone();
        system
            .set(
                "capabilities",
                lua.create_function(move |lua, ()| {
                    let table = lua.create_table()?;
                    for (index, name) in capabilities.iter().enumerate() {
                        table.set(index + 1, name)?;
                    }
                    Ok(table)
                })
                .map_err(internal)?,
            )
            .map_err(internal)?;
        system
            .set(
                "version",
                lua.create_function(|_, ()| Ok(env!("CARGO_PKG_VERSION")))
                    .map_err(internal)?,
            )
            .map_err(internal)?;
        let lifecycle = self.lifecycle.as_str();
        system
            .set(
                "lifecycle",
                lua.create_function(move |_, ()| Ok(lifecycle))
                    .map_err(internal)?,
            )
            .map_err(internal)?;
        root.set("System", system).map_err(internal)?;

        // ---- Larp.Log
        let log = lua.create_table().map_err(internal)?;
        for (name, level) in [
            ("error", LogLevel::Error),
            ("warn", LogLevel::Warn),
            ("info", LogLevel::Info),
            ("debug", LogLevel::Debug),
            ("trace", LogLevel::Trace),
        ] {
            let logger = Arc::clone(&self.logger);
            let id = self.id.clone();
            log.set(
                name,
                lua.create_function(move |lua, message: Value| {
                    let text = match message {
                        Value::String(text) => text.to_str()?.to_owned(),
                        other => format!("{other:?}"),
                    };
                    logger.log(level, "lua", Some(&id), None, &text);
                    let _ = lua;
                    Ok(())
                })
                .map_err(internal)?,
            )
            .map_err(internal)?;
        }
        root.set("Log", log).map_err(internal)?;

        // ---- Larp.Events
        let events = lua.create_table().map_err(internal)?;
        {
            let subscriptions = Rc::clone(&self.subscriptions);
            let bus = Arc::clone(&bus);
            let tx = tx.clone();
            let id = self.id.clone();
            let maximum = self.limits.maximum_subscriptions;
            let next_id = Rc::new(Cell::new(1u64));
            events
                .set(
                    "on",
                    lua.create_function(move |lua, (name, function): (String, Function)| {
                        if name.is_empty() || name.len() > 64 {
                            return Err(raise(
                                lua,
                                LarpError::invalid("event name must be 1..=64 characters"),
                            ));
                        }
                        if subscriptions.borrow().len() >= maximum {
                            return Err(raise(
                                lua,
                                LarpError::new(
                                    ErrorCode::LimitExceeded,
                                    format!("subscription limit reached ({maximum})"),
                                ),
                            ));
                        }
                        let callback_id = next_id.get();
                        next_id.set(callback_id + 1);
                        let key = lua.create_registry_value(function)?;
                        let sender = tx.clone();
                        let queued_id = callback_id;
                        let handle = bus
                            .subscribe(
                                &name,
                                &id,
                                Arc::new(move |event| {
                                    sender
                                        .try_send(InboundEvent {
                                            callback_id: queued_id,
                                            payload: event.payload.clone(),
                                        })
                                        .map_err(|error| match error {
                                            std::sync::mpsc::TrySendError::Full(_) => {
                                                "QUEUE_FULL: event queue is full".to_owned()
                                            }
                                            std::sync::mpsc::TrySendError::Disconnected(_) => {
                                                "script is unloading".to_owned()
                                            }
                                        })
                                }),
                            )
                            .map_err(|error| raise(lua, error))?;
                        subscriptions
                            .borrow_mut()
                            .insert(callback_id, (handle, key));
                        Ok(callback_id)
                    })
                    .map_err(internal)?,
                )
                .map_err(internal)?;
        }
        {
            let subscriptions = Rc::clone(&self.subscriptions);
            let bus = Arc::clone(&bus);
            events
                .set(
                    "off",
                    lua.create_function(move |lua, callback_id: u64| {
                        if let Some((handle, key)) = subscriptions.borrow_mut().remove(&callback_id)
                        {
                            bus.unsubscribe(handle);
                            let _ = lua.remove_registry_value(key);
                        }
                        Ok(())
                    })
                    .map_err(internal)?,
                )
                .map_err(internal)?;
        }
        root.set("Events", events).map_err(internal)?;

        // ---- Larp.Timer
        let timer = lua.create_table().map_err(internal)?;
        {
            let timers = Rc::clone(&self.timers);
            let maximum = self.limits.maximum_timers;
            timer
                .set(
                    "after",
                    lua.create_function(move |lua, (delay_ms, function): (u64, Function)| {
                        schedule_timer(lua, &timers, maximum, delay_ms, function, false)
                    })
                    .map_err(internal)?,
                )
                .map_err(internal)?;
        }
        {
            let timers = Rc::clone(&self.timers);
            let maximum = self.limits.maximum_timers;
            timer
                .set(
                    "every",
                    lua.create_function(move |lua, (interval_ms, function): (u64, Function)| {
                        if interval_ms == 0 {
                            return Err(raise(
                                lua,
                                LarpError::invalid("interval must be at least 1 ms"),
                            ));
                        }
                        schedule_timer(lua, &timers, maximum, interval_ms, function, true)
                    })
                    .map_err(internal)?,
                )
                .map_err(internal)?;
        }
        {
            let timers = Rc::clone(&self.timers);
            timer
                .set(
                    "cancel",
                    lua.create_function(move |_, token: u64| {
                        let mut state = timers.borrow_mut();
                        let before = state.pending.len();
                        state.pending.retain(
                            |op| !matches!(op, TimerOp::Cancel { token: t } if *t == token),
                        );
                        let pending_match = state.pending.iter().any(|op| timer_token(op) == token);
                        if pending_match {
                            state.pending.retain(|op| timer_token(op) != token);
                            state.count = state.count.saturating_sub(1);
                        } else {
                            state.pending.push(TimerOp::Cancel { token });
                            let _ = before;
                        }
                        Ok(())
                    })
                    .map_err(internal)?,
                )
                .map_err(internal)?;
        }
        root.set("Timer", timer).map_err(internal)?;

        // ---- Larp.Storage
        let storage = lua.create_table().map_err(internal)?;
        {
            let data_dir = self.data_dir.clone();
            storage
                .set(
                    "set",
                    lua.create_function(move |lua, (key, value): (String, String)| {
                        store_set(lua, &data_dir, &key, &value)
                    })
                    .map_err(internal)?,
                )
                .map_err(internal)?;
        }
        {
            let data_dir = self.data_dir.clone();
            storage
                .set(
                    "get",
                    lua.create_function(move |lua, key: String| store_get(lua, &data_dir, &key))
                        .map_err(internal)?,
                )
                .map_err(internal)?;
        }
        {
            let data_dir = self.data_dir.clone();
            storage
                .set(
                    "remove",
                    lua.create_function(move |lua, key: String| {
                        let path = storage_path(lua, &data_dir, &key)?;
                        let existed = path.exists();
                        let _ = std::fs::remove_file(&path);
                        Ok(existed)
                    })
                    .map_err(internal)?,
                )
                .map_err(internal)?;
        }
        root.set("Storage", storage).map_err(internal)?;

        // ---- Larp.Assets (read-only files the package ships)
        let assets = lua.create_table().map_err(internal)?;
        let read_root = self.package_root.clone();
        let read_allowed = self.permissions.assets;
        assets
            .set(
                "read",
                lua.create_function(move |lua, name: String| {
                    asset_bytes_value(lua, read_asset(&read_root, read_allowed, &name))
                })
                .map_err(internal)?,
            )
            .map_err(internal)?;
        let size_root = self.package_root.clone();
        let size_allowed = self.permissions.assets;
        assets
            .set(
                "size",
                lua.create_function(move |lua, name: String| {
                    asset_size_value(lua, asset_size(&size_root, size_allowed, &name))
                })
                .map_err(internal)?,
            )
            .map_err(internal)?;
        root.set("Assets", assets).map_err(internal)?;

        // ---- Larp.Audio (host-backed; the null backend plays nothing)
        let audio = lua.create_table().map_err(internal)?;
        let audio_gate = FeatureGate::new(
            self.permissions.audio,
            &self.capabilities,
            capabilities::names::AUDIO,
            "audio",
        );
        {
            let backend = Arc::clone(&self.audio);
            let handles = Rc::clone(&self.audio_handles);
            let next = Rc::new(Cell::new(1u64));
            let root = self.package_root.clone();
            let gate = audio_gate;
            audio
                .set(
                    "play",
                    lua.create_function(move |lua, (name, opts): (String, Option<Table>)| {
                        if let Some(reason) = gate.refusal() {
                            return refused(lua, reason);
                        }
                        if let Err(reason) = asset_metadata(&root, true, &name) {
                            return refused(lua, reason);
                        }
                        let (volume, looping) = play_options(lua, opts)?;
                        let request = AudioRequest {
                            name: name.clone(),
                            volume,
                            looping,
                        };
                        match backend.play(request) {
                            Ok(handle) => {
                                let token = next.get();
                                next.set(token + 1);
                                handles.borrow_mut().insert(token, handle);
                                Ok(single_value(Value::Integer(token as i64)))
                            }
                            Err(error) => {
                                refused(lua, format!("{}: {}", error.code, error.message))
                            }
                        }
                    })
                    .map_err(internal)?,
                )
                .map_err(internal)?;
        }
        {
            let backend = Arc::clone(&self.audio);
            let handles = Rc::clone(&self.audio_handles);
            let gate = audio_gate;
            audio
                .set(
                    "stop",
                    lua.create_function(move |lua, token: u64| {
                        if let Some(reason) = gate.refusal() {
                            return refused(lua, reason);
                        }
                        let Some(handle) = handles.borrow_mut().remove(&token) else {
                            return refused(
                                lua,
                                format!("INVALID_HANDLE: no sound with handle {token}"),
                            );
                        };
                        match backend.stop(handle) {
                            Ok(()) => Ok(single_value(Value::Boolean(true))),
                            Err(error) => {
                                refused(lua, format!("{}: {}", error.code, error.message))
                            }
                        }
                    })
                    .map_err(internal)?,
                )
                .map_err(internal)?;
        }
        {
            let backend = Arc::clone(&self.audio);
            let gate = audio_gate;
            audio
                .set(
                    "setMasterVolume",
                    lua.create_function(move |lua, volume: f64| {
                        if let Some(reason) = gate.refusal() {
                            return refused(lua, reason);
                        }
                        if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
                            return refused(
                                lua,
                                "INVALID_ARGUMENT: master volume must be between 0 and 1"
                                    .to_owned(),
                            );
                        }
                        match backend.set_master_volume(volume as f32) {
                            Ok(()) => Ok(single_value(Value::Boolean(true))),
                            Err(error) => {
                                refused(lua, format!("{}: {}", error.code, error.message))
                            }
                        }
                    })
                    .map_err(internal)?,
                )
                .map_err(internal)?;
        }
        {
            let backend = Arc::clone(&self.audio);
            audio
                .set(
                    "masterVolume",
                    lua.create_function(move |_, ()| Ok(backend.master_volume() as f64))
                        .map_err(internal)?,
                )
                .map_err(internal)?;
        }
        root.set("Audio", audio).map_err(internal)?;

        // ---- Larp.UI (prompts; the null backend draws nothing)
        let ui = lua.create_table().map_err(internal)?;
        let prompt_gate = FeatureGate::new(
            self.permissions.prompts,
            &self.capabilities,
            capabilities::names::UI_PROMPTS,
            "ui.prompts",
        );
        {
            let backend = Arc::clone(&self.ui);
            let prompts = Rc::clone(&self.prompts);
            let next = Rc::new(Cell::new(1u64));
            let gate = prompt_gate;
            ui.set(
                "prompt",
                lua.create_function(move |lua, spec: Table| {
                    if let Some(reason) = gate.refusal() {
                        return refused(lua, reason);
                    }
                    let label: String = spec.get("label")?;
                    let label = label.trim().to_owned();
                    if label.is_empty() || label.len() > 80 {
                        return Err(raise(
                            lua,
                            LarpError::invalid("prompt label must be 1..=80 characters"),
                        ));
                    }
                    let distance: f64 = spec.get("distance")?;
                    if !distance.is_finite() || !(0.0..=50.0).contains(&distance) {
                        return Err(raise(
                            lua,
                            LarpError::invalid("prompt distance must be between 0 and 50"),
                        ));
                    }
                    let callback: Function = spec.get("on_activate")?;
                    let spec = PromptSpec {
                        label,
                        distance: distance as f32,
                    };
                    let handle = match backend.add_prompt(spec.clone()) {
                        Ok(handle) => handle,
                        Err(error) => {
                            return refused(lua, format!("{}: {}", error.code, error.message));
                        }
                    };
                    let key = lua.create_registry_value(callback)?;
                    let token = next.get();
                    next.set(token + 1);
                    prompts.borrow_mut().insert(
                        token,
                        PromptEntry {
                            handle,
                            spec,
                            callback: key,
                        },
                    );
                    Ok(single_value(Value::Integer(token as i64)))
                })
                .map_err(internal)?,
            )
            .map_err(internal)?;
        }
        {
            let backend = Arc::clone(&self.ui);
            let prompts = Rc::clone(&self.prompts);
            let gate = prompt_gate;
            ui.set(
                "removePrompt",
                lua.create_function(move |lua, token: u64| {
                    if let Some(reason) = gate.refusal() {
                        return refused(lua, reason);
                    }
                    let Some(entry) = prompts.borrow_mut().remove(&token) else {
                        return refused(
                            lua,
                            format!("INVALID_HANDLE: no prompt with handle {token}"),
                        );
                    };
                    let _ = lua.remove_registry_value(entry.callback);
                    match backend.remove_prompt(entry.handle) {
                        Ok(()) => Ok(single_value(Value::Boolean(true))),
                        Err(error) => refused(lua, format!("{}: {}", error.code, error.message)),
                    }
                })
                .map_err(internal)?,
            )
            .map_err(internal)?;
        }
        {
            let prompts = Rc::clone(&self.prompts);
            ui.set(
                "prompts",
                lua.create_function(move |lua, ()| {
                    let list = lua.create_table()?;
                    for (index, (token, entry)) in prompts.borrow().iter().enumerate() {
                        let item = lua.create_table()?;
                        item.set("id", *token)?;
                        item.set("label", entry.spec.label.as_str())?;
                        item.set("distance", entry.spec.distance as f64)?;
                        list.set(index + 1, item)?;
                    }
                    Ok(Value::Table(list))
                })
                .map_err(internal)?,
            )
            .map_err(internal)?;
        }
        root.set("UI", ui).map_err(internal)?;

        // ---- Larp.Draw (host-backed; the null backend refuses with UNSUPPORTED)
        let draw = lua.create_table().map_err(internal)?;
        {
            let backend = Arc::clone(&self.draw);
            draw.set(
                "text",
                lua.create_function(move |lua, (text, x, y, size): (String, f64, f64, f64)| {
                    match backend.text(text, x as f32, y as f32, size as f32) {
                        Ok(()) => Ok(single_value(Value::Boolean(true))),
                        Err(error) => refused(lua, format!("{}: {}", error.code, error.message)),
                    }
                })
                .map_err(internal)?,
            )
            .map_err(internal)?;
        }
        {
            let backend = Arc::clone(&self.draw);
            draw.set(
                "rect",
                lua.create_function(move |lua, (x, y, width, height): (f64, f64, f64, f64)| {
                    match backend.rect(x as f32, y as f32, width as f32, height as f32) {
                        Ok(()) => Ok(single_value(Value::Boolean(true))),
                        Err(error) => refused(lua, format!("{}: {}", error.code, error.message)),
                    }
                })
                .map_err(internal)?,
            )
            .map_err(internal)?;
        }
        {
            let backend = Arc::clone(&self.draw);
            draw.set(
                "clear",
                lua.create_function(move |lua, ()| match backend.clear() {
                    Ok(()) => Ok(single_value(Value::Boolean(true))),
                    Err(error) => refused(lua, format!("{}: {}", error.code, error.message)),
                })
                .map_err(internal)?,
            )
            .map_err(internal)?;
        }
        root.set("Draw", draw).map_err(internal)?;

        // ---- Larp.World (host-backed reads; `nil, reason` without a game)
        let world = lua.create_table().map_err(internal)?;
        {
            let backend = Arc::clone(&self.world);
            world
                .set(
                    "player",
                    lua.create_function(move |lua, ()| match backend.player() {
                        Ok(view) => {
                            let table = lua.create_table()?;
                            table.set("x", view.position[0])?;
                            table.set("y", view.position[1])?;
                            table.set("z", view.position[2])?;
                            table.set("heading", view.heading)?;
                            Ok(single_value(Value::Table(table)))
                        }
                        Err(error) => refused(lua, format!("{}: {}", error.code, error.message)),
                    })
                    .map_err(internal)?,
                )
                .map_err(internal)?;
        }
        {
            let backend = Arc::clone(&self.world);
            world
                .set(
                    "get",
                    lua.create_function(move |lua, name: String| {
                        if let Err(error) = check_value_name(&name) {
                            return Err(raise(lua, error));
                        }
                        match backend.value(&name) {
                            Ok(value) => {
                                Ok(single_value(Value::String(lua.create_string(&value)?)))
                            }
                            Err(error) => {
                                refused(lua, format!("{}: {}", error.code, error.message))
                            }
                        }
                    })
                    .map_err(internal)?,
                )
                .map_err(internal)?;
        }
        root.set("World", world).map_err(internal)?;

        // ---- Larp.Time (the host clock; the mock moves it per frame)
        let time = lua.create_table().map_err(internal)?;
        {
            let clock = Arc::clone(&self.clock);
            time.set(
                "now",
                lua.create_function(move |_, ()| {
                    Ok(i64::try_from(clock.now_ms()).unwrap_or(i64::MAX))
                })
                .map_err(internal)?,
            )
            .map_err(internal)?;
        }
        root.set("Time", time).map_err(internal)?;

        // ---- Larp.Input (host-backed; the null backend refuses with UNSUPPORTED)
        let input = lua.create_table().map_err(internal)?;
        {
            let backend = Arc::clone(&self.input);
            input
                .set(
                    "isDown",
                    lua.create_function(move |lua, name: String| {
                        if let Err(error) = larphook_host::input::check_key(&name) {
                            return Err(raise(lua, error));
                        }
                        match backend.is_down(&name) {
                            Ok(down) => Ok(single_value(Value::Boolean(down))),
                            Err(error) => {
                                refused(lua, format!("{}: {}", error.code, error.message))
                            }
                        }
                    })
                    .map_err(internal)?,
                )
                .map_err(internal)?;
        }
        {
            let backend = Arc::clone(&self.input);
            input
                .set(
                    "mouse",
                    lua.create_function(move |lua, ()| match backend.mouse() {
                        Ok((x, y)) => {
                            let table = lua.create_table()?;
                            table.set("x", x)?;
                            table.set("y", y)?;
                            Ok(single_value(Value::Table(table)))
                        }
                        Err(error) => refused(lua, format!("{}: {}", error.code, error.message)),
                    })
                    .map_err(internal)?,
                )
                .map_err(internal)?;
        }
        root.set("Input", input).map_err(internal)?;

        // ---- Larp.Config (read-only snapshot)
        let config_table = json_to_lua(lua, &config).map_err(internal)?;
        root.set("Config", config_table).map_err(internal)?;

        // ---- Larp.Diagnostics
        let diagnostics = lua.create_table().map_err(internal)?;
        {
            let counters = Rc::clone(&self.counters);
            let timers = Rc::clone(&self.timers);
            let subscriptions = Rc::clone(&self.subscriptions);
            let sounds = Rc::clone(&self.audio_handles);
            let prompts = Rc::clone(&self.prompts);
            let capabilities = self.capabilities.clone();
            let id = self.id.clone();
            diagnostics
                .set(
                    "info",
                    lua.create_function(move |lua, ()| {
                        let table = lua.create_table()?;
                        table.set("mod_id", id.as_str())?;
                        table.set("version", env!("CARGO_PKG_VERSION"))?;
                        table.set("api_version", API_VERSION)?;
                        table.set("errors", counters.borrow().errors)?;
                        table.set("timers", timers.borrow().count)?;
                        table.set("subscriptions", subscriptions.borrow().len())?;
                        table.set("sounds", sounds.borrow().len())?;
                        table.set("prompts", prompts.borrow().len())?;
                        let caps = lua.create_table()?;
                        for (index, name) in capabilities.iter().enumerate() {
                            caps.set(index + 1, name)?;
                        }
                        table.set("capabilities", caps)?;
                        Ok(table)
                    })
                    .map_err(internal)?,
                )
                .map_err(internal)?;
        }
        root.set("Diagnostics", diagnostics).map_err(internal)?;

        // ---- Larp.OnFrame
        // One callback, run once per host frame. Without a game the loader has
        // no frame loop, so it never runs there; the mock drives it.
        let slot = Rc::clone(&self.on_frame);
        root.set(
            "OnFrame",
            lua.create_function(move |lua, function: Option<Function>| {
                let mut slot = slot.borrow_mut();
                if let Some(previous) = slot.take() {
                    let _ = lua.remove_registry_value(previous);
                }
                if let Some(function) = function {
                    *slot = Some(lua.create_registry_value(function)?);
                }
                Ok(())
            })
            .map_err(internal)?,
        )
        .map_err(internal)?;

        // ---- Larp.OnUnload
        // One callback, run when the script is unloaded or replaced by a reload.
        let slot = Rc::clone(&self.on_unload);
        root.set(
            "OnUnload",
            lua.create_function(move |lua, function: Option<Function>| {
                let mut slot = slot.borrow_mut();
                if let Some(previous) = slot.take() {
                    let _ = lua.remove_registry_value(previous);
                }
                if let Some(function) = function {
                    *slot = Some(lua.create_registry_value(function)?);
                }
                Ok(())
            })
            .map_err(internal)?,
        )
        .map_err(internal)?;

        self.lua.globals().set("Larp", root).map_err(internal)?;

        // `print` goes to the log instead of a console the game does not show.
        let logger = Arc::clone(&self.logger);
        let id = self.id.clone();
        self.lua
            .globals()
            .set(
                "print",
                self.lua
                    .create_function(move |_, message: Value| {
                        let text = match message {
                            Value::String(text) => text.to_str()?.to_owned(),
                            other => format!("{other:?}"),
                        };
                        logger.log(LogLevel::Info, "lua", Some(&id), None, &text);
                        Ok(())
                    })
                    .map_err(internal)?,
            )
            .map_err(internal)?;

        let _ = json!({});
        Ok(())
    }

    /// Run the entry script under the instruction budget.
    pub fn run_entry(&mut self, source_path: &Path) -> Result<(), ScriptFailure> {
        let metadata = std::fs::metadata(source_path).map_err(|error| {
            ScriptFailure::new(
                ErrorCode::NotFound,
                format!("could not read {}: {error}", source_path.display()),
            )
        })?;
        if metadata.len() > MAX_SOURCE_BYTES {
            return Err(ScriptFailure::new(
                ErrorCode::LimitExceeded,
                format!(
                    "{} is larger than {MAX_SOURCE_BYTES} bytes",
                    source_path.display()
                ),
            ));
        }
        let source = std::fs::read(source_path).map_err(|error| {
            ScriptFailure::new(
                ErrorCode::Io,
                format!("could not read {}: {error}", source_path.display()),
            )
        })?;
        let name = source_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("main.lua")
            .to_owned();
        self.reset_fuel();
        let result = with_mod(&self.id, || self.lua.load(&source).set_name(name).exec());
        result.map_err(|error| self.record_error(&error))
    }

    /// Run the `Larp.OnFrame` callback once, if the mod set one. Returns true
    /// when a callback ran. A failing callback is logged and does not stop the
    /// frame.
    pub fn pump_frame(&mut self) -> bool {
        let callback = {
            let slot = self.on_frame.borrow();
            slot.as_ref()
                .and_then(|key| self.lua.registry_value::<Function>(key).ok())
        };
        let Some(callback) = callback else {
            return false;
        };
        self.reset_fuel();
        if let Err(error) = with_mod(&self.id, || callback.call::<()>(())) {
            self.record_error(&error);
        }
        true
    }

    /// Run callbacks for prompts the host reports as activated. Returns the
    /// number of callbacks run.
    pub fn pump_prompts(&mut self) -> usize {
        let activated = with_mod(&self.id, || self.ui.take_activated());
        let mut ran = 0;
        for handle in activated {
            // Find the callback while the map is borrowed, then release the
            // borrow before calling into Lua.
            let callback = {
                let prompts = self.prompts.borrow();
                prompts
                    .values()
                    .find(|entry| entry.handle == handle)
                    .and_then(|entry| self.lua.registry_value::<Function>(&entry.callback).ok())
            };
            let Some(callback) = callback else { continue };
            self.reset_fuel();
            if let Err(error) = with_mod(&self.id, || callback.call::<()>(())) {
                self.record_error(&error);
            }
            ran += 1;
        }
        ran
    }

    /// Deliver queued event callbacks. Returns the number of callbacks run.
    pub fn pump_events(&mut self) -> usize {
        let mut ran = 0;
        while let Ok(event) = self.events.try_recv() {
            // Fetch the function while the map is borrowed, then release the
            // borrow before calling into Lua.
            let function = {
                let subscriptions = self.subscriptions.borrow();
                subscriptions
                    .get(&event.callback_id)
                    .and_then(|(_, key)| self.lua.registry_value::<Function>(key).ok())
            };
            let Some(function) = function else { continue };
            let payload = json_to_lua(&self.lua, &event.payload).unwrap_or(Value::Nil);
            self.reset_fuel();
            if let Err(error) = with_mod(&self.id, || function.call::<()>(payload)) {
                self.record_error(&error);
            }
            ran += 1;
        }
        ran
    }

    /// Apply timer registrations made by Lua since the last flush.
    pub fn flush_timers(&mut self) {
        let ops: Vec<TimerOp> = std::mem::take(&mut self.timers.borrow_mut().pending);
        for op in ops {
            match op {
                TimerOp::Cancel { token } => {
                    if let Some(handle) = self.timers.borrow_mut().active.remove(&token) {
                        self.scheduler.borrow_mut().cancel(handle);
                    }
                    let count = self.timers.borrow().active.len();
                    self.timers.borrow_mut().count = count;
                }
                TimerOp::After {
                    token,
                    delay_ms,
                    callback,
                } => {
                    let lua = self.lua.clone();
                    let timers = Rc::clone(&self.timers);
                    let fuel = Rc::clone(&self.fuel);
                    let logger = Arc::clone(&self.logger);
                    let mod_id = self.id.clone();
                    let limit = self.limits.instruction_limit;
                    let handle =
                        self.scheduler
                            .borrow_mut()
                            .schedule_after(&self.id, delay_ms, move || {
                                let result =
                                    invoke(&lua, &callback, &fuel, limit, &logger, &mod_id);
                                timers.borrow_mut().active.remove(&token);
                                let count = timers.borrow().active.len();
                                timers.borrow_mut().count = count;
                                result
                            });
                    match handle {
                        Ok(handle) => {
                            let mut timers = self.timers.borrow_mut();
                            timers.active.insert(token, handle);
                            timers.count = timers.active.len();
                        }
                        Err(error) => {
                            self.logger.log(
                                LogLevel::Warn,
                                "scheduler",
                                Some(&self.id),
                                Some(error.code),
                                &error.message,
                            );
                        }
                    }
                }
                TimerOp::Every {
                    token,
                    interval_ms,
                    callback,
                } => {
                    let lua = self.lua.clone();
                    let fuel = Rc::clone(&self.fuel);
                    let logger = Arc::clone(&self.logger);
                    let mod_id = self.id.clone();
                    let limit = self.limits.instruction_limit;
                    if let Ok(handle) = self.scheduler.borrow_mut().schedule_every(
                        &self.id,
                        interval_ms,
                        move || invoke(&lua, &callback, &fuel, limit, &logger, &mod_id),
                    ) {
                        let mut timers = self.timers.borrow_mut();
                        timers.active.insert(token, handle);
                        timers.count = timers.active.len();
                    }
                }
            }
        }
    }

    /// Remove every timer and subscription of this mod.
    ///
    /// The callback registered with `Larp.OnUnload` runs first, so a mod can put
    /// back everything it changed. A failing callback is logged and does not
    /// stop the rest of the unload.
    pub fn unload(&mut self, bus: &EventBus) {
        let id = self.id.clone();
        with_mod(&id, || self.unload_effects(bus));
    }

    /// Remove every timer, subscription, prompt and sound of this mod, after
    /// its `Larp.OnUnload` callback.
    fn unload_effects(&mut self, bus: &EventBus) {
        self.run_unload_callback();
        if let Some(key) = self.on_frame.borrow_mut().take() {
            let _ = self.lua.remove_registry_value(key);
        }
        self.flush_timers();
        self.timers.borrow_mut().pending.clear();
        let handles: Vec<TimerHandle> = self
            .timers
            .borrow_mut()
            .active
            .drain()
            .map(|(_, handle)| handle)
            .collect();
        self.timers.borrow_mut().count = 0;
        for handle in handles {
            self.scheduler.borrow_mut().cancel(handle);
        }
        let subscriptions = std::mem::take(&mut *self.subscriptions.borrow_mut());
        for (_, (handle, key)) in subscriptions {
            bus.unsubscribe(handle);
            let _ = self.lua.remove_registry_value(key);
        }
        let prompts = std::mem::take(&mut *self.prompts.borrow_mut());
        for (_, entry) in prompts {
            let _ = self.ui.remove_prompt(entry.handle);
            let _ = self.lua.remove_registry_value(entry.callback);
        }
        let sounds = std::mem::take(&mut *self.audio_handles.borrow_mut());
        for (_, handle) in sounds {
            let _ = self.audio.stop(handle);
        }
        while self.events.try_recv().is_ok() {}
    }

    fn run_unload_callback(&mut self) {
        let key = self.on_unload.borrow_mut().take();
        let Some(key) = key else { return };
        if let Ok(function) = self.lua.registry_value::<Function>(&key) {
            self.reset_fuel();
            if let Err(error) = with_mod(&self.id, || function.call::<()>(())) {
                let failure = ScriptFailure::from_lua(&error);
                self.logger.log(
                    LogLevel::Error,
                    "lua",
                    Some(&self.id),
                    Some(failure.code),
                    &format!("unload callback failed: {}", failure.message),
                );
            }
        }
        let _ = self.lua.remove_registry_value(key);
    }

    pub fn errors(&self) -> u32 {
        self.counters.borrow().errors
    }

    pub fn active_timers(&self) -> usize {
        self.timers.borrow().count
    }

    pub fn subscriptions(&self) -> usize {
        self.subscriptions.borrow().len()
    }

    /// Every name the installed `Larp` table exposes, with its kind, plus the
    /// `print` global. Keys look like `Larp.Storage.set`, `Larp.Timer` and
    /// `print`.
    ///
    /// `docs/api.html` is built from [`api::ENTRIES`]; the test in
    /// `tests/api_doc.rs` compares this map with that table both ways, so the
    /// page and the state cannot drift apart.
    pub fn api_surface(&self) -> BTreeMap<String, api::Kind> {
        let mut out = BTreeMap::new();
        if let Ok(root) = self.lua.globals().get::<Table>("Larp") {
            for pair in root.pairs::<String, Value>() {
                let Ok((name, value)) = pair else { continue };
                if let Value::Table(table) = &value {
                    out.insert(format!("Larp.{name}"), api::Kind::Data);
                    for inner in table.pairs::<String, Value>() {
                        let Ok((inner_name, inner_value)) = inner else {
                            continue;
                        };
                        out.insert(
                            format!("Larp.{name}.{inner_name}"),
                            surface_kind(&inner_value),
                        );
                    }
                } else {
                    out.insert(format!("Larp.{name}"), surface_kind(&value));
                }
            }
        }
        if let Ok(Value::Function(_)) = self.lua.globals().get::<Value>("print") {
            out.insert("print".to_owned(), api::Kind::Function);
        }
        out
    }

    fn reset_fuel(&self) {
        self.fuel.set(self.limits.instruction_limit);
    }

    fn record_error(&self, error: &mlua::Error) -> ScriptFailure {
        let failure = ScriptFailure::from_lua(error);
        self.counters.borrow_mut().errors += 1;
        self.logger.log(
            LogLevel::Error,
            "lua",
            Some(&self.id),
            Some(failure.code),
            &failure.message,
        );
        failure
    }
}

fn surface_kind(value: &Value) -> api::Kind {
    match value {
        Value::Function(_) => api::Kind::Function,
        Value::Table(_) => api::Kind::Data,
        _ => api::Kind::Value,
    }
}

fn timer_token(op: &TimerOp) -> u64 {
    match op {
        TimerOp::After { token, .. } | TimerOp::Every { token, .. } | TimerOp::Cancel { token } => {
            *token
        }
    }
}

fn schedule_timer(
    lua: &Lua,
    timers: &Rc<RefCell<TimerState>>,
    maximum: usize,
    interval_ms: u64,
    function: Function,
    repeating: bool,
) -> mlua::Result<u64> {
    if interval_ms > 86_400_000 {
        return Err(raise(
            lua,
            LarpError::invalid("timer interval must be at most 24 hours"),
        ));
    }
    let mut state = timers.borrow_mut();
    if state.count >= maximum {
        return Err(raise(
            lua,
            LarpError::new(
                ErrorCode::LimitExceeded,
                format!("timer limit reached ({maximum})"),
            ),
        ));
    }
    let token = state.next_token;
    state.next_token += 1;
    let callback = lua.create_registry_value(function)?;
    if repeating {
        state.pending.push(TimerOp::Every {
            token,
            interval_ms,
            callback,
        });
    } else {
        state.pending.push(TimerOp::After {
            token,
            delay_ms: interval_ms,
            callback,
        });
    }
    state.count += 1;
    Ok(token)
}

fn storage_path(lua: &Lua, data_dir: &Path, key: &str) -> mlua::Result<PathBuf> {
    let valid = (1..=64).contains(&key.len())
        && !key.contains("..")
        && key
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'));
    if !valid {
        return Err(raise(
            lua,
            LarpError::new(
                ErrorCode::PermissionDenied,
                format!("storage key '{key}' is not allowed"),
            ),
        ));
    }
    safe_join(data_dir, key).map_err(|error| raise(lua, error))
}

fn store_set(lua: &Lua, data_dir: &Path, key: &str, value: &str) -> mlua::Result<bool> {
    if value.len() > MAX_STORAGE_VALUE_BYTES {
        return Err(raise(
            lua,
            LarpError::new(
                ErrorCode::LimitExceeded,
                format!("value is larger than {MAX_STORAGE_VALUE_BYTES} bytes"),
            ),
        ));
    }
    let path = storage_path(lua, data_dir, key)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| raise(lua, LarpError::new(ErrorCode::Io, error.to_string())))?;
    }
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, value)
        .and_then(|_| std::fs::rename(&temporary, &path))
        .map_err(|error| {
            let _ = std::fs::remove_file(&temporary);
            raise(lua, LarpError::new(ErrorCode::Io, error.to_string()))
        })?;
    Ok(true)
}

fn store_get(lua: &Lua, data_dir: &Path, key: &str) -> mlua::Result<Value> {
    let path = storage_path(lua, data_dir, key)?;
    match std::fs::metadata(&path) {
        Ok(metadata) if metadata.len() as usize > MAX_STORAGE_VALUE_BYTES => Err(raise(
            lua,
            LarpError::new(ErrorCode::LimitExceeded, "stored value is too large"),
        )),
        Ok(_) => {
            let text = std::fs::read_to_string(&path)
                .map_err(|error| raise(lua, LarpError::new(ErrorCode::Io, error.to_string())))?;
            Ok(Value::String(lua.create_string(&text)?))
        }
        Err(_) => Ok(Value::Nil),
    }
}

fn invoke(
    lua: &Lua,
    callback: &RegistryKey,
    fuel: &Rc<Cell<u64>>,
    limit: u64,
    logger: &Arc<Logger>,
    mod_id: &str,
) -> Result<(), String> {
    let Ok(function) = lua.registry_value::<Function>(callback) else {
        return Ok(());
    };
    fuel.set(limit);
    match with_mod(mod_id, || function.call::<()>(())) {
        Ok(()) => Ok(()),
        Err(error) => {
            let failure = ScriptFailure::from_lua(&error);
            logger.log(
                LogLevel::Error,
                "lua",
                Some(mod_id),
                Some(failure.code),
                &failure.message,
            );
            Err(format!("{}: {}", failure.code, failure.message))
        }
    }
}

fn json_to_lua(lua: &Lua, value: &serde_json::Value) -> mlua::Result<Value> {
    Ok(match value {
        serde_json::Value::Null => Value::Nil,
        serde_json::Value::Bool(flag) => Value::Boolean(*flag),
        serde_json::Value::Number(number) => {
            if let Some(integer) = number.as_i64() {
                Value::Integer(integer)
            } else {
                Value::Number(number.as_f64().unwrap_or(0.0))
            }
        }
        serde_json::Value::String(text) => Value::String(lua.create_string(text)?),
        serde_json::Value::Array(items) => {
            let table = lua.create_table()?;
            for (index, item) in items.iter().enumerate() {
                table.set(index + 1, json_to_lua(lua, item)?)?;
            }
            Value::Table(table)
        }
        serde_json::Value::Object(map) => {
            let table = lua.create_table()?;
            for (key, item) in map {
                table.set(key.as_str(), json_to_lua(lua, item)?)?;
            }
            Value::Table(table)
        }
    })
}

/// The whole script side: one thread owns every Lua state.
pub struct ScriptHost {
    pub bus: Arc<EventBus>,
    pub scheduler: Rc<RefCell<Scheduler>>,
    data_root: PathBuf,
    logger: Arc<Logger>,
    capabilities: CapabilitySet,
    lifecycle: LifecycleState,
    audio: Arc<dyn AudioHost>,
    ui: Arc<dyn UiHost>,
    draw: Arc<dyn DrawHost>,
    world: Arc<dyn WorldHost>,
    clock: Arc<dyn ClockHost>,
    input: Arc<dyn InputHost>,
    /// Timer callbacks that have run, over every script.
    fired: u64,
    /// Frames run, over every script, since the host started.
    frames: u64,
    scripts: Vec<ModScript>,
}

impl ScriptHost {
    pub fn new(
        bus: Arc<EventBus>,
        scheduler: Rc<RefCell<Scheduler>>,
        data_root: impl Into<PathBuf>,
        logger: Arc<Logger>,
        capabilities: CapabilitySet,
    ) -> Self {
        Self {
            bus,
            scheduler,
            data_root: data_root.into(),
            logger,
            capabilities,
            lifecycle: LifecycleState::HostReady,
            audio: Arc::new(larphook_host::audio::NullAudio::new()),
            ui: Arc::new(larphook_host::ui::NullUi::new()),
            draw: Arc::new(larphook_host::draw::NullDraw::new()),
            world: Arc::new(larphook_host::world::NullWorld::new()),
            clock: Arc::new(larphook_host::clock::SystemClock::new()),
            input: Arc::new(larphook_host::input::NullInput::new()),
            fired: 0,
            frames: 0,
            scripts: Vec::new(),
        }
    }

    /// Replace the audio backend. The default plays nothing and records calls.
    pub fn with_audio(mut self, audio: Arc<dyn AudioHost>) -> Self {
        self.audio = audio;
        self
    }

    /// Replace the prompt backend. The default draws nothing and records
    /// prompts.
    pub fn with_ui(mut self, ui: Arc<dyn UiHost>) -> Self {
        self.ui = ui;
        self
    }

    /// Replace the drawing backend. The default refuses every call, because no
    /// render hook exists.
    pub fn with_draw(mut self, draw: Arc<dyn DrawHost>) -> Self {
        self.draw = draw;
        self
    }

    /// Replace the world-read backend. The default refuses every read, because
    /// no game read hook exists.
    pub fn with_world(mut self, world: Arc<dyn WorldHost>) -> Self {
        self.world = world;
        self
    }

    /// Replace the clock. The default is elapsed system time; the mock moves a
    /// fake clock one frame at a time.
    pub fn with_clock(mut self, clock: Arc<dyn ClockHost>) -> Self {
        self.clock = clock;
        self
    }

    /// Replace the input backend. The default refuses every read, because no
    /// input hook exists.
    pub fn with_input(mut self, input: Arc<dyn InputHost>) -> Self {
        self.input = input;
        self
    }

    pub fn set_lifecycle(&mut self, state: LifecycleState) {
        self.lifecycle = state;
    }

    pub fn scripts(&self) -> &[ModScript] {
        &self.scripts
    }

    pub fn script(&self, id: &str) -> Option<&ModScript> {
        self.scripts.iter().find(|script| script.id == id)
    }

    /// Load one Lua mod from its package folder.
    pub fn load(
        &mut self,
        id: &str,
        package_root: &Path,
        entry: &str,
        permissions: ModPermissions,
        limits: LuaLimits,
    ) -> LarpResult<()> {
        if self.script(id).is_some() {
            return Err(LarpError::new(
                ErrorCode::InvalidArgument,
                format!("{id} is already loaded"),
            ));
        }
        let script = self.build(id, package_root, entry, permissions, limits)?;
        self.scripts.push(script);
        Ok(())
    }

    /// Compile a fresh state for `id` without touching a running one.
    fn build(
        &self,
        id: &str,
        package_root: &Path,
        entry: &str,
        permissions: ModPermissions,
        limits: LuaLimits,
    ) -> LarpResult<ModScript> {
        let data_dir = self.data_root.join(id);
        std::fs::create_dir_all(&data_dir).map_err(LarpError::io(format!(
            "could not create {}",
            data_dir.display()
        )))?;
        let config = read_package_config(package_root).unwrap_or_else(|| json!({}));
        let mut script = ModScript::new(
            id,
            limits,
            self.lifecycle,
            Arc::clone(&self.logger),
            self.capabilities.clone(),
            Arc::clone(&self.bus),
            Rc::clone(&self.scheduler),
            data_dir,
            package_root.to_path_buf(),
            permissions,
            Arc::clone(&self.audio),
            Arc::clone(&self.ui),
            Arc::clone(&self.draw),
            Arc::clone(&self.world),
            Arc::clone(&self.clock),
            Arc::clone(&self.input),
            config,
        )?;
        let entry_path = safe_join(package_root, entry)?;
        script.run_entry(&entry_path).map_err(|failure| {
            LarpError::new(failure.code, format!("{id}: {}", failure.message))
        })?;
        script.flush_timers();
        Ok(script)
    }

    /// Replace a running script. The new version is compiled and its entry
    /// runs before the old callbacks are removed, so a compile error leaves
    /// the working version untouched. Timers and subscriptions of the old
    /// version are always cancelled, so reloads cannot duplicate callbacks.
    pub fn reload(
        &mut self,
        id: &str,
        package_root: &Path,
        entry: &str,
        permissions: ModPermissions,
        limits: LuaLimits,
    ) -> LarpResult<()> {
        let Some(position) = self.scripts.iter().position(|script| script.id == id) else {
            return Err(LarpError::new(
                ErrorCode::NotFound,
                format!("{id} is not loaded"),
            ));
        };
        let mut fresh = self.build(id, package_root, entry, permissions, limits)?;
        fresh.flush_timers();
        let mut old = std::mem::replace(&mut self.scripts[position], fresh);
        old.unload(&self.bus);
        self.logger
            .log(LogLevel::Info, "lua", Some(id), None, "reloaded");
        Ok(())
    }

    pub fn unload(&mut self, id: &str) -> bool {
        if let Some(position) = self.scripts.iter().position(|script| script.id == id) {
            let mut script = self.scripts.remove(position);
            script.unload(&self.bus);
            true
        } else {
            false
        }
    }

    /// Run due timers and deliver queued callbacks once.
    pub fn pump(&mut self, now_ms: u64, budget: std::time::Duration) {
        for script in &mut self.scripts {
            script.flush_timers();
            script.pump_events();
            script.pump_prompts();
        }
        let report = self.scheduler.borrow_mut().tick(now_ms, budget);
        self.fired += report.ran as u64;
        // Due timers run first, then the frame hook, then timers the frame set.
        for script in &mut self.scripts {
            script.flush_timers();
            if script.pump_frame() {
                self.frames += 1;
            }
        }
        for script in &mut self.scripts {
            script.flush_timers();
        }
    }

    pub fn total_timers(&self) -> usize {
        self.scheduler.borrow().len()
    }

    /// Timer callbacks that have run, over every script, since the host
    /// started. The command-line mock puts this number in its summary.
    pub fn fired_timers(&self) -> u64 {
        self.fired
    }

    /// Frame hooks that have run, over every script, since the host started.
    pub fn frames(&self) -> u64 {
        self.frames
    }
}

/// Largest file `Larp.Assets.read` returns, the same cap as one archive entry.
const MAX_ASSET_BYTES: u64 = 64 * 1024 * 1024;
/// Longest asset name accepted, in bytes.
const MAX_ASSET_NAME_BYTES: usize = 512;

/// Resolve an asset name inside the package. `safe_join` refuses absolute
/// paths, drive letters, backslashes and `..`, so a name cannot leave the
/// package folder.
fn asset_path(root: &Path, allowed: bool, name: &str) -> Result<PathBuf, String> {
    if !allowed {
        return Err("PERMISSION_DENIED: the assets permission is off in mod.toml".to_owned());
    }
    if name.is_empty() || name.len() > MAX_ASSET_NAME_BYTES {
        return Err(format!(
            "LIMIT_EXCEEDED: an asset name must be 1 to {MAX_ASSET_NAME_BYTES} bytes"
        ));
    }
    safe_join(root, name).map_err(|error| format!("{}: {}", error.code, error.message))
}

fn asset_metadata(root: &Path, allowed: bool, name: &str) -> Result<std::fs::Metadata, String> {
    let path = asset_path(root, allowed, name)?;
    // Check the link itself first: following a symbolic link could read a file
    // outside the package, even when the name is clean.
    let metadata = std::fs::symlink_metadata(&path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            format!("NOT_FOUND: no asset {name}")
        } else {
            format!("IO: {error}")
        }
    })?;
    if metadata.file_type().is_symlink() {
        return Err(format!(
            "PERMISSION_DENIED: asset {name} is a symbolic link"
        ));
    }
    if !metadata.is_file() {
        return Err(format!("NOT_FOUND: no asset {name}"));
    }
    Ok(metadata)
}

fn read_asset(root: &Path, allowed: bool, name: &str) -> Result<Vec<u8>, String> {
    let metadata = asset_metadata(root, allowed, name)?;
    if metadata.len() > MAX_ASSET_BYTES {
        return Err(format!(
            "LIMIT_EXCEEDED: asset {name} is larger than 64 MiB"
        ));
    }
    let path = asset_path(root, allowed, name)?;
    std::fs::read(&path).map_err(|error| format!("IO: {error}"))
}

fn asset_size(root: &Path, allowed: bool, name: &str) -> Result<u64, String> {
    Ok(asset_metadata(root, allowed, name)?.len())
}

/// `read` returns the bytes, or `nil, reason`.
fn asset_bytes_value(lua: &Lua, result: Result<Vec<u8>, String>) -> mlua::Result<MultiValue> {
    let mut out = MultiValue::new();
    match result {
        Ok(bytes) => out.push_back(Value::String(lua.create_string(&bytes)?)),
        Err(reason) => {
            out.push_back(Value::Nil);
            out.push_back(Value::String(lua.create_string(&reason)?));
        }
    }
    Ok(out)
}

/// `size` returns the byte count, or `nil, reason`.
fn asset_size_value(lua: &Lua, result: Result<u64, String>) -> mlua::Result<MultiValue> {
    let mut out = MultiValue::new();
    match result {
        Ok(size) => out.push_back(Value::Integer(size as i64)),
        Err(reason) => {
            out.push_back(Value::Nil);
            out.push_back(Value::String(lua.create_string(&reason)?));
        }
    }
    Ok(out)
}

fn read_package_config(root: &Path) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(root.join("config.toml")).ok()?;
    let table: toml::Table = toml::from_str(&text).ok()?;
    serde_json::to_value(table).ok()
}

#[cfg(test)]
mod tests;
