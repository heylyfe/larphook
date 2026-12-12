//! `larphook-cli ls`: what is installed, what each package asks for, and why a
//! package would not load.
//!
//! Every test runs the real binary against packages built in a temporary
//! folder, because that is what a player types.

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

/// `larphook-cli ls <root>`, with extra flags.
fn ls(root: &Path, extra: &[&str]) -> Run {
    let mut args = vec!["ls".to_owned(), root.display().to_string()];
    args.extend(extra.iter().map(|value| value.to_string()));
    let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
    cli(&borrowed)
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

/// `compatibility.toml` that refuses every package without a trusted signature.
fn require_signatures(root: &Path) {
    fs::write(
        root.join("mods/LarpHook/compatibility.toml"),
        "schema_version = 1\nsignature = \"require\"\n\n[build]\nrelease = \"LarpCity 1.0\"\narchitecture = \"x64\"\nadapter_version = \"0.1.0\"\n",
    )
    .unwrap();
}

/// One Lua mod folder. `extra_permissions` is appended to `[permissions]`.
fn mod_folder(root: &Path, folder: &str, id: &str, extra_permissions: &str) -> PathBuf {
    let path = packages(root).join(folder);
    fs::create_dir_all(&path).unwrap();
    fs::write(
        path.join("mod.toml"),
        format!(
            "schema_version = 1\n\n[mod]\nid = \"{id}\"\nname = \"{folder}\"\nversion = \"1.0.0\"\nauthor = \"test\"\ndescription = \"test mod\"\ntype = \"lua\"\nentry = \"main.lua\"\n\n[compatibility]\nlarphook = \">=0.5.0, <1.0.0\"\n\n[permissions]\nstorage = true\nassets = true\n{extra_permissions}\n"
        ),
    )
    .unwrap();
    fs::write(
        path.join("main.lua"),
        "Larp.Log.info(\"this script must not run\")\n",
    )
    .unwrap();
    path
}

/// A signing key pair. The private key stays outside the package.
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

fn sign(folder: &Path, key: &Path) {
    let run = cli(&[
        "mods",
        "sign",
        &folder.display().to_string(),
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

/// Every path and size under a folder, sorted, to prove a run wrote nothing.
fn tree(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, out: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            out.push(format!("{} {size}", path.display()));
            if path.is_dir() {
                walk(&path, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, &mut out);
    out.sort();
    out
}

#[test]
fn a_trusted_signed_mod_loads() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    require_signatures(&root);
    let folder = mod_folder(&root, "example.good", "example.good", "");
    let (key, public) = keygen(dir.path(), "author");
    sign(&folder, &key);
    trust(&root, &public);

    let run = ls(&root, &[]);
    assert_eq!(run.code, 0, "{}", run.text);
    for wanted in [
        "example.good  \"example.good\" 1.0.0",
        "loader API   >=0.5.0, <1.0.0",
        "signature    trusted (",
        "permissions  storage, assets",
        "loads now    yes",
        "1 package(s): 1 would load, 0 would not",
    ] {
        assert!(
            run.text.contains(wanted),
            "missing {wanted:?} in\n{}",
            run.text
        );
    }
    assert!(!run.text.contains("reason"), "{}", run.text);
}

#[test]
fn an_unknown_key_and_an_unsigned_package_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    require_signatures(&root);
    let unknown = mod_folder(&root, "example.unknown", "example.unknown", "");
    let (other_key, _) = keygen(dir.path(), "stranger");
    sign(&unknown, &other_key);
    mod_folder(&root, "example.unsigned", "example.unsigned", "");

    let run = ls(&root, &[]);
    assert_eq!(run.code, 2, "{}", run.text);
    assert!(
        run.text.contains("signature    unknown key ("),
        "{}",
        run.text
    );
    assert!(
        run.text.contains("which is not in the trust store"),
        "{}",
        run.text
    );
    assert!(run.text.contains("signature    unsigned"), "{}", run.text);
    assert!(
        run.text.contains("the package is not signed"),
        "{}",
        run.text
    );
    assert!(run.text.contains("loads now    no"), "{}", run.text);
    assert!(
        run.text.contains("2 package(s): 0 would load, 2 would not"),
        "{}",
        run.text
    );
}

#[test]
fn a_permission_the_policy_leaves_off_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    require_signatures(&root);
    let folder = mod_folder(&root, "example.net", "example.net", "network = true");
    let (key, public) = keygen(dir.path(), "author");
    sign(&folder, &key);
    trust(&root, &public);

    let run = ls(&root, &[]);
    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("network = true"), "{}", run.text);
    assert!(run.text.contains("allow_network_access"), "{}", run.text);
    assert!(run.text.contains("loads now    no"), "{}", run.text);
}

#[test]
fn a_broken_zip_and_a_plain_folder_do_not_stop_the_list() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    require_signatures(&root);
    let good = mod_folder(&root, "example.good", "example.good", "");
    let (key, public) = keygen(dir.path(), "author");
    sign(&good, &key);
    trust(&root, &public);
    fs::write(
        packages(&root).join("broken.larpmod"),
        b"this is not a zip file",
    )
    .unwrap();
    fs::create_dir_all(packages(&root).join("notes")).unwrap();
    fs::write(packages(&root).join("notes/readme.txt"), b"just a folder").unwrap();

    let run = ls(&root, &[]);
    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("loads now    yes"), "{}", run.text);
    assert!(run.text.contains("broken.larpmod"), "{}", run.text);
    assert!(
        run.text.contains("the package cannot be read"),
        "{}",
        run.text
    );
    assert!(run.text.contains("notes"), "{}", run.text);
    assert!(
        run.text
            .contains("there is no mod.toml in this folder, so it is not a mod"),
        "{}",
        run.text
    );
    assert!(
        run.text.contains("3 package(s): 1 would load, 2 would not"),
        "{}",
        run.text
    );
}

#[test]
fn json_has_a_fixed_shape() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    require_signatures(&root);
    let good = mod_folder(&root, "example.good", "example.good", "");
    let (key, public) = keygen(dir.path(), "author");
    sign(&good, &key);
    trust(&root, &public);
    fs::write(packages(&root).join("broken.larpmod"), b"this is not a zip").unwrap();

    let run = ls(&root, &["--json"]);
    assert_eq!(run.code, 2, "{}", run.text);
    let document: serde_json::Value = serde_json::from_str(&run.text).expect("valid JSON");
    let object = document.as_object().expect("an object");
    let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["packages", "packages_dir", "policy", "root", "summary"],
        "{}",
        run.text
    );
    let policy = object["policy"].as_object().expect("policy object");
    let mut policy_keys: Vec<&str> = policy.keys().map(String::as_str).collect();
    policy_keys.sort_unstable();
    assert_eq!(policy_keys, ["allow_native", "allow_network", "signature"]);
    assert_eq!(policy["signature"], "require");

    let packages = object["packages"].as_array().expect("an array");
    assert_eq!(packages.len(), 2);
    let good = packages
        .iter()
        .find(|entry| entry["folder"] == "example.good")
        .expect("the good package is listed");
    let mut entry_keys: Vec<&str> = good
        .as_object()
        .expect("entry object")
        .keys()
        .map(String::as_str)
        .collect();
    entry_keys.sort_unstable();
    assert_eq!(
        entry_keys,
        [
            "disabled",
            "folder",
            "id",
            "loader",
            "loads",
            "name",
            "permissions",
            "reason",
            "signature",
            "version"
        ]
    );
    assert_eq!(good["id"], "example.good");
    assert_eq!(good["loads"], true);
    assert_eq!(good["disabled"], false);
    assert_eq!(good["reason"], serde_json::Value::Null);
    assert_eq!(good["signature"]["state"], "trusted");
    assert!(good["signature"]["key"].is_string());
    assert_eq!(good["permissions"][0], "storage");

    let broken = packages
        .iter()
        .find(|entry| entry["folder"] == "broken.larpmod")
        .expect("the broken archive is listed");
    assert_eq!(broken["loads"], false);
    assert!(broken["reason"].is_string());
    assert_eq!(broken["id"], serde_json::Value::Null);

    let summary = object["summary"].as_object().expect("summary object");
    assert_eq!(summary["total"], 2);
    assert_eq!(summary["loads"], 1);
    assert_eq!(summary["refused"], 1);
    assert_eq!(summary["off"], 0);
}

#[test]
fn ls_writes_nothing_and_runs_no_script() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    require_signatures(&root);
    let folder = mod_folder(&root, "example.quiet", "example.quiet", "");
    let (key, public) = keygen(dir.path(), "author");
    sign(&folder, &key);
    trust(&root, &public);

    let before = tree(&root);
    let run = ls(&root, &[]);
    let after = tree(&root);
    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(before, after, "ls must not write a file");
    assert!(
        !run.text.contains("this script must not run"),
        "ls must not run a mod script:\n{}",
        run.text
    );
}
