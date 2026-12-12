//! Native plugin panic isolation through the real runtime.
//!
//! One plugin panics in `LarpHook_PluginInit`. The guard catches it, logs it
//! once with the plugin id, rejects that package and keeps the other mods
//! running. See `docs/SECURITY.md`: a hard fault is not caught.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use larphook_core::abi::LarpHookApiV1;
use larphook_core::buildinfo::BuildInfo;
use larphook_core::capabilities::CapabilitySet;
use larphook_core::config::Config;
use larphook_core::error::ErrorCode;
use larphook_core::paths::Layout;
use larphook_host::{DetachedHost, NativePlugin, NativePluginLoader};
use larphook_runtime::{Runtime, StartOptions, Startup, VERSION};

struct Boom {
    panics: Arc<AtomicUsize>,
    calls: Arc<Mutex<Vec<String>>>,
}

impl NativePlugin for Boom {
    fn init(&mut self, _api: &LarpHookApiV1) -> Result<(), String> {
        self.panics.fetch_add(1, Ordering::SeqCst);
        panic!("boom plugin exploded");
    }

    fn shutdown(&mut self) {
        self.calls.lock().unwrap().push("shutdown:boom".to_owned());
    }
}

struct Quiet {
    name: String,
    calls: Arc<Mutex<Vec<String>>>,
}

impl NativePlugin for Quiet {
    fn init(&mut self, _api: &LarpHookApiV1) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("init:{}", self.name));
        Ok(())
    }

    fn shutdown(&mut self) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("shutdown:{}", self.name));
    }
}

struct MockLoader {
    calls: Arc<Mutex<Vec<String>>>,
    panics: Arc<AtomicUsize>,
}

impl NativePluginLoader for MockLoader {
    fn open(&self, path: &Path) -> Result<Box<dyn NativePlugin>, String> {
        let name = path
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("plugin")
            .to_owned();
        if name.starts_with("boom") {
            Ok(Box::new(Boom {
                panics: Arc::clone(&self.panics),
                calls: Arc::clone(&self.calls),
            }))
        } else {
            Ok(Box::new(Quiet {
                name,
                calls: Arc::clone(&self.calls),
            }))
        }
    }
}

fn add_native(layout: &Layout, id: &str, entry: &str) {
    let root = layout.packages_dir().join(id);
    fs::create_dir_all(&root).unwrap();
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
[permissions]
storage = false
input = false
ui = false
network = false
"#
    );
    fs::write(root.join("mod.toml"), manifest).unwrap();
    fs::write(root.join(entry), b"MZ").unwrap();
}

fn add_lua(layout: &Layout, id: &str) {
    let root = layout.packages_dir().join(id);
    fs::create_dir_all(&root).unwrap();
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
    fs::write(root.join("mod.toml"), manifest).unwrap();
    fs::write(root.join("main.lua"), "Larp.Log.info('other mod ran')").unwrap();
}

fn setup() -> (tempfile::TempDir, Layout) {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    let mut config = Config::default();
    config.security.allow_native_packages = true;
    config.save_atomic(&layout.config_path()).unwrap();
    add_native(&layout, "test.boom", "boom.dll");
    add_native(&layout, "test.quiet", "quiet.dll");
    add_lua(&layout, "example.hud");
    (dir, layout)
}

fn build_info() -> BuildInfo {
    BuildInfo {
        release: "v1.3.1-amd-rc.4".to_owned(),
        architecture: std::env::consts::ARCH.to_owned(),
        executable_sha256: "ab".repeat(32),
        executable_size: 10,
        larphook_version: VERSION.to_owned(),
        adapter_version: VERSION.to_owned(),
        capabilities: CapabilitySet::framework(),
    }
}

#[test]
fn a_panicking_plugin_is_caught_and_the_other_mods_run() {
    let (_dir, layout) = setup();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let panics = Arc::new(AtomicUsize::new(0));
    let loader = Box::new(MockLoader {
        calls: Arc::clone(&calls),
        panics: Arc::clone(&panics),
    });
    let Startup::Running(runtime) = Runtime::start_with_loader(
        layout.clone(),
        Arc::new(DetachedHost::new(build_info())),
        StartOptions::default(),
        loader,
    )
    .unwrap() else {
        panic!("one panicking plugin must not stop the framework");
    };
    let report = runtime.report();
    assert!(report.loaded.contains(&"example.hud".to_owned()));
    assert!(report.loaded.contains(&"test.quiet".to_owned()));
    assert!(!report.loaded.contains(&"test.boom".to_owned()));
    assert!(report.rejected.iter().any(|rejection| {
        rejection.id == "test.boom" && rejection.code == ErrorCode::InternalError
    }));
    runtime.shutdown();

    assert_eq!(panics.load(Ordering::SeqCst), 1, "the plugin ran once");
    let calls = calls.lock().unwrap().clone();
    assert!(calls.contains(&"init:quiet".to_owned()), "{calls:?}");
    assert!(calls.contains(&"shutdown:quiet".to_owned()), "{calls:?}");
    assert!(
        !calls.contains(&"shutdown:boom".to_owned()),
        "a failed plugin is not called again: {calls:?}"
    );

    let text = fs::read_to_string(layout.log_path()).unwrap();
    assert_eq!(text.matches("panicked during init").count(), 1, "{text}");
    assert!(text.contains("[test.boom]"), "{text}");
    assert!(
        text.contains("[packages] [test.quiet] native plugin loaded"),
        "{text}"
    );
    assert!(text.contains("[native] [test.quiet] shutdown"), "{text}");
}
