//! Windows-specific glue for LarpHook.
//!
//! Only Win32 calls declared directly against `kernel32` are used, so the crate
//! links with the MSVC toolchain and needs no external bindings. The code that
//! must not run under the loader lock lives in the runtime, not here.

#![cfg(windows)]

use std::ffi::c_void;
use std::path::{Path, PathBuf};

const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x2;
const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x4;

unsafe extern "system" {
    fn DisableThreadLibraryCalls(module: *mut c_void) -> i32;
    fn GetModuleHandleExW(flags: u32, address: *const c_void, module: *mut *mut c_void) -> i32;
    fn GetModuleFileNameW(module: *mut c_void, buffer: *mut u16, size: u32) -> u32;
    fn LoadLibraryW(path: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    fn GetLastError() -> u32;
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

/// Full path of the DLL that contains `address`.
///
/// # Safety
/// `address` must point at code or data inside this process.
pub unsafe fn module_path_of(address: *const c_void) -> Option<PathBuf> {
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let mut module: *mut c_void = std::ptr::null_mut();
    // SAFETY: `address` is in this module; `module` receives its handle.
    if unsafe { GetModuleHandleExW(flags, address, &mut module) } == 0 {
        return None;
    }
    unsafe { module_file(module) }
}

/// The path of `module`; null means the process's own executable.
///
/// # Safety
/// `module` must be a live module handle or null.
unsafe fn module_file(module: *mut c_void) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 1024];
    // SAFETY: the buffer is valid for `buffer.len()` UTF-16 units.
    let len =
        unsafe { GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len >= buffer.len() {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&buffer[..len])))
}
