//! Mod packages: `mod.toml` manifests, deterministic dependency resolution,
//! validated `.larpmod` (ZIP) installation, and ed25519 package signing.

pub mod archive;
pub mod manifest;
pub mod resolver;
pub mod sign;

pub use archive::{ArchiveLimits, InstallOutcome, Installer};
pub use manifest::{ModManifest, ModType, Permissions};
pub use resolver::{Candidate, Rejection, Resolution, resolve};
pub use sign::{
    FileHash, PublicKeyFile, SignatureBlock, SignatureDecision, SignatureState, SigningKey,
    TrustStore, TrustedKey, VerifyingKey, apply_policy, sign_archive, sign_folder, verify_archive,
    verify_folder, verify_path,
};
