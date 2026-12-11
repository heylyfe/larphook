//! Structured error codes. Every public API returns one of these codes so that
//! scripts and native plugins can react to a failure without parsing prose.

use std::fmt;

/// The stable set of LarpHook error codes.
///
/// The string form is part of the public contract: Lua sees it as `err.code`
/// and native plugins receive it in [`crate::error::LarpError`] messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ErrorCode {
    /// The operation exists but this build cannot provide it.
    Unsupported,
    /// A caller supplied a value that does not meet the documented contract.
    InvalidArgument,
    /// A handle is unknown, stale or belongs to another world.
    InvalidHandle,
    /// The operation needs a loaded world and there is none.
    WorldNotReady,
    /// The call came from a thread that does not own the game.
    WrongThread,
    /// A manifest, config or permission rule denies the request.
    PermissionDenied,
    /// A bounded queue is full; retry after the queue drains.
    QueueFull,
    /// A deadline passed before the operation completed.
    Timeout,
    /// The installed host build does not match the adapter.
    IncompatibleBuild,
    /// An unexpected failure inside the framework.
    InternalError,
    /// A path or package does not exist.
    NotFound,
    /// Filesystem or other I/O failure.
    Io,
    /// A manifest is malformed or fails validation.
    ManifestInvalid,
    /// Dependencies cannot be resolved.
    DependencyUnresolved,
    /// A configured limit was exceeded (memory, instructions, timers).
    LimitExceeded,
}

impl ErrorCode {
    /// Every code, in a fixed order. Used to recover a code from error text.
    pub const ALL: [ErrorCode; 15] = [
        Self::Unsupported,
        Self::InvalidArgument,
        Self::InvalidHandle,
        Self::WorldNotReady,
        Self::WrongThread,
        Self::PermissionDenied,
        Self::QueueFull,
        Self::Timeout,
        Self::IncompatibleBuild,
        Self::InternalError,
        Self::NotFound,
        Self::Io,
        Self::ManifestInvalid,
        Self::DependencyUnresolved,
        Self::LimitExceeded,
    ];

    /// The stable uppercase name used in logs and in Lua.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unsupported => "UNSUPPORTED",
            Self::InvalidArgument => "INVALID_ARGUMENT",
            Self::InvalidHandle => "INVALID_HANDLE",
            Self::WorldNotReady => "WORLD_NOT_READY",
            Self::WrongThread => "WRONG_THREAD",
            Self::PermissionDenied => "PERMISSION_DENIED",
            Self::QueueFull => "QUEUE_FULL",
            Self::Timeout => "TIMEOUT",
            Self::IncompatibleBuild => "INCOMPATIBLE_BUILD",
            Self::InternalError => "INTERNAL_ERROR",
            Self::NotFound => "NOT_FOUND",
            Self::Io => "IO",
            Self::ManifestInvalid => "MANIFEST_INVALID",
            Self::DependencyUnresolved => "DEPENDENCY_UNRESOLVED",
            Self::LimitExceeded => "LIMIT_EXCEEDED",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A framework error: a stable code plus a human-readable message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LarpError {
    pub code: ErrorCode,
    pub message: String,
}

impl LarpError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn unsupported(what: impl fmt::Display) -> Self {
        Self::new(
            ErrorCode::Unsupported,
            format!("{what} is not available on this build"),
        )
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidArgument, message)
    }

    pub fn io(context: impl fmt::Display) -> impl FnOnce(std::io::Error) -> Self {
        move |error| Self::new(ErrorCode::Io, format!("{context}: {error}"))
    }
}

impl fmt::Display for LarpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for LarpError {}

impl From<std::io::Error> for LarpError {
    fn from(error: std::io::Error) -> Self {
        Self::new(ErrorCode::Io, error.to_string())
    }
}

pub type LarpResult<T> = Result<T, LarpError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_stable_and_unique() {
        let codes = [
            ErrorCode::Unsupported,
            ErrorCode::InvalidArgument,
            ErrorCode::InvalidHandle,
            ErrorCode::WorldNotReady,
            ErrorCode::WrongThread,
            ErrorCode::PermissionDenied,
            ErrorCode::QueueFull,
            ErrorCode::Timeout,
            ErrorCode::IncompatibleBuild,
            ErrorCode::InternalError,
            ErrorCode::NotFound,
            ErrorCode::Io,
            ErrorCode::ManifestInvalid,
            ErrorCode::DependencyUnresolved,
            ErrorCode::LimitExceeded,
        ];
        let mut names: Vec<&str> = codes.iter().map(|c| c.as_str()).collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count);
        assert_eq!(ErrorCode::WrongThread.to_string(), "WRONG_THREAD");
    }

    #[test]
    fn display_has_code_and_message() {
        let error = LarpError::new(ErrorCode::QueueFull, "timer queue is full");
        assert_eq!(error.to_string(), "QUEUE_FULL: timer queue is full");
    }
}
