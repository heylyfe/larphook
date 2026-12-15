//! The runtime: the ordered startup sequence, package loading and the script
//! thread. Everything here runs off the game thread, because the upstream
//! loader gives a native mod no callbacks (see `docs/UPSTREAM_ANALYSIS.md`).

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::ffi::{CStr, CString, c_char};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use larphook_core::buildinfo::{
    BuildInfo, CompatibilityManifest, CompatibilityStatus, ExeHashDecision, SignaturePolicy,
    check_executable, sha256_reader,
};
use larphook_core::capabilities::CapabilitySet;
use larphook_core::config::Config;
use larphook_core::error::{ErrorCode, LarpError, LarpResult};
use larphook_core::lifecycle::LifecycleState;
use larphook_core::logging::{LogLevel, Logger};
use larphook_core::paths::Layout;
use larphook_diagnostics::{SessionRecord, SessionTracker};
use larphook_events::{Event, EventBus, names};
#[cfg_attr(windows, allow(unused_imports))]
use larphook_host::{DetachedHost, GameHost, HostBuild, NativePluginLoader, UnsupportedLoader};
use larphook_lua::{LuaLimits, ScriptHost};
use larphook_packages::{ModManifest, Rejection, TrustStore};
use larphook_scheduler::{Scheduler, SchedulerLimits};
use serde_json::json;

mod load;
mod watch;
use load::{PackageLoader, check_signature, load_packages, mod_permissions};
use watch::{PackageWatcher, WatchChange};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

// ---- Native plugin ABI state. Set once by `Runtime::start`.
static API_LOG: OnceLock<Arc<Logger>> = OnceLock::new();
static API_CAPABILITIES: OnceLock<CapabilitySet> = OnceLock::new();
static API_VERSION: OnceLock<CString> = OnceLock::new();
static API: OnceLock<larphook_core::abi::LarpHookApiV1> = OnceLock::new();

/// The C ABI handed to native plugins through `LarpHook_GetAPI`.
pub fn api() -> &'static larphook_core::abi::LarpHookApiV1 {
    API.get_or_init(|| {
        larphook_core::abi::LarpHookApiV1::new(api_log, api_has_capability, api_version)
    })
}

unsafe extern "C" fn api_log(level: u32, message: *const c_char) {
    // No panic may cross the C boundary.
    let _ = std::panic::catch_unwind(|| {
        if message.is_null() {
            return;
        }
        // SAFETY: the plugin contract requires a NUL-terminated string.
        let Ok(text) = unsafe { CStr::from_ptr(message) }.to_str() else {
            return;
        };
        let Some(logger) = API_LOG.get() else { return };
        let level = match level {
            0 => LogLevel::Error,
            1 => LogLevel::Warn,
            2 => LogLevel::Info,
            3 => LogLevel::Debug,
            _ => LogLevel::Trace,
        };
        logger.log(level, "native", None, None, text);
    });
}

unsafe extern "C" fn api_has_capability(name: *const c_char) -> u32 {
    let checked = std::panic::catch_unwind(|| {
        if name.is_null() {
            return 0;
        }
        // SAFETY: the plugin contract requires a NUL-terminated string.
        let Ok(name) = unsafe { CStr::from_ptr(name) }.to_str() else {
            return 0;
        };
        u32::from(
            API_CAPABILITIES
                .get()
                .is_some_and(|capabilities| capabilities.has(name)),
        )
    });
    checked.unwrap_or(0)
}

unsafe extern "C" fn api_version() -> *const c_char {
    API_VERSION
        .get()
        .map(|version| version.as_ptr())
        .unwrap_or(std::ptr::null())
}

fn install_api_state(logger: Arc<Logger>, capabilities: CapabilitySet) {
    let _ = API_LOG.set(logger);
    let _ = API_CAPABILITIES.set(capabilities);
    let _ = API_VERSION.set(CString::new(VERSION).unwrap_or_default());
}

/// Set from `DllMain` on process detach. Checked by the runtime loop.
static SHUTDOWN: AtomicBool = AtomicBool::new(false);

/// The log path from the DLL startup, so process detach can append the last
/// line without taking the logger lock.
static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();
/// Set when a final `shutdown` line was already written.
static SHUTDOWN_LOGGED: AtomicBool = AtomicBool::new(false);

pub fn signal_shutdown() {
    SHUTDOWN.store(true, Ordering::SeqCst);
}

/// Called from `DllMain` on `DLL_PROCESS_DETACH`.
///
/// When Windows says the process is terminating, this appends a final
/// `shutdown` line inside the LarpHook log folder without taking the logger
/// lock. Every error is ignored and no panic may escape, because the loader
/// lock is held here.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn process_detach(process_terminating: bool) {
    SHUTDOWN.store(true, Ordering::SeqCst);
    if !process_terminating {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        let Some(path) = LOG_PATH.get() else {
            return;
        };
        if SHUTDOWN_LOGGED.swap(true, Ordering::SeqCst) {
            return;
        }
        use std::io::Write;
        let line = format!(
            "[{}] [INFO ] [core] shutdown\n",
            larphook_core::logging::timestamp(SystemTime::now())
        );
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = file.write_all(line.as_bytes());
            let _ = file.flush();
        }
    });
}

pub fn shutdown_requested() -> bool {
    SHUTDOWN.load(Ordering::SeqCst)
}

#[derive(Debug, Clone, Default)]
pub struct StartOptions {
    /// Ignore config.framework.enabled and load nothing but diagnostics.
    pub safe_mode: bool,
}

/// The DLL and process paths shown in the loader proof line.
struct LoaderInfo {
    dll: PathBuf,
    process: PathBuf,
}

/// Backends a caller may inject into the script host. A `None` field keeps the
/// loader default, which records or refuses and never touches a game. The
/// command-line mock uses this to see every call a mod makes.
#[derive(Clone, Default)]
pub struct ScriptBackends {
    pub audio: Option<Arc<dyn larphook_host::AudioHost>>,
    pub ui: Option<Arc<dyn larphook_host::UiHost>>,
    pub draw: Option<Arc<dyn larphook_host::DrawHost>>,
    pub world: Option<Arc<dyn larphook_host::WorldHost>>,
    pub clock: Option<Arc<dyn larphook_host::ClockHost>>,
    pub input: Option<Arc<dyn larphook_host::InputHost>>,
}

#[derive(Debug, Clone)]
pub struct StartupReport {
    pub loaded: Vec<String>,
    pub rejected: Vec<Rejection>,
    pub recovered: Option<SessionRecord>,
    pub capabilities: CapabilitySet,
    pub lifecycle: LifecycleState,
}

pub struct Runtime {
    layout: Layout,
    config: Config,
    logger: Arc<Logger>,
    bus: Arc<EventBus>,
    scripts: ScriptHost,
    session: SessionTracker,
    report: StartupReport,
    host: Arc<dyn GameHost>,
    native: Vec<LoadedNative>,
    started: Instant,
    error_counts: HashMap<String, u32>,
    last_reload_poll: Instant,
    /// Last seen `config.toml` bytes per Lua mod, for the config watch.
    config_snapshots: HashMap<String, Option<Vec<u8>>>,
    /// `compatibility.toml`'s signature policy, and the keys the user trusts.
    signature_policy: SignaturePolicy,
    trust: TrustStore,
    /// Package folder to mod id, for the watcher.
    folders: HashMap<PathBuf, String>,
    /// Development-mode watcher. `None` means marker polling instead.
    watcher: Option<PackageWatcher>,
    /// `compatibility.toml`'s `hot_reload`. Off unless the player turns it on.
    hot_reload: bool,
    /// The files a refused reload saw, keyed by mod id. While they stay the
    /// same, the runtime does not try again and does not log again.
    reload_failures: HashMap<String, String>,
}

struct LoadedNative {
    id: String,
    plugin: larphook_host::GuardedPlugin,
}

/// The mod whose Lua code is running on this thread, or `None` outside a mod.
///
/// A host is shared by every loaded mod, so this is how a host tells them
/// apart. The command-line mock uses it to name the mod on each log line.
pub fn current_mod_id() -> Option<String> {
    larphook_lua::current_mod_id()
}

pub enum Startup {
    /// `framework.enabled = false`: nothing is started.
    Disabled,
    Running(Box<Runtime>),
}

impl Runtime {
    /// Run the startup sequence. A failure returns a diagnostic; the caller
    /// must not continue with a half-started runtime.
    pub fn start(
        layout: Layout,
        host: Arc<dyn GameHost>,
        options: StartOptions,
    ) -> LarpResult<Startup> {
        Self::start_with_loader(layout, host, options, default_loader())
    }

    /// Start with a specific native plugin loader. The DLL passes the Windows
    /// loader; tests pass a mock.
    pub fn start_with_loader(
        layout: Layout,
        host: Arc<dyn GameHost>,
        options: StartOptions,
        loader: Box<dyn NativePluginLoader>,
    ) -> LarpResult<Startup> {
        Self::start_with_backends(layout, host, options, loader, ScriptBackends::default())
    }

    /// Start with injected script backends. Without them the loader defaults
    /// are used: audio and prompts are recorded by null backends, and drawing
    /// and world reads are refused.
    pub fn start_with_backends(
        layout: Layout,
        host: Arc<dyn GameHost>,
        options: StartOptions,
        loader: Box<dyn NativePluginLoader>,
        backends: ScriptBackends,
    ) -> LarpResult<Startup> {
        Self::start_inner(layout, host, options, loader, backends, None)
    }

    fn start_inner(
        layout: Layout,
        host: Arc<dyn GameHost>,
        options: StartOptions,
        loader: Box<dyn NativePluginLoader>,
        backends: ScriptBackends,
        loader_info: Option<&LoaderInfo>,
    ) -> LarpResult<Startup> {
        let directory_warning = layout.ensure_dirs().err();
        let (config, warnings) = Config::load(&layout.config_path());
        let logger = Arc::new(Logger::new(
            config.logging.level,
            layout.log_path(),
            config.logging.max_file_size_mb.saturating_mul(1024 * 1024),
            config.logging.retained_files,
        ));
        let _ = larphook_core::logging::install(Arc::clone(&logger));
        if let Some(info) = loader_info {
            let _ = LOG_PATH.set(logger.path());
            let message = larphook_core::logging::loader_loaded_message(
                VERSION,
                &info.dll,
                &info.process,
                &larphook_core::logging::timestamp(SystemTime::now()),
            );
            logger.log_always("loader", &message);
        }
        logger.log(
            LogLevel::Info,
            "core",
            None,
            None,
            &format!("LarpHook {VERSION} starting in {}", layout.root().display()),
        );
        if let Some(error) = directory_warning {
            logger.log(
                LogLevel::Warn,
                "core",
                None,
                Some(ErrorCode::Io),
                &format!(
                    "some LarpHook folders cannot be written: {}. The runtime keeps running without them.",
                    error.message
                ),
            );
        }
        for warning in &warnings {
            logger.log(LogLevel::Warn, "config", None, None, warning);
        }

        let build = host.build_info();
        logger.log(
            LogLevel::Info,
            "host",
            None,
            None,
            &format!(
                "host release {} ({}, executable {}, adapter {})",
                build.release,
                build.architecture,
                build.short_hash(),
                build.adapter_version
            ),
        );
        if !config.framework.enabled {
            logger.log(
                LogLevel::Info,
                "core",
                None,
                None,
                "framework.enabled = false: not starting",
            );
            return Ok(Startup::Disabled);
        }

        // `compatibility.toml` decides the executable hash pin, the signature
        // policy and the build check. The hash check runs before any package
        // is touched, so `require` refuses before anything is loaded.
        let compatibility_manifest = load_compatibility(&layout, &build, &logger)?;
        if let Some(manifest) = &compatibility_manifest {
            apply_exe_hash(&layout, manifest, &logger)?;
        }

        let (mut session, previous, session_warning) = SessionTracker::begin_best_effort(
            layout.session_path(),
            VERSION,
            &format!("{}:{}", build.release, build.short_hash()),
        );
        if let Some(error) = session_warning {
            logger.log(
                LogLevel::Warn,
                "core",
                None,
                Some(error.code),
                &format!(
                    "the session file cannot be written: {}. The runtime keeps running without it.",
                    error.message
                ),
            );
        }
        if let Some(previous) = &previous {
            logger.log(
                LogLevel::Warn,
                "recovery",
                None,
                None,
                &format!(
                    "the previous session did not shut down cleanly (stage {}, last package {:?}); packages are not blamed automatically",
                    previous.stage, previous.last_package
                ),
            );
            let _ = session.startup_error("previous session ended without a clean shutdown");
        }

        let mut capabilities = host.capabilities();
        let mut report = StartupReport {
            loaded: Vec::new(),
            rejected: Vec::new(),
            recovered: previous,
            capabilities: capabilities.clone(),
            lifecycle: host.lifecycle_state(),
        };

        // Policy for signed packages. `compatibility.toml` decides; without one
        // the default is `warn`, so nothing is refused by surprise.
        let mut signature_policy = SignaturePolicy::default();
        let mut hot_reload = false;
        if let Some(manifest) = &compatibility_manifest {
            signature_policy = manifest.signature;
            let logging = manifest.logging;
            logger.set_rotation(
                logging.max_file_size_mb.saturating_mul(1024 * 1024),
                logging.retained_files,
            );
            logger.log(
                LogLevel::Info,
                "core",
                None,
                None,
                &format!(
                    "log rotation: {} MiB per file, {} old file(s) kept",
                    logging.max_file_size_mb, logging.retained_files
                ),
            );
            hot_reload = manifest.hot_reload;
            if signature_policy != SignaturePolicy::Warn {
                logger.log(
                    LogLevel::Info,
                    "packages",
                    None,
                    None,
                    &format!("signature policy: {signature_policy}"),
                );
            }
            let compatibility = manifest.check(&build);
            match compatibility.status {
                CompatibilityStatus::Verified => {
                    logger.log(
                        LogLevel::Info,
                        "host",
                        None,
                        None,
                        "compatible build detected",
                    );
                }
                CompatibilityStatus::Incompatible => {
                    for problem in &compatibility.problems {
                        logger.log(
                            LogLevel::Warn,
                            "host",
                            None,
                            Some(ErrorCode::IncompatibleBuild),
                            problem,
                        );
                    }
                    logger.log(
                        LogLevel::Warn,
                        "host",
                        None,
                        None,
                        "unknown build: game capabilities stay disabled",
                    );
                }
            }

            capabilities = compatibility.capabilities;
        }
        logger.log(
            LogLevel::Info,
            "packages",
            None,
            None,
            if hot_reload {
                "hot reload is on: a changed Lua package is reloaded after 300 ms of quiet"
            } else {
                "hot reload is off: set hot_reload = true in compatibility.toml to reload a changed package"
            },
        );
        report.capabilities = capabilities.clone();
        install_api_state(Arc::clone(&logger), capabilities.clone());

        let scheduler =
            std::rc::Rc::new(std::cell::RefCell::new(Scheduler::new(SchedulerLimits {
                maximum_jobs: config.lua.maximum_timers.saturating_mul(16).max(256),
                maximum_jobs_per_tick: 256,
            })));
        let bus = Arc::new(EventBus::new(1024));
        let mut scripts = ScriptHost::new(
            Arc::clone(&bus),
            std::rc::Rc::clone(&scheduler),
            layout.data_dir(),
            Arc::clone(&logger),
            capabilities.clone(),
        );
        if let Some(audio) = backends.audio {
            scripts = scripts.with_audio(audio);
        }
        if let Some(ui) = backends.ui {
            scripts = scripts.with_ui(ui);
        }
        if let Some(draw) = backends.draw {
            scripts = scripts.with_draw(draw);
        }
        if let Some(world) = backends.world {
            scripts = scripts.with_world(world);
        }
        if let Some(clock) = backends.clock {
            scripts = scripts.with_clock(clock);
        }
        if let Some(input) = backends.input {
            scripts = scripts.with_input(input);
        }
        let mut native = Vec::new();
        scripts.set_lifecycle(host.lifecycle_state());

        let trust = {
            let (store, problem) = TrustStore::load(&layout.trust_store_path());
            if let Some(problem) = problem {
                logger.log(LogLevel::Warn, "packages", None, None, &problem);
            }
            store
        };

        if let Err(error) = session.stage("packages") {
            log_session_warning(&logger, &error);
        }
        let safe_mode = config.framework.safe_mode || options.safe_mode;
        if safe_mode {
            logger.log(
                LogLevel::Warn,
                "packages",
                None,
                None,
                "safe mode: no packages are loaded",
            );
        } else {
            load_packages(
                PackageLoader {
                    layout: &layout,
                    config: &config,
                    logger: &logger,
                    loader: loader.as_ref(),
                    signature_policy,
                    trust: &trust,
                },
                &mut scripts,
                &mut native,
                &mut session,
                &mut report,
            );
        }

        if let Err(error) = session.stage("running") {
            log_session_warning(&logger, &error);
        }
        logger.log(
            LogLevel::Info,
            "core",
            None,
            None,
            &format!(
                "initialised with {} package(s); capabilities: {}",
                report.loaded.len(),
                report.capabilities.iter().collect::<Vec<_>>().join(", ")
            ),
        );

        let mut runtime = Self {
            layout,
            config,
            logger,
            bus,
            scripts,
            session,
            report,
            host,
            native,
            started: Instant::now(),
            error_counts: HashMap::new(),
            last_reload_poll: Instant::now(),
            config_snapshots: HashMap::new(),
            signature_policy,
            trust,
            folders: HashMap::new(),
            watcher: None,
            hot_reload,
            reload_failures: HashMap::new(),
        };
        // Record each mod's config as it was at load, so the watch reacts to
        // edits only, not to the file that was already there.
        runtime.seed_config_snapshots();
        runtime.seed_folders();
        runtime.start_watcher();
        runtime.bus.dispatch(Event::with_payload(
            names::LIFECYCLE_CHANGED,
            json!({ "state": runtime.report.lifecycle.as_str() }),
        ))?;
        runtime.bus.dispatch(Event::with_payload(
            names::FRAMEWORK_READY,
            json!({
                "version": VERSION,
                "lifecycle": runtime.report.lifecycle.as_str(),
                "capabilities": runtime.report.capabilities.to_vec(),
            }),
        ))?;
        for id in &runtime.report.loaded {
            let _ = runtime
                .bus
                .dispatch(Event::with_payload(names::MOD_ENABLED, json!({ "id": id })));
        }
        Ok(Startup::Running(Box::new(runtime)))
    }

    pub fn bus(&self) -> &Arc<EventBus> {
        &self.bus
    }

    pub fn logger(&self) -> &Arc<Logger> {
        &self.logger
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn report(&self) -> &StartupReport {
        &self.report
    }

    pub fn lifecycle(&self) -> LifecycleState {
        self.host.lifecycle_state()
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Timer callbacks that have run since the runtime started.
    pub fn fired_timers(&self) -> u64 {
        self.scripts.fired_timers()
    }

    /// Reload one mod from its package folder. On failure the running script
    /// stays untouched.
    pub fn reload(&mut self, id: &str) -> LarpResult<()> {
        let root = self
            .layout
            .packages_dir()
            .join(id)
            .canonicalize()
            .ok()
            .filter(|path| path.join("mod.toml").is_file())
            .or_else(|| find_package_root(&self.layout, id));
        let Some(root) = root else {
            return Err(LarpError::new(
                ErrorCode::NotFound,
                format!("no installed package has the id {id}"),
            ));
        };
        if self.native.iter().any(|loaded| loaded.id == id) {
            return Err(LarpError::new(
                ErrorCode::Unsupported,
                format!(
                    "{id}: a native plugin cannot be reloaded while the game runs; restart LarpCity to load the new DLL. To fix: close the game, replace the DLL in the package, then start it again."
                ),
            ));
        }
        let manifest = ModManifest::load(&root.join("mod.toml"))?;
        // The folder may have changed since it loaded, so check the policy and
        // the permissions again. A refused reload keeps the running script.
        manifest.check_permissions(
            self.config.security.allow_native_packages,
            self.config.security.allow_network_access,
        )?;
        check_signature(self.signature_policy, &self.trust, id, &root, &self.logger)?;
        self.scripts.reload(
            id,
            &root,
            &manifest.r#mod.entry,
            mod_permissions(&manifest),
            LuaLimits::from_config(&self.config.lua),
        )?;
        let _ = self.bus.dispatch(Event::with_payload(
            names::MOD_RELOADED,
            json!({ "id": id }),
        ));
        Ok(())
    }

    /// Unload one mod and keep every other mod running. The reason goes in the
    /// log with the mod id. Returns false when that mod is not loaded.
    pub fn unload(&mut self, id: &str, reason: &str) -> bool {
        if !self.report.loaded.iter().any(|loaded| loaded == id) {
            return false;
        }
        self.unload_mod(id, reason);
        true
    }

    /// Hot reload only: act on what the file watcher saw.
    fn poll_changes(&mut self) {
        if !self.hot_reload {
            return;
        }
        if self.watcher.is_some() {
            self.poll_watcher();
        } else {
            self.poll_reload_requests();
        }
    }

    /// Reload each changed mod once and unload a mod whose folder is gone.
    /// The debounce lives in the watcher, so a burst of writes is one reload.
    fn poll_watcher(&mut self) {
        let Some(watcher) = self.watcher.as_mut() else {
            return;
        };
        let changes = watcher.poll();
        for change in changes {
            match change {
                WatchChange::Marker(id) => {
                    self.reload_with_reason(&id, "reload requested by marker")
                }
                WatchChange::Folder {
                    folder,
                    config_only,
                } => {
                    let root = self.layout.packages_dir().join(&folder);
                    let Some(id) = self.folders.get(&root).cloned() else {
                        continue;
                    };
                    if !self.report.loaded.iter().any(|loaded| loaded == &id) {
                        continue;
                    }
                    if !root.join("mod.toml").is_file() {
                        self.unload_mod(&id, "package folder removed, unloaded");
                        continue;
                    }
                    if config_only {
                        // Compare the bytes, so a save that changes nothing does
                        // not reload the mod.
                        let current = std::fs::read(root.join("config.toml")).ok();
                        if self.config_snapshots.get(&id) == Some(&current) {
                            continue;
                        }
                        self.config_snapshots.insert(id.clone(), current);
                        self.reload_with_reason(&id, "config.toml changed, reloaded");
                    } else {
                        self.reload_with_reason(&id, "file changed, reloaded");
                    }
                }
            }
        }
    }

    /// Reload one loaded mod and log the outcome. A failed reload keeps the
    /// running script. The refused files are remembered, so the same failure
    /// is tried and logged once, not on every tick.
    fn reload_with_reason(&mut self, id: &str, reason: &str) {
        if !self.report.loaded.iter().any(|loaded| loaded == id) {
            return;
        }
        let Some(root) = find_package_root(&self.layout, id) else {
            return;
        };
        let fingerprint = package_fingerprint(&root);
        if self.reload_failures.get(id) == Some(&fingerprint) {
            return;
        }
        match self.reload(id) {
            Ok(()) => {
                self.reload_failures.remove(id);
                self.config_snapshots
                    .insert(id.to_owned(), std::fs::read(root.join("config.toml")).ok());
                self.logger
                    .log(LogLevel::Info, "packages", Some(id), None, reason);
            }
            Err(error) => {
                self.reload_failures.insert(id.to_owned(), fingerprint);
                self.logger.log(
                    LogLevel::Warn,
                    "packages",
                    Some(id),
                    Some(error.code),
                    &format!(
                        "a file changed, but the new version is refused: {}. The old version keeps running; the runtime waits for the next file change.",
                        error.message
                    ),
                );
            }
        }
    }

    /// Unload a Lua mod whose package folder was deleted. A native plugin
    /// cannot be unloaded, so it is reported and stays until a restart.
    fn unload_mod(&mut self, id: &str, reason: &str) {
        if self.native.iter().any(|loaded| loaded.id == id) {
            self.logger.log(
                LogLevel::Warn,
                "packages",
                Some(id),
                None,
                &format!("{reason}; a native plugin stays loaded until the game restarts"),
            );
            return;
        }
        self.scripts.unload(id);
        self.report.loaded.retain(|loaded| loaded != id);
        self.config_snapshots.remove(id);
        self.error_counts.remove(id);
        self.reload_failures.remove(id);
        self.folders.retain(|_, loaded| loaded != id);
        self.logger
            .log(LogLevel::Warn, "packages", Some(id), None, reason);
        let _ = self.bus.dispatch(Event::with_payload(
            names::MOD_DISABLED,
            json!({ "id": id }),
        ));
    }

    /// Start the file watcher in development mode. When the platform cannot
    /// watch, the marker polling below keeps working instead.
    fn start_watcher(&mut self) {
        if !self.hot_reload {
            return;
        }
        let directory = self.layout.packages_dir();
        match PackageWatcher::start(&directory) {
            Ok(watcher) => {
                self.watcher = Some(watcher);
                self.logger.log(
                    LogLevel::Info,
                    "packages",
                    None,
                    None,
                    &format!("watching {} for changes", directory.display()),
                );
            }
            Err(reason) => {
                self.logger.log(
                    LogLevel::Warn,
                    "packages",
                    None,
                    Some(ErrorCode::Unsupported),
                    &format!("{reason}; falling back to marker polling every 250 ms"),
                );
            }
        }
    }

    /// Map each loaded mod to its package folder, so a watcher event for a
    /// folder can be turned into a mod id, including after the folder is gone.
    fn seed_folders(&mut self) {
        for id in self.report.loaded.clone() {
            if let Some(root) = find_package_root(&self.layout, &id) {
                self.folders.insert(root, id);
            }
        }
    }

    /// Fallback when no watcher is available: a `.reload-<id>` marker in
    /// `packages/` asks for a reload, and a changed `config.toml` asks for one
    /// too. `larphook-cli mods reload` writes the marker. Polled at most four
    /// times a second, so the check is negligible.
    fn poll_reload_requests(&mut self) {
        if !self.hot_reload {
            return;
        }
        if self.last_reload_poll.elapsed() < Duration::from_millis(250) {
            return;
        }
        self.last_reload_poll = Instant::now();
        let directory = self.layout.packages_dir();
        let Ok(entries) = std::fs::read_dir(&directory) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(id) = name.strip_prefix(".reload-") else {
                continue;
            };
            let _ = std::fs::remove_file(entry.path());
            if !self.report.loaded.iter().any(|loaded| loaded == id) {
                continue;
            }
            match self.reload(id) {
                Ok(()) => self.logger.log(
                    LogLevel::Info,
                    "packages",
                    Some(id),
                    None,
                    "reload requested by marker",
                ),
                Err(error) => self.logger.log(
                    LogLevel::Warn,
                    "packages",
                    Some(id),
                    Some(error.code),
                    &format!("reload failed, old script kept: {}", error.message),
                ),
            };
        }
        self.poll_config_changes();
    }

    /// Record the `config.toml` bytes of every loaded Lua mod.
    fn seed_config_snapshots(&mut self) {
        for id in self.report.loaded.clone() {
            if self.scripts.script(&id).is_none() {
                continue;
            }
            let Some(root) = find_package_root(&self.layout, &id) else {
                continue;
            };
            self.config_snapshots
                .insert(id, std::fs::read(root.join("config.toml")).ok());
        }
    }

    /// Development mode only: when a loaded Lua mod's `config.toml` changes,
    /// reload that mod so the new values take effect without a restart. The
    /// bytes are compared, so a save that keeps the same content does nothing,
    /// and a file that appears or disappears counts as a change.
    fn poll_config_changes(&mut self) {
        let mut changed = Vec::new();
        for id in self.report.loaded.clone() {
            if self.scripts.script(&id).is_none() {
                continue;
            }
            let Some(root) = find_package_root(&self.layout, &id) else {
                continue;
            };
            let current = std::fs::read(root.join("config.toml")).ok();
            match self.config_snapshots.entry(id.clone()) {
                Entry::Occupied(mut slot) => {
                    if *slot.get() != current {
                        slot.insert(current);
                        changed.push(id);
                    }
                }
                // First look: record the file as it is, so loading is not a change.
                Entry::Vacant(slot) => {
                    slot.insert(current);
                }
            }
        }
        for id in changed {
            self.reload_with_reason(&id, "config.toml changed, reloaded");
        }
    }

    /// One scheduler turn. `now_ms` is monotonic time supplied by the caller.
    pub fn tick(&mut self, now_ms: u64) {
        self.poll_changes();
        let budget = Duration::from_secs_f64(self.config.scheduler.frame_budget_ms / 1000.0);
        self.scripts.pump(now_ms, budget);

        let errors = self.scripts.scheduler.borrow_mut().take_errors();
        for error in errors {
            self.logger.log(
                LogLevel::Error,
                "lua",
                Some(&error.owner),
                Some(ErrorCode::InternalError),
                &error.message,
            );
            *self.error_counts.entry(error.owner).or_insert(0) += 1;
        }
        let threshold = self.config.lua.error_quarantine_threshold;
        let suspects: Vec<String> = self
            .scripts
            .scripts()
            .iter()
            .filter(|script| {
                let counted = self.error_counts.get(&script.id).copied().unwrap_or(0);
                counted + script.errors() >= threshold
            })
            .map(|script| script.id.clone())
            .collect();
        for id in suspects {
            let _ = self.scripts.unload(&id);
            self.report.loaded.retain(|loaded| loaded != &id);
            self.logger.log(
                LogLevel::Warn,
                "lua",
                Some(&id),
                None,
                &format!("quarantined after {threshold} errors"),
            );
            let _ = self.bus.dispatch(Event::with_payload(
                names::MOD_ERROR,
                json!({ "id": id, "reason": "error threshold reached" }),
            ));
        }
    }

    /// Stop every script, mark the session clean and flush the log.
    pub fn shutdown(mut self) {
        for mut loaded in self.native.drain(..).rev() {
            self.logger
                .log(LogLevel::Info, "native", Some(&loaded.id), None, "shutdown");
            loaded.plugin.shutdown();
        }
        let ids: Vec<String> = self
            .scripts
            .scripts()
            .iter()
            .map(|s| s.id.clone())
            .collect();
        for id in ids {
            self.scripts.unload(&id);
        }
        let _ = self.bus.dispatch(Event::new(names::FRAMEWORK_SHUTDOWN));
        if let Err(error) = self.session.finish() {
            self.logger.log(
                LogLevel::Warn,
                "core",
                None,
                Some(error.code),
                &error.message,
            );
        }
        self.logger
            .log(LogLevel::Info, "core", None, None, "stopped");
        self.logger.log_always("core", "shutdown");
        self.logger.flush();
        SHUTDOWN_LOGGED.store(true, Ordering::SeqCst);
    }
}

fn default_loader() -> Box<dyn NativePluginLoader> {
    #[cfg(windows)]
    {
        Box::new(larphook_win::WinPluginLoader)
    }
    #[cfg(not(windows))]
    {
        Box::new(UnsupportedLoader)
    }
}

/// A digest of the files a reload reads. A refused edit keeps the same digest
/// until the author changes the file, so the runtime can wait instead of
/// retrying and logging on every tick.
fn package_fingerprint(root: &Path) -> String {
    let mut bytes = std::fs::read(root.join("mod.toml")).unwrap_or_default();
    if let Ok(manifest) = ModManifest::load(&root.join("mod.toml")) {
        bytes.push(0);
        bytes.extend_from_slice(
            &std::fs::read(root.join(&manifest.r#mod.entry)).unwrap_or_default(),
        );
    }
    sha256_reader(bytes.as_slice()).unwrap_or_default()
}

fn find_package_root(layout: &Layout, id: &str) -> Option<std::path::PathBuf> {
    let entries = std::fs::read_dir(layout.packages_dir()).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let manifest = path.join("mod.toml");
        if path.is_dir()
            && manifest.is_file()
            && ModManifest::load(&manifest).is_ok_and(|manifest| manifest.id() == id)
        {
            return Some(path);
        }
    }
    None
}

fn load_compatibility(
    layout: &Layout,
    build: &BuildInfo,
    logger: &Logger,
) -> LarpResult<Option<CompatibilityManifest>> {
    let path = layout.larphook_dir().join("compatibility.toml");
    if !path.exists() {
        logger.log(
            LogLevel::Info,
            "host",
            None,
            None,
            &format!(
                "no compatibility.toml: game capabilities disabled (host {})",
                build.short_hash()
            ),
        );
        return Ok(None);
    }
    // A file a stranger could write is size-checked before it is parsed.
    let text = larphook_core::text::read(
        &path,
        "compatibility.toml",
        larphook_core::buildinfo::MAX_COMPATIBILITY_BYTES as u64,
    )?;
    let manifest = CompatibilityManifest::parse(&text)?;
    Ok(Some(manifest))
}

fn log_session_warning(logger: &Logger, error: &LarpError) {
    logger.log(
        LogLevel::Warn,
        "core",
        None,
        Some(error.code),
        &format!(
            "the session file cannot be updated: {}. The runtime keeps running without it.",
            error.message
        ),
    );
}

/// Full path of the process executable for the loader proof line.
#[cfg(windows)]
fn process_path() -> PathBuf {
    larphook_win::process_path().unwrap_or_else(|| PathBuf::from("<unknown>"))
}

#[cfg(not(windows))]
fn process_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("<unknown>"))
}

/// Start the runtime from the DLL path. Called on a thread that is not the
/// game thread; blocking here is fine and expected. The layout comes from the
/// DLL path, so the working directory never matters. A second copy of the DLL
/// under the same Larp folder returns early and starts nothing.
pub fn start_from_dll(dll: &Path) {
    let dll = std::path::absolute(dll).unwrap_or_else(|_| dll.to_path_buf());
    let Ok(layout) = Layout::from_dll(&dll) else {
        return;
    };
    #[cfg(windows)]
    if !larphook_win::claim_runtime_once(layout.root()) {
        return;
    }
    let loader = LoaderInfo {
        dll,
        process: process_path(),
    };
    let build = host_build_info(&layout, &host_build(&layout));
    let host = Arc::new(DetachedHost::new(build));
    match Runtime::start_inner(
        layout.clone(),
        host,
        StartOptions::default(),
        default_loader(),
        ScriptBackends::default(),
        Some(&loader),
    ) {
        Ok(Startup::Disabled) => {}
        Ok(Startup::Running(mut runtime)) => {
            let idle = runtime.config.scheduler.idle_sleep_ms;
            while !shutdown_requested() {
                let now = runtime.elapsed_ms();
                runtime.tick(now);
                std::thread::sleep(Duration::from_millis(idle.max(1)));
            }
            runtime.shutdown();
        }
        Err(error) => {
            if let Some(logger) = larphook_core::logging::global() {
                logger.log(
                    LogLevel::Error,
                    "core",
                    None,
                    Some(error.code),
                    &format!("startup failed: {}", error.message),
                );
                logger.flush();
            }
        }
    }
}

/// Check the pinned executable hash. `off` and an empty pin do nothing; `warn`
/// logs one line and continues; `require` returns a clear error. A missing
/// file only ever warns.
fn apply_exe_hash(
    layout: &Layout,
    manifest: &CompatibilityManifest,
    logger: &Logger,
) -> LarpResult<()> {
    let report = check_executable(
        &layout.executable_path(),
        &manifest.build.executable_sha256,
        manifest.exe_hash,
    );
    match report.decision {
        ExeHashDecision::Skipped => {}
        ExeHashDecision::Match => {
            logger.log(
                LogLevel::Info,
                "host",
                None,
                None,
                &format!(
                    "executable hash matches the pinned value ({} bytes)",
                    report.size
                ),
            );
        }
        ExeHashDecision::Warn(message) => {
            logger.log(LogLevel::Warn, "host", None, None, &message);
        }
        ExeHashDecision::Refuse(error) => {
            logger.log(
                LogLevel::Error,
                "host",
                None,
                Some(error.code),
                &error.message,
            );
            return Err(error);
        }
    }
    Ok(())
}

/// What the game executable says about itself. The version resource holds the
/// release; an install without one keeps `unknown`.
#[cfg(windows)]
fn host_build(layout: &Layout) -> HostBuild {
    let exe = layout.executable_path();
    match larphook_win::release_string(&exe) {
        Some(release) => HostBuild::new(release, String::new()),
        None => HostBuild::default(),
    }
}

#[cfg(not(windows))]
fn host_build(_layout: &Layout) -> HostBuild {
    HostBuild::default()
}

fn host_build_info(layout: &Layout, host: &HostBuild) -> BuildInfo {
    let exe = layout.executable_path();
    let (hash, size) = match larphook_core::buildinfo::sha256_file(&exe) {
        Ok(hash) => {
            let size = std::fs::metadata(&exe).map(|meta| meta.len()).unwrap_or(0);
            (hash, size)
        }
        Err(_) => (String::new(), 0),
    };
    let release = match host.release.trim() {
        "" => "unknown".to_owned(),
        release => release.to_owned(),
    };
    let architecture = match host.architecture.trim() {
        "" => std::env::consts::ARCH.to_owned(),
        architecture => architecture.to_owned(),
    };
    BuildInfo {
        release,
        architecture,
        executable_sha256: hash,
        executable_size: size,
        larphook_version: VERSION.to_owned(),
        adapter_version: VERSION.to_owned(),
        capabilities: CapabilitySet::framework(),
    }
}

#[cfg(test)]
mod tests;
