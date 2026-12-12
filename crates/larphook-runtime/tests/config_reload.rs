//! Hot reload watches each Lua mod's `config.toml`. When the file changes, the
//! runtime reloads that mod, so new values take effect without a restart. With
//! hot reload off the watch does nothing.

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

fn layout_with_config(hot_reload: bool) -> (tempfile::TempDir, Layout) {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    std::fs::write(layout.config_path(), "[framework]\nenabled = true\n").unwrap();
    if hot_reload {
        std::fs::write(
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
fn hot_reload_off_ignores_the_config_watch() {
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
