//! The unsafe count guard.
//!
//! `docs/SAFETY.md` lists every unsafe block and states the total. This test
//! counts the same tokens and fails when the number changes, so a new block
//! cannot be added without a line that explains it.
//!
//! The keyword is built from two pieces so this file does not count itself.

use std::fs;
use std::path::{Path, PathBuf};

fn keyword() -> String {
    ["un", "safe"].concat()
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/<name> has a grandparent")
        .to_path_buf()
}

fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|name| name.to_str()) != Some("target") {
                rust_files(&path, found);
            }
            continue;
        }
        if path.extension().and_then(|extension| extension.to_str()) == Some("rs") {
            found.push(path);
        }
    }
}

/// Count tokens the same way `docs/SAFETY.md` defines it.
fn count(path: &Path) -> usize {
    let keyword = keyword();
    let Ok(text) = fs::read_to_string(path) else {
        return 0;
    };
    text.lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .map(|line| {
            line.split(|character: char| !character.is_alphanumeric() && character != '_')
                .filter(|word| *word == keyword)
                .count()
        })
        .sum()
}

fn documented_total(text: &str) -> Option<usize> {
    let prefix = format!("Total {} occurrences:", keyword());
    text.lines().find_map(|line| {
        line.trim()
            .strip_prefix(&prefix)
            .and_then(|value| value.trim().parse().ok())
    })
}

#[test]
fn the_documented_count_matches_the_code() {
    let root = workspace_root();
    let doc_path = root.join("docs").join("SAFETY.md");
    let doc = fs::read_to_string(&doc_path)
        .unwrap_or_else(|error| panic!("read {}: {error}", doc_path.display()));
    let documented = documented_total(&doc)
        .unwrap_or_else(|| panic!("{} has no total line", doc_path.display()));

    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files);
    files.sort();
    assert!(!files.is_empty(), "no files found under crates/");

    let mut total = 0;
    let mut counted: Vec<(PathBuf, usize)> = Vec::new();
    for file in &files {
        let pieces = count(file);
        if pieces > 0 {
            total += pieces;
            counted.push((file.clone(), pieces));
        }
    }

    assert_eq!(
        documented,
        total,
        "the safety count changed. Add a line per block to docs/SAFETY.md and \
         set its total line to {total}. Files now: {:?}",
        counted
            .iter()
            .map(|(path, count)| (path.display().to_string(), *count))
            .collect::<Vec<_>>()
    );

    for (path, _) in &counted {
        let relative = path
            .strip_prefix(&root)
            .expect("a file under the root")
            .display()
            .to_string()
            .replace('\\', "/");
        assert!(
            doc.contains(&relative),
            "docs/SAFETY.md does not mention {relative}"
        );
    }
}

#[test]
fn the_audit_names_every_file() {
    let root = workspace_root();
    let doc = fs::read_to_string(root.join("docs").join("SAFETY.md")).unwrap();
    for name in [
        "crates/larphook-core/src/abi.rs",
        "crates/larphook-dll/src/lib.rs",
        "crates/larphook-host/src/native.rs",
        "crates/larphook-runtime/src/lib.rs",
        "crates/larphook-runtime/src/tests.rs",
        "crates/larphook-runtime/tests/native.rs",
        "crates/larphook-win/src/lib.rs",
    ] {
        assert!(doc.contains(name), "the audit does not list {name}");
    }
}
