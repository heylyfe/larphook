//! `larphook-cli trust`: read and change the keys the loader trusts.
//!
//! The store is `<Larp>/mods/LarpHook/trusted-keys.toml`, the file the loader
//! reads. Every write goes to a temporary file first and is then moved into
//! place, so a crash cannot leave half a store behind.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use larphook_core::buildinfo::SignaturePolicy;
use larphook_core::logging::timestamp;
use larphook_core::paths::Layout;
use larphook_packages::{TrustStore, TrustedKey, VerifyingKey, verify_path};
use serde_json::json;

use crate::package_state::signature_policy;

/// What `trust add` takes from the command line.
pub struct AddOptions {
    /// The Larp folder: the parent of `mods`.
    pub root: PathBuf,
    /// A public key file, or 64 hex characters, or base64 text of 32 bytes.
    pub key: String,
    /// Create the store without a question, for scripts.
    pub yes: bool,
}

/// Today in UTC as `YYYY-MM-DD`, for the `added` column.
pub(crate) fn today() -> String {
    let stamp = timestamp(SystemTime::now());
    stamp.get(..10).unwrap_or_default().to_owned()
}

/// The store and whether the file is there.
fn read_store(layout: &Layout) -> (TrustStore, bool, Option<String>) {
    let path = layout.trust_store_path();
    let exists = path.exists();
    let (store, problem) = TrustStore::load(&path);
    (store, exists, problem)
}

/// Read the key from the argument: a file path, 64 hex characters, or base64.
///
/// The label comes from a key file when it has one; hex and base64 carry none.
fn parse_key(argument: &str) -> Result<(VerifyingKey, String), String> {
    let path = Path::new(argument);
    if path.is_file() {
        return VerifyingKey::load_file_with_label(path)
            .map_err(|error| format!("{} is not a key: {}", path.display(), error.message));
    }
    let key = if argument.len() == 64 && argument.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        VerifyingKey::from_public_hex(argument)
    } else {
        let bytes = decode_base64(argument)
            .ok_or_else(|| format!("{argument} is not a key: give a public key file, 64 hex characters, or base64 of 32 bytes"))?;
        if bytes.len() != 32 {
            return Err(format!(
                "{argument} is not a key: base64 text must give 32 bytes, not {}",
                bytes.len()
            ));
        }
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        VerifyingKey::from_public_hex(&hex)
    };
    let key = key.map_err(|error| {
        format!(
            "{argument} is not a key: the bytes are not an ed25519 public key ({})",
            error.message
        )
    })?;
    Ok((key, String::new()))
}

/// Base64, standard alphabet, padding optional, `-` and `_` accepted.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for letter in text.chars() {
        let value = match letter {
            'A'..='Z' => letter as u32 - 'A' as u32,
            'a'..='z' => letter as u32 - 'a' as u32 + 26,
            '0'..='9' => letter as u32 - '0' as u32 + 52,
            '+' | '-' => 62,
            '/' | '_' => 63,
            '=' | '\n' | '\r' | ' ' | '\t' => continue,
            _ => return None,
        };
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

/// The one key whose fingerprint starts with `wanted`, or an error.
fn find_key<'a>(store: &'a TrustStore, wanted: &str) -> Result<&'a TrustedKey, String> {
    let wanted = wanted.trim().to_ascii_lowercase();
    if wanted.is_empty() {
        return Err("give the fingerprint that `larphook-cli trust list` prints".to_owned());
    }
    let matches: Vec<&TrustedKey> = store
        .keys
        .iter()
        .filter(|key| key.key_id.to_ascii_lowercase().starts_with(&wanted))
        .collect();
    match matches.as_slice() {
        [key] => Ok(key),
        [] => Err(format!("no trusted key starts with {wanted}")),
        many => Err(format!(
            "{} keys start with {wanted}: give more characters ({})",
            many.len(),
            many.iter()
                .map(|key| key.key_id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn label_text(label: &str) -> String {
    if label.is_empty() {
        "(no name)".to_owned()
    } else {
        format!("\"{label}\"")
    }
}

fn added_text(added: &str) -> &str {
    if added.is_empty() { "unknown" } else { added }
}

/// `larphook-cli trust list`.
pub fn list(root: &Path, json: bool) -> Result<(), String> {
    let layout = Layout::new(root);
    let (store, exists, problem) = read_store(&layout);
    let path = layout.trust_store_path();
    if let Some(problem) = problem {
        return Err(format!("{}: {problem}", path.display()));
    }
    if json {
        let document = json!({
            "store": path.display().to_string(),
            "exists": exists,
            "keys": store.keys.iter().map(|key| json!({
                "fingerprint": key.key_id,
                "name": key.label,
                "added": if key.added.is_empty() { serde_json::Value::Null } else { json!(key.added) },
                "public_key": key.public_key,
            })).collect::<Vec<_>>(),
            "summary": { "total": store.keys.len() },
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&document).unwrap_or_else(|_| "{}".to_owned())
        );
        return Ok(());
    }
    println!("trusted keys in {}", path.display());
    if !exists {
        println!("  (there is no file yet: the loader trusts no key)");
    } else if store.keys.is_empty() {
        println!("  (the file holds no key)");
    }
    for key in &store.keys {
        println!(
            "{:16}  {:14}  added {}",
            key.key_id,
            label_text(&key.label),
            added_text(&key.added)
        );
    }
    if !store.keys.is_empty() {
        println!();
    }
    println!("{} key(s)", store.keys.len());
    if store.keys.is_empty() {
        println!("add one with `larphook-cli trust add <public-key-file>`");
    }
    Ok(())
}

/// Ask one yes or no question. No answer, an empty line and anything else that
/// is not yes mean no.
fn ask(question: &str) -> Result<bool, String> {
    print!("{question} [y/N] ");
    io::stdout()
        .flush()
        .map_err(|error| format!("could not write the question: {error}"))?;
    let mut line = String::new();
    io::stdin()
        .read_line(&mut line)
        .map_err(|error| format!("could not read the answer: {error}"))?;
    Ok(matches!(
        line.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

/// `larphook-cli trust add`.
pub fn add(options: AddOptions) -> Result<(), String> {
    let (key, label) = parse_key(&options.key)?;
    let layout = Layout::new(&options.root);
    let path = layout.trust_store_path();
    let (mut store, exists, problem) = read_store(&layout);
    if let Some(problem) = problem {
        return Err(format!(
            "{problem}: fix or delete {} before adding a key",
            path.display()
        ));
    }
    if store.trusts(&key) {
        return Err(format!("key {} is already trusted", key.key_id()));
    }
    if !exists && !options.yes {
        println!("no trust store exists yet: {}", path.display());
        println!("  creating it trusts 1 key: {}", label_text(&label));
        if !ask("Create it?")? {
            return Err(format!(
                "nothing written: {} was not created",
                path.display()
            ));
        }
    }
    if !store.add(&key, &label, &today()) {
        return Err(format!("key {} is already trusted", key.key_id()));
    }
    store.save(&path).map_err(|error| error.message)?;
    println!(
        "added {}  {} to {}",
        key.key_id(),
        label_text(&label),
        path.display()
    );
    println!("  signed packages from this key now load");
    Ok(())
}

/// `larphook-cli trust remove`.
pub fn remove(root: &Path, fingerprint: &str) -> Result<(), String> {
    let layout = Layout::new(root);
    let path = layout.trust_store_path();
    let (mut store, exists, problem) = read_store(&layout);
    if let Some(problem) = problem {
        return Err(format!("{}: {problem}", path.display()));
    }
    if !exists {
        return Err(format!(
            "no trusted key starts with {}: {} does not exist",
            fingerprint.trim().to_ascii_lowercase(),
            path.display()
        ));
    }
    let key = find_key(&store, fingerprint)?.clone();
    // Say plainly which installed mods depend on this key before the store
    // changes, so nobody finds out from a log at the next start.
    let signed = signed_by(&layout, &key.key_id);
    if !store.remove(&key.key_id) {
        return Err(format!("key {} is not in the store", key.key_id));
    }
    store.save(&path).map_err(|error| error.message)?;
    println!(
        "removed {}  {} from {}",
        key.key_id,
        label_text(&key.label),
        path.display()
    );
    if !signed.is_empty() {
        println!(
            "warning: {} installed mod(s) are signed by this key: {}",
            signed.len(),
            signed.join(", ")
        );
        let policy = signature_policy(&layout);
        if policy == SignaturePolicy::Require {
            println!("warning: they will not load while signature = \"require\"");
        } else {
            println!("warning: they now report as \"unknown key\" and ask before they load");
        }
    }
    Ok(())
}

/// The names of the installed packages signed by this key.
fn signed_by(layout: &Layout, key_id: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(layout.packages_dir()) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            !name.starts_with('.') && !name.starts_with("..")
        })
        .filter(|entry| {
            let path = entry.path();
            verify_path(&path, &TrustStore::default())
                .key_id()
                .is_some_and(|signed| signed == key_id)
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}
