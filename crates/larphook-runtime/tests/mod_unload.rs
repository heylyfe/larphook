//! A mod's `Larp.OnUnload` callback runs when the mod is unloaded. A hot
//! reload unloads the old version, so cleanup runs there too.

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
fn a_reload_runs_the_cleanup_callback() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    let package = layout.packages_dir().join("example.cleanup");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(
        package.join("mod.toml"),
        r#"schema_version = 1

[mod]
id = "example.cleanup"
name = "Cleanup"
version = "1.0.0"
author = "LarpHook"
description = "Registers an unload callback"
type = "lua"
entry = "main.lua"

[compatibility]
larphook = ">=0.2.0, <1.0.0"
"#,
    )
    .unwrap();
    std::fs::write(
        package.join("main.lua"),
        r#"Larp.OnUnload(function() Larp.Log.info("cleanup ran") end)"#,
    )
    .unwrap();

    let host = Arc::new(MockHost::new(build_info()));
    host.transition(LifecycleState::Initialising).unwrap();
    host.transition(LifecycleState::HostReady).unwrap();
    let Startup::Running(mut runtime) =
        Runtime::start(layout.clone(), host, StartOptions::default()).unwrap()
    else {
        panic!("the cleanup mod must not disable the framework");
    };
    assert!(
        runtime.report().rejected.is_empty(),
        "{:?}",
        runtime.report().rejected
    );
    runtime.tick(0);
    runtime.reload("example.cleanup").unwrap();
    runtime.tick(1000);
    runtime.shutdown();

    let log = std::fs::read_to_string(layout.log_path()).unwrap();
    // One line for the reload, one for the shutdown unload.
    assert_eq!(log.matches("cleanup ran").count(), 2, "{log}");
}
