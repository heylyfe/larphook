//! `.larpmod` inspection, safe extraction, install, backup and rollback.
//!
//! An archive is never extracted straight into the live folder. It goes to a
//! staging folder first, is validated there, and only then replaces the old
//! version, which is kept as a backup.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use zip::ZipArchive;

use larphook_core::error::{ErrorCode, LarpError, LarpResult};
use larphook_core::paths::safe_join;

use crate::manifest::ModManifest;

/// Largest `mod.toml` inside a package, in bytes. The manifest parser applies
/// the same limit, so this check only makes the refusal come before the read.
pub const MAX_MANIFEST_BYTES: usize = 32 * 1024;
/// Longest archive path accepted, in bytes.
pub const MAX_PATH_BYTES: usize = 512;
/// Longest single path part accepted, in bytes.
const MAX_PART_BYTES: usize = 255;
/// Names that Windows reserves for devices. A file with one of these names
/// either fails to write or writes to the device, so a package may not use one.
const RESERVED_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Hard limits applied before and during extraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveLimits {
    pub max_files: usize,
    pub max_total_bytes: u64,
    pub max_file_bytes: u64,
}

impl Default for ArchiveLimits {
    fn default() -> Self {
        Self {
            max_files: 4096,
            max_total_bytes: 256 * 1024 * 1024,
            max_file_bytes: 64 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveInfo {
    pub files: usize,
    pub total_bytes: u64,
    pub has_manifest: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallOutcome {
    Installed {
        id: String,
        path: PathBuf,
    },
    Updated {
        id: String,
        path: PathBuf,
        backup: PathBuf,
    },
}

/// Installs packages under `<LarpHook>/packages`.
pub struct Installer {
    packages_dir: PathBuf,
    limits: ArchiveLimits,
}

impl Installer {
    pub fn new(packages_dir: impl Into<PathBuf>, limits: ArchiveLimits) -> Self {
        Self {
            packages_dir: packages_dir.into(),
            limits,
        }
    }

    pub fn packages_dir(&self) -> &Path {
        &self.packages_dir
    }

    fn package_path(&self, id: &str) -> LarpResult<PathBuf> {
        larphook_core::paths::validate_mod_id(id)?;
        Ok(self.packages_dir.join(id))
    }

    /// Read-only validation: name safety, type, size and the manifest.
    pub fn inspect(&self, archive_path: &Path) -> LarpResult<(ArchiveInfo, ModManifest)> {
        let file = File::open(archive_path).map_err(LarpError::io(format!(
            "could not open {}",
            archive_path.display()
        )))?;
        let mut archive = ZipArchive::new(file).map_err(|error| {
            LarpError::new(
                ErrorCode::ManifestInvalid,
                format!("not a ZIP archive: {error}"),
            )
        })?;
        if archive.len() > self.limits.max_files {
            return Err(LarpError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "archive has {} entries, limit is {}",
                    archive.len(),
                    self.limits.max_files
                ),
            ));
        }
        let mut info = ArchiveInfo {
            files: 0,
            total_bytes: 0,
            has_manifest: false,
        };
        let mut manifest_text = None;
        let mut guard = EntryGuard::default();
        for index in 0..archive.len() {
            let entry = archive
                .by_index(index)
                .map_err(|error| LarpError::new(ErrorCode::ManifestInvalid, error.to_string()))?;
            let name = entry.name().to_owned();
            guard.accept(&name, entry.is_dir())?;
            if entry.is_dir() {
                continue;
            }
            if is_symlink(entry.unix_mode()) {
                return Err(LarpError::new(
                    ErrorCode::PermissionDenied,
                    format!("symbolic links are not allowed in a package: {name}"),
                ));
            }
            if entry.size() > self.limits.max_file_bytes {
                return Err(LarpError::new(
                    ErrorCode::LimitExceeded,
                    format!(
                        "{name} is {} bytes, limit is {}",
                        entry.size(),
                        self.limits.max_file_bytes
                    ),
                ));
            }
            info.files += 1;
            info.total_bytes = info.total_bytes.saturating_add(entry.size());
            if info.total_bytes > self.limits.max_total_bytes {
                return Err(LarpError::new(
                    ErrorCode::LimitExceeded,
                    format!(
                        "archive expands beyond {} bytes",
                        self.limits.max_total_bytes
                    ),
                ));
            }
            if name == "mod.toml" {
                info.has_manifest = true;
                if entry.size() > MAX_MANIFEST_BYTES as u64 {
                    return Err(LarpError::new(
                        ErrorCode::LimitExceeded,
                        format!(
                            "mod.toml is {} bytes, the limit is {MAX_MANIFEST_BYTES}",
                            entry.size()
                        ),
                    ));
                }
                let mut text = String::new();
                entry
                    .take(MAX_MANIFEST_BYTES as u64 + 1)
                    .read_to_string(&mut text)
                    .map_err(|error| {
                        LarpError::new(ErrorCode::ManifestInvalid, error.to_string())
                    })?;
                if text.len() > MAX_MANIFEST_BYTES {
                    return Err(LarpError::new(
                        ErrorCode::LimitExceeded,
                        format!("mod.toml is larger than {MAX_MANIFEST_BYTES} bytes"),
                    ));
                }
                manifest_text = Some(text);
            }
        }
        let Some(text) = manifest_text else {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                "archive has no mod.toml at its root",
            ));
        };
        let manifest = ModManifest::parse(&text)?;
        Ok((info, manifest))
    }

    /// Install or update. The old version is kept as a backup.
    pub fn install(
        &self,
        archive_path: &Path,
        allow_native: bool,
        allow_network: bool,
    ) -> LarpResult<InstallOutcome> {
        let (_, manifest) = self.inspect(archive_path)?;
        manifest.check_permissions(allow_native, allow_network)?;
        fs::create_dir_all(&self.packages_dir).map_err(LarpError::io(format!(
            "could not create {}",
            self.packages_dir.display()
        )))?;
        let id = manifest.id().to_owned();
        let staging = self.packages_dir.join(format!(
            ".staging-{}-{}",
            std::process::id(),
            unique_suffix()
        ));
        let live = self.package_path(&id)?;

        let extract = self.extract(archive_path, &staging);
        if let Err(error) = extract {
            let _ = fs::remove_dir_all(&staging);
            return Err(error);
        }
        // The manifest must be present after extraction as well: an entry name
        // that only matched during inspection is not enough.
        let installed = ModManifest::load(&staging.join("mod.toml")).and_then(|installed| {
            if installed != manifest {
                Err(LarpError::new(
                    ErrorCode::ManifestInvalid,
                    "manifest changed between inspection and extraction",
                ))
            } else {
                Ok(installed)
            }
        });
        if let Err(error) = installed {
            let _ = fs::remove_dir_all(&staging);
            return Err(error);
        }

        let placed = self.place(&id, &staging, &live);
        if placed.is_err() {
            // Whatever step failed, never leave a staging folder behind.
            let _ = fs::remove_dir_all(&staging);
        }
        placed
    }

    /// Move the checked staging folder into the live path, in one step. The
    /// old version stays a backup, and comes back when the move fails.
    fn place(&self, id: &str, staging: &Path, live: &Path) -> LarpResult<InstallOutcome> {
        if live.exists() {
            let backup = self.backup_path(id)?;
            fs::create_dir_all(backup.parent().expect("backup has a parent"))?;
            if let Err(error) = fs::rename(live, &backup) {
                return Err(LarpError::io(format!(
                    "could not back up {}",
                    live.display()
                ))(error));
            }
            if let Err(error) = fs::rename(staging, live) {
                // Put the old version back; never leave the mod missing.
                let _ = fs::rename(&backup, live);
                return Err(LarpError::io(format!(
                    "could not install {}",
                    live.display()
                ))(error));
            }
            return Ok(InstallOutcome::Updated {
                id: id.to_owned(),
                path: live.to_path_buf(),
                backup,
            });
        }
        fs::rename(staging, live).map_err(|error| {
            LarpError::io(format!("could not install {}", live.display()))(error)
        })?;
        Ok(InstallOutcome::Installed {
            id: id.to_owned(),
            path: live.to_path_buf(),
        })
    }

    fn extract(&self, archive_path: &Path, destination: &Path) -> LarpResult<()> {
        let file = File::open(archive_path).map_err(LarpError::io(format!(
            "could not open {}",
            archive_path.display()
        )))?;
        let mut archive = ZipArchive::new(file)
            .map_err(|error| LarpError::new(ErrorCode::ManifestInvalid, error.to_string()))?;
        fs::create_dir_all(destination).map_err(LarpError::io(format!(
            "could not create {}",
            destination.display()
        )))?;
        let mut written = 0u64;
        let mut guard = EntryGuard::default();
        for index in 0..archive.len() {
            let mut entry = archive
                .by_index(index)
                .map_err(|error| LarpError::new(ErrorCode::ManifestInvalid, error.to_string()))?;
            let name = entry.name().to_owned();
            guard.accept(&name, entry.is_dir())?;
            if is_symlink(entry.unix_mode()) {
                return Err(LarpError::new(
                    ErrorCode::PermissionDenied,
                    format!("symbolic links are not allowed in a package: {name}"),
                ));
            }
            let target = safe_join(destination, &name)?;
            if entry.is_dir() {
                fs::create_dir_all(&target)?;
                continue;
            }
            if entry.size() > self.limits.max_file_bytes {
                return Err(LarpError::new(
                    ErrorCode::LimitExceeded,
                    format!("{name} is larger than {} bytes", self.limits.max_file_bytes),
                ));
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut output = File::create(&target).map_err(LarpError::io(format!(
                "could not write {}",
                target.display()
            )))?;
            let mut buffer = [0u8; 32 * 1024];
            let mut entry_bytes = 0u64;
            loop {
                let read = entry.read(&mut buffer)?;
                if read == 0 {
                    break;
                }
                entry_bytes += read as u64;
                written += read as u64;
                if entry_bytes > self.limits.max_file_bytes || written > self.limits.max_total_bytes
                {
                    return Err(LarpError::new(
                        ErrorCode::LimitExceeded,
                        format!("{name} expands beyond the archive limits"),
                    ));
                }
                output.write_all(&buffer[..read])?;
            }
        }
        Ok(())
    }

    fn backup_path(&self, id: &str) -> LarpResult<PathBuf> {
        larphook_core::paths::validate_mod_id(id)?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        Ok(self
            .packages_dir
            .join(".backup")
            .join(format!("{id}-{stamp}-{}", unique_suffix())))
    }

    /// Restore the newest backup of `id`.
    pub fn rollback(&self, id: &str) -> LarpResult<PathBuf> {
        let backup = self.latest_backup(id)?;
        let live = self.package_path(id)?;
        if live.exists() {
            fs::rename(
                &live,
                self.packages_dir
                    .join(format!(".discarded-{}", unique_suffix())),
            )?;
        }
        fs::rename(&backup, &live).map_err(LarpError::io(format!(
            "could not restore {}",
            live.display()
        )))?;
        Ok(live)
    }

    pub fn latest_backup(&self, id: &str) -> LarpResult<PathBuf> {
        larphook_core::paths::validate_mod_id(id)?;
        let root = self.packages_dir.join(".backup");
        let mut candidates: Vec<PathBuf> = fs::read_dir(&root)
            .map_err(|_| LarpError::new(ErrorCode::NotFound, format!("no backup for {id}")))?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(&format!("{id}-")))
            })
            .collect();
        candidates.sort();
        candidates
            .pop()
            .ok_or_else(|| LarpError::new(ErrorCode::NotFound, format!("no backup for {id}")))
    }

    /// Remove an installed package. Its files are moved to `.backup` so the
    /// operation can be undone.
    pub fn uninstall(&self, id: &str) -> LarpResult<PathBuf> {
        let live = self.package_path(id)?;
        if !live.exists() {
            return Err(LarpError::new(
                ErrorCode::NotFound,
                format!("{id} is not installed"),
            ));
        }
        let backup = self.backup_path(id)?;
        fs::create_dir_all(backup.parent().expect("backup has a parent"))?;
        fs::rename(&live, &backup)?;
        Ok(backup)
    }

    /// All installed package folders, sorted by name.
    pub fn list(&self) -> Vec<PathBuf> {
        let Ok(entries) = fs::read_dir(&self.packages_dir) else {
            return Vec::new();
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_dir()
                    && path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| !name.starts_with('.'))
            })
            .collect();
        paths.sort();
        paths
    }
}

fn unique_suffix() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

fn is_symlink(mode: Option<u32>) -> bool {
    mode.is_some_and(|mode| mode & 0o170000 == 0o120000)
}

/// `safe_join` refuses `..`, absolute paths, drive letters and backslashes.
/// The other checks refuse names that are legal on Linux but unsafe or
/// ambiguous on Windows, and names longer than the limits.
fn validate_entry_name(name: &str) -> LarpResult<()> {
    if name.is_empty() {
        return Err(LarpError::invalid("archive entry has an empty name"));
    }
    safe_join(Path::new("."), name)?;
    if name.len() > MAX_PATH_BYTES {
        return Err(LarpError::new(
            ErrorCode::LimitExceeded,
            format!(
                "archive path {} is {} bytes, the limit is {MAX_PATH_BYTES}",
                short(name),
                name.len()
            ),
        ));
    }
    for part in name.trim_end_matches('/').split('/') {
        if part.is_empty() {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                format!("archive entry {} has an empty path part", short(name)),
            ));
        }
        if part.len() > MAX_PART_BYTES {
            return Err(LarpError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "archive entry {} has a part longer than {MAX_PART_BYTES} bytes",
                    short(name)
                ),
            ));
        }
        if part.ends_with('.') || part.ends_with(' ') {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                format!(
                    "archive entry {} has a part that ends with a dot or a space",
                    short(name)
                ),
            ));
        }
        let stem = part.split('.').next().unwrap_or(part).to_ascii_uppercase();
        if RESERVED_NAMES.contains(&stem.as_str()) {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                format!(
                    "archive entry {} uses the reserved Windows name {stem}",
                    short(name)
                ),
            ));
        }
    }
    Ok(())
}

/// A short form for a message about a long path.
fn short(name: &str) -> String {
    if name.len() <= 80 {
        return name.to_owned();
    }
    let mut end = 80;
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &name[..end])
}

/// Names already seen in one archive, so duplicates and file/folder clashes
/// are refused before a single byte is written.
#[derive(Default)]
struct EntryGuard {
    files: BTreeSet<String>,
    folders: BTreeSet<String>,
}

impl EntryGuard {
    /// `name` must already be validated by `validate_entry_name`.
    fn accept(&mut self, name: &str, is_dir: bool) -> LarpResult<()> {
        validate_entry_name(name)?;
        let key = name.trim_end_matches('/').to_ascii_lowercase();
        let mut prefix = String::new();
        let mut parts: Vec<&str> = key.split('/').collect();
        parts.pop();
        for part in parts {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            if self.files.contains(&prefix) {
                return Err(LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!("archive entry {} is inside the file {prefix}", short(name)),
                ));
            }
        }
        let (same, other) = if is_dir {
            (&mut self.folders, &self.files)
        } else {
            (&mut self.files, &self.folders)
        };
        if other.contains(&key) {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                format!("archive entry {} is both a file and a folder", short(name)),
            ));
        }
        if !same.insert(key) {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                format!(
                    "archive has more than one entry named {} (names are compared without case)",
                    short(name)
                ),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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

    #[test]
    fn inspect_reads_the_manifest() {
        let dir = tempdir().unwrap();
        let archive = dir.path().join("test.larpmod");
        write_zip(
            &archive,
            &[("mod.toml", MANIFEST), ("main.lua", "print('hi')")],
        );
        let (info, manifest) = installer(dir.path()).inspect(&archive).unwrap();
        assert_eq!(info.files, 2);
        assert!(info.has_manifest);
        assert_eq!(manifest.id(), "example.test");
    }

    #[test]
    fn missing_manifest_is_refused() {
        let dir = tempdir().unwrap();
        let archive = dir.path().join("bad.larpmod");
        write_zip(&archive, &[("main.lua", "print('hi')")]);
        let error = installer(dir.path()).inspect(&archive).unwrap_err();
        assert_eq!(error.code, ErrorCode::ManifestInvalid);
    }

    #[test]
    fn path_traversal_in_a_name_is_refused() {
        let dir = tempdir().unwrap();
        let archive = dir.path().join("evil.larpmod");
        write_zip(
            &archive,
            &[("mod.toml", MANIFEST), ("../../evil.lua", "print('x')")],
        );
        let error = installer(dir.path()).inspect(&archive).unwrap_err();
        assert_eq!(error.code, ErrorCode::PermissionDenied);
    }

    #[test]
    fn absolute_paths_and_backslashes_are_refused() {
        for name in ["/abs.lua", "C:\\abs.lua", "a\\..\\..\\evil.lua"] {
            let dir = tempdir().unwrap();
            let archive = dir.path().join("evil.larpmod");
            write_zip(&archive, &[("mod.toml", MANIFEST), (name, "x")]);
            assert!(
                installer(dir.path()).inspect(&archive).is_err(),
                "{name} must be refused"
            );
        }
    }

    #[test]
    fn file_count_limit_is_enforced() {
        let dir = tempdir().unwrap();
        let archive = dir.path().join("many.larpmod");
        let mut entries = vec![("mod.toml", MANIFEST)];
        let content = "x".to_owned();
        let names: Vec<String> = (0..5).map(|index| format!("file{index}.txt")).collect();
        for name in &names {
            entries.push((name.as_str(), content.as_str()));
        }
        write_zip(&archive, &entries);
        let install = Installer::new(
            dir.path().join("packages"),
            ArchiveLimits {
                max_files: 3,
                ..ArchiveLimits::default()
            },
        );
        let error = install.inspect(&archive).unwrap_err();
        assert_eq!(error.code, ErrorCode::LimitExceeded);
    }

    #[test]
    fn install_extracts_and_update_keeps_a_backup_that_can_be_restored() {
        let dir = tempdir().unwrap();
        let archive = dir.path().join("test.larpmod");
        write_zip(
            &archive,
            &[("mod.toml", MANIFEST), ("main.lua", "print('one')")],
        );
        let installer = installer(dir.path());
        let outcome = installer.install(&archive, false, false).unwrap();
        let InstallOutcome::Installed { path, .. } = outcome else {
            panic!("expected a fresh install");
        };
        assert_eq!(
            fs::read_to_string(path.join("main.lua")).unwrap(),
            "print('one')"
        );

        let second = dir.path().join("test2.larpmod");
        let updated_manifest = MANIFEST.replace("1.0.0", "1.1.0");
        write_zip(
            &second,
            &[
                ("mod.toml", &updated_manifest),
                ("main.lua", "print('two')"),
            ],
        );
        let outcome = installer.install(&second, false, false).unwrap();
        let InstallOutcome::Updated { backup, .. } = outcome else {
            panic!("expected an update");
        };
        assert!(backup.exists());
        assert_eq!(
            fs::read_to_string(path.join("main.lua")).unwrap(),
            "print('two')"
        );

        installer.rollback("example.test").unwrap();
        assert_eq!(
            fs::read_to_string(path.join("main.lua")).unwrap(),
            "print('one')"
        );
    }

    #[test]
    fn native_and_network_permissions_are_enforced_before_extraction() {
        let dir = tempdir().unwrap();
        let native = MANIFEST
            .replace("type = \"lua\"", "type = \"native\"")
            .replace("entry = \"main.lua\"", "entry = \"main.dll\"");
        let archive = dir.path().join("native.larpmod");
        write_zip(&archive, &[("mod.toml", &native), ("main.dll", "MZ")]);
        let installer = installer(dir.path());
        let error = installer.install(&archive, false, false).unwrap_err();
        assert_eq!(error.code, ErrorCode::PermissionDenied);
        assert!(installer.install(&archive, true, false).is_ok());
    }

    #[test]
    fn duplicate_and_clashing_names_are_refused_before_writing() {
        let mut guard = EntryGuard::default();
        guard.accept("a.lua", false).unwrap();
        let error = guard.accept("a.lua", false).unwrap_err();
        assert_eq!(error.code, ErrorCode::ManifestInvalid);
        assert!(error.message.contains("more than one entry"), "{error}");
        assert!(guard.accept("A.LUA", false).is_err(), "case variant");
        assert!(
            guard.accept("a.lua/deep.bin", false).is_err(),
            "file as folder"
        );
        guard.accept("assets", true).unwrap();
        assert!(guard.accept("assets", false).is_err(), "folder as file");
        guard.accept("assets/part.glb", false).unwrap();
    }

    #[test]
    fn names_that_are_unsafe_on_windows_are_refused() {
        for name in ["CON", "nul.txt", "bad.", "bad ", "COM1.lua"] {
            let error = validate_entry_name(name).unwrap_err();
            assert_eq!(error.code, ErrorCode::ManifestInvalid, "{name}");
        }
        let long = "a".repeat(MAX_PATH_BYTES + 1);
        assert_eq!(
            validate_entry_name(&long).unwrap_err().code,
            ErrorCode::LimitExceeded
        );
    }

    #[test]
    fn uninstall_moves_the_package_to_a_backup() {
        let dir = tempdir().unwrap();
        let archive = dir.path().join("test.larpmod");
        write_zip(&archive, &[("mod.toml", MANIFEST), ("main.lua", "x")]);
        let installer = installer(dir.path());
        installer.install(&archive, false, false).unwrap();
        let backup = installer.uninstall("example.test").unwrap();
        assert!(backup.exists());
        assert!(!installer.packages_dir().join("example.test").exists());
        assert_eq!(installer.list().len(), 0);
    }
}
