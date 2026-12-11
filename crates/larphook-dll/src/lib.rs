//! `LarpHook.dll`: the native mod that LarpCity's `mods\` loader picks up.
//!
//! `DllMain` stays minimal. It disables thread notifications and starts the
//! runtime on its own thread, because the loader lock is held during attach.
//! Nothing else happens here. See `docs/UPSTREAM_ANALYSIS.md` for the verified
//! loader behaviour this relies on.

#![allow(non_snake_case)] // The crate name is the DLL file name: LarpHook.dll.

#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(windows)]
static STARTED: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
mod windows_impl {
    use super::*;

    const DLL_PROCESS_ATTACH: u32 = 1;
    const DLL_PROCESS_DETACH: u32 = 0;

    #[unsafe(no_mangle)]
    pub extern "system" fn DllMain(
        module: *mut c_void,
        reason: u32,
        _reserved: *mut c_void,
    ) -> i32 {
        match reason {
            DLL_PROCESS_ATTACH => {
                // SAFETY: `module` is this DLL's own handle on attach.
                unsafe { larphook_win::disable_thread_library_calls(module) };
                let _ = std::thread::Builder::new()
                    .name("larphook-init".into())
                    .spawn(start);
            }
            DLL_PROCESS_DETACH => {
                // Under the loader lock: only an atomic store is allowed here.
                larphook_runtime::signal_shutdown();
            }
            _ => {}
        }
        1
    }

    fn start() {
        if STARTED.swap(true, Ordering::SeqCst) {
            return;
        }
        // SAFETY: `DllMain` is inside this DLL, so its address is valid.
        let Some(dll) = (unsafe { larphook_win::module_path_of(DllMain as *const c_void) }) else {
            return;
        };
        larphook_runtime::start_from_dll(&dll);
    }
}

/// The C ABI for native plugins. A plugin finds this export with
/// `GetModuleHandleW(L"LarpHook.dll")` and `GetProcAddress`, then checks
/// `abi_version` and `struct_size` before it calls anything.
#[unsafe(no_mangle)]
pub extern "system" fn LarpHook_GetAPI() -> *const larphook_core::abi::LarpHookApiV1 {
    larphook_runtime::api()
}
