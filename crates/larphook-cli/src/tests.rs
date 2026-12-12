//! CLI tests for the package helpers and `verify-executable`.

use super::*;
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("larphook-cli-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn install(layout: &Layout, folder: &str, id: &str) {
    let dir = layout.packages_dir().join(folder);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("mod.toml"), lua_manifest(id)).unwrap();
    fs::write(dir.join("main.lua"), "").unwrap();
}

#[test]
fn verify_executable_prints_the_hash_and_refuses_a_missing_file() {
    let root = scratch("exe-hash");
    let layout = Layout::new(&root);
    fs::create_dir_all(root.join("bin")).unwrap();
    let error = verify_executable(&layout).unwrap_err();
    assert!(error.to_string().contains("missing"), "{error}");
    fs::write(root.join("bin/larp.exe"), b"a fake game").unwrap();
    verify_executable(&layout).unwrap();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn logs_reads_the_newest_file_and_lists_the_older_ones() {
    let root = scratch("logs");
    let layout = Layout::new(&root);
    layout.ensure_dirs().unwrap();
    fs::write(layout.log_path(), "one\ntwo\nthree\n").unwrap();
    fs::write(rotation_path(&layout.log_path(), 1), "old\n").unwrap();
    logs(&layout, 2).unwrap();
    let error = logs(&Layout::new(root.join("missing")), 2).unwrap_err();
    assert!(error.to_string().contains("is missing"), "{error}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn package_folder_uses_the_manifest_id() {
    let root = scratch("find");
    let layout = Layout::new(&root);
    install(&layout, "camera-tools", "larp.camera-tools");
    let (path, on) = package_folder(&layout, "larp.camera-tools").unwrap();
    assert_eq!(path, layout.packages_dir().join("camera-tools"));
    assert!(on);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn package_folder_sees_a_disabled_folder() {
    let root = scratch("disabled");
    let layout = Layout::new(&root);
    install(&layout, ".disabled-camera-tools", "larp.camera-tools");
    let (path, on) = package_folder(&layout, "larp.camera-tools").unwrap();
    assert_eq!(path, layout.packages_dir().join(".disabled-camera-tools"));
    assert!(!on);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn package_folder_reports_an_unknown_id() {
    let root = scratch("unknown");
    let layout = Layout::new(&root);
    install(&layout, "camera-tools", "larp.camera-tools");
    let error = package_folder(&layout, "larp.nope").unwrap_err();
    assert!(error.to_string().contains("no package folder"), "{error}");
    let _ = fs::remove_dir_all(&root);
}
