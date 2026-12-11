//! The versioned C ABI handed to native plugins.
//!
//! The structure is `#[repr(C)]` and mirrored by `sdk/include/larphook.h`.
//! It grows only by appending fields; `struct_size` lets an old plugin talk to
//! a new host and a new plugin detect an old host.

use std::ffi::{CStr, c_char};

/// Bumped only when an existing field changes meaning.
pub const LARPHOOK_API_VERSION: u32 = 1;

pub const LOG_ERROR: u32 = 0;
pub const LOG_WARN: u32 = 1;
pub const LOG_INFO: u32 = 2;
pub const LOG_DEBUG: u32 = 3;
pub const LOG_TRACE: u32 = 4;

/// Compiled into every native plugin and into the host.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LarpHookApiV1 {
    pub abi_version: u32,
    pub struct_size: u32,
    /// Write one line to the framework log. The string is UTF-8 and is not
    /// kept by the host after the call returns.
    pub log: Option<unsafe extern "C" fn(level: u32, message: *const c_char)>,
    /// 1 when the capability is available, 0 otherwise, including unknown names.
    pub has_capability: Option<unsafe extern "C" fn(name: *const c_char) -> u32>,
    /// Framework version as a static NUL-terminated string, valid for the
    /// lifetime of the process.
    pub version: Option<unsafe extern "C" fn() -> *const c_char>,
}

impl LarpHookApiV1 {
    pub fn new(
        log: unsafe extern "C" fn(u32, *const c_char),
        has_capability: unsafe extern "C" fn(*const c_char) -> u32,
        version: unsafe extern "C" fn() -> *const c_char,
    ) -> Self {
        Self {
            abi_version: LARPHOOK_API_VERSION,
            struct_size: std::mem::size_of::<Self>() as u32,
            log: Some(log),
            has_capability: Some(has_capability),
            version: Some(version),
        }
    }

    /// A plugin refuses to start when this returns false. The check is
    /// deliberately strict: an unknown ABI is never guessed at.
    pub fn is_compatible(&self) -> bool {
        self.abi_version == LARPHOOK_API_VERSION
            && self.struct_size as usize >= std::mem::size_of::<Self>()
            && self.log.is_some()
            && self.has_capability.is_some()
            && self.version.is_some()
    }

    /// Safe wrapper used by the framework itself and by tests.
    pub fn write_log(&self, level: u32, message: &CStr) {
        if let Some(log) = self.log {
            // SAFETY: `log` is a host function with this exact signature and
            // `message` is a valid NUL-terminated string for the call.
            unsafe { log(level, message.as_ptr()) };
        }
    }

    pub fn capability(&self, name: &CStr) -> bool {
        match self.has_capability {
            // SAFETY: `name` is a valid NUL-terminated string.
            Some(check) => unsafe { check(name.as_ptr()) == 1 },
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::sync::atomic::{AtomicU32, Ordering};

    static LAST_LEVEL: AtomicU32 = AtomicU32::new(u32::MAX);

    unsafe extern "C" fn test_log(level: u32, _message: *const c_char) {
        LAST_LEVEL.store(level, Ordering::SeqCst);
    }

    unsafe extern "C" fn test_capability(_name: *const c_char) -> u32 {
        1
    }

    unsafe extern "C" fn test_version() -> *const c_char {
        c"0.2.0".as_ptr()
    }

    #[test]
    fn layout_is_pinned_for_the_c_header() {
        assert_eq!(std::mem::size_of::<LarpHookApiV1>(), 32);
        assert_eq!(std::mem::offset_of!(LarpHookApiV1, abi_version), 0);
        assert_eq!(std::mem::offset_of!(LarpHookApiV1, struct_size), 4);
        assert_eq!(std::mem::offset_of!(LarpHookApiV1, log), 8);
        assert_eq!(std::mem::offset_of!(LarpHookApiV1, has_capability), 16);
        assert_eq!(std::mem::offset_of!(LarpHookApiV1, version), 24);
    }

    #[test]
    fn a_current_host_is_accepted() {
        let api = LarpHookApiV1::new(test_log, test_capability, test_version);
        assert!(api.is_compatible());
        assert_eq!(
            api.struct_size as usize,
            std::mem::size_of::<LarpHookApiV1>()
        );
    }

    #[test]
    fn a_future_or_past_abi_is_refused() {
        let mut api = LarpHookApiV1::new(test_log, test_capability, test_version);
        api.abi_version = 2;
        assert!(!api.is_compatible());
        let mut api = LarpHookApiV1::new(test_log, test_capability, test_version);
        api.struct_size = 8;
        assert!(!api.is_compatible());
        let mut api = LarpHookApiV1::new(test_log, test_capability, test_version);
        api.log = None;
        assert!(!api.is_compatible());
    }

    #[test]
    fn the_wrappers_call_through() {
        let api = LarpHookApiV1::new(test_log, test_capability, test_version);
        api.write_log(LOG_WARN, &CString::new("hello").unwrap());
        assert_eq!(LAST_LEVEL.load(Ordering::SeqCst), LOG_WARN);
        assert!(api.capability(&CString::new("lua").unwrap()));
    }
}
