//! The small sample mods in `examples/` load through the real runtime.
//!
//! These tests carry the package-loading coverage the loader needs. The
//! Bolt-On mod lives in its own repository, so no loader test needs it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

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

fn install(layout: &Layout, name: &str) -> PathBuf {
    let target = layout.packages_dir().join(name);
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name);
    copy_dir(&source, &target);
    target
}

fn start(layout: Layout) -> Runtime {
    let host = Arc::new(MockHost::new(build_info()));
    host.transition(LifecycleState::Initialising).unwrap();
    host.transition(LifecycleState::HostReady).unwrap();
    let Startup::Running(runtime) = Runtime::start(layout, host, StartOptions::default()).unwrap()
    else {
        panic!("the sample mod must not disable the framework");
    };
    *runtime
}

#[test]
fn the_hello_world_sample_loads_and_stops() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    install(&layout, "hello-world");
    let mut runtime = start(layout.clone());

    assert!(
        runtime.report().rejected.is_empty(),
        "hello-world was rejected: {:?}",
        runtime.report().rejected
    );
    assert_eq!(runtime.report().loaded, ["example.hello-world"]);
    for tick in 0..3 {
        runtime.tick(tick * 1000);
    }
    runtime.shutdown();

    let log = std::fs::read_to_string(layout.log_path()).unwrap();
    assert!(log.contains("[example.hello-world] loaded"), "{log}");
    assert!(log.contains("Hello from LarpHook"), "{log}");
    assert!(log.contains("stopped"), "{log}");
}

#[test]
fn the_camera_tools_sample_stays_off_without_the_capability() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    install(&layout, "camera-tools");
    let mut runtime = start(layout.clone());

    assert_eq!(runtime.report().loaded, ["example.camera-tools"]);
    runtime.tick(0);
    runtime.shutdown();

    let log = std::fs::read_to_string(layout.log_path()).unwrap();
    assert!(
        log.contains("camera.control is unavailable on this build"),
        "{log}"
    );
    assert!(!log.contains("camera tools active"), "{log}");
}
