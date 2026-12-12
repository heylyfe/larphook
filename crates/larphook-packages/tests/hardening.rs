//! Hostile package tests: every input that a stranger can write is refused
//! with one readable sentence, before a file is written.

use std::fs::File;
use std::io::Write;
use std::path::Path;

use larphook_core::ErrorCode;
use larphook_packages::archive::{MAX_MANIFEST_BYTES, MAX_PATH_BYTES};
use larphook_packages::manifest::{MAX_DEPENDENCIES, ModManifest};
use larphook_packages::sign::{
    FileHash, MAX_SIGNATURE_BYTES, MAX_SIGNED_FILES, MAX_TRUSTED_KEYS, SignatureBlock, SigningKey,
    TrustStore, TrustedKey,
};
use larphook_packages::{ArchiveLimits, Installer};
use tempfile::tempdir;
use zip::write::SimpleFileOptions;

const MANIFEST: &str = r#"
schema_version = 1
[mod]
id = "example.test"
name = "Test"
version = "1.0.0"
type = "lua"
entry = "main.lua"
"#;

fn write_zip(path: &Path, entries: &[(&str, &str)]) {
    let file = File::create(path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    let options = SimpleFileOptions::default();
    for (name, content) in entries {
        zip.start_file(*name, options).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

fn installer(dir: &Path) -> Installer {
    Installer::new(dir.join("packages"), ArchiveLimits::default())
}

fn inspect_error(entries: &[(&str, &str)]) -> larphook_core::LarpError {
    let dir = tempdir().unwrap();
    let archive = dir.path().join("test.larpmod");
    write_zip(&archive, entries);
    installer(dir.path()).inspect(&archive).unwrap_err()
}

fn manifest_error(text: &str) -> larphook_core::LarpError {
    ModManifest::parse(text).unwrap_err()
}

fn assert_one_sentence(error: &larphook_core::LarpError) {
    assert!(!error.message.is_empty(), "a refusal needs a message");
    assert!(
        !error.message.contains('\n'),
        "a refusal is one sentence: {error}"
    );
}

// ---- mod.toml ---------------------------------------------------------------

#[test]
fn an_oversized_manifest_is_refused() {
    let text = format!("{MANIFEST}\n# {}", "x".repeat(MAX_MANIFEST_BYTES));
    let error = manifest_error(&text);
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert!(
        error.message.contains("32 KiB") || error.message.contains("limit"),
        "{error}"
    );
    assert_one_sentence(&error);
}

#[test]
fn a_deeply_nested_manifest_is_refused_before_parsing() {
    let text = format!(
        "schema_version = 1\ndeep = {}{}",
        "[".repeat(64),
        "]".repeat(64)
    );
    let error = manifest_error(&text);
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert!(error.message.contains("nests brackets"), "{error}");
    assert_one_sentence(&error);
}

#[test]
fn a_manifest_with_a_nul_byte_is_refused() {
    let text = format!("{MANIFEST}\n# a\0b");
    let error = manifest_error(&text);
    assert_eq!(error.code, ErrorCode::ManifestInvalid);
    assert!(error.message.contains("NUL"), "{error}");
}

#[test]
fn too_many_dependencies_are_refused() {
    let mut text = MANIFEST.to_owned();
    text.push_str("[dependencies]\n");
    for index in 0..=MAX_DEPENDENCIES {
        text.push_str(&format!("\"dep{index}\" = \"^1\"\n"));
    }
    let error = manifest_error(&text);
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert_one_sentence(&error);
}

#[test]
fn long_fields_are_refused() {
    let long_author = MANIFEST.replace(
        "entry = \"main.lua\"",
        &format!("entry = \"main.lua\"\nauthor = \"{}\"", "a".repeat(201)),
    );
    assert_eq!(manifest_error(&long_author).code, ErrorCode::LimitExceeded);

    let long_entry = MANIFEST.replace(
        "entry = \"main.lua\"",
        &format!("entry = \"{}.lua\"", "a".repeat(261)),
    );
    assert_eq!(manifest_error(&long_entry).code, ErrorCode::LimitExceeded);

    let long_range = format!(
        "{MANIFEST}\n[compatibility]\nlarphook = \"{}\"",
        "1".repeat(201)
    );
    assert_eq!(manifest_error(&long_range).code, ErrorCode::LimitExceeded);
}

// ---- Archive names ----------------------------------------------------------

#[test]
fn case_only_duplicates_are_refused() {
    // Windows treats these as one file, so the second would replace the first.
    let error = inspect_error(&[("mod.toml", MANIFEST), ("Main.lua", "x"), ("main.lua", "y")]);
    assert_eq!(error.code, ErrorCode::ManifestInvalid);
    assert!(error.message.contains("more than one entry"), "{error}");
}

#[test]
fn a_file_used_as_a_folder_is_refused() {
    let error = inspect_error(&[
        ("mod.toml", MANIFEST),
        ("assets", "not a folder"),
        ("assets/part.glb", "glTF"),
    ]);
    assert_eq!(error.code, ErrorCode::ManifestInvalid);
    assert!(error.message.contains("inside the file"), "{error}");
}

#[test]
fn trailing_dots_and_spaces_are_refused() {
    for name in ["bad.", "bad ", "folder /x.lua"] {
        let error = inspect_error(&[("mod.toml", MANIFEST), (name, "x")]);
        assert_eq!(error.code, ErrorCode::ManifestInvalid, "{name}");
        assert!(error.message.contains("dot or a space"), "{error}");
    }
}

#[test]
fn reserved_windows_names_are_refused() {
    for name in ["CON", "nul.txt", "Com1.lua", "LPT9"] {
        let error = inspect_error(&[("mod.toml", MANIFEST), (name, "x")]);
        assert_eq!(error.code, ErrorCode::ManifestInvalid, "{name}");
        assert!(error.message.contains("reserved Windows name"), "{error}");
    }
}

#[test]
fn an_over_long_path_is_refused() {
    let name = "a".repeat(MAX_PATH_BYTES + 1);
    let error = inspect_error(&[("mod.toml", MANIFEST), (name.as_str(), "x")]);
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert!(error.message.contains("512"), "{error}");
}

#[test]
fn a_package_with_an_oversized_manifest_is_refused() {
    let manifest = format!("#{}", "x".repeat(MAX_MANIFEST_BYTES));
    let error = inspect_error(&[("mod.toml", manifest.as_str())]);
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert!(error.message.contains("mod.toml"), "{error}");
}

#[test]
fn a_package_with_a_deeply_nested_manifest_is_refused() {
    let manifest = format!("{MANIFEST}\ndeep = {}{}", "[".repeat(64), "]".repeat(64));
    let error = inspect_error(&[("mod.toml", manifest.as_str())]);
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert!(error.message.contains("nests brackets"), "{error}");
}

#[test]
fn a_refused_package_writes_nothing() {
    let dir = tempdir().unwrap();
    let archive = dir.path().join("evil.larpmod");
    write_zip(&archive, &[("mod.toml", MANIFEST), ("../escape.lua", "x")]);
    let packages = dir.path().join("packages");
    let installer = Installer::new(&packages, ArchiveLimits::default());
    let error = installer.install(&archive, true, true).unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(
        !packages.exists(),
        "the installer must validate before it writes"
    );
}

// ---- Signature and trust store ---------------------------------------------

fn valid_block() -> SignatureBlock {
    let key = SigningKey::from_seed([7u8; 32]);
    SignatureBlock::create(&key, &[])
}

#[test]
fn an_oversized_signature_file_is_refused() {
    let text = "x".repeat(MAX_SIGNATURE_BYTES + 1);
    let error = SignatureBlock::parse(&text).unwrap_err();
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert_one_sentence(&error);
}

#[test]
fn a_signature_with_too_many_files_is_refused() {
    let mut block = valid_block();
    block.files = (0..=MAX_SIGNED_FILES)
        .map(|index| FileHash {
            path: format!("file{index}.lua"),
            sha256: "00".repeat(32),
        })
        .collect();
    let error = SignatureBlock::parse(&block.to_toml().unwrap()).unwrap_err();
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert!(error.message.contains("4096"), "{error}");
}

#[test]
fn a_signature_with_a_bad_hash_or_path_is_refused() {
    let mut block = valid_block();
    block.files = vec![FileHash {
        path: "main.lua".to_owned(),
        sha256: "not a hash".to_owned(),
    }];
    assert_eq!(
        SignatureBlock::parse(&block.to_toml().unwrap())
            .unwrap_err()
            .code,
        ErrorCode::ManifestInvalid
    );

    for path in ["../evil.lua", "C:\\evil.lua", "a\\b.lua"] {
        let mut block = valid_block();
        block.files = vec![FileHash {
            path: path.to_owned(),
            sha256: "00".repeat(32),
        }];
        let error = SignatureBlock::parse(&block.to_toml().unwrap()).unwrap_err();
        assert_eq!(error.code, ErrorCode::ManifestInvalid, "{path}");
    }
}

#[test]
fn a_signature_that_lists_a_file_twice_is_refused() {
    let mut block = valid_block();
    block.files = vec![
        FileHash {
            path: "main.lua".to_owned(),
            sha256: "00".repeat(32),
        },
        FileHash {
            path: "main.lua".to_owned(),
            sha256: "11".repeat(32),
        },
    ];
    let error = SignatureBlock::parse(&block.to_toml().unwrap()).unwrap_err();
    assert!(error.message.contains("more than once"), "{error}");
}

#[test]
fn a_signature_of_the_wrong_length_is_refused() {
    let text = valid_block().to_toml().unwrap().replace(
        &format!("signature = \"{}\"", valid_block().signature),
        "signature = \"00\"",
    );
    let error = SignatureBlock::parse(&text).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert!(error.message.contains("128"), "{error}");
}

#[test]
fn an_oversized_trust_store_is_refused() {
    let store = TrustStore {
        schema_version: 1,
        keys: (0..=MAX_TRUSTED_KEYS)
            .map(|index| TrustedKey {
                key_id: format!("{index:016x}"),
                public_key: "00".repeat(32),
                label: String::new(),
                added: String::new(),
            })
            .collect(),
    };
    let error = TrustStore::parse(&store.to_toml().unwrap()).unwrap_err();
    assert_eq!(error.code, ErrorCode::LimitExceeded);
}

#[test]
fn a_trust_store_with_a_bad_key_is_refused() {
    let store = TrustStore {
        schema_version: 1,
        keys: vec![TrustedKey {
            key_id: "abcd".to_owned(),
            public_key: "xyz".to_owned(),
            label: String::new(),
            added: String::new(),
        }],
    };
    let error = TrustStore::parse(&store.to_toml().unwrap()).unwrap_err();
    assert_eq!(error.code, ErrorCode::ManifestInvalid);
    assert_one_sentence(&error);
}
