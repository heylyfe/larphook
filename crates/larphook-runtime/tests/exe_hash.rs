//! Executable hash pinning through the real startup sequence.
//!
//! The hash comes from `<root>/bin/larp.exe`, the existing game root setting.
//! `warn` starts the framework, `require` refuses a different file, and a
//! missing file only ever warns.

use std::fs;
use std::sync::Arc;

use larphook_core::buildinfo::{BuildInfo, sha256_file};
use larphook_core::capabilities::CapabilitySet;
use larphook_core::error::ErrorCode;
use larphook_core::paths::Layout;
use larphook_host::DetachedHost;
use larphook_runtime::{Runtime, StartOptions, Startup, VERSION};
use tempfile::TempDir;

const RELEASE: &str = "v1.3.1-amd-rc.4";

fn layout() -> (TempDir, Layout) {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    fs::create_dir_all(layout.root().join("bin")).unwrap();
    (dir, layout)
}

fn manifest(layout: &Layout, policy: &str, pinned: &str) {
    let text = format!(
        "schema_version = 1\nexe_hash = \"{policy}\"\n[build]\nrelease = \"{RELEASE}\"\narchitecture = \"{}\"\nadapter_version = \"{VERSION}\"\nexecutable_sha256 = \"{pinned}\"\n[capabilities]\n",
        std::env::consts::ARCH
    );
    fs::write(layout.larphook_dir().join("compatibility.toml"), text).unwrap();
}

fn host(hash: &str) -> Arc<DetachedHost> {
    Arc::new(DetachedHost::new(BuildInfo {
        release: RELEASE.to_owned(),
        architecture: std::env::consts::ARCH.to_owned(),
        executable_sha256: hash.to_owned(),
        executable_size: 10,
        larphook_version: VERSION.to_owned(),
        adapter_version: VERSION.to_owned(),
        capabilities: CapabilitySet::framework(),
    }))
}

#[test]
fn a_matching_pinned_hash_passes() {
    let (_dir, layout) = layout();
    fs::write(layout.executable_path(), b"the real game").unwrap();
    let hash = sha256_file(&layout.executable_path()).unwrap();
    manifest(&layout, "require", &hash);
    let Startup::Running(runtime) =
        Runtime::start(layout.clone(), host(&hash), StartOptions::default()).unwrap()
    else {
        panic!("a matching hash must start the framework");
    };
    runtime.shutdown();
    let text = fs::read_to_string(layout.log_path()).unwrap();
    assert!(
        text.contains("executable hash matches the pinned value"),
        "{text}"
    );
}

#[test]
fn a_different_hash_warns_and_starts() {
    let (_dir, layout) = layout();
    fs::write(layout.executable_path(), b"a patched game").unwrap();
    let pinned = "00".repeat(32);
    manifest(&layout, "warn", &pinned);
    let Startup::Running(runtime) =
        Runtime::start(layout.clone(), host(&pinned), StartOptions::default()).unwrap()
    else {
        panic!("warn must start the framework");
    };
    runtime.shutdown();
    let text = fs::read_to_string(layout.log_path()).unwrap();
    assert!(text.contains("but compatibility.toml pins"), "{text}");
    assert!(text.contains("verify-executable"), "{text}");
}

#[test]
fn a_different_hash_refuses_under_require() {
    let (_dir, layout) = layout();
    fs::write(layout.executable_path(), b"a patched game").unwrap();
    let pinned = "00".repeat(32);
    manifest(&layout, "require", &pinned);
    match Runtime::start(layout, host(&pinned), StartOptions::default()) {
        Err(error) => {
            assert_eq!(error.code, ErrorCode::IncompatibleBuild);
            assert!(error.message.contains("has hash"), "{error}");
        }
        Ok(_) => panic!("require must refuse a different hash"),
    }
}

#[test]
fn a_missing_executable_warns_and_does_not_refuse() {
    let (_dir, layout) = layout();
    let pinned = "ab".repeat(32);
    manifest(&layout, "require", &pinned);
    let Startup::Running(runtime) =
        Runtime::start(layout.clone(), host(&pinned), StartOptions::default()).unwrap()
    else {
        panic!("a missing file must not stop startup");
    };
    runtime.shutdown();
    let text = fs::read_to_string(layout.log_path()).unwrap();
    assert!(text.contains("cannot be read"), "{text}");
    assert!(text.contains("starting anyway"), "{text}");
}

#[test]
fn off_skips_the_hash_check() {
    let (_dir, layout) = layout();
    let pinned = "ab".repeat(32);
    manifest(&layout, "off", &pinned);
    let Startup::Running(runtime) =
        Runtime::start(layout.clone(), host(&pinned), StartOptions::default()).unwrap()
    else {
        panic!("off must start the framework");
    };
    runtime.shutdown();
    let text = fs::read_to_string(layout.log_path()).unwrap();
    assert!(!text.contains("executable hash matches"), "{text}");
    assert!(!text.contains("cannot be read"), "{text}");
}
