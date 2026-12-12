//! Signature policy at load time. `compatibility.toml` chooses between `off`,
//! `warn` and `require`; the trust store holds the keys the user accepts.

use std::fs;
use std::sync::Arc;

use larphook_core::LifecycleState;
use larphook_core::buildinfo::BuildInfo;
use larphook_core::capabilities::CapabilitySet;
use larphook_core::error::ErrorCode;
use larphook_core::paths::Layout;
use larphook_host::MockHost;
use larphook_packages::{SigningKey, TrustStore, sign_folder};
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

/// An installation with `signature = "<policy>"` and one Lua mod that logs a
/// line when it runs.
fn layout_with_policy(policy: &str) -> (tempfile::TempDir, Layout) {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    fs::write(
        layout.larphook_dir().join("compatibility.toml"),
        format!(
            "schema_version = 1\nsignature = \"{policy}\"\n\n[build]\nrelease = \"v1.3.1-amd-rc.4\"\narchitecture = \"x86_64\"\nadapter_version = \"{}\"\n",
            env!("CARGO_PKG_VERSION")
        ),
    )
    .unwrap();
    let package = layout.packages_dir().join("example.signed");
    fs::create_dir_all(&package).unwrap();
    fs::write(
        package.join("mod.toml"),
        r#"schema_version = 1

[mod]
id = "example.signed"
name = "Signed"
version = "1.0.0"
type = "lua"
entry = "main.lua"

[compatibility]
larphook = ">=0.2.0, <1.0.0"
"#,
    )
    .unwrap();
    fs::write(package.join("main.lua"), "Larp.Log.info('signed mod ran')").unwrap();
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

fn trust(layout: &Layout, key: &SigningKey) {
    let mut store = TrustStore::default();
    assert!(store.add(&key.verifying_key(), "test author", ""));
    store.save(&layout.trust_store_path()).unwrap();
}

#[test]
fn require_refuses_an_unsigned_package() {
    let (_dir, layout) = layout_with_policy("require");
    let runtime = run(layout.clone());
    assert!(runtime.report().loaded.is_empty());
    assert!(
        runtime
            .report()
            .rejected
            .iter()
            .any(|rejection| rejection.code == ErrorCode::PermissionDenied
                && rejection.reason.contains("not signed")),
        "{:?}",
        runtime.report().rejected
    );
    runtime.shutdown();
    let log = fs::read_to_string(layout.log_path()).unwrap();
    assert!(log.contains("not signed"), "{log}");
    assert!(log.contains("signature = \"require\""), "{log}");
}

#[test]
fn warn_loads_an_unsigned_package_and_logs_one_line() {
    let (_dir, layout) = layout_with_policy("warn");
    let runtime = run(layout.clone());
    assert_eq!(runtime.report().loaded, ["example.signed"]);
    let warnings = runtime
        .report()
        .rejected
        .iter()
        .filter(|rejection| rejection.reason.contains("not signed"))
        .count();
    assert_eq!(warnings, 0, "warn must not reject the package");
    runtime.shutdown();
    let log = fs::read_to_string(layout.log_path()).unwrap();
    assert_eq!(
        log.matches("the package is not signed").count(),
        1,
        "one line per package: {log}"
    );
    assert!(log.contains("signed mod ran"), "{log}");
}

#[test]
fn off_does_not_look_at_the_signature() {
    let (_dir, layout) = layout_with_policy("off");
    let runtime = run(layout.clone());
    assert_eq!(runtime.report().loaded, ["example.signed"]);
    runtime.shutdown();
    let log = fs::read_to_string(layout.log_path()).unwrap();
    assert!(!log.contains("not signed"), "{log}");
}

#[test]
fn a_trusted_signature_loads_and_runs_its_lua() {
    let (_dir, layout) = layout_with_policy("require");
    let key = SigningKey::generate();
    sign_folder(&layout.packages_dir().join("example.signed"), &key).unwrap();
    trust(&layout, &key);
    let runtime = run(layout.clone());
    assert_eq!(runtime.report().loaded, ["example.signed"]);
    assert!(runtime.report().rejected.is_empty());
    runtime.shutdown();
    let log = fs::read_to_string(layout.log_path()).unwrap();
    assert!(log.contains("signed mod ran"), "{log}");
    assert!(!log.contains("not signed"), "{log}");
}

#[test]
fn require_refuses_a_package_signed_by_an_unknown_key() {
    let (_dir, layout) = layout_with_policy("require");
    let signer = SigningKey::generate();
    let other = SigningKey::generate();
    sign_folder(&layout.packages_dir().join("example.signed"), &signer).unwrap();
    trust(&layout, &other);
    let runtime = run(layout.clone());
    assert!(runtime.report().loaded.is_empty());
    assert!(
        runtime.report().rejected[0]
            .reason
            .contains("not in the trust store"),
        "{:?}",
        runtime.report().rejected
    );
    runtime.shutdown();
}

#[test]
fn require_refuses_a_changed_file() {
    let (_dir, layout) = layout_with_policy("require");
    let key = SigningKey::generate();
    let package = layout.packages_dir().join("example.signed");
    sign_folder(&package, &key).unwrap();
    trust(&layout, &key);
    // One byte changes after signing.
    fs::write(package.join("main.lua"), "Larp.Log.info('signed mod ran!')").unwrap();
    let runtime = run(layout.clone());
    assert!(runtime.report().loaded.is_empty());
    let log = fs::read_to_string(layout.log_path()).unwrap();
    assert!(log.contains("main.lua"), "{log}");
    runtime.shutdown();
}

#[test]
fn require_still_loads_a_package_when_the_users_config_changes() {
    let (_dir, layout) = layout_with_policy("require");
    let package = layout.packages_dir().join("example.signed");
    fs::write(package.join("config.toml"), "family = \"rifle\"\n").unwrap();
    let key = SigningKey::generate();
    sign_folder(&package, &key).unwrap();
    trust(&layout, &key);
    // The user edits their own config: the signature must stay valid.
    fs::write(package.join("config.toml"), "family = \"smg\"\n").unwrap();
    let runtime = run(layout.clone());
    assert_eq!(runtime.report().loaded, ["example.signed"]);
    runtime.shutdown();
}
