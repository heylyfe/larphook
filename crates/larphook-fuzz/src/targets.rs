//! The two targets: install a package, parse a manifest.

use larphook_packages::archive::{ArchiveLimits, Installer};
use larphook_packages::manifest::ModManifest;

/// Small limits, so a run covers many inputs quickly. The production limits
/// are larger; these only make the same checks cheaper.
pub fn fuzz_limits() -> ArchiveLimits {
    ArchiveLimits {
        max_files: 64,
        max_total_bytes: 1024 * 1024,
        max_file_bytes: 256 * 1024,
    }
}

/// Parse one `mod.toml` with the production parser.
///
/// Bytes that are not UTF-8 are refused before the parser sees them, which is
/// what the loader does too.
pub fn read_manifest(bytes: &[u8]) -> Result<(), String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "not UTF-8".to_owned())?;
    ModManifest::parse(text)
        .map(|_| ())
        .map_err(|error| format!("{:?}: {}", error.code, error.message))
}

/// Install one `.larpmod` with the production installer, into a temporary
/// folder. Permissions are relaxed so a permission refusal cannot hide a
/// parsing or extraction bug.
pub fn read_package(bytes: &[u8]) -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
    let path = dir.path().join("fuzz.larpmod");
    std::fs::write(&path, bytes).map_err(|error| error.to_string())?;
    let installer = Installer::new(dir.path().join("packages"), fuzz_limits());
    match installer.install(&path, true, true) {
        Ok(_) => Ok(()),
        Err(error) => Err(format!("{:?}: {}", error.code, error.message)),
    }
}
