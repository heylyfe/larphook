//! Native plugin lifecycle.
//!
//! A native package exports `LarpHook_PluginInit` and optionally
//! `LarpHook_PluginShutdown`. The runtime opens the DLL, calls init with the C
//! ABI pointer, and calls shutdown in reverse load order at process exit.
//!
//! The DLL is never unloaded. Native plugins are trusted code with the game's
//! privileges; see `docs/SECURITY.md`.
//!
//! [`GuardedPlugin`] catches a Rust panic in a plugin call. It is a guard, not
//! a sandbox: an illegal instruction or a hard fault still ends the process.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;

use larphook_core::abi::LarpHookApiV1;
use larphook_core::error::ErrorCode;
use larphook_core::logging::{LogLevel, Logger};

pub trait NativePlugin {
    /// Called once with the host API. A non-zero result rejects the plugin.
    fn init(&mut self, api: &LarpHookApiV1) -> Result<(), String>;
    /// Called once at shutdown. Must not block.
    fn shutdown(&mut self);
}

pub trait NativePluginLoader {
    fn open(&self, path: &Path) -> Result<Box<dyn NativePlugin>, String>;
}

/// One native plugin behind a panic guard.
///
/// The first panic is logged once with the plugin id, the plugin is marked
/// failed, and every later call returns an error without calling it again, so
/// the loader and the other mods keep running.
///
/// Only a Rust panic is caught. An illegal instruction, a stack overflow or a
/// hard memory fault in native code still kills the process; this is a guard,
/// not a sandbox.
pub struct GuardedPlugin {
    id: String,
    plugin: Box<dyn NativePlugin>,
    logger: Arc<Logger>,
    failed: bool,
}

impl GuardedPlugin {
    pub fn new(id: impl Into<String>, plugin: Box<dyn NativePlugin>, logger: Arc<Logger>) -> Self {
        Self {
            id: id.into(),
            plugin,
            logger,
            failed: false,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn is_failed(&self) -> bool {
        self.failed
    }

    /// Call the plugin's init behind the guard.
    pub fn init(&mut self, api: &LarpHookApiV1) -> Result<(), String> {
        if self.failed {
            return Err(self.failed_message());
        }
        match catch_unwind(AssertUnwindSafe(|| self.plugin.init(api))) {
            Ok(result) => result,
            Err(payload) => Err(self.mark_failed("init", payload.as_ref())),
        }
    }

    /// Call the plugin's shutdown behind the guard. A failed plugin is not
    /// called again.
    pub fn shutdown(&mut self) {
        if self.failed {
            return;
        }
        if let Err(payload) = catch_unwind(AssertUnwindSafe(|| self.plugin.shutdown())) {
            let _ = self.mark_failed("shutdown", payload.as_ref());
        }
    }

    fn mark_failed(&mut self, phase: &str, payload: &(dyn Any + Send)) -> String {
        self.failed = true;
        let message = format!(
            "native plugin {} panicked during {phase}: {}; it is marked failed and will not be called again",
            self.id,
            panic_text(payload)
        );
        self.logger.log(
            LogLevel::Error,
            "native",
            Some(&self.id),
            Some(ErrorCode::InternalError),
            &message,
        );
        message
    }

    fn failed_message(&self) -> String {
        format!(
            "native plugin {} is marked failed after a panic; it is not called again",
            self.id
        )
    }
}

fn panic_text(payload: &(dyn Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "panic with no message".to_owned()
    }
}

/// Platforms without a dynamic loader. Reports a clear error instead of
/// pretending the plugin loaded.
pub struct UnsupportedLoader;

impl NativePluginLoader for UnsupportedLoader {
    fn open(&self, _path: &Path) -> Result<Box<dyn NativePlugin>, String> {
        Err("native plugins can only be loaded on Windows".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use tempfile::tempdir;

    struct TestPlugin(Arc<Mutex<Vec<bool>>>);

    impl NativePlugin for TestPlugin {
        fn init(&mut self, api: &LarpHookApiV1) -> Result<(), String> {
            self.0.lock().unwrap().push(api.is_compatible());
            Ok(())
        }

        fn shutdown(&mut self) {}
    }

    struct TestLoader(Arc<Mutex<Vec<bool>>>);

    impl NativePluginLoader for TestLoader {
        fn open(&self, _path: &Path) -> Result<Box<dyn NativePlugin>, String> {
            Ok(Box::new(TestPlugin(Arc::clone(&self.0))))
        }
    }

    unsafe extern "C" fn log_fn(_level: u32, _message: *const std::ffi::c_char) {}
    unsafe extern "C" fn capability(_name: *const std::ffi::c_char) -> u32 {
        1
    }
    unsafe extern "C" fn version() -> *const std::ffi::c_char {
        c"test".as_ptr()
    }

    #[test]
    fn a_plugin_receives_a_compatible_api() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let loader = TestLoader(Arc::clone(&seen));
        let api = LarpHookApiV1::new(log_fn, capability, version);
        loader
            .open(Path::new("plugin.dll"))
            .unwrap()
            .init(&api)
            .unwrap();
        assert_eq!(*seen.lock().unwrap(), [true]);
    }

    #[test]
    fn the_unsupported_loader_says_why() {
        let error = UnsupportedLoader
            .open(Path::new("plugin.dll"))
            .err()
            .expect("must fail");
        assert!(error.contains("Windows"), "{error}");
    }

    struct PanickingPlugin {
        attempts: Arc<AtomicUsize>,
        shutdowns: Arc<AtomicUsize>,
    }

    impl NativePlugin for PanickingPlugin {
        fn init(&mut self, _api: &LarpHookApiV1) -> Result<(), String> {
            self.attempts.fetch_add(1, Ordering::SeqCst);
            panic!("mock plugin exploded");
        }

        fn shutdown(&mut self) {
            self.shutdowns.fetch_add(1, Ordering::SeqCst);
        }
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        logger: Arc<Logger>,
        plugin: GuardedPlugin,
        attempts: Arc<AtomicUsize>,
        shutdowns: Arc<AtomicUsize>,
    }

    fn guarded(name: &str) -> Fixture {
        let dir = tempdir().unwrap();
        let logger = Arc::new(Logger::new(
            LogLevel::Info,
            dir.path().join("log"),
            1 << 20,
            1,
        ));
        let attempts = Arc::new(AtomicUsize::new(0));
        let shutdowns = Arc::new(AtomicUsize::new(0));
        let plugin = GuardedPlugin::new(
            name,
            Box::new(PanickingPlugin {
                attempts: Arc::clone(&attempts),
                shutdowns: Arc::clone(&shutdowns),
            }),
            Arc::clone(&logger),
        );
        Fixture {
            _dir: dir,
            logger,
            plugin,
            attempts,
            shutdowns,
        }
    }

    unsafe extern "C" fn log_fn2(_level: u32, _message: *const std::ffi::c_char) {}
    unsafe extern "C" fn capability2(_name: *const std::ffi::c_char) -> u32 {
        1
    }
    unsafe extern "C" fn version2() -> *const std::ffi::c_char {
        c"test".as_ptr()
    }

    #[test]
    fn a_panicking_plugin_is_caught_and_logged_once() {
        let mut fixture = guarded("test.boom");
        let api = LarpHookApiV1::new(log_fn2, capability2, version2);
        let error = fixture.plugin.init(&api).unwrap_err();
        assert!(error.contains("panicked during init"), "{error}");
        assert!(fixture.plugin.is_failed());
        assert_eq!(fixture.attempts.load(Ordering::SeqCst), 1);
        fixture.logger.flush();
        let text = std::fs::read_to_string(fixture.logger.path()).unwrap();
        assert_eq!(text.matches("panicked during init").count(), 1, "{text}");
        assert!(text.contains("[test.boom]"), "{text}");
    }

    #[test]
    fn a_second_call_is_refused_instead_of_panicking_again() {
        let mut fixture = guarded("test.boom");
        let api = LarpHookApiV1::new(log_fn2, capability2, version2);
        assert!(fixture.plugin.init(&api).is_err());
        let second = fixture.plugin.init(&api).unwrap_err();
        assert!(second.contains("not called again"), "{second}");
        fixture.plugin.shutdown();
        assert_eq!(
            fixture.attempts.load(Ordering::SeqCst),
            1,
            "the plugin ran once"
        );
        assert_eq!(
            fixture.shutdowns.load(Ordering::SeqCst),
            0,
            "shutdown is skipped"
        );
        fixture.logger.flush();
        let text = std::fs::read_to_string(fixture.logger.path()).unwrap();
        assert_eq!(text.matches("panicked").count(), 1, "{text}");
    }

    #[test]
    fn a_plugin_that_does_not_panic_is_called_normally() {
        let dir = tempdir().unwrap();
        let logger = Arc::new(Logger::new(
            LogLevel::Info,
            dir.path().join("log"),
            1 << 20,
            1,
        ));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut plugin = GuardedPlugin::new(
            "test.quiet",
            Box::new(TestPlugin(Arc::clone(&seen))),
            logger,
        );
        let api = LarpHookApiV1::new(log_fn2, capability2, version2);
        plugin.init(&api).unwrap();
        plugin.shutdown();
        assert!(!plugin.is_failed());
        assert_eq!(*seen.lock().unwrap(), [true]);
    }
}
