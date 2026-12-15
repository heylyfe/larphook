//! Startup keeps loading packages when folders and logs cannot be written.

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

#[test]
fn startup_keeps_loading_when_folders_and_logs_cannot_be_written() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    let package = layout.packages_dir().join("example.hud");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(
        package.join("mod.toml"),
        r#"
schema_version = 1
[mod]
id = "example.hud"
name = "example.hud"
version = "1.0.0"
type = "lua"
entry = "main.lua"
[compatibility]
larphook = ">=0.1.0, <1.0.0"
"#,
    )
    .unwrap();
    std::fs::write(package.join("main.lua"), "Larp.Log.info('loaded')").unwrap();
    // A file where a folder must be blocks writes even for an admin or root.
    for blocked in ["data", "logs", "cache"] {
        std::fs::write(layout.larphook_dir().join(blocked), b"blocked").unwrap();
    }

    let host = Arc::new(MockHost::new(build_info()));
    host.transition(LifecycleState::Initialising).unwrap();
    host.transition(LifecycleState::HostReady).unwrap();
    let Startup::Running(mut runtime) =
        Runtime::start(layout.clone(), host, StartOptions::default()).unwrap()
    else {
        panic!("blocked folders must not stop the runtime");
    };
    assert_eq!(runtime.report().loaded, ["example.hud"]);
    runtime.tick(0);
    runtime.shutdown();
    assert!(!layout.log_path().exists());
    assert!(!layout.session_path().exists());
}
