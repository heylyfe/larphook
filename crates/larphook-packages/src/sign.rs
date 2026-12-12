//! Ed25519 package signing and the local trust store.
//!
//! A `.larpmod` archive can carry a `signature.toml` block. The block lists the
//! SHA-256 hash of every shipped file, and the ed25519 signature covers that
//! list. A changed file, an added file or a missing file therefore breaks the
//! signature.
//!
//! Two files are never signed:
//!
//! - `signature.toml` itself.
//! - `config.toml`, which belongs to the user and may be edited.
//!
//! A signature proves which key signed a package. It does **not** prove that
//! the code is safe: a trusted key can still sign hostile code.
//!
//! The private key is stored only in the file the signer names. It is never
//! printed, and [`SigningKey`] hides it in its `Debug` output.

use std::fmt;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use ed25519_dalek::{
    Signature, Signer, SigningKey as DalekSigningKey, VerifyingKey as DalekVerifyingKey,
};
use rand_core::OsRng;
use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use larphook_core::buildinfo::{SignaturePolicy, sha256_file, sha256_reader};
use larphook_core::error::{ErrorCode, LarpError, LarpResult};

/// The signature block inside a package, at the archive root.
pub const SIGNATURE_FILE: &str = "signature.toml";
/// The user's trust store, beside `config.toml`.
pub const TRUST_STORE_FILE: &str = "trusted-keys.toml";
pub const SIGNATURE_SCHEMA_VERSION: u32 = 1;
pub const ALGORITHM: &str = "ed25519";
const KEY_FILE_SCHEMA_VERSION: u32 = 1;
const PAYLOAD_HEADER: &[u8] = b"larphook-package-files-v1\n";
/// Files that are not part of the signature: the signature itself and the
/// user-editable config.
const UNSIGNED_FILES: [&str; 2] = [SIGNATURE_FILE, "config.toml"];

/// One file in a package: its archive path and the SHA-256 of its bytes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileHash {
    pub path: String,
    pub sha256: String,
}

/// The signature block stored as `signature.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignatureBlock {
    pub schema_version: u32,
    pub algorithm: String,
    pub key_id: String,
    pub public_key: String,
    pub files: Vec<FileHash>,
    pub signature: String,
}

impl SignatureBlock {
    /// Sign a list of files. The list is sorted, so the same files always
    /// produce the same signed bytes.
    pub fn create(key: &SigningKey, files: &[FileHash]) -> Self {
        let mut files = files.to_vec();
        files.sort();
        let signature = key.dalek().sign(&payload(&files));
        Self {
            schema_version: SIGNATURE_SCHEMA_VERSION,
            algorithm: ALGORITHM.to_owned(),
            key_id: key.key_id().to_owned(),
            public_key: key.public_key_hex(),
            files,
            signature: to_hex(&signature.to_bytes()),
        }
    }

    pub fn parse(text: &str) -> LarpResult<Self> {
        let block: Self = toml::from_str(text).map_err(|error| {
            LarpError::new(
                ErrorCode::ManifestInvalid,
                format!("signature.toml: {error}"),
            )
        })?;
        block.validate()?;
        Ok(block)
    }

    pub fn load(path: &Path) -> LarpResult<Self> {
        let text = fs::read_to_string(path)
            .map_err(LarpError::io(format!("could not read {}", path.display())))?;
        Self::parse(&text)
    }

    pub fn to_toml(&self) -> LarpResult<String> {
        toml::to_string(self)
            .map_err(|error| LarpError::new(ErrorCode::InternalError, error.to_string()))
    }

    pub fn save(&self, path: &Path) -> LarpResult<()> {
        let text = self.to_toml()?;
        fs::write(path, text).map_err(LarpError::io(format!("could not write {}", path.display())))
    }

    fn validate(&self) -> LarpResult<()> {
        if self.schema_version != SIGNATURE_SCHEMA_VERSION {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                format!(
                    "signature.toml schema {} is not {SIGNATURE_SCHEMA_VERSION}",
                    self.schema_version
                ),
            ));
        }
        if self.algorithm != ALGORITHM {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                format!("signature.toml uses {}, not {ALGORITHM}", self.algorithm),
            ));
        }
        from_hex(&self.public_key, 32, "public key")?;
        from_hex(&self.signature, 64, "signature")?;
        Ok(())
    }

    /// Check the signature and compare it with the files that are present.
    ///
    /// Errors name the first problem: a changed file, an extra file, a missing
    /// file or a signature that does not match.
    pub fn verify(&self, files: &[FileHash]) -> LarpResult<()> {
        self.validate()?;
        let key = VerifyingKey::from_public_hex(&self.public_key)?;
        if key.key_id() != self.key_id {
            return Err(LarpError::new(
                ErrorCode::ManifestInvalid,
                format!(
                    "signature.toml names key {} but the public key is {}",
                    self.key_id,
                    key.key_id()
                ),
            ));
        }
        let mut signed = self.files.clone();
        signed.sort();
        let mut present = files.to_vec();
        present.sort();
        for file in &present {
            if !signed.iter().any(|known| known.path == file.path) {
                return Err(LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!("file {} is not covered by the signature", file.path),
                ));
            }
        }
        for file in &signed {
            match present.iter().find(|found| found.path == file.path) {
                Some(found) if found.sha256 != file.sha256 => {
                    return Err(LarpError::new(
                        ErrorCode::ManifestInvalid,
                        format!("file {} does not match the signed hash", file.path),
                    ));
                }
                Some(_) => {}
                None => {
                    return Err(LarpError::new(
                        ErrorCode::ManifestInvalid,
                        format!("file {} is signed but missing", file.path),
                    ));
                }
            }
        }
        key.check(&payload(&self.files), &self.signature)
            .map_err(|error| {
                LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!("signature does not verify: {}", error.message),
                )
            })
    }
}

/// The signed bytes: a fixed header, then every path and hash, sorted.
fn payload(files: &[FileHash]) -> Vec<u8> {
    let mut sorted: Vec<&FileHash> = files.iter().collect();
    sorted.sort();
    let mut out = PAYLOAD_HEADER.to_vec();
    for file in sorted {
        out.extend_from_slice(file.path.as_bytes());
        out.push(0);
        out.extend_from_slice(file.sha256.as_bytes());
        out.push(b'\n');
    }
    out
}

// ---- Keys -------------------------------------------------------------------

/// A private signing key. Its secret bytes never appear in `Debug`.
pub struct SigningKey {
    key_id: String,
    secret: [u8; 32],
}

impl SigningKey {
    /// Make a new key from the operating system's random generator.
    pub fn generate() -> Self {
        Self::from_seed(DalekSigningKey::generate(&mut OsRng).to_bytes())
    }

    pub fn from_seed(seed: [u8; 32]) -> Self {
        let dalek = DalekSigningKey::from_bytes(&seed);
        Self {
            key_id: key_id_for(&dalek.verifying_key()),
            secret: seed,
        }
    }

    pub fn from_secret_hex(text: &str) -> LarpResult<Self> {
        let bytes = from_hex(text, 32, "secret key")?;
        let mut seed = [0u8; 32];
        seed.copy_from_slice(&bytes);
        Ok(Self::from_seed(seed))
    }

    pub fn key_id(&self) -> &str {
        &self.key_id
    }

    fn dalek(&self) -> DalekSigningKey {
        DalekSigningKey::from_bytes(&self.secret)
    }

    pub fn verifying_key(&self) -> VerifyingKey {
        VerifyingKey {
            key_id: self.key_id.clone(),
            key: self.dalek().verifying_key(),
        }
    }

    pub fn public_key_hex(&self) -> String {
        to_hex(self.dalek().verifying_key().as_bytes())
    }

    /// The secret in hex. Use it only to write the key file.
    pub fn secret_hex(&self) -> String {
        to_hex(&self.secret)
    }

    /// The private key file. The first line says not to share it.
    pub fn to_secret_file(&self) -> String {
        let file = SecretKeyFile {
            schema_version: KEY_FILE_SCHEMA_VERSION,
            key_id: self.key_id.clone(),
            secret_key: self.secret_hex(),
        };
        format!(
            "# LarpHook signing key. Keep this file private: anyone who has it can\n\
             # sign packages in your name. Never commit it and never share it.\n{}",
            toml::to_string(&file).expect("a key file always serialises")
        )
    }

    pub fn from_secret_file(text: &str) -> LarpResult<Self> {
        let file: SecretKeyFile = toml::from_str(text).map_err(|error| {
            LarpError::new(ErrorCode::InvalidArgument, format!("signing key: {error}"))
        })?;
        if file.schema_version != KEY_FILE_SCHEMA_VERSION {
            return Err(LarpError::new(
                ErrorCode::InvalidArgument,
                format!(
                    "signing key schema {} is not {KEY_FILE_SCHEMA_VERSION}",
                    file.schema_version
                ),
            ));
        }
        let key = Self::from_secret_hex(&file.secret_key)?;
        if key.key_id != file.key_id {
            return Err(LarpError::new(
                ErrorCode::InvalidArgument,
                format!(
                    "signing key file says {} but the key is {}",
                    file.key_id, key.key_id
                ),
            ));
        }
        Ok(key)
    }

    pub fn load_secret_file(path: &Path) -> LarpResult<Self> {
        let text = fs::read_to_string(path).map_err(LarpError::io(format!(
            "could not read the signing key {}",
            path.display()
        )))?;
        Self::from_secret_file(&text)
    }

    /// Write the private key. On Unix the file is readable by its owner only.
    pub fn write_secret_file(&self, path: &Path) -> LarpResult<()> {
        fs::write(path, self.to_secret_file())
            .map_err(LarpError::io(format!("could not write {}", path.display())))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(LarpError::io(
                format!("could not protect {}", path.display()),
            ))?;
        }
        Ok(())
    }

    pub fn write_public_file(&self, path: &Path, label: &str) -> LarpResult<()> {
        let text = self.verifying_key().to_public_file(label);
        fs::write(path, text).map_err(LarpError::io(format!("could not write {}", path.display())))
    }
}

impl fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SigningKey({}, secret hidden)", self.key_id)
    }
}

/// A public key, with its key id.
#[derive(Clone, PartialEq, Eq)]
pub struct VerifyingKey {
    key_id: String,
    key: DalekVerifyingKey,
}

impl VerifyingKey {
    pub fn from_public_hex(text: &str) -> LarpResult<Self> {
        let bytes = from_hex(text, 32, "public key")?;
        let mut key = [0u8; 32];
        key.copy_from_slice(&bytes);
        let key = DalekVerifyingKey::from_bytes(&key).map_err(|error| {
            LarpError::new(
                ErrorCode::InvalidArgument,
                format!("public key is not valid: {error}"),
            )
        })?;
        Ok(Self {
            key_id: key_id_for(&key),
            key,
        })
    }

    pub fn key_id(&self) -> &str {
        &self.key_id
    }

    pub fn public_key_hex(&self) -> String {
        to_hex(self.key.as_bytes())
    }

    /// Check a signature over `message`.
    pub fn check(&self, message: &[u8], signature_hex: &str) -> LarpResult<()> {
        let bytes = from_hex(signature_hex, 64, "signature")?;
        let mut signature = [0u8; 64];
        signature.copy_from_slice(&bytes);
        self.key
            .verify_strict(message, &Signature::from_bytes(&signature))
            .map_err(|error| {
                LarpError::new(
                    ErrorCode::ManifestInvalid,
                    format!("the signature is not valid for this key: {error}"),
                )
            })
    }

    pub fn to_public_file(&self, label: &str) -> String {
        let file = PublicKeyFile {
            schema_version: KEY_FILE_SCHEMA_VERSION,
            key_id: self.key_id.clone(),
            public_key: self.public_key_hex(),
            label: label.to_owned(),
        };
        format!(
            "# LarpHook public key. Share it freely; it can only check signatures.\n{}",
            toml::to_string(&file).expect("a key file always serialises")
        )
    }

    pub fn from_public_file(text: &str) -> LarpResult<Self> {
        let file: PublicKeyFile = toml::from_str(text).map_err(|error| {
            LarpError::new(ErrorCode::InvalidArgument, format!("public key: {error}"))
        })?;
        if file.schema_version != KEY_FILE_SCHEMA_VERSION {
            return Err(LarpError::new(
                ErrorCode::InvalidArgument,
                format!(
                    "public key schema {} is not {KEY_FILE_SCHEMA_VERSION}",
                    file.schema_version
                ),
            ));
        }
        let key = Self::from_public_hex(&file.public_key)?;
        if key.key_id != file.key_id {
            return Err(LarpError::new(
                ErrorCode::InvalidArgument,
                format!(
                    "public key file says {} but the key is {}",
                    file.key_id, key.key_id
                ),
            ));
        }
        Ok(key)
    }

    pub fn load_file(path: &Path) -> LarpResult<Self> {
        let text = fs::read_to_string(path).map_err(LarpError::io(format!(
            "could not read the public key {}",
            path.display()
        )))?;
        Self::from_public_file(&text)
    }
}

impl fmt::Debug for VerifyingKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "VerifyingKey({})", self.key_id)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SecretKeyFile {
    schema_version: u32,
    key_id: String,
    secret_key: String,
}

/// A public key file. Users pass these files to `mods trust`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicKeyFile {
    pub schema_version: u32,
    pub key_id: String,
    pub public_key: String,
    #[serde(default)]
    pub label: String,
}

/// The key id: the first 16 hex digits of the SHA-256 of the public key.
fn key_id_for(key: &DalekVerifyingKey) -> String {
    let hash = sha256_reader(&key.as_bytes()[..]).unwrap_or_default();
    hash.chars().take(16).collect()
}
