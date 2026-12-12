//! `larphook-cli new` writes a mod that packs, signs, loads, runs and unloads
//! with no edits. The whole chain runs here: scaffold, pack, sign, load with
//! the null backends, run one timer, unload.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use larphook_core::LifecycleState;
use larphook_core::buildinfo::BuildInfo;
use larphook_core::capabilities::CapabilitySet;
use larphook_core::paths::Layout;
use larphook_host::MockHost;
use larphook_runtime::{Runtime, StartOptions, Startup};

const CLI: &str = env!("CARGO_BIN_EXE_larphook-cli");
const ID: &str = "example.scaffold";

fn run(args: &[&str], dir: &Path) -> String {
    let output = Command::new(CLI)
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("could not run {CLI}: {error}"));
    assert!(
        output.status.success(),
        "larphook-cli {args:?} failed:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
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

fn start(layout: &Layout) -> Runtime {
    let host = Arc::new(MockHost::new(build_info()));
    host.transition(LifecycleState::Initialising).unwrap();
    host.transition(LifecycleState::HostReady).unwrap();
    let Startup::Running(runtime) =
        Runtime::start(layout.clone(), host, StartOptions::default()).unwrap()
    else {
        panic!("the framework must not be disabled");
    };
    *runtime
}

#[test]
fn a_scaffolded_mod_packs_signs_loads_runs_and_unloads() {
    let work = tempfile::tempdir().unwrap();
    let out = work.path().join("mods");
    fs::create_dir_all(&out).unwrap();
    let out_arg = out.to_string_lossy().into_owned();
    run(&["new", ID, "--dir", &out_arg], work.path());

    let folder = out.join(ID);
    for file in ["mod.toml", "main.lua", "README.md"] {
        assert!(folder.join(file).is_file(), "{file} is missing");
    }

    // Pack and sign what `new` wrote, with no edit in between.
    let archive = work.path().join(format!("{ID}-0.1.0.larpmod"));
    let folder_arg = folder.to_string_lossy().into_owned();
    let archive_arg = archive.to_string_lossy().into_owned();
    run(
        &["mods", "pack", &folder_arg, "--output", &archive_arg],
        work.path(),
    );
    assert!(archive.is_file(), "pack wrote no archive");
    let key = work.path().join("author.key");
    let key_arg = key.to_string_lossy().into_owned();
    run(&["mods", "keygen", "--key", &key_arg], work.path());
    run(
        &["mods", "sign", &archive_arg, "--key", &key_arg],
        work.path(),
    );

    // Load the scaffolded folder with the null backends and run it.
    let layout = Layout::new(work.path().join("Larp"));
    layout.ensure_dirs().unwrap();
    copy_dir(&folder, &layout.packages_dir().join(ID));
    let mut runtime = start(&layout);
    assert!(
        runtime.report().rejected.is_empty(),
        "the scaffold was rejected: {:?}",
        runtime.report().rejected
    );
    assert_eq!(runtime.report().loaded, [ID]);
    runtime.tick(0);
    runtime.tick(5000);

    let log = fs::read_to_string(layout.log_path()).unwrap();
    assert!(log.contains("example.scaffold is ready"), "{log}");
    assert!(log.contains("example.scaffold tick 1"), "{log}");
    assert!(!log.contains("ERROR"), "{log}");

    runtime.shutdown();
    let log = fs::read_to_string(layout.log_path()).unwrap();
    assert_eq!(
        log.matches("example.scaffold unloaded after 1 tick(s)")
            .count(),
        1,
        "the unload callback must run exactly once:\n{log}"
    );
    assert!(!log.contains("ERROR"), "{log}");
}
