//! World reads: the player and named world values a mod may read.
//!
//! No game read hook exists yet, so the loader ships [`NullWorld`], which
//! refuses both reads with `UNSUPPORTED`. A stand-in host can answer instead,
//! and a mod must handle the `nil, reason` form, because the game is not
//! required to answer either.

use larphook_core::error::{ErrorCode, LarpError, LarpResult};

/// The player, as a mod may read it. A copy of values, never a pointer into
/// game memory.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerView {
    pub position: [f32; 3],
    pub heading: f32,
}

/// Longest name `Larp.World.get` accepts, in bytes.
pub const MAX_VALUE_NAME_BYTES: usize = 64;

/// The read side of the game state a mod may see.
pub trait WorldHost: Send + Sync {
    /// Where the player is and which way they face.
    fn player(&self) -> LarpResult<PlayerView>;
    /// A named world value, such as the weather. The host decides which names
    /// exist.
    fn value(&self, name: &str) -> LarpResult<String>;
}

/// A host that has no world. Every read is refused with `UNSUPPORTED`, so a
/// mod sees the same answer before and after a game read hook exists.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullWorld;

impl NullWorld {
    pub fn new() -> Self {
        Self
    }
}

impl WorldHost for NullWorld {
    fn player(&self) -> LarpResult<PlayerView> {
        Err(LarpError::new(
            ErrorCode::Unsupported,
            "there is no game read hook: the player cannot be read yet",
        ))
    }

    fn value(&self, name: &str) -> LarpResult<String> {
        Err(LarpError::new(
            ErrorCode::Unsupported,
            format!("there is no game read hook: the world value {name} cannot be read yet"),
        ))
    }
}

/// Refuse a value name a host must not receive.
pub fn check_value_name(name: &str) -> LarpResult<()> {
    if name.is_empty() || name.len() > MAX_VALUE_NAME_BYTES {
        return Err(LarpError::invalid(format!(
            "a world value name must be 1 to {MAX_VALUE_NAME_BYTES} bytes"
        )));
    }
    if !name
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-'))
    {
        return Err(LarpError::invalid(
            "a world value name may hold letters, digits, dots, dashes and underscores",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_null_world_refuses_both_reads() {
        let world = NullWorld::new();
        assert_eq!(world.player().unwrap_err().code, ErrorCode::Unsupported);
        assert_eq!(
            world.value("weather").unwrap_err().code,
            ErrorCode::Unsupported
        );
    }

    #[test]
    fn a_value_name_is_checked() {
        assert!(check_value_name("weather").is_ok());
        assert!(check_value_name("time.of-day").is_ok());
        for bad in ["", "a b", "weather!", &"x".repeat(MAX_VALUE_NAME_BYTES + 1)] {
            assert!(check_value_name(bad).is_err(), "{bad:?} must be refused");
        }
    }
}
