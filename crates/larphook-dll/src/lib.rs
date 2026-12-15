//! `larphook.dll`: the native mod that LarpCity's `mods\\` loader picks up.
//!
//! `DllMain` stays minimal. It disables thread notifications, takes the
//! module handle Windows passes, and starts the runtime on its own thread,
//! because the loader lock is held during attach. The path of the DLL comes
//! from that module handle, never from the working directory or `argv[0]`.
//! Nothing else happens here. See `docs/UPSTREAM_ANALYSIS.md` for the verified
//! loader behaviour this relies on.

#![allow(non_snake_case)] // The DLL exports DllMain and LarpHook_GetAPI.

/// Startup failures that happen before the runtime or its logger exists.
#[cfg(any(windows, test))]
mod failure {
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::path::Path;

    pub(crate) const STARTUP_THREAD_FAILED: &str =
        "dll: startup thread could not be created; the mod is not running";
    pub(crate) const DLL_PATH_NOT_FOUND: &str =
        "dll: could not find this DLL's path; the mod is not running";

    /// One log line in the same format as the loader uses.
    pub(crate) fn line(message: &str) -> String {
        format!(
            "[{}] [ERROR] [core] {message}\n",
            larphook_core::logging::timestamp(std::time::SystemTime::now())
        )
    }

    /// Append one failure line to the log file without the logger lock.
    /// Errors are ignored and a panic is caught, because DllMain may be under
    /// the loader lock.
    pub(crate) fn append_to_file(path: &Path, message: &str) -> bool {
        std::panic::catch_unwind(|| {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) else {
                return false;
            };
            let text = line(message);
            file.write_all(text.as_bytes()).is_ok() && file.flush().is_ok()
        })
        .unwrap_or(false)
    }

    /// Report a failure. Use the live logger when it exists, else append to
    /// the known log path. Returns false when both are unavailable, so the
    /// caller can fall back to debug output.
    pub(crate) fn report(message: &str, log_path: Option<&Path>) -> bool {
        if let Some(logger) = larphook_core::logging::global() {
            let written = logger.log(
                larphook_core::logging::LogLevel::Error,
                "core",
                None,
                None,
                message,
            );
            logger.flush();
            if written {
                return true;
            }
        }
        log_path.is_some_and(|path| append_to_file(path, message))
    }
}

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
    use std::path::Path;

    const DLL_PROCESS_ATTACH: u32 = 1;
    const DLL_PROCESS_DETACH: u32 = 0;

    unsafe extern "system" {
        fn OutputDebugStringW(text: *const u16);
    }

    /// Write the failure line to the Windows debug output. Used only when the
    /// logger and the log file cannot be used.
    fn output_debug_string(message: &str) {
        let _ = std::panic::catch_unwind(|| {
            let wide: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
            // SAFETY: `wide` is a live NUL-terminated UTF-16 string.
            unsafe { OutputDebugStringW(wide.as_ptr()) };
        });
    }

    /// Log a startup failure without letting an error or a panic escape.
    fn report_failure(message: &str, log_path: Option<&Path>) {
        let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            failure::report(message, log_path)
        }))
        .unwrap_or(false);
        if !handled {
            output_debug_string(message);
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn DllMain(module: *mut c_void, reason: u32, reserved: *mut c_void) -> i32 {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            match reason {
                DLL_PROCESS_ATTACH => {
                    // SAFETY: `module` is this DLL's own handle on attach.
                    unsafe { larphook_win::disable_thread_library_calls(module) };
                    // A failed spawn or a second attach must not fail the game's
                    // load of the DLL. DllMain always returns TRUE.
                    if !STARTED.swap(true, Ordering::SeqCst) {
                        let module_bits = module as usize;
                        let spawned = std::thread::Builder::new()
                            .name("larphook-init".into())
                            .spawn(move || start(module_bits));
                        if spawned.is_err() {
                            STARTED.store(false, Ordering::SeqCst);
                            // SAFETY: `module` is this DLL's own handle on attach.
                            let log_path = unsafe { larphook_win::module_path(module) }
                                .and_then(|dll| larphook_core::paths::Layout::from_dll(&dll).ok())
                                .map(|layout| layout.log_path());
                            report_failure(failure::STARTUP_THREAD_FAILED, log_path.as_deref());
                        }
                    }
                }
                DLL_PROCESS_DETACH => {
                    // Under the loader lock: this sets the stop flag, and on process
                    // termination appends the last log line with every error ignored.
                    larphook_runtime::process_detach(!reserved.is_null());
                }
                _ => {}
            }
        }));
        1
    }

    fn start(module: usize) {
        // A panic in the init thread must not end the game process. The
        // runtime catches errors and writes them to the log; this catches a
        // panic that escaped before the logger existed.
        let outcome = std::panic::catch_unwind(|| {
            // SAFETY: `module` is the handle Windows passed to DllMain, and
            // the module stays loaded for the life of the process.
            let Some(dll) = (unsafe { larphook_win::module_path(module as *mut c_void) }) else {
                report_failure(failure::DLL_PATH_NOT_FOUND, None);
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

#[cfg(test)]
mod failure_tests {
    use super::failure;

    #[test]
    fn failure_messages_say_what_failed_and_that_the_mod_is_not_running() {
        assert_eq!(
            failure::STARTUP_THREAD_FAILED,
            "dll: startup thread could not be created; the mod is not running"
        );
        assert_eq!(
            failure::DLL_PATH_NOT_FOUND,
            "dll: could not find this DLL's path; the mod is not running"
        );
    }

    #[test]
    fn a_failure_writes_one_line_directly_to_the_loader_log() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mods/LarpHook/logs/larphook.log");
        assert!(failure::append_to_file(
            &path,
            failure::STARTUP_THREAD_FAILED
        ));
        assert!(failure::append_to_file(&path, failure::DLL_PATH_NOT_FOUND));
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(
            lines[0].contains(
                "] [ERROR] [core] dll: startup thread could not be created; the mod is not running"
            ),
            "{text}"
        );
        assert!(
            lines[1].contains(
                "] [ERROR] [core] dll: could not find this DLL's path; the mod is not running"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_blocked_log_path_returns_false_without_panicking() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!failure::append_to_file(
            dir.path(),
            failure::STARTUP_THREAD_FAILED
        ));
    }

    #[cfg(not(windows))]
    #[test]
    fn the_failure_branch_writes_to_the_file_or_asks_for_debug_output() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mods/LarpHook/logs/larphook.log");
        assert!(failure::report(failure::STARTUP_THREAD_FAILED, Some(&path)));
        assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 1);
        assert!(!failure::report(failure::DLL_PATH_NOT_FOUND, None));
        assert!(!failure::report(
            failure::STARTUP_THREAD_FAILED,
            Some(dir.path())
        ));
    }
}

#[cfg(all(test, windows))]
mod tests {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::{Mutex, MutexGuard};
    use std::time::{Duration, Instant};

    unsafe extern "system" {
        fn LoadLibraryW(path: *const u16) -> *mut c_void;
    }

    /// Tests share one process and one working directory, so they run one at a
    /// time. Each test keeps its own temp folder, and its own DLL copy.
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn serial() -> MutexGuard<'static, ()> {
        TEST_LOCK.lock().unwrap_or_else(|error| error.into_inner())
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

    /// Build a fake `Larp` folder with the DLL in `mods\\larphook.dll`, the
    /// sample package, and all normal folders.
    fn prepare_root(root: &Path) -> PathBuf {
        let dll = dll_path();
        assert!(
            dll.is_file(),
            "larphook.dll is missing at {}: run `cargo build -p larphook-dll` or set LARPHOOK_TEST_DLL",
            dll.display()
        );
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
        installed
    }

    fn load_dll(path: &Path) -> *mut c_void {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: `wide` is a live NUL-terminated UTF-16 path.
        let module = unsafe { LoadLibraryW(wide.as_ptr()) };
        assert!(
            !module.is_null(),
            "LoadLibraryW failed for {}",
            path.display()
        );
        module
    }

    fn wait_for_file(path: &Path, wanted: &[&str]) -> String {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let text = std::fs::read_to_string(path).unwrap_or_default();
            if wanted.iter().all(|needle| text.contains(needle)) {
                return text;
            }
            if Instant::now() >= deadline {
                panic!(
                    "the file {} did not contain all wanted lines within 20 s. Content:\n{text}",
                    path.display()
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    struct CwdGuard {
        previous: PathBuf,
    }

    impl CwdGuard {
        fn change_to(folder: &Path) -> Self {
            let previous = std::env::current_dir().expect("current directory");
            std::fs::create_dir_all(folder).unwrap();
            std::env::set_current_dir(folder).expect("set temporary working directory");
            Self { previous }
        }
    }

    impl Drop for CwdGuard {
        fn drop(&mut self) {
            let _ = std::env::set_current_dir(&self.previous);
        }
    }

    /// Load the real DLL with `LoadLibraryW`, as LarpCity's `mods\\` loader
    /// does. `DllMain` must start the runtime, discover the package in the
    /// normal `mods\\LarpHook\\packages` folder, load it, deliver
    /// `framework.ready` and tick its timer, with no callbacks from the host.
    #[test]
    fn the_dll_starts_the_runtime_and_loads_a_package_when_loaded() {
        let _lock = serial();
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Larp");
        let installed = prepare_root(&root);
        let _module = load_dll(&installed);

        let log_path = root.join("mods/LarpHook/logs/larphook.log");
        let log = wait_for_file(
            &log_path,
            &[
                "[packages] [sample.event-loop] loaded",
                "event loop ready in",
                "loop tick 1",
            ],
        );
        assert!(log.contains("LarpHook"), "{log}");
        assert!(log.contains("no compatibility.toml"), "{log}");
        let first = log.lines().next().unwrap_or_default();
        assert!(first.contains("[loader] loaded: "), "{first}");
        let load = larphook_core::logging::parse_loader_loaded(first).expect("proof line facts");
        assert_eq!(load.version, env!("CARGO_PKG_VERSION"));
        let comparable = |path: &str| {
            path.replace('/', std::path::MAIN_SEPARATOR_STR)
                .to_ascii_lowercase()
        };
        assert_eq!(
            comparable(&load.dll),
            comparable(&installed.display().to_string()),
            "the loaded line must name the full DLL path"
        );
        let process = std::env::current_exe().expect("test executable path");
        assert_eq!(
            comparable(&load.process),
            comparable(&process.display().to_string()),
            "the loaded line must name the full process path"
        );
        assert!(
            load.time.contains('T') && load.time.ends_with('Z'),
            "the loaded line must carry a timestamp: {}",
            load.time
        );
        // The DLL stays mapped and its runtime thread keeps running until the
        // process exits, as in the game. Keep the folder so the mapped DLL can
        // be deleted by the OS later instead of failing on drop.
        let _ = temp.keep();
    }

    /// The game can start from a launcher with a different working directory,
    /// and both folders can have spaces in their names. The log must appear
    /// beside the DLL, not in the working directory.
    #[test]
    fn the_dll_finds_its_own_folder_when_the_working_directory_is_elsewhere() {
        let _lock = serial();
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Larp Game Folder");
        let installed = prepare_root(&root);
        let workdir = temp.path().join("Some Other Working Folder");
        {
            let _cwd = CwdGuard::change_to(&workdir);
            let _module = load_dll(&installed);
            let log_path = root.join("mods/LarpHook/logs/larphook.log");
            let log = wait_for_file(
                &log_path,
                &[
                    "[packages] [sample.event-loop] loaded",
                    "event loop ready in",
                    "loop tick 1",
                ],
            );
            assert!(log.contains("LarpHook"), "{log}");
            assert!(
                !workdir.join("mods/LarpHook/logs/larphook.log").exists(),
                "the log must not be written in the working directory"
            );
            assert_eq!(
                std::fs::read_dir(&workdir).unwrap().count(),
                0,
                "the DLL must not write in the working directory"
            );
        }
        let _ = temp.keep();
    }

    /// LarpCity can load both `Larp\\mods\\larphook.dll` and
    /// `Larp\\bin\\mods\\larphook.dll`. Both copies map to the same LarpHook
    /// folder, and the runtime must start only once.
    #[test]
    fn two_copies_of_the_dll_start_the_runtime_only_once() {
        let _lock = serial();
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Larp Two Copies");
        let mods_dll = prepare_root(&root);
        std::fs::create_dir_all(root.join("bin/mods")).unwrap();
        let bin_dll = root.join("bin/mods/larphook.dll");
        std::fs::copy(&mods_dll, &bin_dll).unwrap();

        let _first = load_dll(&mods_dll);
        let _second = load_dll(&bin_dll);

        let log_path = root.join("mods/LarpHook/logs/larphook.log");
        let log = wait_for_file(
            &log_path,
            &["[packages] [sample.event-loop] loaded", "loop tick 1"],
        );
        std::thread::sleep(Duration::from_millis(600));
        let log = std::fs::read_to_string(&log_path).unwrap_or(log);
        assert_eq!(
            log.matches("[packages] [sample.event-loop] loaded").count(),
            1,
            "the package was loaded more than once:\n{log}"
        );
        assert_eq!(
            log.matches(" starting in ").count(),
            1,
            "the runtime started more than once:\n{log}"
        );
        assert!(
            !root.join("bin/mods/LarpHook").exists(),
            "the DLL in bin\\mods must use Larp\\mods\\LarpHook"
        );
        let _ = temp.keep();
    }

    /// A blocked log and cache folder must not stop the DLL from loading or
    /// stop packages from loading. No file may appear outside the mods folder.
    #[test]
    fn the_dll_still_loads_when_logs_cannot_be_written() {
        let _lock = serial();
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Larp Read Only");
        let installed = prepare_root(&root);
        let lh = root.join("mods/LarpHook");
        std::fs::remove_dir_all(lh.join("logs")).unwrap();
        std::fs::write(lh.join("logs"), b"not a folder").unwrap();
        std::fs::remove_dir_all(lh.join("cache")).unwrap();
        std::fs::write(lh.join("cache"), b"not a folder").unwrap();

        let _module = load_dll(&installed);
        let session_path = lh.join("data/session.json");
        let session = wait_for_file(
            &session_path,
            &["sample.event-loop", "\"stage\": \"running\""],
        );
        assert!(session.contains("loaded_mods"), "{session}");
        assert!(!lh.join("logs/larphook.log").exists());
        assert!(!root.join("LarpHook").exists());
        assert!(!root.join("bin/mods").exists());
        let _ = temp.keep();
    }

    /// Helper run in a child test process: load the DLL, wait for the log,
    /// then return so the child process exits and Windows sends
    /// `DLL_PROCESS_DETACH` to the loader.
    #[test]
    fn child_exit_after_loading_dll() {
        let Some(root) = std::env::var_os("LARPHOOK_EXIT_TEST_ROOT") else {
            return;
        };
        let root = PathBuf::from(root);
        let installed = root.join("mods/larphook.dll");
        let _module = load_dll(&installed);
        let log_path = root.join("mods/LarpHook/logs/larphook.log");
        let _ = wait_for_file(&log_path, &["loop tick 1"]);
    }

    /// The first line of a run says `loaded` with the facts, and process exit
    /// appends `shutdown` as the last line when the loader sees it safely.
    #[test]
    fn the_log_starts_with_loaded_and_ends_with_shutdown_on_process_exit() {
        let _lock = serial();
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Larp Exit Test");
        prepare_root(&root);
        let exe = std::env::current_exe().expect("test executable path");
        let status = Command::new(&exe)
            .arg("--exact")
            .arg("tests::child_exit_after_loading_dll")
            .arg("--nocapture")
            .env("LARPHOOK_EXIT_TEST_ROOT", &root)
            .status()
            .expect("the child test process runs");
        assert!(status.success(), "the child test process failed: {status}");

        let log_path = root.join("mods/LarpHook/logs/larphook.log");
        let log = std::fs::read_to_string(&log_path).expect("the log exists after exit");
        let lines: Vec<&str> = log.lines().filter(|line| !line.trim().is_empty()).collect();
        assert!(lines.len() >= 3, "the log is too short:\n{log}");
        assert!(lines[0].contains("[loader] loaded: "), "{log}");
        assert!(
            lines.last().is_some_and(|line| line.ends_with("shutdown")),
            "the log must end with shutdown:\n{log}"
        );
    }
}
