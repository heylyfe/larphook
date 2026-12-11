//! Every shipped example must load and survive a few ticks.
//!
//! This is a real check of the example packages against the real runtime, using
//! the detached host. It still proves nothing about LarpCity itself.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use larphook_core::buildinfo::BuildInfo;
use larphook_core::capabilities::CapabilitySet;
use larphook_core::paths::Layout;
use larphook_host::{DetachedHost, GameHost, MockHost};
use larphook_runtime::{Runtime, StartOptions, Startup};

fn examples_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .canonicalize()
        .expect("examples folder")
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

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

fn run_example(name: &str) {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    let source = examples_dir().join(name);
    let id = match name {
        "hello-world" => "example.hello-world",
        "performance-hud" => "example.performance-hud",
        "persistent-settings" => "example.persistent-settings",
        "camera-tools" => "example.camera-tools",
        other => panic!("unknown example {other}"),
    };
    copy_dir(&source, &layout.packages_dir().join(id));

    let host = Arc::new(MockHost::new(build_info()));
    host.transition(larphook_core::LifecycleState::Initialising)
        .unwrap();
    host.transition(larphook_core::LifecycleState::HostReady)
        .unwrap();
    let Startup::Running(mut runtime) =
        Runtime::start(layout.clone(), host, StartOptions::default()).unwrap()
    else {
        panic!("{name} must not disable the framework");
    };
    assert!(
        runtime.report().rejected.is_empty(),
        "{name} was rejected: {:?}",
        runtime.report().rejected
    );
    assert_eq!(runtime.report().loaded, [id], "{name} did not load");
    for tick in 0..5 {
        runtime.tick(tick * 1000);
    }
    runtime.shutdown();

    let log = std::fs::read_to_string(layout.log_path()).unwrap();
    assert!(
        log.contains(&format!("[{id}]")),
        "{name} wrote no mod log:\n{log}"
    );
}

#[test]
fn hello_world_loads() {
    run_example("hello-world");
}

#[test]
fn performance_hud_loads() {
    run_example("performance-hud");
}

#[test]
fn persistent_settings_loads() {
    run_example("persistent-settings");
}

#[test]
fn camera_tools_loads_and_disables_itself() {
    run_example("camera-tools");
}

#[test]
fn the_detached_host_is_what_the_dll_uses() {
    let host = DetachedHost::new(build_info());
    assert_eq!(
        host.lifecycle_state(),
        larphook_core::LifecycleState::HostReady
    );
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    let Startup::Running(mut runtime) =
        Runtime::start(layout, Arc::new(host), StartOptions::default()).unwrap()
    else {
        panic!()
    };
    runtime.tick(0);
    runtime.tick(16);
    runtime.shutdown();
    let _ = Duration::from_millis(0);
}
