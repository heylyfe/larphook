//! Hostile mod files: every test here writes a package or a manifest that a
//! stranger could send and checks that it is refused with one sentence, before
//! anything is left on disk.

use std::fs;
use std::io::Write;

use larphook_packages::ErrorCode;
use larphook_packages::archive::{ArchiveLimits, Installer};
use zip::write::SimpleFileOptions;

fn limits() -> ArchiveLimits {
    ArchiveLimits {
        max_files: 8,
        max_total_bytes: 64 * 1024,
        max_file_bytes: 16 * 1024,
    }
}

fn package(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    for (name, content) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(content).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn install(name: &str, bytes: &[u8]) -> (tempfile::TempDir, Result<(), String>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    fs::write(&path, bytes).unwrap();
    let installer = Installer::new(dir.path().join("packages"), limits());
    let result = installer
        .install(&path, true, true)
        .map(|_| ())
        .map_err(|error| format!("{:?}: {}", error.code, error.message));
    (dir, result)
}

const MANIFEST: &[u8] = br#"
schema_version = 1
[mod]
id = "test.mod"
name = "Test"
version = "1.0.0"
type = "lua"
entry = "main.lua"
"#;

fn refused(entries: &[(&str, &[u8])], want: &str) -> String {
    let (_dir, result) = install("bad.larpmod", &package(entries));
    let error = result.expect_err("the package was accepted");
    assert!(
        error.to_lowercase().contains(&want.to_lowercase()),
        "{error} does not mention {want}"
    );
    error
}

#[test]
fn a_path_that_escapes_is_refused() {
    refused(&[("mod.toml", MANIFEST), ("../evil.lua", b"x")], "escapes");
    refused(
        &[("mod.toml", MANIFEST), ("a/../../evil.lua", b"x")],
        "escapes",
    );
}

#[test]
fn an_absolute_path_is_refused() {
    refused(&[("mod.toml", MANIFEST), ("/etc/passwd", b"x")], "absolute");
}

#[test]
fn a_drive_letter_is_refused() {
    refused(&[("mod.toml", MANIFEST), ("C:\\evil.dll", b"x")], "drive");
}

#[test]
fn a_backslash_is_refused() {
    refused(&[("mod.toml", MANIFEST), ("a\\b.lua", b"x")], "backslash");
}

#[test]
fn a_symlink_is_refused() {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().unix_permissions(0o120777);
    writer.start_file("link.lua", options).unwrap();
    writer.write_all(b"/etc/passwd").unwrap();
    let bytes = writer.finish().unwrap().into_inner();
    let (_dir, result) = install("link.larpmod", &bytes);
    let error = result.expect_err("the package was accepted");
    assert!(error.to_lowercase().contains("link"), "{error}");
}

#[test]
fn a_reserved_windows_name_is_refused() {
    refused(&[("mod.toml", MANIFEST), ("CON", b"x")], "reserved");
    refused(&[("mod.toml", MANIFEST), ("aux.txt", b"x")], "reserved");
}

#[test]
fn a_name_with_a_trailing_dot_or_space_is_refused() {
    refused(&[("mod.toml", MANIFEST), ("bad.", b"x")], "dot");
    refused(&[("mod.toml", MANIFEST), ("bad ", b"x")], "space");
}

#[test]
fn a_path_over_the_limit_is_refused() {
    let name = format!("{}.lua", "a".repeat(600));
    refused(&[("mod.toml", MANIFEST), (name.as_str(), b"x")], "512");
}

#[test]
fn too_many_entries_is_refused() {
    let mut entries: Vec<(String, Vec<u8>)> = vec![("mod.toml".to_owned(), MANIFEST.to_vec())];
    for index in 0..20 {
        entries.push((format!("file{index}.txt"), b"x".to_vec()));
    }
    let refs: Vec<(&str, &[u8])> = entries
        .iter()
        .map(|(name, content)| (name.as_str(), content.as_slice()))
        .collect();
    refused(&refs, "files");
}

#[test]
fn a_package_that_unpacks_too_large_is_refused() {
    let big = vec![7u8; 32 * 1024];
    refused(
        &[("mod.toml", MANIFEST), ("big.bin", big.as_slice())],
        "limit",
    );
}

#[test]
fn a_large_manifest_is_refused() {
    let big = format!("# {}\n", "x".repeat(40 * 1024));
    refused(&[("mod.toml", big.as_bytes())], "32768");
}

#[test]
fn a_deeply_nested_manifest_is_refused() {
    let text = format!(
        "schema_version = 1\ndeep = {}{}\n",
        "[".repeat(64),
        "]".repeat(64)
    );
    refused(&[("mod.toml", text.as_bytes())], "nests brackets");
}

#[test]
fn a_manifest_with_a_very_long_field_is_refused() {
    let text = format!(
        "schema_version = 1\n[mod]\nid = \"test.mod\"\nname = \"{}\"\nversion = \"1.0.0\"\ntype = \"lua\"\nentry = \"main.lua\"\n",
        "n".repeat(1000)
    );
    refused(&[("mod.toml", text.as_bytes())], "name");
}

#[test]
fn a_manifest_with_too_many_dependencies_is_refused() {
    let mut text = String::from(
        "schema_version = 1\n[mod]\nid = \"test.mod\"\nname = \"Test\"\nversion = \"1.0.0\"\ntype = \"lua\"\nentry = \"main.lua\"\n[dependencies]\n",
    );
    for index in 0..100 {
        text.push_str(&format!("\"dep{index}\" = \"^1\"\n"));
    }
    refused(&[("mod.toml", text.as_bytes())], "64");
}

#[test]
fn a_nul_byte_in_a_manifest_is_refused() {
    let mut manifest = MANIFEST.to_vec();
    manifest.push(0);
    refused(&[("mod.toml", manifest.as_slice())], "NUL");
}

#[test]
fn nothing_is_left_on_disk_after_a_refusal() {
    let (dir, result) = install(
        "bad.larpmod",
        &package(&[("mod.toml", MANIFEST), ("../evil.lua", b"x")]),
    );
    assert!(result.is_err());
    let packages = dir.path().join("packages");
    let leftovers: Vec<_> = fs::read_dir(&packages)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    assert!(leftovers.is_empty(), "left behind: {leftovers:?}");
}

#[test]
fn a_trust_store_that_is_too_large_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trust.toml");
    fs::write(&path, "#".repeat(2 * 1024 * 1024)).unwrap();
    let error = larphook_packages::sign::TrustStore::load(&path).unwrap_err();
    assert_eq!(error.code, ErrorCode::LimitExceeded);
}

#[test]
fn a_signature_store_that_is_too_large_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("signature.toml");
    fs::write(&path, "#".repeat(2 * 1024 * 1024)).unwrap();
    let error = larphook_packages::sign::SignatureStore::load(&path).unwrap_err();
    assert_eq!(error.code, ErrorCode::LimitExceeded);
}

#[test]
fn a_key_file_that_is_too_large_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("key.txt");
    fs::write(&path, "a".repeat(1024 * 1024)).unwrap();
    let error = larphook_packages::sign::read_public_key(&path).unwrap_err();
    assert_eq!(error.code, ErrorCode::LimitExceeded);
}

#[test]
fn a_compatibility_file_that_is_too_large_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("compatibility.toml");
    fs::write(&path, "#".repeat(128 * 1024)).unwrap();
    let error = larphook_packages::compat::Compatibility::load(&path).unwrap_err();
    assert_eq!(error.code, ErrorCode::LimitExceeded);
}

#[test]
fn a_config_file_that_is_too_large_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(&path, "#".repeat(128 * 1024)).unwrap();
    let error = larphook_core::config::Config::load(&path).unwrap_err();
    assert_eq!(error.code, ErrorCode::LimitExceeded);
}

#[test]
fn a_build_info_file_that_is_too_large_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("build-info.toml");
    fs::write(&path, "#".repeat(128 * 1024)).unwrap();
    let error = larphook_packages::buildinfo::BuildInfo::load(&path).unwrap_err();
    assert_eq!(error.code, ErrorCode::LimitExceeded);
}
