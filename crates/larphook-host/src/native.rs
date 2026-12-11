//! Native plugin lifecycle.
//!
//! A native package exports `LarpHook_PluginInit` and optionally
//! `LarpHook_PluginShutdown`. The runtime opens the DLL, calls init with the C
//! ABI pointer, and calls shutdown in reverse load order at process exit.
//!
//! The DLL is never unloaded. Native plugins are trusted code with the game's
//! privileges; see `docs/SECURITY.md`.

use std::path::Path;

use larphook_core::abi::LarpHookApiV1;

pub trait NativePlugin {
    /// Called once with the host API. A non-zero result rejects the plugin.
    fn init(&mut self, api: &LarpHookApiV1) -> Result<(), String>;
    /// Called once at shutdown. Must not block.
    fn shutdown(&mut self);
}

pub trait NativePluginLoader {
    fn open(&self, path: &Path) -> Result<Box<dyn NativePlugin>, String>;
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
    use std::sync::{Arc, Mutex};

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
}
