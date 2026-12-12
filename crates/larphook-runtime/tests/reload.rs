//! Hot reload of Lua packages, with the recording and null backends.
//!
//! These tests use a temporary folder and the real runtime: a changed file
//! reloads one package, the other package keeps running, storage and config
//! survive, and a refused version never replaces a working one.

use std::fs;
use std::path::{Path, PathBuf};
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

/// A temporary install. Hot reload comes from `compatibility.toml`.
fn install(hot_reload: bool) -> (tempfile::TempDir, Layout) {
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
    (dir, layout)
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

fn manifest(id: &str, network: bool) -> String {
    format!(
        r#"schema_version = 1
[mod]
id = "{id}"
name = "{id}"
version = "1.0.0"
author = "Test"
description = "Hot reload test mod"
type = "lua"
entry = "main.lua"
[compatibility]
larphook = ">=0.2.0, <1.0.0"
[permissions]
storage = true
network = {network}
"#
    )
}

/// Write a package folder. Returns its path.
fn write_mod(layout: &Layout, folder: &str, id: &str, main: &str) -> PathBuf {
    let package = layout.packages_dir().join(folder);
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("mod.toml"), manifest(id, false)).unwrap();
    fs::write(package.join("main.lua"), main).unwrap();
    package
}

/// The first mod: reads its storage at load and cleans up on unload.
const FIRST: &str = r#"
local kept = Larp.Storage.get("kept")
Larp.Log.info("one load kept=" .. tostring(kept))
Larp.Storage.set("kept", "yes")
Larp.OnUnload(function() Larp.Log.info("one unload") end)
"#;

/// The second mod: counts its own timer ticks, so it proves it kept running.
const SECOND: &str = r#"
local count = tonumber(Larp.Storage.get("count") or "0")
Larp.Timer.every(1000, function()
    count = count + 1
    Larp.Storage.set("count", tostring(count))
    Larp.Log.info("two beat " .. count)
end)
"#;

/// Tick until the log contains `needle`, or panic after `timeout`.
fn tick_until(runtime: &mut Runtime, log: &Path, needle: &str, timeout: Duration) {
    let start = Instant::now();
    while start.elapsed() < timeout {
        runtime.tick(elapsed_ms(start));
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

fn elapsed_ms(start: Instant) -> u64 {
    start.elapsed().as_millis() as u64
}

fn text(layout: &Layout) -> String {
    fs::read_to_string(layout.log_path()).unwrap_or_default()
}

/// Let the watcher report anything else it saw, then read the log.
fn settle(runtime: &mut Runtime, layout: &Layout) {
    std::thread::sleep(Duration::from_millis(500));
    for step in 0..10 {
        runtime.tick(100_000 + step * 10);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(layout.log_path().is_file());
}

#[test]
fn a_change_reloads_one_package_and_the_other_keeps_running() {
    let (_dir, layout) = install(true);
    let first = write_mod(&layout, "first", "example.first", FIRST);
    write_mod(&layout, "second", "example.second", SECOND);
    let mut runtime = run(layout.clone());
    runtime.tick(0);
    runtime.tick(1000);
    assert!(text(&layout).contains("two beat 1"), "{}", text(&layout));

    fs::write(
        first.join("main.lua"),
        format!("{FIRST}\nLarp.Log.info(\"one changed\")"),
    )
    .unwrap();
    tick_until(
        &mut runtime,
        &layout.log_path(),
        "file changed, reloaded",
        Duration::from_secs(5),
    );
    settle(&mut runtime, &layout);

    let log = text(&layout);
    assert_eq!(log.matches("file changed, reloaded").count(), 1, "{log}");
    // Storage survives: the second load reads what the first one wrote.
    assert!(log.contains("one load kept=yes"), "{log}");
    // The unload callback ran once at the swap, not at every tick.
    assert_eq!(log.matches("one unload").count(), 1, "{log}");
    // The other package was never reloaded and kept its own counter.
    assert!(log.contains("two beat 1"), "{log}");
    assert!(log.contains("two beat 2"), "{log}");
    assert!(!log.contains("two load kept"), "{log}");

    runtime.shutdown();
    let log = text(&layout);
    assert_eq!(
        log.matches("one unload").count(),
        2,
        "one unload at the swap and one at exit:\n{log}"
    );
}

#[test]
fn a_broken_file_keeps_the_old_version_and_logs_once() {
    let (_dir, layout) = install(true);
    let first = write_mod(&layout, "first", "example.first", FIRST);
    let mut runtime = run(layout.clone());
    runtime.tick(0);

    fs::write(first.join("main.lua"), "this is not lua(").unwrap();
    tick_until(
        &mut runtime,
        &layout.log_path(),
        "the new version is refused",
        Duration::from_secs(5),
    );
    settle(&mut runtime, &layout);

    let log = text(&layout);
    assert_eq!(
        log.matches("the new version is refused").count(),
        1,
        "the same broken file must log once:\n{log}"
    );
    assert!(log.contains("syntax"), "the reason must be named:\n{log}");
    assert_eq!(
        log.matches("one unload").count(),
        0,
        "the old version must keep running:\n{log}"
    );
    assert_eq!(log.matches("one load kept=").count(), 1, "{log}");

    // A changed file is a new attempt: the fix loads.
    fs::write(
        first.join("main.lua"),
        format!("{FIRST}\nLarp.Log.info(\"one fixed\")"),
    )
    .unwrap();
    tick_until(
        &mut runtime,
        &layout.log_path(),
        "one fixed",
        Duration::from_secs(5),
    );
    runtime.shutdown();
    let log = text(&layout);
    assert!(log.contains("one load kept=yes"), "{log}");
}

#[test]
fn a_refused_permission_keeps_the_old_version() {
    let (_dir, layout) = install(true);
    let first = write_mod(&layout, "first", "example.first", FIRST);
    let mut runtime = run(layout.clone());
    runtime.tick(0);

    fs::write(first.join("mod.toml"), manifest("example.first", true)).unwrap();
    tick_until(
        &mut runtime,
        &layout.log_path(),
        "the new version is refused",
        Duration::from_secs(5),
    );
    settle(&mut runtime, &layout);

    let log = text(&layout);
    assert_eq!(
        log.matches("the new version is refused").count(),
        1,
        "{log}"
    );
    assert!(
        log.contains("network = true"),
        "the reason must be named:\n{log}"
    );
    assert_eq!(
        log.matches("one unload").count(),
        0,
        "the old version must keep running:\n{log}"
    );
    runtime.shutdown();
}

#[test]
fn a_burst_of_writes_is_one_reload() {
    let (_dir, layout) = install(true);
    let first = write_mod(&layout, "first", "example.first", FIRST);
    let mut runtime = run(layout.clone());
    runtime.tick(0);

    for index in 0..6 {
        fs::write(
            first.join("main.lua"),
            format!("{FIRST}\nLarp.Log.info(\"burst {index}\")"),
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
    settle(&mut runtime, &layout);
    runtime.shutdown();

    let log = text(&layout);
    assert_eq!(
        log.matches("file changed, reloaded").count(),
        1,
        "a burst must reload once:\n{log}"
    );
}

#[test]
fn hot_reload_is_off_unless_the_compatibility_file_turns_it_on() {
    let (_dir, layout) = install(false);
    let first = write_mod(&layout, "first", "example.first", FIRST);
    let mut runtime = run(layout.clone());
    runtime.tick(0);
    fs::write(first.join("main.lua"), "Larp.Log.info('one off')").unwrap();
    std::thread::sleep(Duration::from_millis(700));
    for step in 0..5 {
        runtime.tick(100_000 + step * 10);
        std::thread::sleep(Duration::from_millis(20));
    }
    runtime.shutdown();
    let log = text(&layout);
    assert!(!log.contains("file changed"), "{log}");
    assert!(!log.contains("one off"), "{log}");
    assert!(log.contains("hot reload is off"), "{log}");
}
