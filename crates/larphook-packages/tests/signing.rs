//! Signing and trust: a good signature, and every way it must fail.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use larphook_core::buildinfo::SignaturePolicy;
use larphook_core::error::ErrorCode;
use larphook_packages::sign::{
    SIGNATURE_FILE, SignatureDecision, SignatureState, SigningKey, TrustStore, VerifyingKey,
    apply_policy, archive_files, sign_archive, sign_folder, verify_archive, verify_folder,
};

fn package(root: &Path) {
    fs::write(root.join("mod.toml"), "schema_version = 1\n").unwrap();
    fs::write(root.join("main.lua"), "print('hi')\n").unwrap();
    fs::create_dir_all(root.join("assets")).unwrap();
    fs::write(root.join("assets/model.bin"), b"model").unwrap();
}

fn trusted_store(key: &SigningKey) -> TrustStore {
    let mut store = TrustStore::default();
    assert!(store.add(&key.verifying_key(), "test", ""));
    store
}

fn write_zip(path: &Path, entries: &[(&str, &str)]) {
    let file = File::create(path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for (name, content) in entries {
        zip.start_file(*name, options).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn a_good_signature_is_trusted() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("pkg");
    fs::create_dir_all(&root).unwrap();
    package(&root);
    let key = SigningKey::generate();
    let block = sign_folder(&root, &key).unwrap();
    assert_eq!(block.files.len(), 3);
    assert!(root.join(SIGNATURE_FILE).is_file());
    let state = verify_folder(&root, &trusted_store(&key));
    assert_eq!(
        state,
        SignatureState::Trusted {
            key_id: key.key_id().to_owned()
        }
    );
    assert!(state.describe().contains(key.key_id()));
}

#[test]
fn the_private_key_never_appears_in_debug() {
    let key = SigningKey::generate();
    let text = format!("{key:?}");
    assert!(!text.contains(&key.secret_hex()), "{text}");
    assert!(text.contains(key.key_id()));
    assert!(!key.to_secret_file().contains("Debug"));
}

#[test]
fn a_key_file_round_trips_and_keeps_its_id() {
    let key = SigningKey::generate();
    let text = key.to_secret_file();
    assert!(text.contains("Keep this file private"));
    let loaded = SigningKey::from_secret_file(&text).unwrap();
    assert_eq!(loaded.key_id(), key.key_id());
    assert_eq!(loaded.public_key_hex(), key.public_key_hex());
    let public = VerifyingKey::from_public_file(&key.verifying_key().to_public_file("me")).unwrap();
    assert_eq!(public.key_id(), key.key_id());
}

#[test]
fn a_key_file_with_the_wrong_id_is_refused() {
    let key = SigningKey::generate();
    let text = key
        .to_secret_file()
        .replace(key.key_id(), "0000000000000000");
    assert!(SigningKey::from_secret_file(&text).is_err());
}

#[test]
fn one_changed_byte_breaks_the_signature() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("pkg");
    fs::create_dir_all(&root).unwrap();
    package(&root);
    let key = SigningKey::generate();
    sign_folder(&root, &key).unwrap();
    fs::write(root.join("main.lua"), "print('HI')\n").unwrap();
    let state = verify_folder(&root, &trusted_store(&key));
    let SignatureState::Invalid { reason, .. } = &state else {
        panic!("a changed file must fail: {state:?}");
    };
    assert!(reason.contains("main.lua"), "{reason}");
}

#[test]
fn an_extra_file_breaks_the_signature() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("pkg");
    fs::create_dir_all(&root).unwrap();
    package(&root);
    let key = SigningKey::generate();
    sign_folder(&root, &key).unwrap();
    fs::write(root.join("extra.lua"), "print('extra')\n").unwrap();
    let SignatureState::Invalid { reason, .. } = verify_folder(&root, &trusted_store(&key)) else {
        panic!("an added file must fail");
    };
    assert!(reason.contains("extra.lua"), "{reason}");
}

#[test]
fn a_missing_file_breaks_the_signature() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("pkg");
    fs::create_dir_all(&root).unwrap();
    package(&root);
    let key = SigningKey::generate();
    sign_folder(&root, &key).unwrap();
    fs::remove_file(root.join("assets/model.bin")).unwrap();
    let SignatureState::Invalid { reason, .. } = verify_folder(&root, &trusted_store(&key)) else {
        panic!("a removed file must fail");
    };
    assert!(reason.contains("assets/model.bin"), "{reason}");
}

#[test]
fn the_users_config_is_not_signed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("pkg");
    fs::create_dir_all(&root).unwrap();
    package(&root);
    fs::write(root.join("config.toml"), "family = \"rifle\"\n").unwrap();
    let key = SigningKey::generate();
    let block = sign_folder(&root, &key).unwrap();
    assert!(
        !block.files.iter().any(|file| file.path == "config.toml"),
        "the user's config must stay editable"
    );
    fs::write(root.join("config.toml"), "family = \"smg\"\n").unwrap();
    assert!(verify_folder(&root, &trusted_store(&key)).is_trusted());
}

#[test]
fn an_unknown_key_is_not_trusted() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("pkg");
    fs::create_dir_all(&root).unwrap();
    package(&root);
    let signer = SigningKey::generate();
    let other = SigningKey::generate();
    sign_folder(&root, &signer).unwrap();
    let state = verify_folder(&root, &trusted_store(&other));
    assert_eq!(
        state,
        SignatureState::Untrusted {
            key_id: signer.key_id().to_owned()
        }
    );
    assert!(state.describe().contains("not in the trust store"));
}

#[test]
fn an_unsigned_package_is_reported_as_missing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("pkg");
    fs::create_dir_all(&root).unwrap();
    package(&root);
    let state = verify_folder(&root, &TrustStore::default());
    assert_eq!(state, SignatureState::Missing);
}

#[test]
fn the_trust_store_round_trips_and_refuses_a_spoofed_id() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trusted-keys.toml");
    let key = SigningKey::generate();
    let mut store = TrustStore::default();
    assert!(store.add(&key.verifying_key(), "author", ""));
    assert!(!store.add(&key.verifying_key(), "again", ""));
    store.save(&path).unwrap();
    let (mut loaded, problem) = TrustStore::load(&path);
    assert!(problem.is_none());
    assert_eq!(loaded, store);
    assert!(loaded.trusts(&key.verifying_key()));
    let other = SigningKey::generate();
    assert!(!loaded.contains(key.key_id(), &other.public_key_hex()));
    assert!(loaded.contains(key.key_id(), &key.public_key_hex().to_uppercase()));
    assert!(loaded.remove(key.key_id()));
    assert!(loaded.keys.is_empty());
}

#[test]
fn a_missing_trust_store_is_empty_and_a_broken_one_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let (store, problem) = TrustStore::load(&dir.path().join("none.toml"));
    assert!(store.keys.is_empty());
    assert!(problem.is_none());
    let path = dir.path().join("broken.toml");
    fs::write(&path, "not toml =").unwrap();
    let (store, problem) = TrustStore::load(&path);
    assert!(store.keys.is_empty());
    assert!(problem.unwrap().contains("trust store"));
}

#[test]
fn a_signed_archive_verifies_and_older_unsigned_archives_still_read() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("test.larpmod");
    write_zip(
        &archive,
        &[
            ("mod.toml", "schema_version = 1\n"),
            ("main.lua", "print('hi')\n"),
        ],
    );
    let key = SigningKey::generate();
    // Unsigned first: the block is missing, and the archive is still valid.
    assert_eq!(
        verify_archive(&archive, &TrustStore::default()),
        SignatureState::Missing
    );
    let block = sign_archive(&archive, &key).unwrap();
    assert_eq!(block.files.len(), 2);
    assert!(archive_files(&archive).unwrap().len() == 2);
    assert_eq!(
        verify_archive(&archive, &trusted_store(&key)),
        SignatureState::Trusted {
            key_id: key.key_id().to_owned()
        }
    );
    // Signing twice replaces the block instead of adding a second one.
    sign_archive(&archive, &key).unwrap();
    assert!(verify_archive(&archive, &trusted_store(&key)).is_trusted());
    assert!(!archive.with_extension("larpmod.tmp").exists());
}

#[test]
fn a_changed_archive_file_breaks_the_signature() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("test.larpmod");
    write_zip(
        &archive,
        &[
            ("mod.toml", "schema_version = 1\n"),
            ("main.lua", "print('hi')\n"),
        ],
    );
    let key = SigningKey::generate();
    sign_archive(&archive, &key).unwrap();
    write_zip(
        &archive,
        &[
            ("mod.toml", "schema_version = 1\n"),
            ("main.lua", "print('HI')\n"),
            (SIGNATURE_FILE, "schema_version = 1\n"),
        ],
    );
    let state = verify_archive(&archive, &trusted_store(&key));
    assert!(matches!(state, SignatureState::Invalid { .. }), "{state:?}");
}

#[test]
fn the_warn_policy_loads_but_says_so() {
    let decision = apply_policy(
        SignaturePolicy::Warn,
        "example.mod",
        &SignatureState::Missing,
    );
    let SignatureDecision::Warn(message) = decision else {
        panic!("warn must load the package with a message");
    };
    assert!(message.contains("not signed"), "{message}");
    assert!(message.contains("signature = \"warn\""), "{message}");
}

#[test]
fn the_off_policy_says_nothing() {
    for state in [
        SignatureState::Missing,
        SignatureState::Untrusted {
            key_id: "abcd".to_owned(),
        },
        SignatureState::Invalid {
            key_id: None,
            reason: "changed".to_owned(),
        },
    ] {
        assert_eq!(
            apply_policy(SignaturePolicy::Off, "example.mod", &state),
            SignatureDecision::Allow
        );
    }
}

#[test]
fn the_require_policy_refuses_an_unsigned_or_unknown_package() {
    let SignatureDecision::Refuse(error) = apply_policy(
        SignaturePolicy::Require,
        "example.mod",
        &SignatureState::Missing,
    ) else {
        panic!("require must refuse an unsigned package");
    };
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(error.message.contains("not signed"), "{error}");
    assert!(error.message.contains("require"), "{error}");

    let unknown = SignatureState::Untrusted {
        key_id: "abcd".to_owned(),
    };
    let SignatureDecision::Refuse(error) =
        apply_policy(SignaturePolicy::Require, "example.mod", &unknown)
    else {
        panic!("require must refuse an unknown key");
    };
    assert!(error.message.contains("mods trust"), "{error}");

    let trusted = SignatureState::Trusted {
        key_id: "abcd".to_owned(),
    };
    assert_eq!(
        apply_policy(SignaturePolicy::Require, "example.mod", &trusted),
        SignatureDecision::Allow
    );
}
