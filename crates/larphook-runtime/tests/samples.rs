//! The three samples in `samples/` load, run and unload without leftovers.
//!
//! Each test reloads the sample, so the old script and everything it
//! registered must go. A leftover script would run its unload callback a
//! third time at exit, so the tests count exactly two unload lines.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use larphook_core::LifecycleState;
use larphook_core::buildinfo::BuildInfo;
use larphook_core::capabilities::CapabilitySet;
use larphook_core::paths::Layout;
use larphook_host::MockHost;
use larphook_runtime::{Runtime, StartOptions, Startup};

fn samples_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples")
        .canonicalize()
        .expect("samples folder")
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

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

fn start(layout: &Layout) -> Runtime {
    let host = Arc::new(MockHost::new(build_info()));
    host.transition(LifecycleState::Initialising).unwrap();
    host.transition(LifecycleState::HostReady).unwrap();
    let Startup::Running(runtime) =
        Runtime::start(layout.clone(), host, StartOptions::default()).unwrap()
    else {
        panic!("the sample must not disable the framework");
    };
    *runtime
}

/// Load a sample, run it, reload it and stop. Returns the log.
fn run_sample(folder: &str, id: &str, ran: &str, unloaded: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    copy_dir(&samples_dir().join(folder), &layout.packages_dir().join(id));

    let mut runtime = start(&layout);
    assert!(
        runtime.report().rejected.is_empty(),
        "{folder} was rejected: {:?}",
        runtime.report().rejected
    );
    assert_eq!(runtime.report().loaded, [id], "{folder} did not load");
    runtime.tick(0);
    runtime.tick(1000);

    let log = std::fs::read_to_string(layout.log_path()).unwrap();
    assert!(log.contains(ran), "{folder} did not run:\n{log}");

    runtime.reload(id).unwrap();
    runtime.tick(2000);
    runtime.shutdown();

    let log = std::fs::read_to_string(layout.log_path()).unwrap();
    // One unload at the reload and one at exit. A third would mean the old
    // script was still loaded, so a reload left something behind.
    assert_eq!(
        log.matches(unloaded).count(),
        2,
        "{folder} did not unload cleanly on reload and on exit:\n{log}"
    );
    assert!(!log.contains("ERROR"), "{folder} logged an error:\n{log}");
    log
}

#[test]
fn the_settings_menu_sample_loads_and_unloads() {
    run_sample(
        "settings-menu",
        "sample.settings-menu",
        "settings menu:",
        "settings menu closed and saved",
    );
}

#[test]
fn the_event_loop_sample_loads_and_unloads() {
    run_sample(
        "event-loop",
        "sample.event-loop",
        "event loop ready",
        "event loop stopped cleanly",
    );
}

#[test]
fn the_asset_permission_sample_loads_and_unloads() {
    run_sample(
        "asset-permission",
        "sample.asset-permission",
        "asset permission is on",
        "asset sample unloaded",
    );
}

#[test]
fn every_sample_has_a_manifest_a_readme_and_a_script() {
    for folder in ["settings-menu", "event-loop", "asset-permission"] {
        let root = samples_dir().join(folder);
        assert!(root.join("mod.toml").is_file(), "{folder} has no mod.toml");
        assert!(root.join("main.lua").is_file(), "{folder} has no main.lua");
        assert!(
            root.join("README.md").is_file(),
            "{folder} has no README.md"
        );
    }
}
