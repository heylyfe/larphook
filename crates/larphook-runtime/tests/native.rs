//! Native package lifecycle through the real runtime and a mock loader.
//!
//! One opt-in test loads a real DLL with the Windows `LoadLibraryW` loader and
//! calls it with a local API, so it does not depend on the process-wide ABI
//! state or on test order. It runs only when `LARPHOOK_TEST_NATIVE_DLL` names a
//! built native package DLL:
//!
//! ```powershell
//! $env:LARPHOOK_TEST_NATIVE_DLL = "C:\path\to\larphook_native_example.dll"
//! cargo test -p larphook-runtime --test native the_windows_loader_initialises_a_real_plugin_dll -- --exact
//! ```

use std::path::Path;
use std::sync::{Arc, Mutex};

use larphook_core::abi::LarpHookApiV1;
use larphook_core::buildinfo::BuildInfo;
use larphook_core::capabilities::CapabilitySet;
use larphook_core::config::Config;
use larphook_core::error::ErrorCode;
use larphook_core::paths::Layout;
use larphook_host::{DetachedHost, NativePlugin, NativePluginLoader};
use larphook_runtime::{Runtime, StartOptions, Startup};

type Log = Arc<Mutex<Vec<String>>>;

struct RecordingPlugin {
    name: String,
    log: Log,
    fail: bool,
}

impl NativePlugin for RecordingPlugin {
    fn init(&mut self, api: &LarpHookApiV1) -> Result<(), String> {
        self.log.lock().unwrap().push(format!(
            "init:{}:compatible={}",
            self.name,
            api.is_compatible()
        ));
        if self.fail {
            return Err("mock plugin refuses the API".to_owned());
        }
        Ok(())
    }

    fn shutdown(&mut self) {
        self.log
            .lock()
            .unwrap()
            .push(format!("shutdown:{}", self.name));
    }
}

struct RecordingLoader {
    log: Log,
    fail: bool,
}

impl NativePluginLoader for RecordingLoader {
    fn open(&self, path: &Path) -> Result<Box<dyn NativePlugin>, String> {
        let name = path
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("plugin")
            .to_owned();
        Ok(Box::new(RecordingPlugin {
            name,
            log: Arc::clone(&self.log),
            fail: self.fail,
        }))
    }
}

fn build_info() -> BuildInfo {
    BuildInfo {
        release: "v1.3.1-amd-rc.4".to_owned(),
        architecture: "x86_64".to_owned(),
        executable_sha256: "ab".repeat(32),
        executable_size: 10,
        larphook_version: env!("CARGO_PKG_VERSION").to_owned(),
        adapter_version: env!("CARGO_PKG_VERSION").to_owned(),
        capabilities: CapabilitySet::framework(),
    }
}

fn layout_with_config(allow_native: bool) -> (tempfile::TempDir, Layout) {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    let mut config = Config::load(&layout.config_path()).0;
    config.security.allow_native_packages = allow_native;
    config.save_atomic(&layout.config_path()).unwrap();
    (dir, layout)
}

fn add_native(layout: &Layout, id: &str, entry: &str) {
    let root = layout.packages_dir().join(id);
    std::fs::create_dir_all(&root).unwrap();
    let manifest = format!(
        r#"
schema_version = 1
[mod]
id = "{id}"
name = "{id}"
version = "1.0.0"
author = "Test"
description = "Test native package"
type = "native"
entry = "{entry}"
[compatibility]
larphook = ">=0.1.0, <1.0.0"
[dependencies]
[permissions]
storage = false
input = false
ui = false
network = false
"#
    );
    std::fs::write(root.join("mod.toml"), manifest).unwrap();
    std::fs::write(root.join(entry), b"MZ").unwrap();
}

fn start(layout: &Layout, loader: Box<dyn NativePluginLoader>) -> Startup {
    let host = Arc::new(DetachedHost::new(build_info()));
    Runtime::start_with_loader(layout.clone(), host, StartOptions::default(), loader).unwrap()
}

#[test]
fn a_native_plugin_is_initialised_with_the_api_and_shut_down() {
    let (_dir, layout) = layout_with_config(true);
    add_native(&layout, "test.native", "plugin.dll");
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let Startup::Running(runtime) = start(
        &layout,
        Box::new(RecordingLoader {
            log: Arc::clone(&log),
            fail: false,
        }),
    ) else {
        panic!("framework must start");
    };
    assert!(runtime.report().loaded.contains(&"test.native".to_owned()));
    runtime.shutdown();
    assert_eq!(
        *log.lock().unwrap(),
        ["init:plugin:compatible=true", "shutdown:plugin"]
    );
}

#[test]
fn plugins_shut_down_in_reverse_load_order() {
    let (_dir, layout) = layout_with_config(true);
    add_native(&layout, "test.alpha", "alpha.dll");
    add_native(&layout, "test.beta", "beta.dll");
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let Startup::Running(runtime) = start(
        &layout,
        Box::new(RecordingLoader {
            log: Arc::clone(&log),
            fail: false,
        }),
    ) else {
        panic!("framework must start");
    };
    runtime.shutdown();
    let entries = log.lock().unwrap().clone();
    assert_eq!(
        entries,
        [
            "init:alpha:compatible=true",
            "init:beta:compatible=true",
            "shutdown:beta",
            "shutdown:alpha",
        ]
    );
}

#[test]
fn a_failed_init_rejects_the_package() {
    let (_dir, layout) = layout_with_config(true);
    add_native(&layout, "test.native", "plugin.dll");
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let Startup::Running(runtime) = start(
        &layout,
        Box::new(RecordingLoader {
            log: Arc::clone(&log),
            fail: true,
        }),
    ) else {
        panic!("framework must start");
    };
    assert!(runtime.report().loaded.is_empty());
    assert!(runtime.report().rejected.iter().any(
        |rejection| rejection.id == "test.native" && rejection.code == ErrorCode::InternalError
    ));
    runtime.shutdown();
    assert_eq!(*log.lock().unwrap(), ["init:plugin:compatible=true"]);
}

#[cfg(windows)]
#[test]
fn the_windows_loader_initialises_a_real_plugin_dll() {
    use std::ffi::c_char;
    use std::sync::Mutex;

    static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

    unsafe extern "C" fn log(_level: u32, message: *const c_char) {
        if message.is_null() {
            return;
        }
        // SAFETY: the plugin passes a NUL-terminated string for this call.
        let Ok(text) = (unsafe { std::ffi::CStr::from_ptr(message) }).to_str() else {
            return;
        };
        LINES.lock().unwrap().push(text.to_owned());
    }

    unsafe extern "C" fn capability(_name: *const c_char) -> u32 {
        1
    }

    unsafe extern "C" fn version() -> *const c_char {
        c"test".as_ptr()
    }

    let Some(source) = std::env::var_os("LARPHOOK_TEST_NATIVE_DLL") else {
        return;
    };
    let api = LarpHookApiV1::new(log, capability, version);
    let loader = larphook_win::WinPluginLoader;
    let mut plugin = loader
        .open(Path::new(&source))
        .expect("the loader opens the DLL");
    plugin.init(&api).expect("init accepts the API");
    plugin.shutdown();
    let lines = LINES.lock().unwrap().clone();
    assert!(
        lines
            .iter()
            .any(|line| line.contains("native example started")),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("native example stopped")),
        "{lines:?}"
    );
}

#[test]
fn native_packages_stay_disabled_by_default() {
    let (_dir, layout) = layout_with_config(false);
    add_native(&layout, "test.native", "plugin.dll");
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let Startup::Running(runtime) = start(
        &layout,
        Box::new(RecordingLoader {
            log: Arc::clone(&log),
            fail: false,
        }),
    ) else {
        panic!("framework must start");
    };
    assert!(runtime.report().loaded.is_empty());
    assert!(
        runtime
            .report()
            .rejected
            .iter()
            .any(|rejection| rejection.id == "test.native"
                && rejection.code == ErrorCode::PermissionDenied)
    );
    runtime.shutdown();
    assert!(log.lock().unwrap().is_empty());
}
