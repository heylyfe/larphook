//! Development mode watches each Lua mod's `config.toml`. When the file
//! changes, the runtime reloads that mod, so new values take effect without a
//! restart. Outside development mode the watch does nothing.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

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

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn layout_with_config(development_mode: bool) -> (tempfile::TempDir, Layout) {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    std::fs::write(
        layout.config_path(),
        format!("[framework]\nenabled = true\ndevelopment_mode = {development_mode}\n"),
    )
    .unwrap();
    (dir, layout)
}

fn run(layout: Layout) -> Runtime {
    let host = Arc::new(MockHost::new(build_info()));
    host.transition(LifecycleState::Initialising).unwrap();
    host.transition(LifecycleState::HostReady).unwrap();
    let Startup::Running(runtime) = Runtime::start(layout, host, StartOptions::default()).unwrap()
    else {
        panic!("the test package must not disable the framework");
    };
    *runtime
}

/// A small mod that logs the `family` it reads from its config.
fn install_logging_mod(layout: &Layout) {
    let package = layout.packages_dir().join("example.config");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(
        package.join("mod.toml"),
        r#"schema_version = 1

[mod]
id = "example.config"
name = "Config"
version = "1.0.0"
author = "LarpHook"
description = "Logs its config"
type = "lua"
entry = "main.lua"

[compatibility]
larphook = ">=0.2.0, <1.0.0"
"#,
    )
    .unwrap();
    std::fs::write(
        package.join("main.lua"),
        r#"Larp.Log.info("plan " .. tostring(Larp.Config.family))"#,
    )
    .unwrap();
    std::fs::write(package.join("config.toml"), "family = \"rifle\"\n").unwrap();
}

/// The poll gate is 250 ms of real time, so each check waits past it.
fn wait_for_poll() {
    std::thread::sleep(Duration::from_millis(300));
}

#[test]
fn a_config_change_reloads_the_mod() {
    let (_dir, layout) = layout_with_config(true);
    install_logging_mod(&layout);
    let package = layout.packages_dir().join("example.config");
    let mut runtime = run(layout.clone());

    runtime.tick(0);
    wait_for_poll();
    std::fs::write(package.join("config.toml"), "family = \"smg\"\n").unwrap();
    wait_for_poll();
    runtime.tick(1000);
    runtime.tick(2000);
    runtime.shutdown();

    let log = std::fs::read_to_string(layout.log_path()).unwrap();
    assert!(log.contains("plan rifle"), "{log}");
    assert!(log.contains("plan smg"), "{log}");
    assert_eq!(
        log.matches("config.toml changed, reloaded").count(),
        1,
        "{log}"
    );
}

#[test]
fn an_unchanged_config_is_not_reloaded() {
    let (_dir, layout) = layout_with_config(true);
    install_logging_mod(&layout);
    let mut runtime = run(layout.clone());

    runtime.tick(0);
    wait_for_poll();
    runtime.tick(1000);
    wait_for_poll();
    runtime.tick(2000);
    runtime.shutdown();

    let log = std::fs::read_to_string(layout.log_path()).unwrap();
    assert_eq!(log.matches("plan rifle").count(), 1, "{log}");
    assert!(!log.contains("config.toml changed"), "{log}");
}

#[test]
fn development_mode_off_ignores_the_config_watch() {
    let (_dir, layout) = layout_with_config(false);
    install_logging_mod(&layout);
    let package = layout.packages_dir().join("example.config");
    let mut runtime = run(layout.clone());

    runtime.tick(0);
    wait_for_poll();
    std::fs::write(package.join("config.toml"), "family = \"smg\"\n").unwrap();
    wait_for_poll();
    runtime.tick(1000);
    runtime.shutdown();

    let log = std::fs::read_to_string(layout.log_path()).unwrap();
    assert_eq!(log.matches("plan rifle").count(), 1, "{log}");
    assert!(!log.contains("plan smg"), "{log}");
    assert!(!log.contains("config.toml changed"), "{log}");
}

/// The whole point for Bolt-On: edit the file, see the new plan, and the old
/// plan's guns go back to stock through the unload callback.
#[test]
fn a_bolt_on_config_edit_logs_the_new_plan() {
    let (_dir, layout) = layout_with_config(true);
    let package = layout.packages_dir().join("bolt-on");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/bolt-on"),
        &package,
    );
    let mut runtime = run(layout.clone());

    runtime.tick(0);
    wait_for_poll();
    std::fs::write(package.join("config.toml"), "family = \"smg\"\n").unwrap();
    wait_for_poll();
    runtime.tick(1000);
    runtime.shutdown();

    let log = std::fs::read_to_string(layout.log_path()).unwrap();
    assert!(log.contains("config loadout rifle:"), "{log}");
    assert!(log.contains("config loadout smg:"), "{log}");
    assert_eq!(
        log.matches("config.toml changed, reloaded").count(),
        1,
        "{log}"
    );
}
