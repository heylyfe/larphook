//! `larphook-cli disable` and `larphook-cli enable`: turn one mod off and on.
//!
//! Every test runs the real binary against a temporary Larp folder, because
//! that is what a player types.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Run {
    text: String,
    code: i32,
}

fn cli(args: &[&str]) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_larphook-cli"))
        .args(args)
        .output()
        .expect("the cli binary runs");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    Run {
        text,
        code: output.status.code().unwrap_or(-1),
    }
}

/// A Larp folder with an empty packages folder.
fn larp(dir: &Path) -> PathBuf {
    let root = dir.join("Larp");
    fs::create_dir_all(root.join("mods/LarpHook/packages")).unwrap();
    root
}

fn config_path(root: &Path) -> PathBuf {
    root.join("mods/LarpHook/config.toml")
}

fn toggle(root: &Path, verb: &str, id: &str) -> Run {
    cli(&["--root", &root.display().to_string(), verb, id])
}

fn ls(root: &Path) -> Run {
    cli(&["ls", &root.display().to_string()])
}

/// One installed package folder, with its script.
fn install_folder(root: &Path, id: &str) -> PathBuf {
    let folder = root.join(format!("mods/LarpHook/packages/{id}-1.0.0"));
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join("mod.toml"),
        format!(
            "schema_version = 1\n\n[mod]\nid = \"{id}\"\nname = \"Example Mod\"\nversion = \"1.0.0\"\nauthor = \"test\"\ndescription = \"test mod\"\ntype = \"lua\"\nentry = \"main.lua\"\n\n[compatibility]\nlarphook = \">=0.5.0, <1.0.0\"\n\n[permissions]\nstorage = true\n"
        ),
    )
    .unwrap();
    fs::write(folder.join("main.lua"), "Larp.Log.info(\"hello\")\n").unwrap();
    folder
}

/// Every file under a folder with its size, sorted, to prove nothing changed.
fn tree(folder: &Path) -> Vec<(String, u64)> {
    let mut found = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(path) = stack.pop() {
        for entry in fs::read_dir(&path).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path.clone());
                found.push((path.strip_prefix(folder).unwrap().display().to_string(), 0));
            } else {
                found.push((
                    path.strip_prefix(folder).unwrap().display().to_string(),
                    fs::metadata(&path).unwrap().len(),
                ));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn disable_then_ls_says_off() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    install_folder(&root, "example.good");

    let run = toggle(&root, "disable", "example.good");
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(
        run.text
            .contains("disabled example.good  \"Example Mod\" 1.0.0"),
        "{}",
        run.text
    );
    assert!(run.text.contains("loads now    no (off)"), "{}", run.text);
    let config = fs::read_to_string(config_path(&root)).unwrap();
    assert!(config.contains("disabled = [\"example.good\"]"), "{config}");

    let list = ls(&root);
    assert_eq!(list.code, 0, "a mod the player turned off is not a failure");
    assert!(list.text.contains("off (disabled by you)"), "{}", list.text);
    assert!(list.text.contains("0 would not, 1 off"), "{}", list.text);
}

#[test]
fn enable_turns_it_back_on() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    install_folder(&root, "example.good");
    assert_eq!(toggle(&root, "disable", "example.good").code, 0);

    let run = toggle(&root, "enable", "example.good");
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(
        run.text
            .contains("enabled example.good  \"Example Mod\" 1.0.0"),
        "{}",
        run.text
    );
    assert!(run.text.contains("loads now    yes"), "{}", run.text);
    let config = fs::read_to_string(config_path(&root)).unwrap();
    assert!(config.contains("disabled = []"), "{config}");

    let list = ls(&root);
    assert_eq!(list.code, 0, "{}", list.text);
    assert!(list.text.contains("loads now    yes"), "{}", list.text);
    assert!(!list.text.contains("disabled by you"), "{}", list.text);
}

#[test]
fn disable_a_missing_mod_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());

    let run = toggle(&root, "disable", "example.good");
    assert_ne!(run.code, 0);
    assert!(run.text.contains("is not installed"), "{}", run.text);
    assert!(!config_path(&root).exists(), "nothing was written");
}

#[test]
fn disable_twice_is_refused_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    install_folder(&root, "example.good");
    assert_eq!(toggle(&root, "disable", "example.good").code, 0);
    let before = fs::read_to_string(config_path(&root)).unwrap();

    let run = toggle(&root, "disable", "example.good");
    assert_ne!(run.code, 0);
    assert!(run.text.contains("is already off"), "{}", run.text);
    assert_eq!(fs::read_to_string(config_path(&root)).unwrap(), before);
}

#[test]
fn enable_a_mod_that_is_on_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    install_folder(&root, "example.good");

    let run = toggle(&root, "enable", "example.good");
    assert_ne!(run.code, 0);
    assert!(run.text.contains("is already on"), "{}", run.text);
}

#[test]
fn a_mod_already_off_in_the_file_is_read_before_the_command() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    install_folder(&root, "example.good");
    fs::write(
        config_path(&root),
        "schema_version = 1\n\n[mods]\ndisabled = [\"example.good\"]\n",
    )
    .unwrap();

    let list = ls(&root);
    assert!(list.text.contains("off (disabled by you)"), "{}", list.text);

    let again = toggle(&root, "disable", "example.good");
    assert_ne!(again.code, 0);
    assert!(again.text.contains("is already off"), "{}", again.text);

    let run = toggle(&root, "enable", "example.good");
    assert_eq!(run.code, 0, "{}", run.text);
    let config = fs::read_to_string(config_path(&root)).unwrap();
    assert!(!config.contains("example.good"), "{config}");
    assert!(ls(&root).text.contains("loads now    yes"));
}

#[test]
fn the_mod_files_are_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    let folder = install_folder(&root, "example.good");
    let before = tree(&folder);

    assert_eq!(toggle(&root, "disable", "example.good").code, 0);
    assert_eq!(tree(&folder), before, "disable touched the package folder");
    assert_eq!(toggle(&root, "enable", "example.good").code, 0);
    assert_eq!(tree(&folder), before, "enable touched the package folder");
}

#[test]
fn other_settings_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    install_folder(&root, "example.good");
    fs::write(
        config_path(&root),
        "schema_version = 1\n\n[logging]\nlevel = \"debug\"\n\n[lua]\ninstruction_limit = 20000\n",
    )
    .unwrap();

    assert_eq!(toggle(&root, "disable", "example.good").code, 0);
    let config = fs::read_to_string(config_path(&root)).unwrap();
    assert!(config.contains("level = \"debug\""), "{config}");
    assert!(config.contains("instruction_limit = 20000"), "{config}");
    assert!(config.contains("disabled = [\"example.good\"]"), "{config}");
}

#[test]
fn a_broken_config_is_refused_and_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    install_folder(&root, "example.good");
    fs::write(config_path(&root), "this is not toml =").unwrap();

    let run = toggle(&root, "disable", "example.good");
    assert_ne!(run.code, 0);
    assert!(run.text.contains("has a problem"), "{}", run.text);
    assert_eq!(
        fs::read_to_string(config_path(&root)).unwrap(),
        "this is not toml ="
    );
}
