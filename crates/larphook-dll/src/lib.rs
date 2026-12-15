//! `larphook.dll`: the native mod that LarpCity's `mods\` loader picks up.
//!
//! `DllMain` stays minimal. It disables thread notifications and starts the
//! runtime on its own thread, because the loader lock is held during attach.
//! Nothing else happens here. See `docs/UPSTREAM_ANALYSIS.md` for the verified
//! loader behaviour this relies on.

#![allow(non_snake_case)] // The DLL exports DllMain and LarpHook_GetAPI.

#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(windows)]
static STARTED: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
mod windows_impl {
    use super::*;
    use larphook_core::logging::LogLevel;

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
        // A panic in the init thread must not end the game process. The
        // runtime catches errors and writes them to the log; this catches a
        // panic that escaped before the logger existed.
        let outcome = std::panic::catch_unwind(|| {
            // SAFETY: `DllMain` is inside this DLL, so its address is valid.
            let Some(dll) = (unsafe { larphook_win::module_path_of(DllMain as *const c_void) })
            else {
                return;
            };
            larphook_runtime::start_from_dll(&dll);
        });
        if outcome.is_err()
            && let Some(logger) = larphook_core::logging::global()
        {
            logger.log(
                LogLevel::Error,
                "core",
                None,
                None,
                "the startup thread panicked; the game keeps running",
            );
            logger.flush();
        }
    }
}

/// The C ABI for native plugins. A plugin finds this export with
/// `GetModuleHandleW(L"larphook.dll")` and `GetProcAddress`, then checks
/// `abi_version` and `struct_size` before it calls anything.
#[unsafe(no_mangle)]
pub extern "system" fn LarpHook_GetAPI() -> *const larphook_core::abi::LarpHookApiV1 {
    larphook_runtime::api()
}

#[cfg(all(test, windows))]
mod tests {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    unsafe extern "system" {
        fn LoadLibraryW(path: *const u16) -> *mut c_void;
    }

    /// The built loader DLL: `LARPHOOK_TEST_DLL` when set, else the debug
    /// build beside the test executable.
    fn dll_path() -> PathBuf {
        if let Some(path) = std::env::var_os("LARPHOOK_TEST_DLL") {
            return PathBuf::from(path);
        }
        let exe = std::env::current_exe().expect("test executable path");
        exe.parent()
            .and_then(Path::parent)
            .expect("target/<profile> folder")
            .join("larphook.dll")
    }

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap().flatten() {
            let target = to.join(entry.file_name());
            if entry.path().is_dir() {
                copy_dir(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    /// Load the real DLL with `LoadLibraryW`, as LarpCity's `mods\` loader
    /// does. `DllMain` must start the runtime, discover the package in the
    /// normal `mods\LarpHook\packages` folder, load it, deliver
    /// `framework.ready` and tick its timer, with no callbacks from the host.
    #[test]
    fn the_dll_starts_the_runtime_and_loads_a_package_when_loaded() {
        let dll = dll_path();
        assert!(
            dll.is_file(),
            "larphook.dll is missing at {}: run `cargo build -p larphook-dll` or set LARPHOOK_TEST_DLL",
            dll.display()
        );

        // The DLL maps its root from its own path: <root>\mods\larphook.dll.
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        std::fs::create_dir_all(root.join("mods/LarpHook/packages")).unwrap();
        std::fs::create_dir_all(root.join("mods/LarpHook/data")).unwrap();
        std::fs::create_dir_all(root.join("mods/LarpHook/logs")).unwrap();
        std::fs::create_dir_all(root.join("mods/LarpHook/cache")).unwrap();
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::write(root.join("bin/larp.exe"), b"not a real game").unwrap();
        let installed = root.join("mods/larphook.dll");
        std::fs::copy(&dll, &installed).unwrap();
        copy_dir(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/event-loop"),
            &root.join("mods/LarpHook/packages/sample.event-loop"),
        );
        std::fs::write(
            root.join("mods/LarpHook/config.toml"),
            "schema_version = 1\n",
        )
        .unwrap();

        let wide: Vec<u16> = installed.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: `wide` is a live NUL-terminated UTF-16 path.
        let module = unsafe { LoadLibraryW(wide.as_ptr()) };
        assert!(
            !module.is_null(),
            "LoadLibraryW failed for {}",
            installed.display()
        );

        let log_path = root.join("mods/LarpHook/logs/larphook.log");
        let wanted = [
            "[packages] [sample.event-loop] loaded",
            "event loop ready in",
            "loop tick 1",
        ];
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let log = std::fs::read_to_string(&log_path).unwrap_or_default();
            if wanted.iter().all(|needle| log.contains(needle)) {
                assert!(log.contains("LarpHook"), "{log}");
                assert!(log.contains("no compatibility.toml"), "{log}");
                break;
            }
            if Instant::now() >= deadline {
                panic!(
                    "the DLL did not start and load the package within 20 s. Log from {}:\n{log}",
                    log_path.display()
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // The DLL stays mapped and its runtime thread keeps running until the
        // process exits, as in the game. Keep the folder so the mapped DLL can
        // be deleted by the OS later instead of failing on drop.
        let _ = temp.keep();
    }
}
