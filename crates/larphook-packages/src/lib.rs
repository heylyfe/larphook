//! Mod packages: `mod.toml` manifests, deterministic dependency resolution and
//! validated `.larpmod` (ZIP) installation.

pub mod archive;
pub mod manifest;
pub mod resolver;

pub use archive::{ArchiveLimits, InstallOutcome, Installer};
pub use manifest::{ModManifest, ModType, Permissions};
pub use resolver::{Candidate, Rejection, Resolution, resolve};
