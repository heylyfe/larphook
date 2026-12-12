//! Hot reload uses a file watcher, not a timer. These tests turn it on in
//! `compatibility.toml`, change files on disk and wait for the runtime to act.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use larphook_core::LifecycleState;
use larphook_core::buildinfo::BuildInfo;
use larphook_core::capabilities::CapabilitySet;
use larphook_core::paths::Layout;
use larphook_host::MockHost;
use larphook_runtime::{Runtime, StartOptions, Startup};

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

/// An installation with one Lua mod. `main` is the script. The compatibility
/// file is written only when hot reload is on, so the off case proves the
/// default.
fn install(
    hot_reload: bool,
    id: &str,
    main: &str,
) -> (tempfile::TempDir, Layout, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    fs::write(layout.config_path(), "[framework]\nenabled = true\n").unwrap();
    if hot_reload {
        fs::write(
            layout.larphook_dir().join("compatibility.toml"),
            "schema_version = 1\nhot_reload = true\n[build]\nrelease = \"v1.3.1-amd-rc.4\"\narchitecture = \"x86_64\"\nadapter_version = \"0.2.0\"\n",
        )
        .unwrap();
    }
    let package = layout.packages_dir().join(id);
    fs::create_dir_all(&package).unwrap();
    fs::write(
        package.join("mod.toml"),
        format!(
            r#"schema_version = 1
[mod]
id = "{id}"
name = "{id}"
version = "1.0.0"
type = "lua"
entry = "main.lua"
[compatibility]
larphook = ">=0.2.0, <1.0.0"
"#
        ),
    )
    .unwrap();
    fs::write(package.join("main.lua"), main).unwrap();
    (dir, layout, package)
}

fn run(layout: Layout) -> Runtime {
    let host = Arc::new(MockHost::new(build_info()));
    host.transition(LifecycleState::Initialising).unwrap();
    host.transition(LifecycleState::HostReady).unwrap();
    let Startup::Running(runtime) = Runtime::start(layout, host, StartOptions::default()).unwrap()
    else {
        panic!("the framework must start");
    };
    *runtime
}

/// Tick until the log contains `needle`, or fail after `timeout`.
fn tick_until(runtime: &mut Runtime, log: &Path, needle: &str, timeout: Duration) {
    let start = Instant::now();
    while start.elapsed() < timeout {
        runtime.tick(0);
        if fs::read_to_string(log)
            .map(|text| text.contains(needle))
            .unwrap_or(false)
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let text = fs::read_to_string(log).unwrap_or_default();
    panic!("the log never contained {needle:?}:\n{text}");
}

#[test]
fn a_file_change_is_reloaded_by_the_watcher() {
    let (_dir, layout, package) = install(true, "example.watch", "Larp.Log.info('one')");
    let mut runtime = run(layout.clone());
    runtime.tick(0);
    fs::write(package.join("main.lua"), "Larp.Log.info('two')").unwrap();
    tick_until(
        &mut runtime,
        &layout.log_path(),
        "file changed, reloaded",
        Duration::from_secs(5),
    );
    runtime.shutdown();
    let log = fs::read_to_string(layout.log_path()).unwrap();
    assert!(log.contains("two"), "{log}");
}

#[test]
fn a_burst_of_changes_is_one_reload() {
    let (_dir, layout, package) = install(true, "example.burst", "Larp.Log.info('start')");
    let mut runtime = run(layout.clone());
    runtime.tick(0);
    for index in 0..6 {
        fs::write(
            package.join("main.lua"),
            format!("Larp.Log.info('burst {index}')"),
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }
    tick_until(
        &mut runtime,
        &layout.log_path(),
        "file changed, reloaded",
        Duration::from_secs(5),
    );
    // Give the watcher time to report anything else it saw.
    std::thread::sleep(Duration::from_millis(400));
    for _ in 0..5 {
        runtime.tick(0);
        std::thread::sleep(Duration::from_millis(20));
    }
    runtime.shutdown();
    let log = fs::read_to_string(layout.log_path()).unwrap();
    assert_eq!(
        log.matches("file changed, reloaded").count(),
        1,
        "a burst must reload once:\n{log}"
    );
}

#[test]
fn a_deleted_mod_is_unloaded() {
    let (_dir, layout, package) = install(
        true,
        "example.vanish",
        "Larp.OnUnload(function() Larp.Log.info('goodbye') end)",
    );
    let mut runtime = run(layout.clone());
    runtime.tick(0);
    assert_eq!(runtime.report().loaded, ["example.vanish"]);
    fs::remove_dir_all(&package).unwrap();
    tick_until(
        &mut runtime,
        &layout.log_path(),
        "package folder removed, unloaded",
        Duration::from_secs(5),
    );
    assert!(runtime.report().loaded.is_empty());
    runtime.shutdown();
    let log = fs::read_to_string(layout.log_path()).unwrap();
    assert!(
        log.contains("goodbye"),
        "the unload callback must run:\n{log}"
    );
}

#[test]
fn nothing_is_watched_when_hot_reload_is_off() {
    let (_dir, layout, package) = install(false, "example.watch", "Larp.Log.info('one')");
    let mut runtime = run(layout.clone());
    runtime.tick(0);
    fs::write(package.join("main.lua"), "Larp.Log.info('two')").unwrap();
    std::thread::sleep(Duration::from_millis(400));
    for _ in 0..5 {
        runtime.tick(0);
        std::thread::sleep(Duration::from_millis(20));
    }
    runtime.shutdown();
    let log = fs::read_to_string(layout.log_path()).unwrap();
    assert!(!log.contains("file changed"), "{log}");
    assert!(!log.contains("two"), "{log}");
}
