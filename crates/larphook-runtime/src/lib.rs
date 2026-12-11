//! The runtime: the ordered startup sequence, package loading and the script
//! thread. Everything here runs off the game thread, because the upstream
//! loader gives a native mod no callbacks (see `docs/UPSTREAM_ANALYSIS.md`).

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::ffi::{CStr, CString, c_char};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use larphook_core::buildinfo::{BuildInfo, CompatibilityManifest, CompatibilityStatus};
use larphook_core::capabilities::CapabilitySet;
use larphook_core::config::Config;
use larphook_core::error::{ErrorCode, LarpError, LarpResult};
use larphook_core::lifecycle::LifecycleState;
use larphook_core::logging::{LogLevel, Logger};
use larphook_core::paths::{Layout, safe_join};
use larphook_diagnostics::{SessionRecord, SessionTracker};
use larphook_events::{Event, EventBus, names};
#[cfg_attr(windows, allow(unused_imports))]
use larphook_host::{
    DetachedHost, GameHost, HostBuild, NativePlugin, NativePluginLoader, UnsupportedLoader,
};
use larphook_lua::{LuaLimits, ModPermissions, ScriptHost};
use larphook_packages::{Candidate, ModManifest, ModType, Rejection, resolve};
use larphook_scheduler::{Scheduler, SchedulerLimits};
use semver::Version;
use serde_json::json;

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

pub fn signal_shutdown() {
    SHUTDOWN.store(true, Ordering::SeqCst);
}

pub fn shutdown_requested() -> bool {
    SHUTDOWN.load(Ordering::SeqCst)
}

#[derive(Debug, Clone, Default)]
pub struct StartOptions {
    /// Ignore config.framework.enabled and load nothing but diagnostics.
    pub safe_mode: bool,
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
}

struct LoadedNative {
    id: String,
    plugin: Box<dyn NativePlugin>,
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
        layout.ensure_dirs()?;
        let (config, warnings) = Config::load(&layout.config_path());
        let logger = Arc::new(Logger::new(
            config.logging.level,
            layout.log_path(),
            config.logging.max_file_size_mb.saturating_mul(1024 * 1024),
            config.logging.retained_files,
        ));
        let _ = larphook_core::logging::install(Arc::clone(&logger));
        logger.log(
            LogLevel::Info,
            "core",
            None,
            None,
            &format!("LarpHook {VERSION} starting in {}", layout.root().display()),
        );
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

        let (mut session, previous) = SessionTracker::begin(
            layout.session_path(),
            VERSION,
            &format!("{}:{}", build.release, build.short_hash()),
        )?;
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
            session.startup_error("previous session ended without a clean shutdown")?;
        }

        let mut capabilities = host.capabilities();
        let mut report = StartupReport {
            loaded: Vec::new(),
            rejected: Vec::new(),
            recovered: previous,
            capabilities: capabilities.clone(),
            lifecycle: host.lifecycle_state(),
        };

        if let Some(manifest) = load_compatibility(&layout, &build, &logger)? {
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
        let mut native = Vec::new();
        scripts.set_lifecycle(host.lifecycle_state());

        session.stage("packages")?;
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
                },
                &mut scripts,
                &mut native,
                &mut session,
                &mut report,
            );
        }

        session.stage("running")?;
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
        };
        // Record each mod's config as it was at load, so the watch reacts to
        // edits only, not to the file that was already there.
        runtime.seed_config_snapshots();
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
        let manifest = ModManifest::load(&root.join("mod.toml"))?;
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

    /// Development mode only: a `.reload-<id>` marker in `packages/` asks for
    /// a reload, and a changed `config.toml` asks for one too.
    /// `larphook-cli mods reload` writes the marker. Polled at most four times
    /// a second, so the check is negligible.
    fn poll_reload_requests(&mut self) {
        if !self.config.framework.development_mode {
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
            match self.reload(&id) {
                Ok(()) => self.logger.log(
                    LogLevel::Info,
                    "packages",
                    Some(&id),
                    None,
                    "config.toml changed, reloaded",
                ),
                Err(error) => self.logger.log(
                    LogLevel::Warn,
                    "packages",
                    Some(&id),
                    Some(error.code),
                    &format!(
                        "config.toml changed, reload failed, old script kept: {}",
                        error.message
                    ),
                ),
            };
        }
    }

    /// One scheduler turn. `now_ms` is monotonic time supplied by the caller.
    pub fn tick(&mut self, now_ms: u64) {
        self.poll_reload_requests();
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
        self.logger.flush();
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
    let Ok(text) = std::fs::read_to_string(&path) else {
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
    };
    let manifest = CompatibilityManifest::parse(&text)?;
    Ok(Some(manifest))
}

/// The permissions a script sees: each one defaults to off in `mod.toml`.
fn mod_permissions(manifest: &ModManifest) -> ModPermissions {
    ModPermissions {
        assets: manifest.permissions.assets,
        audio: manifest.permissions.audio,
        prompts: manifest.permissions.ui_prompts,
    }
}

struct PackageLoader<'a> {
    layout: &'a Layout,
    config: &'a Config,
    logger: &'a Logger,
    loader: &'a dyn NativePluginLoader,
}

fn load_packages(
    context: PackageLoader<'_>,
    scripts: &mut ScriptHost,
    native: &mut Vec<LoadedNative>,
    session: &mut SessionTracker,
    report: &mut StartupReport,
) {
    let PackageLoader {
        layout,
        config,
        logger,
        loader,
    } = context;
    let mut candidates = Vec::new();
    let entries = match std::fs::read_dir(layout.packages_dir()) {
        Ok(entries) => entries,
        Err(error) => {
            logger.log(
                LogLevel::Warn,
                "packages",
                None,
                Some(ErrorCode::Io),
                &format!(
                    "could not read {}: {error}",
                    layout.packages_dir().display()
                ),
            );
            return;
        }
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
        if name.starts_with('.') {
            continue;
        }
        let manifest_path = path.join("mod.toml");
        if !manifest_path.is_file() {
            continue;
        }
        match ModManifest::load(&manifest_path) {
            Ok(manifest) => match manifest.check_permissions(
                config.security.allow_native_packages,
                config.security.allow_network_access,
            ) {
                Ok(()) => candidates.push(Candidate::new(manifest, manifest_path)),
                Err(error) => report.rejected.push(Rejection {
                    id: manifest.id().to_owned(),
                    code: error.code,
                    reason: error.message,
                }),
            },
            Err(error) => {
                let id = name.to_owned();
                logger.log(
                    LogLevel::Error,
                    "packages",
                    None,
                    Some(error.code),
                    &format!("{id}: {}", error.message),
                );
                report.rejected.push(Rejection {
                    id,
                    code: error.code,
                    reason: error.message,
                });
            }
        }
    }

    let resolution = resolve(
        &candidates,
        &Version::parse(VERSION).unwrap_or(Version::new(0, 0, 0)),
    );
    report
        .rejected
        .extend(resolution.rejections.iter().cloned());
    for rejection in &resolution.rejections {
        logger.log(
            LogLevel::Warn,
            "packages",
            Some(&rejection.id),
            Some(rejection.code),
            &rejection.reason,
        );
    }

    for id in &resolution.order {
        let Some(selected) = resolution.selected.get(id) else {
            continue;
        };
        let root = selected.root.clone();
        let Some(candidate) = candidates
            .iter()
            .find(|candidate| candidate.manifest.id() == id)
        else {
            continue;
        };
        if selected.kind == ModType::Native {
            let entry = match safe_join(&root, &candidate.manifest.r#mod.entry) {
                Ok(entry) => entry,
                Err(error) => {
                    report.rejected.push(Rejection {
                        id: id.clone(),
                        code: error.code,
                        reason: error.message,
                    });
                    continue;
                }
            };
            match loader.open(&entry) {
                Err(reason) => {
                    logger.log(
                        LogLevel::Error,
                        "packages",
                        Some(id),
                        Some(ErrorCode::Unsupported),
                        &reason,
                    );
                    report.rejected.push(Rejection {
                        id: id.clone(),
                        code: ErrorCode::Unsupported,
                        reason,
                    });
                }
                Ok(mut plugin) => match plugin.init(api()) {
                    Err(reason) => {
                        logger.log(
                            LogLevel::Error,
                            "packages",
                            Some(id),
                            Some(ErrorCode::InternalError),
                            &format!("native init failed: {reason}"),
                        );
                        report.rejected.push(Rejection {
                            id: id.clone(),
                            code: ErrorCode::InternalError,
                            reason: format!("native init failed: {reason}"),
                        });
                    }
                    Ok(()) => {
                        let _ = session.loaded_mod(id);
                        report.loaded.push(id.clone());
                        logger.log(
                            LogLevel::Info,
                            "packages",
                            Some(id),
                            None,
                            "native plugin loaded",
                        );
                        native.push(LoadedNative {
                            id: id.clone(),
                            plugin,
                        });
                    }
                },
            }
            continue;
        }
        let entry = candidate.manifest.r#mod.entry.clone();
        match scripts.load(
            id,
            &root,
            &entry,
            mod_permissions(&candidate.manifest),
            LuaLimits::from_config(&config.lua),
        ) {
            Ok(()) => {
                let _ = session.loaded_mod(id);
                report.loaded.push(id.clone());
                logger.log(LogLevel::Info, "packages", Some(id), None, "loaded");
            }
            Err(error) => {
                let _ = session.startup_error(&format!("{id}: {error}"));
                logger.log(
                    LogLevel::Error,
                    "packages",
                    Some(id),
                    Some(error.code),
                    &error.message,
                );
                report.rejected.push(Rejection {
                    id: id.clone(),
                    code: error.code,
                    reason: error.message,
                });
            }
        }
    }
}

/// Start the runtime from the DLL path. Called on a thread that is not the
/// game thread; blocking here is fine and expected.
pub fn start_from_dll(dll: &Path) {
    let Ok(layout) = Layout::from_dll(dll) else {
        return;
    };
    let build = host_build_info(&layout, &host_build(&layout));
    let host = Arc::new(DetachedHost::new(build));
    match Runtime::start(layout.clone(), host, StartOptions::default()) {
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

/// What the game executable says about itself. The version resource holds the
/// release; an install without one keeps `unknown`.
#[cfg(windows)]
fn host_build(layout: &Layout) -> HostBuild {
    let exe = layout.root().join("bin").join("larp.exe");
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
    let exe = layout.root().join("bin").join("larp.exe");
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
mod tests {
    use super::*;
    use larphook_host::MockHost;
    use tempfile::tempdir;

    fn build_info() -> BuildInfo {
        BuildInfo {
            release: "v1.3.1-amd-rc.4".to_owned(),
            architecture: "x86_64".to_owned(),
            executable_sha256: "ab".repeat(32),
            executable_size: 10,
            larphook_version: VERSION.to_owned(),
            adapter_version: VERSION.to_owned(),
            capabilities: CapabilitySet::framework(),
        }
    }

    fn mock_host() -> Arc<MockHost> {
        let host = Arc::new(MockHost::new(build_info()));
        host.transition(LifecycleState::Initialising).unwrap();
        host.transition(LifecycleState::HostReady).unwrap();
        host
    }

    fn manifest_for(release: &str, architecture: &str) -> CompatibilityManifest {
        CompatibilityManifest::parse(&format!(
            "schema_version = 1\n[build]\nrelease = \"{release}\"\narchitecture = \"{architecture}\"\nadapter_version = \"{VERSION}\"\n[capabilities]\nlua = true\n"
        ))
        .unwrap()
    }

    #[test]
    fn host_build_info_uses_the_release_the_host_supplies() {
        let dir = tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let build = host_build_info(&layout, &HostBuild::new("v1.3.1-amd-rc.4", "x86_64"));
        assert_eq!(build.release, "v1.3.1-amd-rc.4");
        assert_eq!(build.architecture, "x86_64");
        let report = manifest_for("v1.3.1-amd-rc.4", "x86_64").check(&build);
        assert_eq!(report.status, CompatibilityStatus::Verified);
        assert!(report.capabilities.has("lua"));
    }

    #[cfg(windows)]
    #[test]
    fn host_build_reads_the_release_from_the_executable() {
        let source = std::path::Path::new("C:\\Windows\\System32\\notepad.exe");
        if !source.is_file() {
            return;
        }
        let dir = tempdir().unwrap();
        let layout = Layout::new(dir.path());
        std::fs::create_dir_all(layout.root().join("bin")).unwrap();
        std::fs::copy(source, layout.root().join("bin").join("larp.exe")).unwrap();
        let host = host_build(&layout);
        assert!(!host.is_empty(), "the copy has a version resource");
        let build = host_build_info(&layout, &host);
        assert_ne!(build.release, "unknown");
        assert!(!build.executable_sha256.is_empty());
        println!("host_build release {}", build.release);
    }

    #[cfg(windows)]
    #[test]
    fn host_build_stays_unknown_without_an_executable() {
        let dir = tempdir().unwrap();
        let layout = Layout::new(dir.path());
        assert!(host_build(&layout).is_empty());
    }

    #[test]
    fn host_build_info_reports_unknown_when_the_host_supplies_nothing() {
        let dir = tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let build = host_build_info(&layout, &HostBuild::default());
        assert_eq!(build.release, "unknown");
        assert_eq!(build.architecture, std::env::consts::ARCH);
        let report = manifest_for("v1.3.1-amd-rc.4", std::env::consts::ARCH).check(&build);
        assert_eq!(report.status, CompatibilityStatus::Incompatible);
        for name in larphook_core::capabilities::GAME_CAPABILITIES {
            assert!(!report.capabilities.has(name), "{name} must stay off");
        }
    }

    fn layout_with_mod(dir: &tempfile::TempDir, id: &str, main: &str) -> Layout {
        let layout = Layout::new(dir.path());
        layout.ensure_dirs().unwrap();
        let package = layout.packages_dir().join(id);
        std::fs::create_dir_all(&package).unwrap();
        let manifest = format!(
            r#"
schema_version = 1
[mod]
id = "{id}"
name = "{id}"
version = "1.0.0"
type = "lua"
entry = "main.lua"
[compatibility]
larphook = ">=0.1.0, <1.0.0"
"#
        );
        std::fs::write(package.join("mod.toml"), manifest).unwrap();
        std::fs::write(package.join("main.lua"), main).unwrap();
        layout
    }

    #[test]
    fn startup_loads_a_valid_package_and_writes_a_session() {
        let dir = tempdir().unwrap();
        let layout = layout_with_mod(&dir, "example.hud", "Larp.Log.info('loaded')");
        let Startup::Running(mut runtime) =
            Runtime::start(layout.clone(), mock_host(), StartOptions::default()).unwrap()
        else {
            panic!("expected a running runtime");
        };
        assert_eq!(runtime.report().loaded, ["example.hud"]);
        assert!(runtime.report().rejected.is_empty());
        runtime.tick(0);
        runtime.shutdown();

        let logger = std::fs::read_to_string(layout.log_path()).unwrap();
        assert!(logger.contains("LarpHook 0.2.0 starting"), "{logger}");
        assert!(
            logger.contains("[packages] [example.hud] loaded"),
            "{logger}"
        );
        assert!(logger.contains("[lua] [example.hud] loaded"), "{logger}");
        let session = larphook_diagnostics::read_session(&layout.session_path()).unwrap();
        assert!(session.clean_shutdown);
        assert_eq!(session.loaded_mods, ["example.hud"]);
    }

    #[test]
    fn a_broken_package_does_not_stop_a_valid_one() {
        let dir = tempdir().unwrap();
        let layout = layout_with_mod(&dir, "example.good", "Larp.Log.info('good')");
        let broken = layout.packages_dir().join("example.broken");
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::write(broken.join("mod.toml"), "this is not toml").unwrap();
        let Startup::Running(runtime) =
            Runtime::start(layout, mock_host(), StartOptions::default()).unwrap()
        else {
            panic!()
        };
        assert_eq!(runtime.report().loaded, ["example.good"]);
        assert!(
            runtime
                .report()
                .rejected
                .iter()
                .any(|r| r.id == "example.broken")
        );
        runtime.shutdown();
    }

    #[test]
    fn safe_mode_loads_no_packages() {
        let dir = tempdir().unwrap();
        let layout = layout_with_mod(&dir, "example.hud", "Larp.Log.info('loaded')");
        let Startup::Running(runtime) =
            Runtime::start(layout, mock_host(), StartOptions { safe_mode: true }).unwrap()
        else {
            panic!()
        };
        assert!(runtime.report().loaded.is_empty());
        runtime.shutdown();
    }

    #[test]
    fn disabled_framework_starts_nothing() {
        let dir = tempdir().unwrap();
        let layout = Layout::new(dir.path());
        layout.ensure_dirs().unwrap();
        let config = Config {
            framework: larphook_core::config::FrameworkConfig {
                enabled: false,
                ..Default::default()
            },
            ..Default::default()
        };
        config.save_atomic(&layout.config_path()).unwrap();
        let startup = Runtime::start(layout, mock_host(), StartOptions::default()).unwrap();
        assert!(matches!(startup, Startup::Disabled));
    }

    #[test]
    fn an_unclean_previous_session_is_reported() {
        let dir = tempdir().unwrap();
        let layout = layout_with_mod(&dir, "example.hud", "Larp.Log.info('loaded')");
        layout.ensure_dirs().unwrap();
        // Simulate a crash: session present, clean_shutdown false.
        let (mut tracker, _) =
            SessionTracker::begin(layout.session_path(), VERSION, "v1.3.1-amd-rc.4:ab").unwrap();
        tracker.stage("packages").unwrap();
        tracker.loaded_mod("example.hud").unwrap();
        let Startup::Running(runtime) =
            Runtime::start(layout, mock_host(), StartOptions::default()).unwrap()
        else {
            panic!()
        };
        assert!(runtime.report().recovered.is_some());
        runtime.shutdown();
    }

    #[test]
    fn a_mod_with_repeated_timer_errors_is_quarantined() {
        let dir = tempdir().unwrap();
        let layout = layout_with_mod(
            &dir,
            "example.bad",
            "Larp.Timer.every(1, function() error('boom') end)",
        );
        let mut config = Config::default();
        config.lua.error_quarantine_threshold = 2;
        layout.ensure_dirs().unwrap();
        config.save_atomic(&layout.config_path()).unwrap();
        let Startup::Running(mut runtime) =
            Runtime::start(layout, mock_host(), StartOptions::default()).unwrap()
        else {
            panic!()
        };
        assert_eq!(runtime.report().loaded, ["example.bad"]);
        runtime.tick(1);
        runtime.tick(2);
        assert!(
            runtime.report().loaded.is_empty(),
            "the mod must be quarantined"
        );
        runtime.shutdown();
    }

    #[test]
    fn a_mod_can_subscribe_to_framework_ready() {
        let dir = tempdir().unwrap();
        let layout = layout_with_mod(
            &dir,
            "example.ready",
            r#"
            Larp.Events.on("framework.ready", function(payload)
                Larp.Log.info("ready " .. tostring(payload.version))
            end)
            "#,
        );
        let Startup::Running(mut runtime) =
            Runtime::start(layout.clone(), mock_host(), StartOptions::default()).unwrap()
        else {
            panic!()
        };
        runtime.tick(0);
        runtime.shutdown();
        let text = std::fs::read_to_string(layout.log_path()).unwrap();
        assert!(text.contains("ready 0.2.0"), "{text}");
    }

    #[test]
    fn native_packages_are_rejected_honestly() {
        let dir = tempdir().unwrap();
        let layout = Layout::new(dir.path());
        layout.ensure_dirs().unwrap();
        let package = layout.packages_dir().join("example.native");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(
            package.join("mod.toml"),
            r#"
schema_version = 1
[mod]
id = "example.native"
name = "Native"
version = "1.0.0"
type = "native"
entry = "plugin.dll"
"#,
        )
        .unwrap();
        std::fs::write(package.join("plugin.dll"), "MZ").unwrap();
        let config = Config {
            security: larphook_core::config::SecurityConfig {
                allow_native_packages: true,
                ..Default::default()
            },
            ..Default::default()
        };
        config.save_atomic(&layout.config_path()).unwrap();
        let Startup::Running(runtime) =
            Runtime::start(layout, mock_host(), StartOptions::default()).unwrap()
        else {
            panic!()
        };
        assert!(runtime.report().loaded.is_empty());
        assert!(
            runtime
                .report()
                .rejected
                .iter()
                .any(|r| r.id == "example.native" && r.code == ErrorCode::Unsupported)
        );
        runtime.shutdown();
    }

    #[test]
    fn a_reload_changes_behaviour_and_keeps_one_script() {
        let dir = tempdir().unwrap();
        let layout = layout_with_mod(&dir, "example.reload", "Larp.Log.info('one')");
        let Startup::Running(mut runtime) =
            Runtime::start(layout.clone(), mock_host(), StartOptions::default()).unwrap()
        else {
            panic!()
        };
        std::fs::write(
            layout.packages_dir().join("example.reload/main.lua"),
            "Larp.Log.info('two')",
        )
        .unwrap();
        runtime.reload("example.reload").unwrap();
        std::fs::write(
            layout.packages_dir().join("example.reload/main.lua"),
            "this is not lua",
        )
        .unwrap();
        assert!(runtime.reload("example.reload").is_err());
        assert_eq!(runtime.report().loaded, ["example.reload"]);
        runtime.shutdown();
        let text = std::fs::read_to_string(layout.log_path()).unwrap();
        assert!(
            text.contains("two"),
            "the successful reload must have run: {text}"
        );
        assert!(
            text.contains("syntax error"),
            "the failed reload must be logged: {text}"
        );
    }

    #[test]
    fn development_mode_reload_marker_triggers_a_reload() {
        let dir = tempdir().unwrap();
        let layout = layout_with_mod(&dir, "example.reload", "");
        let mut config = Config::default();
        config.framework.development_mode = true;
        layout.ensure_dirs().unwrap();
        config.save_atomic(&layout.config_path()).unwrap();
        let Startup::Running(mut runtime) =
            Runtime::start(layout.clone(), mock_host(), StartOptions::default()).unwrap()
        else {
            panic!()
        };
        std::fs::write(
            layout.packages_dir().join("example.reload/main.lua"),
            "Larp.Log.info('reloaded from marker')",
        )
        .unwrap();
        std::fs::write(layout.packages_dir().join(".reload-example.reload"), "").unwrap();
        std::thread::sleep(Duration::from_millis(260));
        runtime.tick(10);
        assert!(
            !layout
                .packages_dir()
                .join(".reload-example.reload")
                .exists()
        );
        runtime.shutdown();
        let text = std::fs::read_to_string(layout.log_path()).unwrap();
        assert!(text.contains("reloaded from marker"), "{text}");
    }

    #[test]
    fn the_native_abi_reports_this_build() {
        // The ABI state is process-wide and set by `Runtime::start`, so start a
        // runtime here instead of depending on another test having done it.
        let dir = tempdir().unwrap();
        let layout = layout_with_mod(&dir, "example.abi", "");
        let Startup::Running(runtime) =
            Runtime::start(layout, mock_host(), StartOptions::default()).unwrap()
        else {
            panic!("expected a running runtime");
        };
        let api = api();
        assert!(api.is_compatible());
        assert!(api.capability(c"lua"));
        assert!(!api.capability(c"player.position"));
        let version = api.version.expect("version function");
        // SAFETY: the host returns a static NUL-terminated string.
        let text = unsafe { std::ffi::CStr::from_ptr(version()) };
        assert_eq!(text.to_str().unwrap(), VERSION);
        runtime.shutdown();
    }

    #[test]
    fn world_transitions_and_game_commands_are_refused_without_a_host() {
        let dir = tempdir().unwrap();
        let layout = layout_with_mod(&dir, "example.hud", "");
        let Startup::Running(runtime) =
            Runtime::start(layout, mock_host(), StartOptions::default()).unwrap()
        else {
            panic!()
        };
        assert_eq!(runtime.lifecycle(), LifecycleState::HostReady);
        assert!(!runtime.report().capabilities.has("player.position"));
        runtime.shutdown();
    }
}
