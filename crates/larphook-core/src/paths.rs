//! Installation layout and path safety.
//!
//! Deployment:
//! ```text
//! Larp/mods/larphook.dll          (also loaded from Larp/bin/mods by the game)
//! Larp/mods/LarpHook/config.toml
//! Larp/mods/LarpHook/trusted-keys.toml
//! Larp/mods/LarpHook/packages/
//! Larp/mods/LarpHook/data/
//! Larp/mods/LarpHook/logs/larphook.log
//! Larp/mods/LarpHook/cache/
//! ```
//! Package sources live in `packages/`, never directly in `mods/`, so the
//! upstream loader cannot initialise one of them a second time.

use std::path::{Component, Path, PathBuf};

use crate::error::{ErrorCode, LarpError, LarpResult};

pub const MAX_MOD_ID_LEN: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    root: PathBuf,
}

impl Layout {
    /// `root` is the `Larp` folder: the parent of `mods`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Derive the layout from the DLL path (`Larp/mods/larphook.dll`).
    ///
    /// LarpCity also loads DLLs from `<root>/bin/mods`. A DLL found there
    /// maps back to `<root>` so it uses the same `mods/LarpHook` folder as
    /// the CLI and an install in `Larp/mods`.
    pub fn from_dll(dll: &Path) -> LarpResult<Self> {
        let mods = dll
            .parent()
            .ok_or_else(|| LarpError::invalid("DLL path has no folder"))?;
        let mut root = mods
            .parent()
            .ok_or_else(|| LarpError::invalid("mods folder has no parent"))?;
        if mods
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("mods"))
            && root
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("bin"))
            && let Some(parent) = root.parent()
        {
            root = parent;
        }
        Ok(Self::new(root))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn mods_dir(&self) -> PathBuf {
        self.root.join("mods")
    }

    pub fn larphook_dir(&self) -> PathBuf {
        self.mods_dir().join("LarpHook")
    }

    pub fn config_path(&self) -> PathBuf {
        self.larphook_dir().join("config.toml")
    }

    pub fn packages_dir(&self) -> PathBuf {
        self.larphook_dir().join("packages")
    }

    /// The game executable whose hash `compatibility.toml` can pin.
    pub fn executable_path(&self) -> PathBuf {
        self.root.join("bin").join("larp.exe")
    }

    pub fn data_dir(&self) -> PathBuf {
        self.larphook_dir().join("data")
    }

    /// Public keys the user chose to trust, as `trusted-keys.toml`.
    pub fn trust_store_path(&self) -> PathBuf {
        self.larphook_dir().join("trusted-keys.toml")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.larphook_dir().join("logs")
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.larphook_dir().join("cache")
    }

    pub fn log_path(&self) -> PathBuf {
        self.logs_dir().join("larphook.log")
    }

    pub fn session_path(&self) -> PathBuf {
        self.data_dir().join("session.json")
    }

    /// Create the framework folders. Never touches the game's own files.
    ///
    /// Tries every folder even when one fails, so a blocked log folder does
    /// not stop the data folder from being prepared. Returns the first error.
    pub fn ensure_dirs(&self) -> LarpResult<()> {
        let mut first_error = None;
        for dir in [
            self.larphook_dir(),
            self.packages_dir(),
            self.data_dir(),
            self.logs_dir(),
            self.cache_dir(),
        ] {
            if let Err(error) = std::fs::create_dir_all(&dir)
                && first_error.is_none()
            {
                first_error =
                    Some(LarpError::io(format!("could not create {}", dir.display()))(error));
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

/// A mod ID: lowercase letters, digits, `.`, `-` and `_`; it must start with a
/// letter or digit and must not contain `..`.
pub fn validate_mod_id(id: &str) -> LarpResult<()> {
    if id.is_empty() || id.len() > MAX_MOD_ID_LEN {
        return Err(LarpError::new(
            ErrorCode::ManifestInvalid,
            format!("mod id must be 1..={MAX_MOD_ID_LEN} characters"),
        ));
    }
    let mut chars = id.chars();
    let first = chars.next().expect("non-empty");
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return Err(LarpError::new(
            ErrorCode::ManifestInvalid,
            format!("mod id '{id}' must start with a lowercase letter or digit"),
        ));
    }
    if id.contains("..") {
        return Err(LarpError::new(
            ErrorCode::ManifestInvalid,
            format!("mod id '{id}' must not contain '..'"),
        ));
    }
    for ch in id.chars() {
        let ok = ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '.' | '-' | '_');
        if !ok {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                format!("mod id '{id}' contains '{ch}'; use a-z, 0-9, '.', '-' and '_'"),
            ));
        }
    }
    Ok(())
}

/// Join a package-relative path onto `base` and refuse anything that could
/// escape it. Lexical only: the target may not exist yet.
pub fn safe_join(base: &Path, relative: &str) -> LarpResult<PathBuf> {
    if relative.is_empty() {
        return Err(LarpError::invalid("path is empty"));
    }
    if relative.contains('\0') {
        return Err(LarpError::invalid("path contains a NUL byte"));
    }
    let candidate = Path::new(relative);
    if candidate.is_absolute() {
        return Err(LarpError::new(
            ErrorCode::PermissionDenied,
            format!("absolute path refused: {relative}"),
        ));
    }
    if relative.contains(':') {
        return Err(LarpError::new(
            ErrorCode::PermissionDenied,
            format!("drive or alternate-stream path refused: {relative}"),
        ));
    }
    // Archive and manifest paths use '/'. A backslash means different things
    // on Windows and Linux, so refuse it instead of guessing.
    if relative.contains('\\') {
        return Err(LarpError::new(
            ErrorCode::PermissionDenied,
            format!("backslash in path refused: {relative}"),
        ));
    }
    let mut clean = PathBuf::new();
    for component in candidate.components() {
        match component {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(LarpError::new(
                    ErrorCode::PermissionDenied,
                    format!("path traversal refused: {relative}"),
                ));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(LarpError::new(
                    ErrorCode::PermissionDenied,
                    format!("absolute path refused: {relative}"),
                ));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(LarpError::invalid("path has no file name"));
    }
    Ok(base.join(clean))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn layout_is_relative_to_the_larp_folder() {
        let layout = Layout::from_dll(Path::new("/opt/Larp/mods/larphook.dll")).unwrap();
        assert_eq!(
            layout.config_path(),
            Path::new("/opt/Larp/mods/LarpHook/config.toml")
        );
        assert_eq!(
            layout.log_path(),
            Path::new("/opt/Larp/mods/LarpHook/logs/larphook.log")
        );
        assert_eq!(
            layout.packages_dir(),
            Path::new("/opt/Larp/mods/LarpHook/packages")
        );
        assert_eq!(
            layout.trust_store_path(),
            Path::new("/opt/Larp/mods/LarpHook/trusted-keys.toml")
        );
        assert_eq!(
            layout.executable_path(),
            Path::new("/opt/Larp/bin/larp.exe")
        );
    }

    #[cfg(windows)]
    #[test]
    fn layout_is_relative_to_the_larp_folder() {
        let layout = Layout::from_dll(Path::new(r"C:\Larp\mods\larphook.dll")).unwrap();
        assert_eq!(
            layout.config_path(),
            Path::new(r"C:\Larp\mods\LarpHook\config.toml")
        );
        assert_eq!(
            layout.log_path(),
            Path::new(r"C:\Larp\mods\LarpHook\logs\larphook.log")
        );
        assert_eq!(
            layout.packages_dir(),
            Path::new(r"C:\Larp\mods\LarpHook\packages")
        );
        assert_eq!(layout.executable_path(), Path::new(r"C:\Larp\bin\larp.exe"));
    }

    #[test]
    fn a_dll_in_bin_mods_uses_the_larp_folder_layout() {
        let layout = Layout::from_dll(Path::new("Larp/bin/mods/larphook.dll")).unwrap();
        assert_eq!(layout.root(), Path::new("Larp"));
        assert_eq!(
            layout.packages_dir(),
            Path::new("Larp/mods/LarpHook/packages")
        );
    }

    #[test]
    fn valid_ids_are_accepted() {
        for id in ["example.hud", "a", "mod-1", "x_y", "0mod"] {
            validate_mod_id(id).unwrap_or_else(|e| panic!("{id}: {e}"));
        }
    }

    #[test]
    fn unsafe_ids_are_refused() {
        for id in [
            "", "Example", "../x", "a/b", "a\\b", ".hidden", "a..b", "a b", "é",
        ] {
            assert!(validate_mod_id(id).is_err(), "{id} must be refused");
        }
        assert!(validate_mod_id(&"a".repeat(MAX_MOD_ID_LEN + 1)).is_err());
    }

    #[test]
    fn safe_join_normalises_and_stays_inside() {
        let base = Path::new("/data/mods/example");
        assert_eq!(
            safe_join(base, "assets/a.txt").unwrap(),
            base.join("assets/a.txt")
        );
        assert_eq!(
            safe_join(base, "./a/./b.txt").unwrap(),
            base.join("a/b.txt")
        );
    }

    #[test]
    fn safe_join_refuses_escapes() {
        let base = Path::new("/data/mods/example");
        for bad in [
            "../x",
            "a/../../x",
            "/etc/passwd",
            r"C:\Windows\x",
            "a\\..\\..\\x",
            "a\0b",
            "",
        ] {
            assert!(safe_join(base, bad).is_err(), "{bad:?} must be refused");
        }
        assert!(safe_join(base, "a:b").is_err());
    }
}
