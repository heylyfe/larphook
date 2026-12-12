//! `larphook-cli trust`: list, add and remove the keys the loader trusts.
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

/// A Larp folder with an empty packages folder and no trust store.
fn larp(dir: &Path) -> PathBuf {
    let root = dir.join("Larp");
    fs::create_dir_all(root.join("mods/LarpHook/packages")).unwrap();
    root
}

fn store_path(root: &Path) -> PathBuf {
    root.join("mods/LarpHook/trusted-keys.toml")
}

fn trust(root: &Path, args: &[&str]) -> Run {
    let mut full = vec![
        "--root".to_owned(),
        root.display().to_string(),
        "trust".to_owned(),
    ];
    full.extend(args.iter().map(|value| value.to_string()));
    let borrowed: Vec<&str> = full.iter().map(String::as_str).collect();
    cli(&borrowed)
}

fn ls(root: &Path) -> Run {
    cli(&["ls", &root.display().to_string()])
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
        "--label",
        "Test Author",
    ]);
    assert_eq!(run.code, 0, "keygen failed: {}", run.text);
    (key, public)
}

/// The hex public key inside a `.pub` file, and the key id it carries.
fn public_hex(public: &Path) -> String {
    let text = fs::read_to_string(public).unwrap();
    text.lines()
        .find_map(|line| line.strip_prefix("public_key = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .expect("a public_key line")
        .to_owned()
}

fn key_id(public: &Path) -> String {
    let text = fs::read_to_string(public).unwrap();
    text.lines()
        .find_map(|line| line.strip_prefix("key_id = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .expect("a key_id line")
        .to_owned()
}

/// Base64 of the 32 key bytes, padded.
fn base64(hex: &str) -> String {
    let bytes: Vec<u8> = (0..hex.len() / 2)
        .map(|index| u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).unwrap())
        .collect();
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let value = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(ALPHABET[(value >> 18) as usize & 63] as char);
        out.push(ALPHABET[(value >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(value >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[value as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

fn mod_folder(dir: &Path, id: &str, version: &str) -> PathBuf {
    let folder = dir.join(format!("{id}-{version}"));
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join("mod.toml"),
        format!(
            "schema_version = 1\n\n[mod]\nid = \"{id}\"\nname = \"Example Mod\"\nversion = \"{version}\"\nauthor = \"test\"\ndescription = \"test mod\"\ntype = \"lua\"\nentry = \"main.lua\"\n\n[compatibility]\nlarphook = \">=0.5.0, <1.0.0\"\n\n[permissions]\nstorage = true\n"
        ),
    )
    .unwrap();
    fs::write(folder.join("main.lua"), "Larp.Log.info(\"hello\")\n").unwrap();
    folder
}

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

fn install(root: &Path, file: &Path) -> Run {
    cli(&[
        "--root",
        &root.display().to_string(),
        "install",
        &file.display().to_string(),
        "--yes",
    ])
}

#[test]
fn list_of_an_empty_store_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());

    let run = trust(&root, &["list"]);
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(
        run.text.contains("trusted keys in"),
        "missing the store path:\n{}",
        run.text
    );
    assert!(run.text.contains("there is no file yet"), "{}", run.text);
    assert!(run.text.contains("0 key(s)"), "{}", run.text);
    assert!(run.text.contains("trust add"), "{}", run.text);

    let json = trust(&root, &["list", "--json"]);
    assert_eq!(json.code, 0, "{}", json.text);
    assert!(json.text.contains("\"exists\": false"), "{}", json.text);
    assert!(json.text.contains("\"total\": 0"), "{}", json.text);
}

#[test]
fn add_a_good_key_from_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    let (_key, public) = keygen(dir.path(), "author");
    let id = key_id(&public);

    let run = trust(&root, &["add", &public.display().to_string(), "--yes"]);
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains(&format!("added {id}")), "{}", run.text);
    assert!(run.text.contains("\"Test Author\""), "{}", run.text);

    let text = fs::read_to_string(store_path(&root)).unwrap();
    assert!(text.contains(&id), "{}", text);
    assert!(text.contains("added = \"20"), "no date in\n{text}");

    let listed = trust(&root, &["list"]);
    assert_eq!(listed.code, 0, "{}", listed.text);
    assert!(listed.text.contains(&id), "{}", listed.text);
    assert!(listed.text.contains("Test Author"), "{}", listed.text);
    assert!(listed.text.contains("added 20"), "{}", listed.text);
    assert!(listed.text.contains("1 key(s)"), "{}", listed.text);

    let json = trust(&root, &["list", "--json"]);
    assert!(json.text.contains("\"fingerprint\": \""), "{}", json.text);
    assert!(
        json.text.contains("\"name\": \"Test Author\""),
        "{}",
        json.text
    );
    assert!(json.text.contains("\"exists\": true"), "{}", json.text);
}

#[test]
fn add_the_same_key_twice_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    let (_key, public) = keygen(dir.path(), "author");
    let id = key_id(&public);
    assert_eq!(
        trust(&root, &["add", &public.display().to_string(), "--yes"]).code,
        0
    );

    let again = trust(&root, &["add", &public.display().to_string()]);
    assert_ne!(again.code, 0, "{}", again.text);
    assert!(again.text.contains("already trusted"), "{}", again.text);

    let text = fs::read_to_string(store_path(&root)).unwrap();
    assert_eq!(
        text.matches(&id).count(),
        1,
        "the key is listed twice:\n{text}"
    );
}

#[test]
fn add_something_that_is_not_a_key_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());

    for argument in ["not-a-key", "abcd", &"00".repeat(31)] {
        let run = trust(&root, &["add", argument]);
        assert_ne!(run.code, 0, "{argument} was accepted:\n{}", run.text);
        assert!(run.text.contains("is not a key"), "{}", run.text);
        assert!(!store_path(&root).exists(), "the store was created");
    }
}

#[test]
fn creating_the_store_without_an_answer_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    let (_key, public) = keygen(dir.path(), "author");
    let hex = public_hex(&public);

    let run = trust(&root, &["add", &hex]);
    assert_ne!(run.code, 0, "{}", run.text);
    assert!(
        run.text.contains("no trust store exists yet"),
        "{}",
        run.text
    );
    assert!(run.text.contains("Create it? [y/N]"), "{}", run.text);
    assert!(!store_path(&root).exists(), "nothing must be written");
}

#[test]
fn creating_the_store_with_yes_writes_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    let (_key, public) = keygen(dir.path(), "author");
    let hex = public_hex(&public);

    let run = trust(&root, &["add", &hex, "--yes"]);
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(!run.text.contains("Create it?"), "{}", run.text);
    assert!(store_path(&root).is_file(), "the store is missing");
    let text = fs::read_to_string(store_path(&root)).unwrap();
    assert!(text.contains(&key_id(&public)), "{text}");
}

#[test]
fn add_takes_hex_and_base64_text() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    let (_first_key, first) = keygen(dir.path(), "first");
    let (_second_key, second) = keygen(dir.path(), "second");

    let hex = public_hex(&first);
    let run = trust(&root, &["add", &hex, "--yes"]);
    assert_eq!(run.code, 0, "hex text was refused: {}", run.text);

    let encoded = base64(&public_hex(&second));
    let run = trust(&root, &["add", &encoded, "--yes"]);
    assert_eq!(run.code, 0, "base64 text was refused: {}", run.text);

    let listed = trust(&root, &["list"]);
    assert!(listed.text.contains(&key_id(&first)), "{}", listed.text);
    assert!(listed.text.contains(&key_id(&second)), "{}", listed.text);
    assert!(listed.text.contains("2 key(s)"), "{}", listed.text);
}

#[test]
fn remove_takes_one_key_out() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    let (_key, public) = keygen(dir.path(), "author");
    let id = key_id(&public);
    assert_eq!(
        trust(&root, &["add", &public.display().to_string(), "--yes"]).code,
        0
    );

    let run = trust(&root, &["remove", &id[..8]]);
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains(&format!("removed {id}")), "{}", run.text);

    let listed = trust(&root, &["list"]);
    assert!(listed.text.contains("0 key(s)"), "{}", listed.text);
    assert!(!listed.text.contains(&id), "{}", listed.text);
    let text = fs::read_to_string(store_path(&root)).unwrap();
    assert!(!text.contains(&id), "{text}");
}

#[test]
fn remove_of_an_unknown_fingerprint_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    let (_key, public) = keygen(dir.path(), "author");
    assert_eq!(
        trust(&root, &["add", &public.display().to_string(), "--yes"]).code,
        0
    );

    let run = trust(&root, &["remove", "ffffffff"]);
    assert_ne!(run.code, 0, "{}", run.text);
    assert!(
        run.text.contains("no trusted key starts with ffffffff"),
        "{}",
        run.text
    );
    let text = fs::read_to_string(store_path(&root)).unwrap();
    assert!(
        text.contains(&key_id(&public)),
        "the key was removed:\n{text}"
    );
}

#[test]
fn a_removed_key_leaves_its_mod_untrusted() {
    let dir = tempfile::tempdir().unwrap();
    let root = larp(dir.path());
    let (key, public) = keygen(dir.path(), "author");
    let id = key_id(&public);
    let file = pack(&mod_folder(dir.path(), "example.signed", "1.0.0"));
    sign(&file, &key);

    assert_eq!(
        trust(&root, &["add", &public.display().to_string(), "--yes"]).code,
        0
    );
    let installed = install(&root, &file);
    assert_eq!(installed.code, 0, "{}", installed.text);
    assert!(
        ls(&root).text.contains("signature    trusted"),
        "{}",
        ls(&root).text
    );

    let removed = trust(&root, &["remove", &id]);
    assert_eq!(removed.code, 0, "{}", removed.text);
    assert!(
        removed
            .text
            .contains("installed mod(s) are signed by this key: example.signed"),
        "the removal must name the mod:\n{}",
        removed.text
    );
    assert!(removed.text.contains("unknown key"), "{}", removed.text);

    let after = ls(&root);
    assert!(
        after.text.contains("unknown key"),
        "the mod must report an unknown key:\n{}",
        after.text
    );
    assert!(!after.text.contains("trusted ("), "{}", after.text);
}
