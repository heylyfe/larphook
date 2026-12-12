//! Shared primitives for LarpHook: errors, configuration, logging, capabilities,
//! lifecycle states and installation paths.
//!
//! This crate has no game dependency. Everything here is verified by unit tests
//! and compiles on every platform, which lets the framework be built and tested
//! without a LarpCity installation.

pub mod abi;
pub mod buildinfo;
pub mod capabilities;
pub mod config;
pub mod error;
pub mod lifecycle;
pub mod logging;
pub mod paths;
pub mod text;

pub use capabilities::CapabilitySet;
pub use config::Config;
pub use error::{ErrorCode, LarpError, LarpResult};
pub use lifecycle::LifecycleState;
pub use logging::{LogLevel, Logger};
pub use paths::Layout;
