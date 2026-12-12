//! Input backend. A mod reads a held key with `Larp.Input.isDown` and the
//! mouse with `Larp.Input.mouse`. No input hook exists yet, so the loader ships
//! [`NullInput`], which refuses every read with `UNSUPPORTED`. The command-line
//! mock feeds a script of key and mouse lines and answers the same calls.

use larphook_core::error::{ErrorCode, LarpError, LarpResult};

/// Longest key name a mod may ask about.
pub const MAX_KEY_BYTES: usize = 32;

/// The input side of the host.
pub trait InputHost: Send + Sync {
    /// Whether `name` is held down now. Names look like `w`, `space` and
    /// `mouse.left`.
    fn is_down(&self, name: &str) -> LarpResult<bool>;
    /// The mouse position, in screen points.
    fn mouse(&self) -> LarpResult<(f32, f32)>;
}

/// Refuse a key name a host must not receive. Every backend calls this first,
/// so a mod sees the same error with the real host and with a stand-in.
pub fn check_key(name: &str) -> LarpResult<()> {
    if name.is_empty() {
        return Err(LarpError::invalid("key name must not be empty"));
    }
    if name.len() > MAX_KEY_BYTES {
        return Err(LarpError::new(
            ErrorCode::LimitExceeded,
            format!("key name must be 1 to {MAX_KEY_BYTES} bytes"),
        ));
    }
    if let Some(bad) = name.chars().find(|ch| {
        !(ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '.' | '_' | '-'))
    }) {
        return Err(LarpError::invalid(format!(
            "key name must be lowercase letters, digits, dots, dashes or underscores, not {bad:?}"
        )));
    }
    Ok(())
}

fn no_hook() -> LarpError {
    LarpError::new(
        ErrorCode::Unsupported,
        "there is no input hook: no key or mouse state can be read yet",
    )
}

/// A backend that reads nothing. Every well-formed call is refused with
/// `UNSUPPORTED`, because no input hook exists.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullInput;

impl NullInput {
    pub fn new() -> Self {
        Self
    }
}

impl InputHost for NullInput {
    fn is_down(&self, name: &str) -> LarpResult<bool> {
        check_key(name)?;
        Err(no_hook())
    }

    fn mouse(&self) -> LarpResult<(f32, f32)> {
        Err(no_hook())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_null_backend_refuses_every_well_formed_read() {
        let input = NullInput::new();
        assert_eq!(input.is_down("w").unwrap_err().code, ErrorCode::Unsupported);
        assert_eq!(input.mouse().unwrap_err().code, ErrorCode::Unsupported);
    }

    #[test]
    fn bad_key_names_are_refused_before_the_hook_is_asked() {
        for name in [
            String::new(),
            "W".to_owned(),
            "w!".to_owned(),
            "x".repeat(33),
        ] {
            assert!(check_key(&name).is_err(), "{name:?} passed");
        }
        for name in ["w", "space", "mouse.left", "f1", "arrow_up", "numpad-1"] {
            assert!(check_key(name).is_ok(), "{name:?} failed");
        }
    }
}
