//! Doctor tests: a real folder tree, checked without starting a game.

use super::*;
use larphook_core::buildinfo::sha256_file;
use larphook_packages::{SigningKey, sign_folder};
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("larphook-doctor-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct Install {
    root: PathBuf,
    key: SigningKey,
}

impl Drop for Install {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn package_text(id: &str, extra: &str) -> String {
    format!(
        r#"schema_version = 1
[mod]
id = "{id}"
name = "Test {id}"
version = "1.0.0"
author = "Test"
description = "A doctor test package"
type = "lua"
entry = "main.lua"
[compatibility]
larphook = ">=0.2.0, <1.0.0"
[permissions]
storage = true
{extra}"#
    )
}

fn compatibility(hash: &str, signature: &str) -> String {
    format!(
        r#"schema_version = 1
signature = "{signature}"
exe_hash = "require"
[build]
release = "v1.3.1-amd-rc.4"
architecture = "x86_64"
adapter_version = "0.2.0"
executable_sha256 = "{hash}"
[capabilities]
storage = true
"#
    )
}

/// A complete install: executable, loader DLL, compatibility file, log and
/// a signed package whose key is trusted. The test removes what it needs.
fn good_install(name: &str) -> Install {
    let root = scratch(name);
    fs::create_dir_all(root.join("bin")).unwrap();
    fs::write(root.join("bin/larp.exe"), b"a fake game build").unwrap();
    let hash = sha256_file(&root.join("bin/larp.exe")).unwrap();
    let larphook = root.join("mods/LarpHook");
    fs::create_dir_all(larphook.join("packages/good")).unwrap();
    fs::create_dir_all(larphook.join("logs")).unwrap();
    fs::write(root.join("mods/LarpHook.dll"), b"fake loader").unwrap();
    fs::write(
        larphook.join("compatibility.toml"),
        compatibility(&hash, "require"),
    )
    .unwrap();
    fs::write(larphook.join("logs/larphook.log"), "[ready] loaded\n").unwrap();
    fs::write(
        larphook.join("packages/good/mod.toml"),
        package_text("example.good", ""),
    )
    .unwrap();
    fs::write(larphook.join("packages/good/main.lua"), "").unwrap();

    let key = SigningKey::generate();
    sign_folder(&larphook.join("packages/good"), &key).unwrap();
    let mut trust = TrustStore::default();
    trust.add(&key.verifying_key(), "test author", "");
    trust.save(&larphook.join("trusted-keys.toml")).unwrap();
    Install { root, key }
}

fn find<'a>(report: &'a Report, needle: &str) -> Vec<&'a Check> {
    report
        .checks
        .iter()
        .filter(|check| {
            check.area.contains(needle)
                || check.detail.contains(needle)
                || check.action.contains(needle)
        })
        .collect()
}

#[test]
fn a_good_install_has_no_failures_and_no_warnings() {
    let install = good_install("good");
    let report = examine(&Layout::new(&install.root), false);
    assert_eq!(report.failures(), 0, "{:#?}", report.checks);
    assert_eq!(report.warnings(), 0, "{:#?}", report.checks);
    let package = find(&report, "example.good");
    assert_eq!(package.len(), 1);
    assert_eq!(package[0].status, Status::Ok);
    assert!(package[0].detail.contains("signed by trusted key"));
    assert!(find(&report, "last 1 line").len() == 1);
}

#[test]
fn the_log_line_reports_the_path_size_and_rotation() {
    let install = good_install("log-size");
    let report = examine(&Layout::new(&install.root), false);
    let log = report
        .checks
        .iter()
        .find(|check| check.area == "log")
        .expect("a log check");
    assert!(log.detail.contains("larphook.log"), "{:?}", log);
    assert!(log.detail.contains("bytes"), "{:?}", log);
    assert!(log.detail.contains("4 MiB"), "{:?}", log);
    assert!(log.detail.contains("keeps 3 old file(s)"), "{:?}", log);
}

#[test]
fn a_missing_executable_is_a_failure_with_a_fix() {
    let install = good_install("no-exe");
    fs::remove_file(install.root.join("bin/larp.exe")).unwrap();
    let report = examine(&Layout::new(&install.root), false);
    assert!(report.failures() >= 1);
    let exe = find(&report, "game executable");
    assert_eq!(exe[0].status, Status::Fail);
    assert!(exe[0].detail.contains("is missing"), "{:?}", exe[0]);
    assert!(exe[0].action.contains("--root"), "{:?}", exe[0]);
}

#[test]
fn an_unsigned_package_under_warn_is_a_warning_naming_it() {
    let install = good_install("unsigned");
    let larphook = install.root.join("mods/LarpHook");
    fs::write(
        larphook.join("compatibility.toml"),
        compatibility(
            &sha256_file(&install.root.join("bin/larp.exe")).unwrap(),
            "warn",
        ),
    )
    .unwrap();
    fs::remove_file(larphook.join("packages/good/signature.toml")).unwrap();
    let report = examine(&Layout::new(&install.root), false);
    assert_eq!(report.failures(), 0, "{:#?}", report.checks);
    let package = find(&report, "example.good");
    assert_eq!(package[0].status, Status::Warn);
    assert!(package[0].detail.contains("not signed"), "{:?}", package[0]);
    assert!(package[0].action.contains("sign"), "{:?}", package[0]);
    let _ = &install.key;
}

#[test]
fn a_permission_the_compatibility_file_does_not_allow_is_a_failure() {
    let install = good_install("permission");
    let package = install.root.join("mods/LarpHook/packages/good");
    fs::write(
        package.join("mod.toml"),
        package_text("example.good", "ui = true\n"),
    )
    .unwrap();
    sign_folder(
        &package,
        &SigningKey::from_secret_hex(&install.key.secret_hex()).unwrap(),
    )
    .unwrap();
    let report = examine(&Layout::new(&install.root), false);
    let check = find(&report, "example.good");
    assert_eq!(check[0].status, Status::Fail, "{:#?}", report.checks);
    assert!(check[0].detail.contains("ui.overlay"), "{:?}", check[0]);
    assert!(check[0].action.contains("ui.overlay"), "{:?}", check[0]);
    assert!(
        check[0].action.contains("ui = false"),
        "the fix must name both files: {:?}",
        check[0]
    );
}
