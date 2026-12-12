//! Every load refusal reads like a sentence: mod name, file, reason, and what
//! to change. The error code stays in the log after the sentence.

use std::sync::Arc;

use larphook_core::LifecycleState;
use larphook_core::buildinfo::BuildInfo;
use larphook_core::capabilities::CapabilitySet;
use larphook_core::paths::Layout;
use larphook_host::MockHost;
use larphook_packages::{SigningKey, sign_folder};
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

fn manifest(id: &str, permissions: &str, dependencies: &str, entry: &str) -> String {
    format!(
        r#"schema_version = 1

[mod]
id = "{id}"
name = "Test {id}"
version = "1.0.0"
author = "Test"
description = "A refusal test"
type = "lua"
entry = "{entry}"

[compatibility]
larphook = ">=0.2.0, <1.0.0"

[permissions]
storage = true
{permissions}
{dependencies}"#
    )
}

fn start(layout: &Layout) -> Runtime {
    let host = Arc::new(MockHost::new(build_info()));
    host.transition(LifecycleState::Initialising).unwrap();
    host.transition(LifecycleState::HostReady).unwrap();
    let Startup::Running(runtime) =
        Runtime::start(layout.clone(), host, StartOptions::default()).unwrap()
    else {
        panic!("a broken package must not disable the framework");
    };
    *runtime
}

fn install(layout: &Layout, folder: &str, manifest: &str, script: &str) -> std::path::PathBuf {
    let root = layout.packages_dir().join(folder);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("mod.toml"), manifest).unwrap();
    if !script.is_empty() {
        std::fs::write(root.join("main.lua"), script).unwrap();
    }
    root
}

fn require_signatures(layout: &Layout) {
    std::fs::write(
        layout.larphook_dir().join("compatibility.toml"),
        r#"schema_version = 1
signature = "require"

[build]
release = "v1.3.1-amd-rc.4"
architecture = "x86_64"
adapter_version = "0.2.0"
"#,
    )
    .unwrap();
}

/// The one refusal this install produced, with its log line.
fn one_refusal(runtime: &Runtime, layout: &Layout, id: &str) -> (String, String) {
    let refusal = runtime
        .report()
        .rejected
        .iter()
        .find(|rejection| rejection.id == id)
        .unwrap_or_else(|| panic!("{id} was not refused: {:?}", runtime.report().rejected));
    // The report starts the reason with the id; the log puts the id in
    // brackets. Compare the rest of the sentence.
    let rest = refusal
        .reason
        .strip_prefix(&format!("{id}: "))
        .unwrap_or(&refusal.reason);
    let needle: String = rest.chars().take(60).collect();
    let log = std::fs::read_to_string(layout.log_path()).unwrap();
    let line = log
        .lines()
        .find(|line| line.contains(&needle))
        .unwrap_or_else(|| panic!("the refusal is not in the log:\n{log}"))
        .to_owned();
    (refusal.reason.clone(), line)
}

fn assert_readable(reason: &str, id: &str, parts: &[&str]) {
    assert!(
        reason.starts_with(id),
        "the reason does not start with {id}: {reason}"
    );
    assert!(
        reason.contains("To fix:"),
        "the reason has no fix: {reason}"
    );
    assert!(
        !reason.contains("LarpError {") && !reason.contains("panicked at"),
        "the reason is raw debug output: {reason}"
    );
    assert!(
        !reason.contains('\n'),
        "the reason is not one line: {reason}"
    );
    for part in parts {
        assert!(
            reason.contains(part),
            "the reason does not say {part}: {reason}"
        );
    }
}

#[test]
fn a_broken_manifest_names_the_file_and_the_fix() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    install(
        &layout,
        "broken",
        "schema_version = 1\n[mod\nid = \"x\"",
        "",
    );
    let runtime = start(&layout);
    let reason = &runtime.report().rejected[0].reason;
    assert!(reason.contains("broken"), "{reason}");
    assert!(reason.contains("mod.toml"), "{reason}");
    assert!(reason.contains("To fix:"), "{reason}");
    assert!(!reason.contains('\n'), "{reason}");
    runtime.shutdown();
}

#[test]
fn an_unsigned_package_under_require_names_the_key_to_add() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    require_signatures(&layout);
    install(
        &layout,
        "unsigned",
        &manifest("test.unsigned", "", "", "main.lua"),
        "",
    );
    let mut runtime = start(&layout);
    let (reason, line) = one_refusal(&runtime, &layout, "test.unsigned");
    assert_readable(&reason, "test.unsigned", &["not signed", "signature"]);
    assert!(
        line.contains("(PERMISSION_DENIED)"),
        "the code is lost: {line}"
    );
    runtime.tick(0);
    runtime.shutdown();
}

#[test]
fn a_changed_signature_says_the_files_no_longer_match() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    require_signatures(&layout);
    let package = install(
        &layout,
        "changed",
        &manifest("test.changed", "", "", "main.lua"),
        "Larp.Log.info(\"one\")\n",
    );
    let key = SigningKey::generate();
    sign_folder(&package, &key).unwrap();
    std::fs::write(
        package.join("main.lua"),
        "Larp.Log.info(\"two, edited after signing\")\n",
    )
    .unwrap();

    let runtime = start(&layout);
    let (reason, _) = one_refusal(&runtime, &layout, "test.changed");
    assert_readable(
        &reason,
        "test.changed",
        &["does not match", "download the package again"],
    );
    runtime.shutdown();
}

#[test]
fn a_network_permission_says_which_config_switch_to_change() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    install(
        &layout,
        "network",
        &manifest("test.network", "network = true\n", "", "main.lua"),
        "",
    );
    let runtime = start(&layout);
    let (reason, line) = one_refusal(&runtime, &layout, "test.network");
    assert_readable(
        &reason,
        "test.network",
        &["network", "allow_network_access"],
    );
    assert!(line.contains("(PERMISSION_DENIED)"), "{line}");
    runtime.shutdown();
}

#[test]
fn a_missing_dependency_names_the_dependency_and_the_fix() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    install(
        &layout,
        "dependent",
        &manifest(
            "test.dependent",
            "",
            "[dependencies]\n\"lib.missing\" = \"^1.0.0\"",
            "main.lua",
        ),
        "",
    );
    let runtime = start(&layout);
    let (reason, line) = one_refusal(&runtime, &layout, "test.dependent");
    assert_readable(&reason, "test.dependent", &["lib.missing", "not installed"]);
    assert!(
        line.contains("(DEPENDENCY_UNRESOLVED)"),
        "the code is lost: {line}"
    );
    runtime.shutdown();
}

#[test]
fn a_missing_entry_file_names_the_script_and_the_fix() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    layout.ensure_dirs().unwrap();
    install(
        &layout,
        "no-entry",
        &manifest("test.no-entry", "", "", "main.lua"),
        "",
    );
    let runtime = start(&layout);
    let (reason, line) = one_refusal(&runtime, &layout, "test.no-entry");
    assert_readable(&reason, "test.no-entry", &["main.lua", "stopped at load"]);
    assert!(
        line.contains("(NOT_FOUND)") || line.contains("(IO)"),
        "{line}"
    );
    runtime.shutdown();
}
