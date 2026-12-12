//! `larphook-cli install` and `uninstall`: one package in, one package out.
//!
//! Every test runs the real binary against a temporary Larp folder, because
//! that is what a player types.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct Run {
    text: String,
    code: i32,
}

fn cli(args: &[&str]) -> Run {
    run(args, None)
}

/// One run, with these bytes on standard input. `None` closes it at once, so
/// a question gets no answer.
fn run(args: &[&str], stdin: Option<&str>) -> Run {
    let mut command = Command::new(env!("CARGO_BIN_EXE_larphook-cli"));
    command.args(args);
    command.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    command.stdout(Stdio::piped());
    command.stderr(Stdio::piped());
    let mut child = command.spawn().expect("the cli binary runs");
    if let Some(text) = stdin {
        let mut pipe = child.stdin.take().expect("piped stdin");
        pipe.write_all(text.as_bytes()).unwrap();
    }
    let output = child.wait_with_output().expect("the cli binary finishes");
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

fn packages(root: &Path) -> PathBuf {
    root.join("mods/LarpHook/packages")
}

fn installed(root: &Path, id: &str) -> PathBuf {
    packages(root).join(id)
}

/// `compatibility.toml` that refuses every package without a trusted signature.
fn require_signatures(root: &Path) {
    fs::write(
        root.join("mods/LarpHook/compatibility.toml"),
        "schema_version = 1\nsignature = \"require\"\n\n[build]\nrelease = \"LarpCity 1.0\"\narchitecture = \"x64\"\nadapter_version = \"0.1.0\"\n",
    )
    .unwrap();
}

/// A mod folder to pack. `extra_permissions` is appended to `[permissions]`.
fn mod_folder(dir: &Path, id: &str, version: &str, extra_permissions: &str) -> PathBuf {
    let folder = dir.join(format!("{id}-{version}"));
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join("mod.toml"),
        format!(
            "schema_version = 1\n\n[mod]\nid = \"{id}\"\nname = \"Example Mod\"\nversion = \"{version}\"\nauthor = \"test\"\ndescription = \"test mod\"\ntype = \"lua\"\nentry = \"main.lua\"\n\n[compatibility]\nlarphook = \">=0.5.0, <1.0.0\"\n\n[permissions]\nstorage = true\nassets = true\n{extra_permissions}\n"
        ),
    )
    .unwrap();
    fs::write(folder.join("main.lua"), "Larp.Log.info(\"hello\")\n").unwrap();
    folder
}

/// Pack a folder into a `.larpmod` next to it.
fn pack(folder: &Path) -> PathBuf {
    let output = folder.with_extension("larpmod");
    let run = cli(&[
        "mods",
        "pack",
        &folder.display().to_string(),
        "--output",
        &output.display().to_string(),
    ]);
    assert_eq!(run.code, 0, "pack failed: {}", run.text);
    output
}

fn keygen(dir: &Path, name: &str) -> (PathBuf, PathBuf) {
    let key = dir.join(format!("{name}.key"));
    let public = dir.join(format!("{name}.pub"));
    let run = cli(&[
        "mods",
        "keygen",
        "--key",
        &key.display().to_string(),
        "--public",
        &public.display().to_string(),
    ]);
    assert_eq!(run.code, 0, "keygen failed: {}", run.text);
    (key, public)
}

fn sign(file: &Path, key: &Path) {
    let run = cli(&[
        "mods",
        "sign",
        &file.display().to_string(),
        "--key",
        &key.display().to_string(),
    ]);
    assert_eq!(run.code, 0, "sign failed: {}", run.text);
}

fn trust(root: &Path, public: &Path) {
    let run = cli(&[
        "--root",
        &root.display().to_string(),
        "mods",
        "trust",
        &public.display().to_string(),
    ]);
    assert_eq!(run.code, 0, "trust failed: {}", run.text);
}

fn install(root: &Path, file: &Path, extra: &[&str]) -> Run {
    let mut args = vec![
        "--root".to_owned(),
        root.display().to_string(),
        "install".to_owned(),
        file.display().to_string(),
    ];
    args.extend(extra.iter().map(|value| value.to_string()));
    let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
    cli(&borrowed)
}

fn uninstall(root: &Path, id: &str) -> Run {
    cli(&["--root", &root.display().to_string(), "uninstall", id])
}

fn ls(root: &Path) -> Run {
    cli(&["ls", &root.display().to_string()])
}

/// Names in the packages folder, to prove no staging folder is left behind.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn assert_no_leftovers(root: &Path) {
    for name in names(&packages(root)) {
        assert!(
            !name.starts_with(".staging-"),
            "a staging folder was left behind: {name}"
        );
    }
}

fn installed_version(root: &Path, id: &str) -> String {
    let text = fs::read_to_string(installed(root, id).join("mod.toml")).unwrap();
    text.lines()
        .find_map(|line| line.strip_prefix("version = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .expect("a version in mod.toml")
        .to_owned()
}

#[test]
fn installs_a_good_package_and_ls_shows_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    require_signatures(&root);
    let (key, public) = keygen(dir.path(), "author");
    let file = pack(&mod_folder(dir.path(), "example.good", "1.0.0", ""));
    sign(&file, &key);
    trust(&root, &public);

    let run = install(&root, &file, &[]);
    assert_eq!(run.code, 0, "{}", run.text);
    for wanted in [
        "installed example.good  \"Example Mod\" 1.0.0",
        "signature    trusted (",
        "permissions  storage, assets",
        "loads now    yes",
    ] {
        assert!(
            run.text.contains(wanted),
            "missing {wanted:?} in\n{}",
            run.text
        );
    }
    assert_eq!(installed_version(&root, "example.good"), "1.0.0");
    assert!(installed(&root, "example.good").join("main.lua").is_file());
    assert_no_leftovers(&root);

    let after = ls(&root);
    assert_eq!(after.code, 0, "{}", after.text);
    assert!(after.text.contains("example.good"), "{}", after.text);
    assert!(after.text.contains("loads now    yes"), "{}", after.text);
    assert!(
        after
            .text
            .contains("1 package(s): 1 would load, 0 would not"),
        "{}",
        after.text
    );
}

#[test]
fn a_refused_signature_writes_nothing_without_an_answer() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    require_signatures(&root);
    let file = pack(&mod_folder(dir.path(), "example.unsigned", "1.0.0", ""));

    let run = install(&root, &file, &[]);
    assert_ne!(run.code, 0, "{}", run.text);
    assert!(
        run.text.contains("example.unsigned  \"Example Mod\" 1.0.0"),
        "{}",
        run.text
    );
    assert!(
        run.text.contains("Install it anyway? [y/N]"),
        "{}",
        run.text
    );
    assert!(run.text.contains("not installed"), "{}", run.text);
    assert!(!installed(&root, "example.unsigned").exists());
    assert_eq!(names(&packages(&root)), Vec::<String>::new());
}

#[test]
fn yes_flag_installs_an_unsigned_package() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    require_signatures(&root);
    let file = pack(&mod_folder(dir.path(), "example.unsigned", "1.0.0", ""));

    let run = install(&root, &file, &["--yes"]);
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("signature    unsigned"), "{}", run.text);
    assert!(!run.text.contains("Install it anyway?"), "{}", run.text);
    assert_eq!(installed_version(&root, "example.unsigned"), "1.0.0");
    assert_no_leftovers(&root);
}

#[test]
fn a_package_that_would_not_load_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    require_signatures(&root);
    let (key, public) = keygen(dir.path(), "author");
    let file = pack(&mod_folder(
        dir.path(),
        "example.net",
        "1.0.0",
        "network = true",
    ));
    sign(&file, &key);
    trust(&root, &public);

    let run = install(&root, &file, &["--yes"]);
    assert_ne!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("allow_network_access"), "{}", run.text);
    assert!(run.text.contains("not installed"), "{}", run.text);
    assert!(!installed(&root, "example.net").exists());
    assert_eq!(names(&packages(&root)), Vec::<String>::new());
}

#[test]
fn a_failed_move_leaves_the_old_mod_intact() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    require_signatures(&root);
    let (key, public) = keygen(dir.path(), "author");
    let first = pack(&mod_folder(dir.path(), "example.good", "1.0.0", ""));
    sign(&first, &key);
    trust(&root, &public);
    assert_eq!(install(&root, &first, &[]).code, 0);

    // The backup folder cannot be made, so the old version cannot be moved
    // out of the way and the new one must not replace it.
    fs::write(packages(&root).join(".backup"), b"not a folder").unwrap();
    let second = pack(&mod_folder(dir.path(), "example.good", "2.0.0", ""));
    sign(&second, &key);

    let run = install(&root, &second, &[]);
    assert_ne!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("not installed"), "{}", run.text);
    assert_eq!(
        installed_version(&root, "example.good"),
        "1.0.0",
        "the old version must stay"
    );
    assert!(installed(&root, "example.good").join("main.lua").is_file());
    assert_no_leftovers(&root);
}

#[test]
fn an_older_version_is_refused_then_forced() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    require_signatures(&root);
    let (key, public) = keygen(dir.path(), "author");
    let newer = pack(&mod_folder(dir.path(), "example.good", "1.2.0", ""));
    sign(&newer, &key);
    trust(&root, &public);
    assert_eq!(install(&root, &newer, &[]).code, 0);
    let older = pack(&mod_folder(dir.path(), "example.good", "1.0.0", ""));
    sign(&older, &key);

    let refused = install(&root, &older, &[]);
    assert_ne!(refused.code, 0, "{}", refused.text);
    assert!(refused.text.contains("1.2.0"), "{}", refused.text);
    assert!(refused.text.contains("1.0.0"), "{}", refused.text);
    assert!(refused.text.contains("--force"), "{}", refused.text);
    assert_eq!(installed_version(&root, "example.good"), "1.2.0");

    let forced = install(&root, &older, &["--force"]);
    assert_eq!(forced.code, 0, "{}", forced.text);
    assert!(
        forced.text.contains("updated example.good"),
        "{}",
        forced.text
    );
    assert!(
        forced.text.contains("previous     1.2.0"),
        "{}",
        forced.text
    );
    assert_eq!(installed_version(&root, "example.good"), "1.0.0");
    assert_no_leftovers(&root);
}

#[test]
fn uninstall_removes_the_folder_and_the_storage() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    require_signatures(&root);
    let (key, public) = keygen(dir.path(), "author");
    let file = pack(&mod_folder(dir.path(), "example.good", "1.0.0", ""));
    sign(&file, &key);
    trust(&root, &public);
    assert_eq!(install(&root, &file, &[]).code, 0);
    let storage = root.join("mods/LarpHook/data/example.good");
    fs::create_dir_all(&storage).unwrap();
    fs::write(storage.join("store.json"), b"{}").unwrap();

    let run = uninstall(&root, "example.good");
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(
        run.text
            .contains("removed example.good  \"Example Mod\" 1.0.0"),
        "{}",
        run.text
    );
    assert!(run.text.contains("storage      "), "{}", run.text);
    assert!(!installed(&root, "example.good").exists());
    assert!(!storage.exists());
}

#[test]
fn uninstall_of_a_missing_mod_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());

    let run = uninstall(&root, "example.none");
    assert_ne!(run.code, 0, "{}", run.text);
    assert!(
        run.text.contains("example.none is not installed"),
        "{}",
        run.text
    );
    assert_eq!(names(&packages(&root)), Vec::<String>::new());
}
