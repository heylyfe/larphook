//! Windows-specific glue for LarpHook.
//!
//! Only Win32 calls declared directly against `kernel32` are used, so the crate
//! links with the MSVC toolchain and needs no external bindings. The code that
//! must not run under the loader lock lives in the runtime, not here.

#![cfg(windows)]

use std::ffi::c_void;
use std::path::{Path, PathBuf};

use std::os::windows::ffi::OsStrExt;

const ERROR_ALREADY_EXISTS: u32 = 183;

unsafe extern "system" {
    fn DisableThreadLibraryCalls(module: *mut c_void) -> i32;
    fn GetModuleFileNameW(module: *mut c_void, buffer: *mut u16, size: u32) -> u32;
    fn LoadLibraryW(path: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    fn GetLastError() -> u32;
    fn CreateMutexW(attributes: *mut c_void, initial_owner: i32, name: *const u16) -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

type InitFn = unsafe extern "system" fn(*const larphook_core::abi::LarpHookApiV1) -> u32;
type ShutdownFn = unsafe extern "system" fn();

const PLUGIN_INIT: &[u8] = b"LarpHook_PluginInit\0";
const PLUGIN_SHUTDOWN: &[u8] = b"LarpHook_PluginShutdown\0";

/// A DLL opened for a native package. The module stays loaded until the
/// process exits: native hot unloading is not supported.
pub struct WinPlugin {
    init: Option<InitFn>,
    shutdown: Option<ShutdownFn>,
}

// SAFETY: the runtime keeps every plugin on its own thread; the pointers are
// process-lifetime module handles.
unsafe impl Send for WinPlugin {}

impl larphook_host::NativePlugin for WinPlugin {
    fn init(&mut self, api: &larphook_core::abi::LarpHookApiV1) -> Result<(), String> {
        let Some(init) = self.init else {
            return Err("plugin does not export LarpHook_PluginInit".to_owned());
        };
        // SAFETY: the export has this signature and the API pointer is valid
        // for the rest of the process.
        let code = unsafe { init(api as *const larphook_core::abi::LarpHookApiV1) };
        if code == 0 {
            Ok(())
        } else {
            Err(format!("LarpHook_PluginInit returned {code}"))
        }
    }

    fn shutdown(&mut self) {
        if let Some(shutdown) = self.shutdown {
            // SAFETY: the export has this signature and was resolved once.
            unsafe { shutdown() };
        }
    }
}

/// Windows loader for native packages.
pub struct WinPluginLoader;

impl larphook_host::NativePluginLoader for WinPluginLoader {
    fn open(&self, path: &Path) -> Result<Box<dyn larphook_host::NativePlugin>, String> {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: NUL-terminated UTF-16 path.
        let module = unsafe { LoadLibraryW(wide.as_ptr()) };
        if module.is_null() {
            // SAFETY: reading the thread's last error, no pointer involved.
            let code = unsafe { GetLastError() };
            return Err(format!("LoadLibraryW failed with Windows error {code}"));
        }
        // SAFETY: `module` is a live module handle and the names are NUL-terminated.
        let init = unsafe { GetProcAddress(module, PLUGIN_INIT.as_ptr()) };
        let shutdown = unsafe { GetProcAddress(module, PLUGIN_SHUTDOWN.as_ptr()) };
        // The module handle is not kept: the DLL is never unloaded, so dropping
        // the handle changes nothing.
        Ok(Box::new(WinPlugin {
            // SAFETY: GetProcAddress returns either null or the named export.
            init: (!init.is_null())
                .then(|| unsafe { std::mem::transmute::<*mut c_void, InitFn>(init) }),
            shutdown: (!shutdown.is_null())
                .then(|| unsafe { std::mem::transmute::<*mut c_void, ShutdownFn>(shutdown) }),
        }))
    }
}

/// Stop DLL_THREAD_ATTACH/DETACH calls for this module.
///
/// # Safety
/// `module` must be this DLL's own handle, as Windows passes it to `DllMain`.
pub unsafe fn disable_thread_library_calls(module: *mut c_void) {
    // SAFETY: the caller passes the handle Windows gave to DllMain.
    unsafe { DisableThreadLibraryCalls(module) };
}

/// Full path of the DLL for the module handle Windows gave to `DllMain`.
///
/// The path comes from the module itself, never from the current directory or
/// `argv[0]`. A path with spaces is kept as it is.
///
/// # Safety
/// `module` must be this DLL's live handle, or null.
pub unsafe fn module_path(module: *mut c_void) -> Option<PathBuf> {
    if module.is_null() {
        return None;
    }
    // SAFETY: the caller passes a live module handle.
    unsafe { module_file(module) }
}

/// The path of `module`, or of the process executable when `module` is null.
///
/// # Safety
/// `module` must be a live module handle, or null for the main executable.
unsafe fn module_file(module: *mut c_void) -> Option<PathBuf> {
    // 32,768 UTF-16 units covers the Windows long-path limit.
    let mut buffer = vec![0u16; 32768];
    // SAFETY: the buffer is valid for `buffer.len()` UTF-16 units.
    let len =
        unsafe { GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len >= buffer.len() {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&buffer[..len])))
}

/// Full path of the process executable that loaded this DLL, from
/// `GetModuleFileNameW(NULL, ...)`. The path is never guessed from the current
/// directory.
pub fn process_path() -> Option<PathBuf> {
    // SAFETY: null asks Windows for the main executable's path.
    unsafe { module_file(std::ptr::null_mut()) }
}

/// Claim the one runtime slot for `root` in this process.
///
/// A second copy of the DLL under the same Larp folder returns false and must
/// not start another runtime. The mutex handle stays open until the process
/// exits; Windows closes it then. If Windows cannot make the mutex, startup
/// continues rather than blocking the game.
pub fn claim_runtime_once(root: &Path) -> bool {
    let name = format!(
        "Local\\LarpHookRuntime-{}-{:016x}",
        std::process::id(),
        path_hash(root)
    );
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: `wide` is a live NUL-terminated UTF-16 string; null attributes
    // and a null security pointer are valid for CreateMutexW.
    let handle = unsafe { CreateMutexW(std::ptr::null_mut(), 0, wide.as_ptr()) };
    if handle.is_null() {
        return true;
    }
    // SAFETY: reads the thread's last error after CreateMutexW.
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if already {
        // SAFETY: `handle` is a valid handle from CreateMutexW.
        unsafe { CloseHandle(handle) };
        return false;
    }
    // Keep the handle open for the life of the process on purpose.
    true
}

/// Path text is folded to lower case because Windows paths ignore case.
fn path_hash(root: &Path) -> u64 {
    let text = std::fs::canonicalize(root)
        .unwrap_or_else(|_| root.to_path_buf())
        .to_string_lossy()
        .to_lowercase();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

// ---- Version resource

#[link(name = "version")]
unsafe extern "system" {
    fn GetFileVersionInfoSizeW(file: *const u16, handle: *mut u32) -> u32;
    fn GetFileVersionInfoW(file: *const u16, handle: u32, length: u32, data: *mut c_void) -> i32;
    fn VerQueryValueW(
        data: *const c_void,
        sub_block: *const u16,
        buffer: *mut *mut c_void,
        length: *mut u32,
    ) -> i32;
}

/// The version strings a file's version resource holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileVersions {
    pub file: Option<String>,
    pub product: Option<String>,
}

/// Read the version resource of `path`.
///
/// `None` when the file is missing, has no version resource, or is not a
/// Windows executable. This never panics: every Win32 call is checked.
pub fn file_versions(path: &Path) -> Option<FileVersions> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut handle = 0u32;
    // SAFETY: `wide` is NUL-terminated UTF-16 and `handle` is a valid out pointer.
    let size = unsafe { GetFileVersionInfoSizeW(wide.as_ptr(), &mut handle) };
    if size == 0 {
        return None;
    }
    let mut buffer = vec![0u8; size as usize];
    // SAFETY: the buffer holds `size` bytes, the size the first call reported.
    if unsafe { GetFileVersionInfoW(wide.as_ptr(), 0, size, buffer.as_mut_ptr().cast()) } == 0 {
        return None;
    }
    let data = buffer.as_ptr().cast::<c_void>();
    let file = string_value(data, "FileVersion");
    let product = string_value(data, "ProductVersion");
    if file.is_none() && product.is_none() {
        return None;
    }
    Some(FileVersions { file, product })
}

/// The version string a build carries: the file version, else the product
/// version. Trailing junk such as ` (WinBuild.160101.0800)` is removed.
pub fn release_string(path: &Path) -> Option<String> {
    let versions = file_versions(path)?;
    versions.file.or(versions.product)
}

fn string_value(data: *const c_void, key: &str) -> Option<String> {
    let translation: Vec<u16> = "\\VarFileInfo\\Translation"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut pointer: *mut c_void = std::ptr::null_mut();
    let mut length = 0u32;
    // SAFETY: `data` is the buffer from GetFileVersionInfoW.
    let (language, code_page) = unsafe {
        if VerQueryValueW(data, translation.as_ptr(), &mut pointer, &mut length) == 0
            || pointer.is_null()
            || length < 4
        {
            (0x0409u16, 0x04b0u16)
        } else {
            // SAFETY: the value holds two UTF-16 words, language then code page.
            let words = std::slice::from_raw_parts(pointer.cast::<u16>(), 2);
            (words[0], words[1])
        }
    };
    let block = format!("\\StringFileInfo\\{language:04x}{code_page:04x}\\{key}");
    let block: Vec<u16> = block.encode_utf16().chain(Some(0)).collect();
    let mut pointer: *mut c_void = std::ptr::null_mut();
    let mut length = 0u32;
    // SAFETY: `data` is the buffer from GetFileVersionInfoW.
    if unsafe { VerQueryValueW(data, block.as_ptr(), &mut pointer, &mut length) } == 0
        || pointer.is_null()
        || length == 0
    {
        return None;
    }
    // `length` counts UTF-16 units, including the terminator.
    // SAFETY: the value is `length` UTF-16 units in the version buffer.
    let units = unsafe { std::slice::from_raw_parts(pointer.cast::<u16>(), length as usize) };
    clean_version(&String::from_utf16_lossy(units))
}

/// Trim what Windows adds after the version, e.g. ` (WinBuild.160101.0800)`.
fn clean_version(text: &str) -> Option<String> {
    let text = text.trim_matches(|c: char| c.is_whitespace() || c == '\0');
    let cut = text
        .find(|c: char| c.is_whitespace() || c == '(')
        .unwrap_or(text.len());
    let text = text[..cut].trim_end_matches(['.', ',', ':', ';', ' ', '\0']);
    if text.is_empty() {
        return None;
    }
    Some(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str, bytes: &[u8]) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        (dir, path)
    }

    #[test]
    fn a_system_executable_reports_its_version() {
        let path = Path::new("C:\\Windows\\System32\\notepad.exe");
        if !path.is_file() {
            return;
        }
        let versions = file_versions(path).expect("notepad has a version resource");
        let release = release_string(path).expect("a release string");
        assert!(!release.is_empty());
        assert!(!release.contains(' '), "{release}");
        assert!(!release.contains('\0'), "{release}");
        if let Some(file) = &versions.file {
            assert_eq!(release, *file);
        }
        println!(
            "notepad file version {:?}, product version {:?}, release {release}",
            versions.file, versions.product
        );
    }

    #[test]
    fn a_file_without_a_version_resource_gives_none() {
        let (_dir, path) = temp_file("plain.exe", b"not a real executable");
        assert_eq!(file_versions(&path), None);
        assert_eq!(release_string(&path), None);
    }

    #[test]
    fn a_missing_file_gives_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.exe");
        assert_eq!(file_versions(&path), None);
        assert_eq!(release_string(&path), None);
    }

    #[test]
    fn a_file_that_is_not_an_executable_gives_none() {
        let (_dir, path) = temp_file("notes.txt", b"hello from a text file\n");
        assert_eq!(file_versions(&path), None);
        assert_eq!(release_string(&path), None);
    }

    #[test]
    fn junk_after_the_version_is_removed() {
        assert_eq!(
            clean_version("10.0.26100.9949 (WinBuild.160101.0800)\0").as_deref(),
            Some("10.0.26100.9949")
        );
        assert_eq!(clean_version("  \0\0").as_deref(), None);
        assert_eq!(clean_version("1.2.3.4\0").as_deref(), Some("1.2.3.4"));
    }
}
