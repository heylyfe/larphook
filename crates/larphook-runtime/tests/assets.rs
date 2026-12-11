//! A package that ships a file and reads it through `Larp.Assets`.
//!
//! The permission is off by default, so the same package is loaded twice: once
//! without `assets = true` and once with it.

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

fn install(layout: &Layout, assets: bool) {
    let package = layout.packages_dir().join("example.assets");
    std::fs::create_dir_all(package.join("assets")).unwrap();
    std::fs::write(
        package.join("mod.toml"),
        format!(
            r#"schema_version = 1

[mod]
id = "example.assets"
name = "Assets"
version = "1.0.0"
author = "LarpHook"
description = "Reads a file it ships"
type = "lua"
entry = "main.lua"

[compatibility]
larphook = ">=0.2.0, <1.0.0"

[permissions]
assets = {assets}
"#
        ),
    )
    .unwrap();
    std::fs::write(
        package.join("main.lua"),
        r#"
local data, why = Larp.Assets.read("assets/part.bin")
if not data then
    Larp.Log.warn("asset refused: " .. tostring(why))
    return
end
local size = Larp.Assets.size("assets/part.bin")
Larp.Log.info("asset bytes " .. #data .. " size " .. tostring(size))
"#,
    )
    .unwrap();
    std::fs::write(package.join("assets/part.bin"), b"glTF\x02\x00\x00\x00").unwrap();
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

#[test]
fn a_package_reads_a_file_it_ships() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    install(&layout, true);
    let mut runtime = run(layout.clone());
    runtime.tick(0);
    runtime.shutdown();

    let log = std::fs::read_to_string(layout.log_path()).unwrap();
    assert!(log.contains("asset bytes 8 size 8"), "{log}");
}

#[test]
fn the_assets_permission_is_off_by_default() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    install(&layout, false);
    let mut runtime = run(layout.clone());
    runtime.tick(0);
    runtime.shutdown();

    let log = std::fs::read_to_string(layout.log_path()).unwrap();
    assert!(log.contains("asset refused: PERMISSION_DENIED"), "{log}");
    assert!(!log.contains("asset bytes"), "{log}");
}
